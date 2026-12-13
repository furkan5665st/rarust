use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL, POINT};
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::CF_HDROP;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::{
    DROPFILES, DragQueryFileW, HDROP, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify,
    ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ};

use crate::config::app_data_dir;

use super::{
    ClipboardEffect, DEFAULT_ARCHIVE_EXTENSIONS, InstallMode, InstallScope, IntegrationOptions,
    IntegrationStatus, write_rarust_ico,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ECF_SEPARATORBEFORE: u32 = 0x0000_0020;

fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn to_wide_str(s: &str) -> Vec<u16> {
    to_wide(OsStr::new(s))
}

fn root_hive(scope: InstallScope) -> RegKey {
    match scope {
        InstallScope::CurrentUser => RegKey::predef(HKEY_CURRENT_USER),
        InstallScope::AllUsers => RegKey::predef(HKEY_LOCAL_MACHINE),
    }
}

pub(super) fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

fn normalize_win_path(p: &Path) -> String {
    let raw = p.to_string_lossy().replace('/', "\\");
    raw.trim_start_matches("\\\\?\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_under_env_dir(norm_path: &str, env_key: &str) -> bool {
    let Ok(val) = std::env::var(env_key) else {
        return false;
    };
    let base = normalize_win_path(Path::new(&val));
    if base.is_empty() {
        return false;
    }
    norm_path == base || norm_path.starts_with(&format!("{base}\\"))
}

pub(super) fn detect_install_mode(exe_path: &Path) -> InstallMode {
    if let Some(dir) = exe_path.parent() {
        if dir.join("rarust.ini").exists() || dir.join("RaRust.ini").exists() {
            return InstallMode::Portable;
        }
        let norm = normalize_win_path(dir);
        if is_under_env_dir(&norm, "ProgramFiles") || is_under_env_dir(&norm, "ProgramFiles(x86)") {
            return InstallMode::InstalledMachine;
        }
        if dir.join("Uninstall.exe").exists() || dir.join(".rarust-installed").exists() {
            return InstallMode::InstalledUser;
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let programs_base = normalize_win_path(&PathBuf::from(local).join("Programs\\RaRust"));
            if norm == programs_base || norm.starts_with(&format!("{programs_base}\\")) {
                return InstallMode::InstalledUser;
            }
        }
    }
    InstallMode::Portable
}

pub(super) fn path_requires_elevation(path: &Path) -> bool {
    let norm = normalize_win_path(path);
    for env_key in ["ProgramFiles", "ProgramFiles(x86)", "SystemRoot", "ProgramData"] {
        if is_under_env_dir(&norm, env_key) {
            return true;
        }
    }
    let mut probe_dir = path.to_path_buf();
    while !probe_dir.is_dir() {
        let Some(parent) = probe_dir.parent() else {
            return false;
        };
        if parent == probe_dir {
            return false;
        }
        probe_dir = parent.to_path_buf();
    }
    let probe_file = probe_dir.join(format!(".rarust_perm_probe_{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_file)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe_file);
            false
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => true,
        Err(_) => false,
    }
}

pub(super) fn needs_elevation_for_options(opts: &IntegrationOptions) -> bool {
    if is_elevated() {
        return false;
    }
    opts.scope == InstallScope::AllUsers
}

fn extract_exe_from_command(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let candidate = &rest[..end];
        if !candidate.is_empty() {
            return Some(PathBuf::from(candidate));
        }
    } else if let Some(first) = trimmed.split_whitespace().next() {
        if !first.is_empty() {
            return Some(PathBuf::from(first));
        }
    }
    None
}

fn has_context_menu_in(hive: &RegKey) -> bool {
    let Ok(classes) = hive.open_subkey_with_flags("Software\\Classes", KEY_READ) else {
        return false;
    };
    for candidate in [
        "*\\shell\\RaRust",
        "*\\shell\\RaRust_01_Open",
        "*\\shell\\RaRust_07_Add",
        "Directory\\shell\\RaRust",
    ] {
        if classes.open_subkey_with_flags(candidate, KEY_READ).is_ok() {
            return true;
        }
    }
    false
}

fn has_default_app_in(hive: &RegKey) -> bool {
    if let Ok(reg_apps) = hive.open_subkey_with_flags("Software\\RegisteredApplications", KEY_READ) {
        if reg_apps.get_value::<String, _>("RaRust").is_ok() {
            return true;
        }
    }
    false
}

fn read_registered_info_from(hive: &RegKey) -> (bool, Option<PathBuf>, Option<PathBuf>) {
    let Ok(classes) = hive.open_subkey_with_flags("Software\\Classes", KEY_READ) else {
        return (false, None, None);
    };
    let Ok(prog) = classes.open_subkey_with_flags("RaRust.Archive", KEY_READ) else {
        return (false, None, None);
    };
    let exe = prog
        .open_subkey_with_flags("shell\\open\\command", KEY_READ)
        .ok()
        .and_then(|k| k.get_value::<String, _>("").ok())
        .and_then(|cmd| extract_exe_from_command(&cmd));
    let icon = prog
        .open_subkey_with_flags("DefaultIcon", KEY_READ)
        .ok()
        .and_then(|k| k.get_value::<String, _>("").ok())
        .map(|raw| {
            let trimmed = raw.trim().trim_matches('"');
            let base = trimmed.split(',').next().unwrap_or(trimmed).trim_matches('"');
            PathBuf::from(base)
        });
    (true, exe, icon)
}

pub(super) fn query_integration_status(exe_path: &Path) -> IntegrationStatus {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (user_reg, user_exe, user_icon) = read_registered_info_from(&hkcu);
    let (mach_reg, mach_exe, mach_icon) = read_registered_info_from(&hklm);
    let ctx_reg = has_context_menu_in(&hkcu) || has_context_menu_in(&hklm);
    let def_reg = has_default_app_in(&hkcu) || has_default_app_in(&hklm);

    IntegrationStatus {
        install_mode: detect_install_mode(exe_path),
        is_elevated: is_elevated(),
        user_registered: user_reg,
        machine_registered: mach_reg,
        context_menu_registered: ctx_reg,
        default_app_registered: def_reg,
        registered_exe: user_exe.or(mach_exe),
        icon_path: user_icon.or(mach_icon),
        shell_ext_registered: false,
    }
}

fn ensure_icon_spec(opts: &IntegrationOptions) -> (String, Option<PathBuf>) {
    if let Some(ref custom) = opts.icon_path {
        if write_rarust_ico(custom).is_ok() {
            return (format!("\"{}\",0", custom.display()), Some(custom.clone()));
        }
    }
    if let Some(dir) = opts.exe_path.parent() {
        let beside = dir.join("RaRust.ico");
        if write_rarust_ico(&beside).is_ok() {
            return (format!("\"{}\",0", beside.display()), Some(beside));
        }
    }
    let fallback_ico = app_data_dir().join("RaRust.ico");
    if write_rarust_ico(&fallback_ico).is_ok() {
        return (
            format!("\"{}\",0", fallback_ico.display()),
            Some(fallback_ico),
        );
    }
    (format!("\"{}\",0", opts.exe_path.display()), None)
}

fn mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "rar" => Some("application/vnd.rar"),
        "zip" | "zipx" => Some("application/zip"),
        "7z" => Some("application/x-7z-compressed"),
        "tar" => Some("application/x-tar"),
        "gz" | "tgz" => Some("application/gzip"),
        "bz2" | "tbz2" => Some("application/x-bzip2"),
        "xz" | "txz" => Some("application/x-xz"),
        "zst" | "tzst" => Some("application/zstd"),
        "cab" => Some("application/vnd.ms-cab-compressed"),
        "iso" => Some("application/x-iso9660-image"),
        "lzh" | "lha" => Some("application/x-lzh-compressed"),
        "arj" => Some("application/x-arj"),
        _ => None,
    }
}

