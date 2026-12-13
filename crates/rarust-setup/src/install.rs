use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use rarust_core::config::{ContextMenuItemsConfig, Language, app_data_dir};
use rarust_core::shell::{
    InstallScope, IntegrationOptions, ShellIntegrationPrefs, apply_integration,
    create_desktop_shortcut_for, create_start_menu_shortcut_for, is_elevated,
    path_requires_elevation, remove_integration, remove_shortcuts, save_shell_prefs,
    write_rarust_ico,
};
use serde::{Deserialize, Serialize};

use crate::i18n::{context_menu_labels, tr};
use crate::payload::{
    extract_from_source_dir, extract_payload_to, read_embedded_payload, write_clean_stub,
};

pub const APP_DISPLAY_NAME: &str = "RaRust 1.0";
pub const APP_VERSION: &str = "1.0.0";
pub const APP_PUBLISHER: &str = "RaRust";
pub const MANIFEST_FILENAME: &str = "install_manifest.json";
pub const ICON_FILENAME: &str = "RaRust.ico";
pub const UNINSTALLER_FILENAME: &str = "Uninstall.exe";
pub const GUI_EXE_FILENAME: &str = "RaRust.exe";
pub const ARP_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RaRust";

pub const INSTALLER_EXTENSIONS: &[&str] = &[
    "rar", "zip", "7z", "tar", "gz", "bz2", "xz", "zst", "cab", "iso", "lzh", "arj",
];

pub fn default_selected_extensions() -> Vec<String> {
    vec![
        "rar".into(),
        "zip".into(),
        "7z".into(),
        "tar".into(),
        "gz".into(),
        "bz2".into(),
        "xz".into(),
        "zst".into(),
        "cab".into(),
        "iso".into(),
    ]
}

pub fn default_install_dir(scope: InstallScope) -> PathBuf {
    #[cfg(windows)]
    {
        match scope {
            InstallScope::CurrentUser => {
                if let Ok(local) = std::env::var("LOCALAPPDATA") {
                    if !local.trim().is_empty() {
                        return PathBuf::from(local).join("Programs").join("RaRust");
                    }
                }
                if let Ok(up) = std::env::var("USERPROFILE") {
                    if !up.trim().is_empty() {
                        return PathBuf::from(up)
                            .join("AppData")
                            .join("Local")
                            .join("Programs")
                            .join("RaRust");
                    }
                }
                PathBuf::from(r"C:\RaRust")
            }
            InstallScope::AllUsers => {
                if let Ok(pf) = std::env::var("ProgramFiles") {
                    if !pf.trim().is_empty() {
                        return PathBuf::from(pf).join("RaRust");
                    }
                }
                PathBuf::from(r"C:\Program Files\RaRust")
            }
        }
    }
    #[cfg(not(windows))]
    {
        match scope {
            InstallScope::CurrentUser => {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
                PathBuf::from(home).join(".local").join("share").join("rarust")
            }
            InstallScope::AllUsers => PathBuf::from("/usr/local/share/rarust"),
        }
    }
}

