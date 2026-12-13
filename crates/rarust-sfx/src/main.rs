use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, MessageBoxW,
};

#[cfg(not(windows))]
const MB_OK: u32 = 0x0000;
#[cfg(not(windows))]
const MB_YESNO: u32 = 0x0004;
#[cfg(not(windows))]
const MB_ICONERROR: u32 = 0x0010;
#[cfg(not(windows))]
const MB_ICONQUESTION: u32 = 0x0020;
#[cfg(not(windows))]
const MB_ICONINFORMATION: u32 = 0x0040;
#[cfg(not(windows))]
const IDYES: i32 = 6;
#[cfg(not(windows))]
const IDNO: i32 = 7;

pub const SFX_MARKER: &[u8; 8] = b"RRSFX01\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SfxSilentMode {
    #[default]
    DisplayAll,
    HideStartDialog,
    HideAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SfxUpdateMode {
    #[default]
    ExtractAndReplace,
    ExtractAndUpdate,
    FreshenOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SfxOverwriteMode {
    #[default]
    Ask,
    OverwriteAll,
    SkipExisting,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SfxShortcut {
    pub desktop: bool,
    pub start_menu: bool,
    pub startup: bool,
    pub source_file: String,
    pub dest_folder: String,
    pub description: String,
    pub name: String,
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SfxConfig {
    pub path: String,
    pub create_in_program_files: bool,
    pub create_in_current: bool,
    pub absolute_path: bool,
    pub save_and_restore_paths: bool,
    pub setup_after: String,
    pub setup_before: String,
    pub wait_and_return_exit_code: bool,
    pub exit_code_adjustment: i32,
    pub temp_mode: bool,
    pub temp_question: String,
    pub temp_question_title: String,
    pub restrict_folder_access: bool,
    pub silent_mode: SfxSilentMode,
    pub delete_files: String,
    pub shortcuts: Vec<SfxShortcut>,
    pub request_admin: bool,
    pub update_mode: SfxUpdateMode,
    pub overwrite_mode: SfxOverwriteMode,
    pub title: String,
    pub text: String,
    pub completion_title: String,
    pub completion_text: String,
    pub license_title: String,
    pub license_text: String,
    pub is_console: bool,
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn msg_box(title: &str, body: &str, flags: u32) -> i32 {
    let t = to_wide(title);
    let b = to_wide(body);
    unsafe { MessageBoxW(std::ptr::null_mut(), b.as_ptr(), t.as_ptr(), flags) }
}

#[cfg(not(windows))]
fn msg_box(title: &str, body: &str, flags: u32) -> i32 {
    let has_display = std::env::var_os("DISPLAY").is_some()
        || std::env::var_os("WAYLAND_DISPLAY").is_some();
    let is_yesno = (flags & MB_YESNO) == MB_YESNO;
    let is_err = (flags & MB_ICONERROR) == MB_ICONERROR;

    if has_display {
        if is_yesno {
            if let Ok(st) = Command::new("zenity")
                .args(["--question", "--title", title, "--text", body])
                .status()
            {
                return if st.success() { IDYES } else { IDNO };
            }
            if let Ok(st) = Command::new("kdialog")
                .args(["--title", title, "--yesno", body])
                .status()
            {
                return if st.success() { IDYES } else { IDNO };
            }
        } else {
            let z_kind = if is_err { "--error" } else { "--info" };
            if Command::new("zenity")
                .args([z_kind, "--title", title, "--text", body])
                .status()
                .is_ok()
            {
                return IDYES;
            }
            let k_kind = if is_err { "--error" } else { "--msgbox" };
            if Command::new("kdialog")
                .args(["--title", title, k_kind, body])
                .status()
                .is_ok()
            {
                return IDYES;
            }
        }
    }

    if is_yesno {
        eprint!("[{title}] {body} [y/N]: ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok() {
            let low = line.trim().to_ascii_lowercase();
            if low == "y" || low == "yes" {
                return IDYES;
            }
        }
        IDNO
    } else {
        eprintln!("[{title}] {body}");
        IDYES
    }
}

fn sanitize_rel_path(name: &str) -> Option<PathBuf> {
    let clean = name.replace('\\', "/");
    let cb = clean.as_bytes();
    if cb.len() >= 2 && cb[0].is_ascii_alphabetic() && cb[1] == b':' {
        return None;
    }
    if clean.starts_with('/') {
        return None;
    }
    let mut rel = PathBuf::new();
    for comp in Path::new(&clean).components() {
        match comp {
            Component::Normal(p) => rel.push(p),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if rel.as_os_str().is_empty() {
        None
    } else {
        Some(rel)
    }
}

fn should_write_file(dest: &Path, cfg: &SfxConfig, force_overwrite: bool) -> bool {
    if !dest.exists() {
        return !matches!(cfg.update_mode, SfxUpdateMode::FreshenOnly);
    }
    if force_overwrite || matches!(cfg.overwrite_mode, SfxOverwriteMode::OverwriteAll) {
        return true;
    }
    if matches!(cfg.overwrite_mode, SfxOverwriteMode::SkipExisting) {
        return false;
    }
    if matches!(cfg.silent_mode, SfxSilentMode::HideAll | SfxSilentMode::HideStartDialog) {
        return true;
    }
    let ans = msg_box(
        if cfg.title.is_empty() { "RaRust SFX" } else { &cfg.title },
        &format!("Replace existing file?\n{}", dest.display()),
        MB_YESNO | MB_ICONQUESTION,
    );
    ans == IDYES
}

fn resolve_dest_dir(cfg: &SfxConfig, cli_dest: Option<&str>) -> PathBuf {
    if let Some(d) = cli_dest {
        return PathBuf::from(d);
    }
    if cfg.temp_mode {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        return std::env::temp_dir().join(format!("RaRustSFX_{nanos}"));
    }
    if !cfg.path.trim().is_empty() {
        let p = PathBuf::from(cfg.path.trim());
        if p.is_absolute() || cfg.absolute_path {
            return p;
        }
        if cfg.create_in_program_files {
            #[cfg(windows)]
            if let Ok(pf) = std::env::var("ProgramFiles") {
                return PathBuf::from(pf).join(p);
            }
            #[cfg(not(windows))]
            {
                if let Ok(home) = std::env::var("HOME") {
                    return PathBuf::from(home).join(".local").join("share").join(p);
                }
                return PathBuf::from("/opt").join(p);
            }
        }
        return std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(p);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn run_setup_cmd(cmd_str: &str, work_dir: &Path, wait: bool) -> Option<i32> {
    let trimmed = cmd_str.trim();
    if trimmed.is_empty() {
        return None;
    }
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", trimmed]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", trimmed]);
        c
    };
    let mut child = cmd.current_dir(work_dir).spawn().ok()?;
    if wait {
        child.wait().ok().and_then(|s| s.code())
    } else {
        None
    }
}

#[cfg(windows)]
fn create_shortcut_platform(lnk_path: &Path, target: &Path, work_dir: &Path, desc: &str, icon: &str) {
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut('{}'); $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.Description = '{}'; {} $s.Save()",
        lnk_path.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''"),
        work_dir.display().to_string().replace('\'', "''"),
        desc.replace('\'', "''"),
        if icon.trim().is_empty() {
            String::new()
        } else {
            format!("$s.IconLocation = '{}';", icon.replace('\'', "''"))
        }
    );
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .output();
}

#[cfg(not(windows))]
fn create_shortcut_platform(desktop_path: &Path, target: &Path, work_dir: &Path, desc: &str, icon: &str) {
    let name = desktop_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Application");
    let icon_line = if icon.trim().is_empty() {
        String::new()
    } else {
        format!("Icon={}\n", icon.trim())
    };
    let content = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment={desc}\nExec=\"{}\"\nPath={}\n{icon_line}Terminal=false\n",
        target.display(),
        work_dir.display(),
    );
    if std::fs::write(desktop_path, content).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(desktop_path, std::fs::Permissions::from_mode(0o755));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cli_dest: Option<String> = None;
    let mut cli_silent = false;
    let mut cli_overwrite = false;
    let mut cli_password: Option<String> = None;

    for a in &args {
        if let Some(d) = a.strip_prefix("-d") {
            cli_dest = Some(d.to_string());
        } else if a == "-s" || a == "-S" {
            cli_silent = true;
        } else if a == "-y" {
            cli_overwrite = true;
        } else if let Some(p) = a.strip_prefix("-p") {
            cli_password = Some(p.to_string());
        }
    }

    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Cannot locate SFX executable: {e}");
            std::process::exit(2);
        }
    };

    let mut exe_bytes = Vec::new();
    if let Err(e) = File::open(&exe_path).and_then(|mut f| f.read_to_end(&mut exe_bytes)) {
        eprintln!("Failed to read SFX executable: {e}");
        std::process::exit(6);
    }

    let (mut cfg, archive_bytes) = if let Some(pos) = exe_bytes.windows(8).rposition(|w| w == SFX_MARKER) {
        let len_off = pos + 8;
        if len_off + 4 > exe_bytes.len() {
            eprintln!("Corrupt SFX header");
            std::process::exit(13);
        }
        let cfg_len = u32::from_le_bytes(exe_bytes[len_off..len_off + 4].try_into().unwrap()) as usize;
        let cfg_start = len_off + 4;
        let cfg_end = cfg_start + cfg_len;
        if cfg_end > exe_bytes.len() {
            eprintln!("Truncated SFX config");
            std::process::exit(13);
        }
        let cfg: SfxConfig = serde_json::from_slice(&exe_bytes[cfg_start..cfg_end]).unwrap_or_default();
        (cfg, &exe_bytes[cfg_end..])
    } else if let Some(pos) = exe_bytes.windows(8).position(|w| w == b"Rar!\x1a\x07\x01\x00") {
        (SfxConfig::default(), &exe_bytes[pos..])
    } else if let Some(pos) = exe_bytes.windows(4).position(|w| w == b"PK\x03\x04") {
        (SfxConfig::default(), &exe_bytes[pos..])
    } else {
        if !cli_silent {
            msg_box("RaRust SFX", "No embedded archive payload found.", MB_OK | MB_ICONINFORMATION);
        }
        std::process::exit(13);
    };

    if cli_silent {
        cfg.silent_mode = SfxSilentMode::HideAll;
    }

    let title = if cfg.title.is_empty() {
        "RaRust Self-Extracting Archive"
    } else {
        &cfg.title
    };

    if !cfg.license_text.trim().is_empty() && matches!(cfg.silent_mode, SfxSilentMode::DisplayAll) {
        let lic_title = if cfg.license_title.is_empty() { "License" } else { &cfg.license_title };
        let ans = msg_box(
            lic_title,
            &format!("{}\n\nAccept license and continue?", cfg.license_text),
            MB_YESNO | MB_ICONQUESTION,
        );
        if ans != IDYES {
            std::process::exit(255);
        }
    }

    if matches!(cfg.silent_mode, SfxSilentMode::DisplayAll) {
        let prompt_txt = if !cfg.temp_question.is_empty() {
            cfg.temp_question.clone()
        } else if !cfg.text.is_empty() {
            cfg.text.clone()
        } else {
            format!(
                "Extract files to:\n{}\n\nProceed?",
                resolve_dest_dir(&cfg, cli_dest.as_deref()).display()
            )
        };
        let ptitle = if !cfg.temp_question_title.is_empty() {
            &cfg.temp_question_title
        } else {
            title
        };
        if msg_box(ptitle, &prompt_txt, MB_YESNO | MB_ICONQUESTION) != IDYES {
            std::process::exit(255);
        }
    }

    let dest_dir = resolve_dest_dir(&cfg, cli_dest.as_deref());
    if let Err(e) = std::fs::create_dir_all(&dest_dir) {
        if !matches!(cfg.silent_mode, SfxSilentMode::HideAll) {
            msg_box(title, &format!("Cannot create folder {}: {e}", dest_dir.display()), MB_OK | MB_ICONERROR);
        }
        std::process::exit(9);
    }

    for pat in cfg.delete_files.split(|c| c == '\n' || c == ';') {
        let p = pat.trim();
        if let Some(rel) = sanitize_rel_path(p) {
            let target = dest_dir.join(rel);
            let _ = std::fs::remove_file(target);
        }
    }

    if !cfg.setup_before.trim().is_empty() {
        let _ = run_setup_cmd(&cfg.setup_before, &dest_dir, true);
    }

    let extract_res: Result<(), String> = if archive_bytes.starts_with(b"PK\x03\x04") {
        (|| -> Result<(), String> {
            let mut zip =
                zip::ZipArchive::new(Cursor::new(archive_bytes)).map_err(|e| e.to_string())?;
            for i in 0..zip.len() {
                let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
                let name = file.name().map(|c| c.into_owned()).unwrap_or_default();
                let Some(rel) = sanitize_rel_path(&name) else {
                    continue;
                };
                let out_path = dest_dir.join(rel);
                if file.is_dir() {
                    std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
                } else {
                    if let Some(parent) = out_path.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    if should_write_file(&out_path, &cfg, cli_overwrite) {
                        let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
                        std::io::copy(&mut file, &mut out).map_err(|e| e.to_string())?;
                    }
                }
            }
            Ok(())
        })()
    } else {
        (|| -> Result<(), String> {
            let tmp_rar =
                std::env::temp_dir().join(format!("rrsfx_payload_{}.rar", std::process::id()));
            File::create(&tmp_rar)
                .and_then(|mut f| f.write_all(archive_bytes))
                .map_err(|e| e.to_string())?;
            let res = (|| -> Result<(), String> {
                let f = File::open(&tmp_rar).map_err(|e| e.to_string())?;
                let mut arch = match cli_password {
                    Some(ref pw) => unrar_rs::RarArchive::open_with_password(f, pw),
                    None => unrar_rs::RarArchive::open(f),
                }
                .map_err(|e| e.to_string())?;
                let entries: Vec<_> = arch.entries().collect();
                for (idx, entry) in entries.iter().enumerate() {
                    let Some(rel) = sanitize_rel_path(&entry.name) else {
                        continue;
                    };
                    let out_path = dest_dir.join(rel);
                    if entry.is_directory {
                        std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
                    } else {
                        if let Some(parent) = out_path.parent() {
                            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                        }
                        if should_write_file(&out_path, &cfg, cli_overwrite) {
                            let mut out_f = File::create(&out_path).map_err(|e| e.to_string())?;
                            arch.by_index(idx)
                                .map_err(|e| e.to_string())?
                                .copy_to(&mut out_f)
                                .map_err(|e| e.to_string())?;
                        }
                    }
                }
                Ok(())
            })();
            let _ = std::fs::remove_file(&tmp_rar);
            res
        })()
    };

    if let Err(e) = extract_res {
        if !matches!(cfg.silent_mode, SfxSilentMode::HideAll) {
            msg_box(title, &format!("Extraction error: {e}"), MB_OK | MB_ICONERROR);
        }
        std::process::exit(2);
    }

    for sc in &cfg.shortcuts {
        if let Some(rel_src) = sanitize_rel_path(&sc.source_file) {
            let target = dest_dir.join(rel_src);
            #[cfg(windows)]
            let link_ext = ".lnk";
            #[cfg(not(windows))]
            let link_ext = ".desktop";
            let link_name = if sc.name.trim().is_empty() {
                format!("Shortcut{link_ext}")
            } else if sc.name.ends_with(link_ext) {
                sc.name.clone()
            } else {
                format!("{}{link_ext}", sc.name)
            };
            #[cfg(windows)]
            {
                if sc.desktop {
                    if let Ok(up) = std::env::var("USERPROFILE") {
                        let p = PathBuf::from(up).join("Desktop").join(&sc.dest_folder).join(&link_name);
                        if let Some(par) = p.parent() {
                            let _ = std::fs::create_dir_all(par);
                        }
                        create_shortcut_platform(&p, &target, &dest_dir, &sc.description, &sc.icon);
                    }
                }
                if sc.start_menu {
                    if let Ok(ad) = std::env::var("APPDATA") {
                        let p = PathBuf::from(ad)
                            .join("Microsoft\\Windows\\Start Menu\\Programs")
                            .join(&sc.dest_folder)
                            .join(&link_name);
                        if let Some(par) = p.parent() {
                            let _ = std::fs::create_dir_all(par);
                        }
                        create_shortcut_platform(&p, &target, &dest_dir, &sc.description, &sc.icon);
                    }
                }
                if sc.startup {
                    if let Ok(ad) = std::env::var("APPDATA") {
                        let p = PathBuf::from(ad)
                            .join("Microsoft\\Windows\\Start Menu\\Programs\\Startup")
                            .join(&sc.dest_folder)
                            .join(&link_name);
                        if let Some(par) = p.parent() {
                            let _ = std::fs::create_dir_all(par);
                        }
                        create_shortcut_platform(&p, &target, &dest_dir, &sc.description, &sc.icon);
                    }
                }
            }
            #[cfg(not(windows))]
            {
                if let Ok(home) = std::env::var("HOME") {
                    let home_p = PathBuf::from(home);
                    if sc.desktop {
                        let p = home_p.join("Desktop").join(&sc.dest_folder).join(&link_name);
                        if let Some(par) = p.parent() {
                            let _ = std::fs::create_dir_all(par);
                        }
                        create_shortcut_platform(&p, &target, &dest_dir, &sc.description, &sc.icon);
                    }
                    if sc.start_menu {
                        let p = home_p
                            .join(".local/share/applications")
                            .join(&sc.dest_folder)
                            .join(&link_name);
                        if let Some(par) = p.parent() {
                            let _ = std::fs::create_dir_all(par);
                        }
                        create_shortcut_platform(&p, &target, &dest_dir, &sc.description, &sc.icon);
                    }
                    if sc.startup {
                        let p = home_p
                            .join(".config/autostart")
                            .join(&sc.dest_folder)
                            .join(&link_name);
                        if let Some(par) = p.parent() {
                            let _ = std::fs::create_dir_all(par);
                        }
                        create_shortcut_platform(&p, &target, &dest_dir, &sc.description, &sc.icon);
                    }
                }
            }
        }
    }

    let mut exit_code = 0i32;
    if !cfg.setup_after.trim().is_empty() {
        if let Some(code) = run_setup_cmd(&cfg.setup_after, &dest_dir, cfg.wait_and_return_exit_code) {
            if cfg.wait_and_return_exit_code {
                exit_code = code + cfg.exit_code_adjustment;
            }
        }
    }

    if !cfg.completion_text.trim().is_empty() && !matches!(cfg.silent_mode, SfxSilentMode::HideAll) {
        let ctitle = if cfg.completion_title.is_empty() {
            title
        } else {
            &cfg.completion_title
        };
        msg_box(ctitle, &cfg.completion_text, MB_OK | MB_ICONINFORMATION);
    }

    if cfg.temp_mode {
        let _ = std::fs::remove_dir_all(&dest_dir);
    }

    std::process::exit(exit_code);
}