fn build_archive_applies_to(extensions: &[String]) -> String {
    let mut all: Vec<String> = DEFAULT_ARCHIVE_EXTENSIONS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    for ext in extensions {
        let cleaned = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if !cleaned.is_empty() && !all.contains(&cleaned) {
            all.push(cleaned);
        }
    }
    all.into_iter()
        .map(|ext| format!("System.FileExtension:=\".{ext}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn write_verb_entry(
    parent_shell: &RegKey,
    subkey_name: &str,
    label: &str,
    command_line: &str,
    icon_spec: Option<&str>,
    applies_to: Option<&str>,
    separator_before: bool,
    multi_select: Option<&str>,
) -> anyhow::Result<()> {
    let (verb_key, _) = parent_shell.create_subkey(subkey_name)?;
    verb_key.set_value("MUIVerb", &label)?;
    if let Some(ico) = icon_spec {
        verb_key.set_value("Icon", &ico)?;
    }
    if let Some(aqs) = applies_to {
        verb_key.set_value("AppliesTo", &aqs)?;
    }
    if separator_before {
        verb_key.set_value("CommandFlags", &ECF_SEPARATORBEFORE)?;
    }
    if let Some(ms) = multi_select {
        verb_key.set_value("MultiSelectModel", &ms)?;
    }
    let (cmd_key, _) = verb_key.create_subkey("command")?;
    cmd_key.set_value("", &command_line)?;
    Ok(())
}

fn clean_shell_verbs_under(classes: &RegKey, target_shell: &str) {
    if let Ok(shell_key) = classes.open_subkey_with_flags(target_shell, KEY_ALL_ACCESS) {
        let to_delete: Vec<String> = shell_key
            .enum_keys()
            .filter_map(|k| k.ok())
            .filter(|name| name == "RaRust" || name.starts_with("RaRust_"))
            .collect();
        for name in to_delete {
            let _ = shell_key.delete_subkey_all(&name);
        }
    }
}

fn notify_shell_assoc_changed() {
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

pub(super) fn apply_integration(opts: &IntegrationOptions) -> anyhow::Result<Vec<String>> {
    if needs_elevation_for_options(opts) {
        anyhow::bail!("Administrator privileges are required for All Users shell integration");
    }

    let mut notes = Vec::new();
    let hive = root_hive(opts.scope);
    let scope_label = match opts.scope {
        InstallScope::CurrentUser => "HKCU",
        InstallScope::AllUsers => "HKLM",
    };
    let (classes, _) = hive.create_subkey("Software\\Classes")?;
    let exe = opts.exe_path.to_string_lossy().to_string();
    let exe_dir = opts
        .exe_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let (icon_spec, written_ico) = ensure_icon_spec(opts);
    if let Some(ico_p) = written_ico {
        notes.push(format!("Wrote icon {}", ico_p.display()));
    }

    let (base_prog, _) = classes.create_subkey("RaRust.Archive")?;
    base_prog.set_value("", &"RaRust Archive")?;
    let (base_ico, _) = base_prog.create_subkey("DefaultIcon")?;
    base_ico.set_value("", &icon_spec)?;
    let (base_open, _) = base_prog.create_subkey("shell\\open\\command")?;
    base_open.set_value("", &format!("\"{exe}\" \"%1\""))?;
    let (base_shell, _) = base_prog.create_subkey("shell")?;
    let opt_icon = if opts.icons_in_context_menus {
        Some(icon_spec.as_str())
    } else {
        None
    };
    let _ = write_verb_entry(
        &base_shell,
        "extract",
        &opts.labels.extract_files,
        &format!("\"{exe}\" --ctx-extract \"%1\""),
        opt_icon,
        None,
        false,
        None,
    );
    let _ = write_verb_entry(
        &base_shell,
        "extract_here",
        &opts.labels.extract_here,
        &format!("\"{exe}\" --ctx-extract-here \"%1\""),
        opt_icon,
        None,
        false,
        None,
    );
    let _ = write_verb_entry(
        &base_shell,
        "extract_folder",
        &opts.labels.extract_to_folder,
        &format!("\"{exe}\" --ctx-extract-to-folder \"%1\""),
        opt_icon,
        None,
        false,
        None,
    );

    let mut exts: Vec<String> = Vec::new();
    for raw in &opts.extensions {
        let cleaned = raw.trim().trim_start_matches('.').to_ascii_lowercase();
        if !cleaned.is_empty() && !exts.contains(&cleaned) {
            exts.push(cleaned);
        }
    }

    for ext in &exts {
        let prog_id = format!("RaRust.{ext}");
        let (prog_key, _) = classes.create_subkey(&prog_id)?;
        prog_key.set_value("", &format!("RaRust {} Archive", ext.to_ascii_uppercase()))?;
        let (p_ico, _) = prog_key.create_subkey("DefaultIcon")?;
        p_ico.set_value("", &icon_spec)?;
        let (p_open, _) = prog_key.create_subkey("shell\\open\\command")?;
        p_open.set_value("", &format!("\"{exe}\" \"%1\""))?;

        let dot_ext = format!(".{ext}");
        if let Ok((ext_key, _)) = classes.create_subkey(&dot_ext) {
            let _ = ext_key.set_value("", &prog_id);
            let _ = ext_key.set_value("PerceivedType", &"compressed");
            if let Some(mime) = mime_for_ext(ext) {
                let _ = ext_key.set_value("Content Type", &mime);
            }
            if let Ok((owp, _)) = ext_key.create_subkey("OpenWithProgids") {
                let _ = owp.set_value(&prog_id, &"");
                let _ = owp.set_value("RaRust.Archive", &"");
            }
            if opts.context_items.new_rar_archive && ext == "rar" {
                if let Ok((sn, _)) = ext_key.create_subkey("ShellNew") {
                    let _ = sn.set_value("NullFile", &"");
                }
            } else if opts.context_items.new_zip_archive && ext == "zip" {
                if let Ok((sn, _)) = ext_key.create_subkey("ShellNew") {
                    let _ = sn.set_value("NullFile", &"");
                }
            }
        }
    }
    notes.push(format!(
        "Registered {} archive extensions under {scope_label}\\Software\\Classes",
        exts.len()
    ));

    let (app_key, _) = classes.create_subkey("Applications\\RaRust.exe")?;
    app_key.set_value("FriendlyAppName", &"RaRust Archive Manager")?;
    let (app_ico, _) = app_key.create_subkey("DefaultIcon")?;
    app_ico.set_value("", &icon_spec)?;
    let (app_open, _) = app_key.create_subkey("shell\\open\\command")?;
    app_open.set_value("", &format!("\"{exe}\" \"%1\""))?;
    let (supp, _) = app_key.create_subkey("SupportedTypes")?;
    for ext in &exts {
        let _ = supp.set_value(format!(".{ext}"), &"");
    }

    if let Ok((app_paths, _)) =
        hive.create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\RaRust.exe")
    {
        let _ = app_paths.set_value("", &exe);
        let _ = app_paths.set_value("Path", &exe_dir);
    }

    if opts.register_default_app {
        let (caps, _) = hive.create_subkey("Software\\RaRust\\Capabilities")?;
        caps.set_value("ApplicationName", &"RaRust")?;
        caps.set_value(
            "ApplicationDescription",
            &"RaRust Archive Manager — fast native archiver for RAR5, ZIP, 7Z, TAR, and more",
        )?;
        caps.set_value("ApplicationIcon", &icon_spec)?;
        let (fa, _) = caps.create_subkey("FileAssociations")?;
        for ext in &exts {
            let _ = fa.set_value(format!(".{ext}"), &format!("RaRust.{ext}"));
        }
        let (reg_apps, _) = hive.create_subkey("Software\\RegisteredApplications")?;
        reg_apps.set_value("RaRust", &"Software\\RaRust\\Capabilities")?;
        notes.push(format!("Registered Default Apps capabilities under {scope_label}"));
    }

    clean_shell_verbs_under(&classes, "*\\shell");
    clean_shell_verbs_under(&classes, "Directory\\shell");

    if opts.integrate_into_shell {
        let applies_to = build_archive_applies_to(&exts);
        let ci = &opts.context_items;

        if opts.cascaded_context_menus {
            let (file_root, _) = classes.create_subkey("*\\shell\\RaRust")?;
            file_root.set_value("MUIVerb", &opts.labels.root_menu)?;
            if let Some(ico) = opt_icon {
                file_root.set_value("Icon", &ico)?;
            }
            file_root.set_value("SubCommands", &"")?;
            file_root.set_value("MultiSelectModel", &"Player")?;
            let (file_sub, _) = file_root.create_subkey("shell")?;

            let mut archive_items_added = false;
            if ci.open_archive {
                write_verb_entry(
                    &file_sub,
                    "01_Open",
                    &opts.labels.open_with_rarust,
                    &format!("\"{exe}\" --ctx-open \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Single"),
                )?;
                archive_items_added = true;
            }
            if ci.extract_files {
                write_verb_entry(
                    &file_sub,
                    "02_Extract",
                    &opts.labels.extract_files,
                    &format!("\"{exe}\" --ctx-extract \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Single"),
                )?;
                archive_items_added = true;
            }
            if ci.extract_here {
                write_verb_entry(
                    &file_sub,
                    "03_ExtractHere",
                    &opts.labels.extract_here,
                    &format!("\"{exe}\" --ctx-extract-here \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Player"),
                )?;
                archive_items_added = true;
            }
            if ci.extract_to_folder {
                write_verb_entry(
                    &file_sub,
                    "04_ExtractToFolder",
                    &opts.labels.extract_to_folder,
                    &format!("\"{exe}\" --ctx-extract-to-folder \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Player"),
                )?;
                archive_items_added = true;
            }
            if ci.test_archive {
                write_verb_entry(
                    &file_sub,
                    "05_Test",
                    &opts.labels.test_archive,
                    &format!("\"{exe}\" --ctx-test \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    archive_items_added,
                    Some("Single"),
                )?;
            }
            if ci.convert_archive {
                write_verb_entry(
                    &file_sub,
                    "06_Convert",
                    &opts.labels.convert_archive,
                    &format!("\"{exe}\" --ctx-convert \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Player"),
                )?;
            }
            if ci.add_to_archive {
                write_verb_entry(
                    &file_sub,
                    "07_Add",
                    &opts.labels.add_to_archive,
                    &format!("\"{exe}\" --ctx-add \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }
            if ci.add_to_name {
                write_verb_entry(
                    &file_sub,
                    "08_AddQuick",
                    &opts.labels.add_to_rar,
                    &format!("\"{exe}\" --ctx-add-quick \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
                write_verb_entry(
                    &file_sub,
                    "09_AddQuickZip",
                    &opts.labels.add_to_zip,
                    &format!("\"{exe}\" --ctx-add-quick-zip \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }

            let (dir_root, _) = classes.create_subkey("Directory\\shell\\RaRust")?;
            dir_root.set_value("MUIVerb", &opts.labels.root_menu)?;
            if let Some(ico) = opt_icon {
                dir_root.set_value("Icon", &ico)?;
            }
            dir_root.set_value("SubCommands", &"")?;
            dir_root.set_value("MultiSelectModel", &"Player")?;
            let (dir_sub, _) = dir_root.create_subkey("shell")?;
            if ci.add_to_archive {
                write_verb_entry(
                    &dir_sub,
                    "01_Add",
                    &opts.labels.add_to_archive,
                    &format!("\"{exe}\" --ctx-add \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }
            if ci.add_to_name {
                write_verb_entry(
                    &dir_sub,
                    "02_AddQuick",
                    &opts.labels.add_to_rar,
                    &format!("\"{exe}\" --ctx-add-quick \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
                write_verb_entry(
                    &dir_sub,
                    "03_AddQuickZip",
                    &opts.labels.add_to_zip,
                    &format!("\"{exe}\" --ctx-add-quick-zip \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }
            notes.push(format!("Installed cascaded Explorer context menu ({scope_label})"));
        } else {
            let (file_shell, _) = classes.create_subkey("*\\shell")?;
            if ci.open_archive {
                write_verb_entry(
                    &file_shell,
                    "RaRust_01_Open",
                    &opts.labels.open_with_rarust,
                    &format!("\"{exe}\" --ctx-open \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Single"),
                )?;
            }
            if ci.extract_files {
                write_verb_entry(
                    &file_shell,
                    "RaRust_02_Extract",
                    &opts.labels.extract_files,
                    &format!("\"{exe}\" --ctx-extract \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Single"),
                )?;
            }
            if ci.extract_here {
                write_verb_entry(
                    &file_shell,
                    "RaRust_03_ExtractHere",
                    &opts.labels.extract_here,
                    &format!("\"{exe}\" --ctx-extract-here \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Player"),
                )?;
            }
            if ci.extract_to_folder {
                write_verb_entry(
                    &file_shell,
                    "RaRust_04_ExtractToFolder",
                    &opts.labels.extract_to_folder,
                    &format!("\"{exe}\" --ctx-extract-to-folder \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Player"),
                )?;
            }
            if ci.test_archive {
                write_verb_entry(
                    &file_shell,
                    "RaRust_05_Test",
                    &opts.labels.test_archive,
                    &format!("\"{exe}\" --ctx-test \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Single"),
                )?;
            }
            if ci.convert_archive {
                write_verb_entry(
                    &file_shell,
                    "RaRust_06_Convert",
                    &opts.labels.convert_archive,
                    &format!("\"{exe}\" --ctx-convert \"%1\""),
                    opt_icon,
                    Some(&applies_to),
                    false,
                    Some("Player"),
                )?;
            }
            if ci.add_to_archive {
                write_verb_entry(
                    &file_shell,
                    "RaRust_07_Add",
                    &opts.labels.add_to_archive,
                    &format!("\"{exe}\" --ctx-add \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }
            if ci.add_to_name {
                write_verb_entry(
                    &file_shell,
                    "RaRust_08_AddQuick",
                    &opts.labels.add_to_rar,
                    &format!("\"{exe}\" --ctx-add-quick \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
                write_verb_entry(
                    &file_shell,
                    "RaRust_09_AddQuickZip",
                    &opts.labels.add_to_zip,
                    &format!("\"{exe}\" --ctx-add-quick-zip \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }

            let (dir_shell, _) = classes.create_subkey("Directory\\shell")?;
            if ci.add_to_archive {
                write_verb_entry(
                    &dir_shell,
                    "RaRust_01_Add",
                    &opts.labels.add_to_archive,
                    &format!("\"{exe}\" --ctx-add \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }
            if ci.add_to_name {
                write_verb_entry(
                    &dir_shell,
                    "RaRust_02_AddQuick",
                    &opts.labels.add_to_rar,
                    &format!("\"{exe}\" --ctx-add-quick \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
                write_verb_entry(
                    &dir_shell,
                    "RaRust_03_AddQuickZip",
                    &opts.labels.add_to_zip,
                    &format!("\"{exe}\" --ctx-add-quick-zip \"%1\""),
                    opt_icon,
                    None,
                    false,
                    Some("Player"),
                )?;
            }
            notes.push(format!("Installed top-level Explorer context menu ({scope_label})"));
        }
    } else {
        notes.push(format!("Removed Explorer context menu ({scope_label})"));
    }

    notify_shell_assoc_changed();
    Ok(notes)
}

fn is_regkey_empty(key: &RegKey) -> bool {
    let has_subkeys = key.enum_keys().any(|k| k.is_ok());
    let has_values = key.enum_values().any(|v| v.is_ok());
    !has_subkeys && !has_values
}

pub(super) fn remove_integration(
    scope: InstallScope,
    _exe_path: Option<&Path>,
) -> anyhow::Result<Vec<String>> {
    if scope == InstallScope::AllUsers && !is_elevated() {
        anyhow::bail!("Administrator privileges are required to remove All Users integration");
    }

    let mut notes = Vec::new();
    let hive = root_hive(scope);
    let scope_label = match scope {
        InstallScope::CurrentUser => "HKCU",
        InstallScope::AllUsers => "HKLM",
    };

    if let Ok(classes) = hive.open_subkey_with_flags("Software\\Classes", KEY_ALL_ACCESS) {
        clean_shell_verbs_under(&classes, "*\\shell");
        clean_shell_verbs_under(&classes, "Directory\\shell");

        let prog_ids: Vec<String> = classes
            .enum_keys()
            .filter_map(|k| k.ok())
            .filter(|name| name == "RaRust.Archive" || name.starts_with("RaRust."))
            .collect();
        for pid in prog_ids {
            let _ = classes.delete_subkey_all(&pid);
        }

        let ext_keys: Vec<String> = classes
            .enum_keys()
            .filter_map(|k| k.ok())
            .filter(|name| name.starts_with('.'))
            .collect();
        for dot_ext in ext_keys {
            let mut remove_ext_key = false;
            if let Ok(ek) = classes.open_subkey_with_flags(&dot_ext, KEY_ALL_ACCESS) {
                let mut owned_by_rarust = false;
                if let Ok(def_val) = ek.get_value::<String, _>("") {
                    if def_val.starts_with("RaRust.") {
                        let _ = ek.delete_value("");
                        owned_by_rarust = true;
                    }
                }

                let mut remove_owp = false;
                if let Ok(owp) = ek.open_subkey_with_flags("OpenWithProgids", KEY_ALL_ACCESS) {
                    let vals: Vec<String> = owp
                        .enum_values()
                        .filter_map(|v| v.ok().map(|(name, _)| name))
                        .filter(|name| name.starts_with("RaRust."))
                        .collect();
                    if !vals.is_empty() {
                        owned_by_rarust = true;
                    }
                    for v in vals {
                        let _ = owp.delete_value(&v);
                    }
                    if owned_by_rarust && is_regkey_empty(&owp) {
                        remove_owp = true;
                    }
                }
                if remove_owp {
                    let _ = ek.delete_subkey("OpenWithProgids");
                }

                let is_rar_or_zip =
                    dot_ext.eq_ignore_ascii_case(".rar") || dot_ext.eq_ignore_ascii_case(".zip");
                if owned_by_rarust && is_rar_or_zip {
                    let mut remove_sn = false;
                    if let Ok(sn) = ek.open_subkey_with_flags("ShellNew", KEY_ALL_ACCESS) {
                        let has_other_shellnew = sn.get_value::<String, _>("FileName").is_ok()
                            || sn.get_raw_value("Data").is_ok()
                            || sn.get_value::<String, _>("Command").is_ok();
                        if !has_other_shellnew && sn.get_value::<String, _>("NullFile").is_ok() {
                            let _ = sn.delete_value("NullFile");
                            if is_regkey_empty(&sn) {
                                remove_sn = true;
                            }
                        }
                    }
                    if remove_sn {
                        let _ = ek.delete_subkey("ShellNew");
                    }
                }

                if owned_by_rarust {
                    let has_default = ek.get_value::<String, _>("").is_ok();
                    let has_subkeys = ek.enum_keys().any(|k| k.is_ok());
                    if !has_default && !has_subkeys {
                        let _ = ek.delete_value("PerceivedType");
                        let _ = ek.delete_value("Content Type");
                        if is_regkey_empty(&ek) {
                            remove_ext_key = true;
                        }
                    }
                }
            }
            if remove_ext_key {
                let _ = classes.delete_subkey(&dot_ext);
            }
        }

        let _ = classes.delete_subkey_all("Applications\\RaRust.exe");
        notes.push(format!(
            "Cleaned ProgIDs, OpenWithProgids, and Explorer menus under {scope_label}"
        ));
    }

    let _ = hive.delete_subkey_all(
        "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\RaRust.exe",
    );
    let _ = hive.delete_subkey_all("Software\\RaRust\\Capabilities");
    let remove_rarust_root = hive
        .open_subkey_with_flags("Software\\RaRust", KEY_READ)
        .map(|k| is_regkey_empty(&k))
        .unwrap_or(false);
    if remove_rarust_root {
        let _ = hive.delete_subkey("Software\\RaRust");
    }
    if let Ok(reg_apps) =
        hive.open_subkey_with_flags("Software\\RegisteredApplications", KEY_ALL_ACCESS)
    {
        let _ = reg_apps.delete_value("RaRust");
    }

    notify_shell_assoc_changed();
    notes.push(format!("Removed Default Apps registration under {scope_label}"));
    Ok(notes)
}

pub(super) fn open_default_apps_settings() -> anyhow::Result<()> {
    let verb = to_wide_str("open");
    let target = to_wide_str("ms-settings:defaultapps");
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (rc as isize) <= 32 {
        anyhow::bail!("Failed to open Windows Default Apps settings (code {})", rc as isize);
    }
    Ok(())
}

fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            out.push_str(&"\\".repeat(backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            if backslashes > 0 {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
            }
            out.push(ch);
        }
    }
    if backslashes > 0 {
        out.push_str(&"\\".repeat(backslashes * 2));
    }
    out.push('"');
    out
}

pub(super) fn relaunch_elevated(exe_path: &Path, args: &[String]) -> anyhow::Result<()> {
    let verb = to_wide_str("runas");
    let file = to_wide(exe_path.as_os_str());
    let params_str = args
        .iter()
        .map(|a| quote_win_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    let params = to_wide_str(&params_str);
    let cwd = exe_path
        .parent()
        .map(|p| to_wide(p.as_os_str()))
        .unwrap_or_else(|| to_wide_str("."));

    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            if args.is_empty() {
                std::ptr::null()
            } else {
                params.as_ptr()
            },
            cwd.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if (rc as isize) <= 32 {
        anyhow::bail!("Elevation request was cancelled or failed (code {})", rc as isize);
    }
    Ok(())
}

fn create_shortcut_ps(
    lnk_path: &Path,
    exe_path: &Path,
    icon_path: Option<&Path>,
) -> anyhow::Result<()> {
    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let icon_loc = match icon_path {
        Some(ico) => ico.display().to_string(),
        None => format!("{},0", exe_path.display()),
    };
    let work_dir = exe_path
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $s = $ws.CreateShortcut('{}'); \
         $s.TargetPath = '{}'; \
         $s.WorkingDirectory = '{}'; \
         $s.IconLocation = '{}'; \
         $s.Description = 'RaRust Archive Manager'; \
         $s.Save()",
        lnk_path.display().to_string().replace('\'', "''"),
        exe_path.display().to_string().replace('\'', "''"),
        work_dir.replace('\'', "''"),
        icon_loc.replace('\'', "''"),
    );
    let out = Command::new("powershell")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .output()?;
    if !out.status.success() {
        anyhow::bail!(
            "Failed to create shortcut {}: {}",
            lnk_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

fn desktop_shortcut_path(scope: InstallScope) -> anyhow::Result<PathBuf> {
    let base = match scope {
        InstallScope::CurrentUser => std::env::var("USERPROFILE")?,
        InstallScope::AllUsers => std::env::var("PUBLIC").unwrap_or_else(|_| "C:\\Users\\Public".into()),
    };
    Ok(PathBuf::from(base).join("Desktop").join("RaRust.lnk"))
}

fn start_menu_dir_path(scope: InstallScope) -> anyhow::Result<PathBuf> {
    let base = match scope {
        InstallScope::CurrentUser => std::env::var("APPDATA")?,
        InstallScope::AllUsers => std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into()),
    };
    Ok(PathBuf::from(base).join("Microsoft\\Windows\\Start Menu\\Programs\\RaRust"))
}

pub(super) fn create_desktop_shortcut_for(
    exe_path: &Path,
    icon_path: Option<&Path>,
    scope: InstallScope,
) -> anyhow::Result<PathBuf> {
    let lnk = desktop_shortcut_path(scope)?;
    create_shortcut_ps(&lnk, exe_path, icon_path)?;
    Ok(lnk)
}

pub(super) fn create_start_menu_shortcut_for(
    exe_path: &Path,
    icon_path: Option<&Path>,
    scope: InstallScope,
) -> anyhow::Result<PathBuf> {
    let dir = start_menu_dir_path(scope)?;
    let lnk = dir.join("RaRust.lnk");
    create_shortcut_ps(&lnk, exe_path, icon_path)?;
    Ok(lnk)
}

pub(super) fn remove_shortcuts(scope: InstallScope) -> anyhow::Result<()> {
    if let Ok(desk) = desktop_shortcut_path(scope) {
        if desk.exists() {
            let _ = std::fs::remove_file(&desk);
        }
    }
    if let Ok(sm_dir) = start_menu_dir_path(scope) {
        if sm_dir.exists() {
            let _ = std::fs::remove_dir_all(&sm_dir);
        }
    }
    Ok(())
}

pub(super) fn open_folder_in_file_manager(path: &Path) -> anyhow::Result<()> {
    Command::new("explorer.exe").arg(path).spawn()?;
    Ok(())
}

pub(super) fn print_file_native(path: &Path) -> anyhow::Result<()> {
    Command::new("notepad.exe").arg("/p").arg(path).spawn()?;
    Ok(())
}

pub(super) fn list_root_drives() -> Vec<PathBuf> {
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for i in 0..26u32 {
        if (mask & (1u32 << i)) != 0 {
            let ch = (b'A' + i as u8) as char;
            drives.push(PathBuf::from(format!("{ch}:\\")));
        }
    }
    if drives.is_empty() {
        drives.push(PathBuf::from("C:\\"));
    }
    drives
}

struct ClipboardGuard;
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

fn open_clipboard_with_retry() -> anyhow::Result<ClipboardGuard> {
    for _ in 0..8 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return Ok(ClipboardGuard);
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    anyhow::bail!("Failed to open Windows clipboard")
}

fn normalize_clipboard_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let s = abs.to_string_lossy().replace('/', "\\");
    let stripped = s.trim_start_matches("\\\\?\\");
    PathBuf::from(stripped)
}

fn build_dropfiles_wide_list(paths: &[PathBuf]) -> Vec<u16> {
    let mut wides = Vec::new();
    for p in paths {
        let norm = normalize_clipboard_path(p);
        wides.extend(norm.as_os_str().encode_wide());
        wides.push(0);
    }
    wides.push(0);
    wides
}

pub(super) fn set_clipboard_files(
    paths: &[PathBuf],
    effect: ClipboardEffect,
) -> anyhow::Result<()> {
    if paths.is_empty() {
        anyhow::bail!("No paths supplied for clipboard");
    }
    let wides = build_dropfiles_wide_list(paths);
    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wides.len() * std::mem::size_of::<u16>();

    let hdrop = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) };
    if hdrop.is_null() {
        anyhow::bail!("GlobalAlloc failed for CF_HDROP");
    }
    unsafe {
        let ptr = GlobalLock(hdrop) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hdrop);
            anyhow::bail!("GlobalLock failed for CF_HDROP");
        }
        let header = DROPFILES {
            pFiles: header_size as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: 1,
        };
        std::ptr::copy_nonoverlapping(
            (&header as *const DROPFILES).cast::<u8>(),
            ptr,
            header_size,
        );
        std::ptr::copy_nonoverlapping(
            wides.as_ptr().cast::<u8>(),
            ptr.add(header_size),
            wides.len() * std::mem::size_of::<u16>(),
        );
        GlobalUnlock(hdrop);
    }

    let eff_val: u32 = match effect {
        ClipboardEffect::Copy => 1,
        ClipboardEffect::Move => 2,
    };
    let heffect = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4) };
    if !heffect.is_null() {
        unsafe {
            let eptr = GlobalLock(heffect) as *mut u32;
            if !eptr.is_null() {
                *eptr = eff_val;
                GlobalUnlock(heffect);
            }
        }
    }

    let _guard = match open_clipboard_with_retry() {
        Ok(g) => g,
        Err(e) => {
            unsafe {
                GlobalFree(hdrop);
                if !heffect.is_null() {
                    GlobalFree(heffect);
                }
            }
            return Err(e);
        }
    };

    unsafe {
        if EmptyClipboard() == 0 {
            GlobalFree(hdrop);
            if !heffect.is_null() {
                GlobalFree(heffect);
            }
            anyhow::bail!("EmptyClipboard failed");
        }
        if SetClipboardData(CF_HDROP as u32, hdrop as HANDLE).is_null() {
            GlobalFree(hdrop);
            if !heffect.is_null() {
                GlobalFree(heffect);
            }
            anyhow::bail!("SetClipboardData(CF_HDROP) failed");
        }
        if !heffect.is_null() {
            let eff_fmt = RegisterClipboardFormatW(to_wide_str("Preferred DropEffect").as_ptr());
            if eff_fmt == 0 || SetClipboardData(eff_fmt, heffect as HANDLE).is_null() {
                GlobalFree(heffect);
            }
        }
    }
    Ok(())
}

pub(super) fn get_clipboard_files() -> anyhow::Result<Option<(Vec<PathBuf>, ClipboardEffect)>> {
    if unsafe { IsClipboardFormatAvailable(CF_HDROP as u32) } == 0 {
        return Ok(None);
    }
    let _guard = open_clipboard_with_retry()?;
    let handle = unsafe { GetClipboardData(CF_HDROP as u32) };
    if handle.is_null() {
        return Ok(None);
    }
    let hdrop = handle as HDROP;
    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0) };
    if count == 0 {
        return Ok(None);
    }
    let mut paths = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let len = unsafe { DragQueryFileW(hdrop, idx, std::ptr::null_mut(), 0) };
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = unsafe { DragQueryFileW(hdrop, idx, buf.as_mut_ptr(), len + 1) };
        if copied > 0 {
            let os = OsString::from_wide(&buf[..copied as usize]);
            paths.push(PathBuf::from(os));
        }
    }
    if paths.is_empty() {
        return Ok(None);
    }

    let mut effect = ClipboardEffect::Copy;
    let eff_fmt = unsafe { RegisterClipboardFormatW(to_wide_str("Preferred DropEffect").as_ptr()) };
    if eff_fmt != 0 {
        let heff = unsafe { GetClipboardData(eff_fmt) };
        if !heff.is_null() {
            unsafe {
                let ptr = GlobalLock(heff as HGLOBAL) as *const u32;
                if !ptr.is_null() {
                    let flags = *ptr;
                    if (flags & 2) != 0 {
                        effect = ClipboardEffect::Move;
                    }
                    GlobalUnlock(heff as HGLOBAL);
                }
            }
        }
    }
    Ok(Some((paths, effect)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::shell::ContextMenuLabels;

    #[test]
    fn detect_portable_and_installed_modes() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_exe = tmp.path().join("RaRust.exe");
        std::fs::write(&fake_exe, b"").unwrap();
        assert_eq!(detect_install_mode(&fake_exe), InstallMode::Portable);

        std::fs::write(tmp.path().join("Uninstall.exe"), b"").unwrap();
        assert_eq!(detect_install_mode(&fake_exe), InstallMode::InstalledUser);

        std::fs::write(tmp.path().join("rarust.ini"), b"{}").unwrap();
        assert_eq!(detect_install_mode(&fake_exe), InstallMode::Portable);

        if let Ok(pf) = std::env::var("ProgramFiles") {
            let mach_exe = PathBuf::from(pf).join("RaRust").join("RaRust.exe");
            assert_eq!(detect_install_mode(&mach_exe), InstallMode::InstalledMachine);
            assert!(path_requires_elevation(mach_exe.parent().unwrap()));
        }
    }

    #[test]
    fn elevation_required_only_for_all_users_when_not_elevated() {
        let cfg = AppConfig::default();
        let user_opts = IntegrationOptions::from_app_config(
            &cfg,
            InstallScope::CurrentUser,
            PathBuf::from("C:\\Temp\\RaRust.exe"),
            ContextMenuLabels::default(),
        );
        assert!(!needs_elevation_for_options(&user_opts));

        let mach_opts = IntegrationOptions::from_app_config(
            &cfg,
            InstallScope::AllUsers,
            PathBuf::from("C:\\Program Files\\RaRust\\RaRust.exe"),
            ContextMenuLabels::default(),
        );
        assert_eq!(needs_elevation_for_options(&mach_opts), !is_elevated());
    }

    #[test]
    fn applies_to_and_arg_quoting_work() {
        let aqs = build_archive_applies_to(&["rar".into(), "zip".into(), "custom".into()]);
        assert!(aqs.contains("System.FileExtension:=\".rar\""));
        assert!(aqs.contains("System.FileExtension:=\".zip\""));
        assert!(aqs.contains("System.FileExtension:=\".custom\""));

        assert_eq!(quote_win_arg("--scope"), "--scope");
        assert_eq!(
            quote_win_arg("C:\\Program Files\\RaRust"),
            "\"C:\\Program Files\\RaRust\""
        );
        assert_eq!(
            extract_exe_from_command("\"C:\\Program Files\\RaRust\\RaRust.exe\" \"%1\""),
            Some(PathBuf::from("C:\\Program Files\\RaRust\\RaRust.exe"))
        );
        assert!(!list_root_drives().is_empty());

        let wides = build_dropfiles_wide_list(&[
            PathBuf::from("C:\\tmp\\a.txt"),
            PathBuf::from("C:\\tmp\\b.txt"),
        ]);
        assert!(wides.ends_with(&[0, 0]));
        let decoded: Vec<String> = wides[..wides.len().saturating_sub(2)]
            .split(|&c| c == 0)
            .map(String::from_utf16_lossy)
            .collect();
        assert_eq!(decoded, vec!["C:\\tmp\\a.txt", "C:\\tmp\\b.txt"]);
    }
}