pub fn is_protected_windows_path(path: &Path) -> bool {
    let norm = path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    for env_key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "SystemRoot", "WINDIR"] {
        if let Ok(val) = std::env::var(env_key) {
            let base = val.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
            if !base.is_empty() && (norm == base || norm.starts_with(&format!("{base}\\"))) {
                return true;
            }
        }
    }
    norm.contains(r"\program files\")
        || norm.ends_with(r"\program files")
        || norm.contains(r"\program files (x86)\")
        || norm.ends_with(r"\program files (x86)")
        || norm.contains(r"\windows\")
        || norm.ends_with(r"\windows")
}

pub fn needs_admin_for_install(scope: InstallScope, dest_dir: &Path) -> bool {
    if is_elevated() {
        return false;
    }
    if scope == InstallScope::AllUsers {
        return true;
    }
    if is_protected_windows_path(dest_dir) || path_requires_elevation(dest_dir) {
        return true;
    }
    false
}

pub fn needs_admin_for_uninstall(scope: InstallScope, install_dir: &Path) -> bool {
    if is_elevated() {
        return false;
    }
    if scope == InstallScope::AllUsers {
        return true;
    }
    is_protected_windows_path(install_dir) || path_requires_elevation(install_dir)
}

#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub scope: InstallScope,
    pub dest_dir: PathBuf,
    pub source_dir: Option<PathBuf>,
    pub extensions: Vec<String>,
    pub integrate_shell: bool,
    pub cascaded_menus: bool,
    pub icons_in_menus: bool,
    pub ctx_extract_items: bool,
    pub ctx_compress_items: bool,
    pub start_menu_shortcut: bool,
    pub desktop_shortcut: bool,
    pub register_arp: bool,
    pub language: Language,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallManifest {
    pub version: String,
    pub scope: InstallScope,
    pub install_dir: PathBuf,
    pub installed_files: Vec<String>,
    pub shell_integrated: bool,
    pub start_menu_shortcut: Option<PathBuf>,
    pub desktop_shortcut: Option<PathBuf>,
    pub arp_registered: bool,
    pub extensions: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct InstallOutcome {
    pub install_dir: PathBuf,
    pub gui_exe: PathBuf,
    pub uninstaller_exe: PathBuf,
    pub icon_path: PathBuf,
    pub files_installed: usize,
    pub notes: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct UninstallOutcome {
    pub install_dir: PathBuf,
    pub removed_files: usize,
    pub notes: Vec<String>,
    pub self_delete_scheduled: bool,
}

pub fn read_manifest(install_dir: &Path) -> Option<InstallManifest> {
    let p = install_dir.join(MANIFEST_FILENAME);
    let txt = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(&txt).ok()
}

pub fn detect_uninstall_target(
    explicit_dir: Option<&Path>,
    current_exe: &Path,
) -> (PathBuf, InstallScope) {
    if let Some(d) = explicit_dir {
        if let Some(m) = read_manifest(d) {
            return (d.to_path_buf(), m.scope);
        }
        let inferred = if is_protected_windows_path(d) {
            InstallScope::AllUsers
        } else {
            InstallScope::CurrentUser
        };
        return (d.to_path_buf(), inferred);
    }

    if let Some(parent) = current_exe.parent() {
        if let Some(m) = read_manifest(parent) {
            return (parent.to_path_buf(), m.scope);
        }
        if parent.join(GUI_EXE_FILENAME).is_file() {
            let inferred = if is_protected_windows_path(parent) {
                InstallScope::AllUsers
            } else {
                InstallScope::CurrentUser
            };
            return (parent.to_path_buf(), inferred);
        }
    }

    for scope in [InstallScope::CurrentUser, InstallScope::AllUsers] {
        let candidate = default_install_dir(scope);
        if candidate.join(MANIFEST_FILENAME).is_file() || candidate.join(GUI_EXE_FILENAME).is_file() {
            return (candidate, scope);
        }
    }

    (default_install_dir(InstallScope::CurrentUser), InstallScope::CurrentUser)
}

fn same_file_path(a: &Path, b: &Path) -> bool {
    let ca = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    #[cfg(windows)]
    {
        ca.to_string_lossy().eq_ignore_ascii_case(&cb.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        ca == cb
    }
}

pub fn perform_install<F>(
    plan: &InstallPlan,
    current_exe: &Path,
    mut on_progress: F,
) -> anyhow::Result<InstallOutcome>
where
    F: FnMut(f32, &str),
{
    let lang = plan.language;
    if plan.dest_dir.as_os_str().is_empty() {
        bail!("Destination folder cannot be empty.");
    }
    if needs_admin_for_install(plan.scope, &plan.dest_dir) {
        bail!("Administrator permission is required to install into {}.", plan.dest_dir.display());
    }

    std::fs::create_dir_all(&plan.dest_dir)
        .with_context(|| format!("Cannot create install folder {}", plan.dest_dir.display()))?;

    on_progress(0.05, tr(lang, "prog_extracting"));
    let embedded = read_embedded_payload(current_exe)?;
    let extracted_files = if let Some(ref payload) = embedded {
        extract_payload_to(payload, &plan.dest_dir, |frac, name| {
            let msg = if name.is_empty() {
                tr(lang, "prog_extracting").to_string()
            } else {
                format!("{} ({name})", tr(lang, "prog_extracting"))
            };
            on_progress(0.05 + frac * 0.50, &msg);
        })?
    } else if let Some(ref src) = plan.source_dir {
        extract_from_source_dir(src, &plan.dest_dir, |frac, name| {
            let msg = if name.is_empty() {
                tr(lang, "prog_extracting").to_string()
            } else {
                format!("{} ({name})", tr(lang, "prog_extracting"))
            };
            on_progress(0.05 + frac * 0.50, &msg);
        })?
    } else {
        bail!("No embedded payload found in setup executable and no --source-dir was provided.");
    };

    on_progress(0.60, tr(lang, "prog_icon"));
    let icon_path = plan.dest_dir.join(ICON_FILENAME);
    write_rarust_ico(&icon_path)?;

    on_progress(0.68, tr(lang, "prog_uninstaller"));
    let uninstaller_exe = plan.dest_dir.join(UNINSTALLER_FILENAME);
    if !same_file_path(current_exe, &uninstaller_exe) {
        write_clean_stub(current_exe, &uninstaller_exe)?;
    }

    let gui_exe = plan.dest_dir.join(GUI_EXE_FILENAME);
    let mut notes = Vec::new();
    notes.push(format!("Extracted {} files to {}", extracted_files.len(), plan.dest_dir.display()));

    let mut shell_integrated = false;
    if plan.integrate_shell || !plan.extensions.is_empty() {
        on_progress(0.76, tr(lang, "prog_shell"));
        let mut context_items = ContextMenuItemsConfig::default();
        context_items.open_archive = plan.ctx_extract_items;
        context_items.extract_files = plan.ctx_extract_items;
        context_items.extract_here = plan.ctx_extract_items;
        context_items.extract_to_folder = plan.ctx_extract_items;
        context_items.test_archive = plan.ctx_extract_items;
        context_items.convert_archive = plan.ctx_extract_items;
        context_items.add_to_archive = plan.ctx_compress_items;
        context_items.add_to_name = plan.ctx_compress_items;

        let opts = IntegrationOptions {
            scope: plan.scope,
            exe_path: gui_exe.clone(),
            icon_path: Some(icon_path.clone()),
            shell_ext_dll: None,
            extensions: plan.extensions.clone(),
            integrate_into_shell: plan.integrate_shell,
            cascaded_context_menus: plan.cascaded_menus,
            icons_in_context_menus: plan.icons_in_menus,
            legacy_context_menus: false,
            context_items,
            labels: context_menu_labels(lang),
            register_default_app: true,
            set_as_default_mime: false,
        };
        let shell_notes = apply_integration(&opts)?;
        notes.extend(shell_notes);
        shell_integrated = true;

        let _ = save_shell_prefs(&ShellIntegrationPrefs {
            preferred_scope: plan.scope,
            elevation_prompt_dismissed: false,
            system_wide_requested: plan.scope == InstallScope::AllUsers,
        });
    }

    let mut start_menu_shortcut = None;
    let mut desktop_shortcut = None;
    if plan.start_menu_shortcut || plan.desktop_shortcut {
        on_progress(0.85, tr(lang, "prog_shortcuts"));
        if plan.start_menu_shortcut {
            match create_start_menu_shortcut_for(&gui_exe, Some(&icon_path), plan.scope) {
                Ok(p) => {
                    notes.push(format!("Created Start Menu shortcut {}", p.display()));
                    start_menu_shortcut = Some(p);
                }
                Err(e) => notes.push(format!("Start Menu shortcut warning: {e}")),
            }
        }
        if plan.desktop_shortcut {
            match create_desktop_shortcut_for(&gui_exe, Some(&icon_path), plan.scope) {
                Ok(p) => {
                    notes.push(format!("Created Desktop shortcut {}", p.display()));
                    desktop_shortcut = Some(p);
                }
                Err(e) => notes.push(format!("Desktop shortcut warning: {e}")),
            }
        }
    }

    let mut arp_registered = false;
    if plan.register_arp {
        on_progress(0.92, tr(lang, "prog_arp"));
        let total_kb = compute_dir_size_kb(&plan.dest_dir);
        register_arp_entry(plan.scope, &plan.dest_dir, &icon_path, &uninstaller_exe, total_kb)?;
        arp_registered = true;
        notes.push("Registered in Windows Installed Apps".into());
    }

    let manifest = InstallManifest {
        version: APP_VERSION.into(),
        scope: plan.scope,
        install_dir: plan.dest_dir.clone(),
        installed_files: extracted_files.clone(),
        shell_integrated,
        start_menu_shortcut,
        desktop_shortcut,
        arp_registered,
        extensions: plan.extensions.clone(),
    };
    let manifest_json = serde_json::to_string_pretty(&manifest)?;
    std::fs::write(plan.dest_dir.join(MANIFEST_FILENAME), manifest_json)?;

    on_progress(1.0, tr(lang, "done_title"));
    Ok(InstallOutcome {
        install_dir: plan.dest_dir.clone(),
        gui_exe,
        uninstaller_exe,
        icon_path,
        files_installed: extracted_files.len(),
        notes,
    })
}

pub fn perform_uninstall<F>(
    install_dir: &Path,
    scope_override: Option<InstallScope>,
    remove_user_data: bool,
    language: Language,
    current_exe: &Path,
    mut on_progress: F,
) -> anyhow::Result<UninstallOutcome>
where
    F: FnMut(f32, &str),
{
    let manifest = read_manifest(install_dir);
    let scope = scope_override
        .or_else(|| manifest.as_ref().map(|m| m.scope))
        .unwrap_or_else(|| {
            if is_protected_windows_path(install_dir) {
                InstallScope::AllUsers
            } else {
                InstallScope::CurrentUser
            }
        });

    if needs_admin_for_uninstall(scope, install_dir) {
        bail!(
            "Administrator permission is required to uninstall from {}.",
            install_dir.display()
        );
    }

    let mut notes = Vec::new();
    let gui_exe = install_dir.join(GUI_EXE_FILENAME);

    let should_remove_shell = manifest.as_ref().map(|m| m.shell_integrated).unwrap_or(true);
    if should_remove_shell {
        on_progress(0.18, tr(language, "prog_removing_shell"));
        match remove_integration(scope, Some(&gui_exe)) {
            Ok(snotes) => notes.extend(snotes),
            Err(e) => notes.push(format!("Shell cleanup warning: {e}")),
        }
    }

    on_progress(0.38, tr(language, "prog_removing_shortcuts"));
    if let Some(ref m) = manifest {
        if let Some(ref sm) = m.start_menu_shortcut {
            let _ = std::fs::remove_file(sm);
            if let Some(dir) = sm.parent() {
                if dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.eq_ignore_ascii_case("RaRust"))
                    .unwrap_or(false)
                {
                    let _ = std::fs::remove_dir(dir);
                }
            }
            notes.push(format!("Removed shortcut {}", sm.display()));
        }
        if let Some(ref dt) = m.desktop_shortcut {
            let _ = std::fs::remove_file(dt);
            notes.push(format!("Removed shortcut {}", dt.display()));
        }
    } else {
        let _ = remove_shortcuts(scope);
        notes.push("Removed shortcuts".into());
    }

    let should_remove_arp = manifest.as_ref().map(|m| m.arp_registered).unwrap_or(true);
    if should_remove_arp {
        on_progress(0.55, tr(language, "prog_removing_arp"));
        unregister_arp_entry(scope);
        notes.push("Removed Installed Apps entry".into());
    }

    on_progress(0.72, tr(language, "prog_removing_files"));
    let mut files_to_delete: Vec<PathBuf> = Vec::new();
    if let Some(ref m) = manifest {
        for rel in &m.installed_files {
            files_to_delete.push(install_dir.join(rel));
        }
    } else {
        for known in [
            "RaRust.exe",
            "rarust-cli.exe",
            "rarust-sfx.exe",
            "RarFiles.lst",
            "rarust.ini",
        ] {
            files_to_delete.push(install_dir.join(known));
        }
    }
    files_to_delete.push(install_dir.join(ICON_FILENAME));
    files_to_delete.push(install_dir.join(MANIFEST_FILENAME));

    let mut removed_files = 0usize;
    for path in files_to_delete {
        if path.is_file() && std::fs::remove_file(&path).is_ok() {
            removed_files += 1;
        }
    }

    if remove_user_data {
        let ad = app_data_dir();
        let is_rarust_dir = ad
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("RaRust"))
            .unwrap_or(false);
        if is_rarust_dir && !same_file_path(&ad, install_dir) && ad.is_dir() {
            if std::fs::remove_dir_all(&ad).is_ok() {
                notes.push(format!("Removed user settings at {}", ad.display()));
            }
        }
    }

    remove_empty_subdirs(install_dir);

    let uninstaller_exe = install_dir.join(UNINSTALLER_FILENAME);
    let mut self_delete_scheduled = false;
    if uninstaller_exe.is_file() {
        if same_file_path(current_exe, &uninstaller_exe) {
            if std::fs::remove_file(&uninstaller_exe).is_ok() {
                removed_files += 1;
                let _ = std::fs::remove_dir(install_dir);
            } else {
                schedule_self_delete(&uninstaller_exe, install_dir);
                self_delete_scheduled = true;
                notes.push("Scheduled final cleanup of Uninstall.exe".into());
            }
        } else if std::fs::remove_file(&uninstaller_exe).is_ok() {
            removed_files += 1;
        }
    }

    if !self_delete_scheduled {
        let _ = std::fs::remove_dir(install_dir);
    }

    on_progress(1.0, tr(language, "uninstall_done_title"));
    Ok(UninstallOutcome {
        install_dir: install_dir.to_path_buf(),
        removed_files,
        notes,
        self_delete_scheduled,
    })
}

fn remove_empty_subdirs(root: &Path) {
    let mut dirs: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_dir())
        .map(|e| e.path().to_path_buf())
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        let _ = std::fs::remove_dir(d);
    }
}

fn compute_dir_size_kb(dir: &Path) -> u32 {
    let total_bytes: u64 = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum();
    ((total_bytes + 1023) / 1024).min(u32::MAX as u64) as u32
}

#[cfg(windows)]
fn register_arp_entry(
    scope: InstallScope,
    install_dir: &Path,
    icon_path: &Path,
    uninstaller_exe: &Path,
    estimated_kb: u32,
) -> anyhow::Result<()> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let root = match scope {
        InstallScope::CurrentUser => RegKey::predef(HKEY_CURRENT_USER),
        InstallScope::AllUsers => RegKey::predef(HKEY_LOCAL_MACHINE),
    };
    let (key, _) = root
        .create_subkey(ARP_REG_PATH)
        .with_context(|| format!("Failed to create Uninstall registry key for {scope:?}"))?;
    key.set_value("DisplayName", &APP_DISPLAY_NAME)?;
    key.set_value("DisplayVersion", &APP_VERSION)?;
    key.set_value("Publisher", &APP_PUBLISHER)?;
    key.set_value("DisplayIcon", &format!("\"{}\"", icon_path.display()))?;
    key.set_value("InstallLocation", &install_dir.to_string_lossy().to_string())?;
    key.set_value(
        "UninstallString",
        &format!("\"{}\" --uninstall", uninstaller_exe.display()),
    )?;
    key.set_value(
        "QuietUninstallString",
        &format!("\"{}\" --uninstall --silent", uninstaller_exe.display()),
    )?;
    key.set_value("EstimatedSize", &estimated_kb)?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)?;
    Ok(())
}

#[cfg(not(windows))]
fn register_arp_entry(
    _scope: InstallScope,
    _install_dir: &Path,
    _icon_path: &Path,
    _uninstaller_exe: &Path,
    _estimated_kb: u32,
) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn unregister_arp_entry(scope: InstallScope) {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let root = match scope {
        InstallScope::CurrentUser => RegKey::predef(HKEY_CURRENT_USER),
        InstallScope::AllUsers => RegKey::predef(HKEY_LOCAL_MACHINE),
    };
    let _ = root.delete_subkey_all(ARP_REG_PATH);
}

#[cfg(not(windows))]
fn unregister_arp_entry(_scope: InstallScope) {}

#[cfg(windows)]
fn schedule_self_delete(uninstaller_exe: &Path, install_dir: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe_str = uninstaller_exe.to_string_lossy().replace('"', "");
    let dir_str = install_dir.to_string_lossy().replace('"', "");
    let raw = format!(
        "/C ping 127.0.0.1 -n 2 >NUL & for /L %i in (1,1,15) do (if exist \"{exe_str}\" (del /F /Q \"{exe_str}\" >NUL 2>&1 & rmdir \"{dir_str}\" >NUL 2>&1 & if exist \"{exe_str}\" ping 127.0.0.1 -n 2 >NUL))"
    );
    let spawned = Command::new("cmd.exe")
        .raw_arg(&raw)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();

    if spawned.is_err() {
        let wide_exe: Vec<u16> = uninstaller_exe
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            windows_sys::Win32::Storage::FileSystem::MoveFileExW(
                wide_exe.as_ptr(),
                std::ptr::null(),
                windows_sys::Win32::Storage::FileSystem::MOVEFILE_DELAY_UNTIL_REBOOT,
            );
        }
    }
}

#[cfg(not(windows))]
fn schedule_self_delete(_uninstaller_exe: &Path, _install_dir: &Path) {}

pub fn launch_installed_app(gui_exe: &Path) {
    if gui_exe.is_file() {
        let mut cmd = std::process::Command::new(gui_exe);
        if let Some(dir) = gui_exe.parent() {
            cmd.current_dir(dir);
        }
        let _ = cmd.spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::pack_payload;

    #[test]
    fn test_protected_path_detection() {
        assert!(is_protected_windows_path(Path::new(r"C:\Program Files\RaRust")));
        assert!(is_protected_windows_path(Path::new(r"C:\Program Files (x86)\RaRust")));
        assert!(is_protected_windows_path(Path::new(r"C:\Windows\System32\RaRust")));
        assert!(!is_protected_windows_path(Path::new(r"C:\Users\Alice\AppData\Local\Programs\RaRust")));
    }

    #[test]
    fn test_isolated_install_and_uninstall_roundtrip() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let stub = tmp.path().join("stub.exe");
        std::fs::write(&stub, b"FAKE_STUB_EXE_BYTES").expect("write stub");

        let staging = tmp.path().join("staging");
        std::fs::create_dir_all(&staging).expect("mkdir staging");
        std::fs::write(staging.join("RaRust.exe"), b"GUI_EXE").expect("write gui");
        std::fs::write(staging.join("rarust-cli.exe"), b"CLI_EXE").expect("write cli");
        std::fs::write(staging.join("rarust-sfx.exe"), b"SFX_EXE").expect("write sfx");
        std::fs::write(staging.join("RarFiles.lst"), b"$default\n").expect("write lst");

        let setup_exe = tmp.path().join("RaRust-Setup-x64.exe");
        pack_payload(&staging, &stub, &setup_exe).expect("pack");

        let install_dir = tmp.path().join("install_target");
        let plan = InstallPlan {
            scope: InstallScope::CurrentUser,
            dest_dir: install_dir.clone(),
            source_dir: None,
            extensions: Vec::new(),
            integrate_shell: false,
            cascaded_menus: false,
            icons_in_menus: false,
            ctx_extract_items: false,
            ctx_compress_items: false,
            start_menu_shortcut: false,
            desktop_shortcut: false,
            register_arp: false,
            language: Language::English,
        };

        let out = perform_install(&plan, &setup_exe, |_, _| {}).expect("install");
        assert_eq!(out.files_installed, 4);
        assert!(install_dir.join("RaRust.exe").is_file());
        assert!(install_dir.join("rarust-cli.exe").is_file());
        assert!(install_dir.join("rarust-sfx.exe").is_file());
        assert!(install_dir.join("RarFiles.lst").is_file());
        assert!(install_dir.join("RaRust.ico").is_file());
        assert!(install_dir.join("Uninstall.exe").is_file());
        assert!(install_dir.join(MANIFEST_FILENAME).is_file());
        assert_eq!(
            std::fs::read(install_dir.join("Uninstall.exe")).unwrap(),
            b"FAKE_STUB_EXE_BYTES"
        );

        let uninst = perform_uninstall(
            &install_dir,
            Some(InstallScope::CurrentUser),
            false,
            Language::English,
            &setup_exe,
            |_, _| {},
        )
        .expect("uninstall");
        assert!(!uninst.self_delete_scheduled);
        assert!(!install_dir.exists());
    }
}
