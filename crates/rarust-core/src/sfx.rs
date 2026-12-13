use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
    pub logo_path: String,
    pub hires_logo_path: String,
    pub icon_path: String,
}

#[derive(Debug, Clone)]
pub struct SfxModuleInfo {
    pub name: String,
    pub description: String,
    pub path: Option<PathBuf>,
    pub is_console: bool,
}

pub fn available_sfx_modules() -> Vec<SfxModuleInfo> {
    let stub = find_sfx_stub_exe();
    #[cfg(windows)]
    let (gui_desc, con_name, con_desc, zip_desc) = (
        "Windows 64-bit GUI RaRust SFX",
        "WinCon.SFX",
        "Windows 64-bit Console RaRust SFX",
        "Windows 64-bit GUI ZIP SFX",
    );
    #[cfg(target_os = "linux")]
    let (gui_desc, con_name, con_desc, zip_desc) = (
        "Linux 64-bit ELF RaRust SFX",
        "LinuxCon.SFX",
        "Linux 64-bit Console ELF RaRust SFX",
        "Linux 64-bit ELF ZIP SFX",
    );
    #[cfg(not(any(windows, target_os = "linux")))]
    let (gui_desc, con_name, con_desc, zip_desc) = (
        "Unix 64-bit RaRust SFX",
        "UnixCon.SFX",
        "Unix 64-bit Console RaRust SFX",
        "Unix 64-bit ZIP SFX",
    );
    vec![
        SfxModuleInfo {
            name: "Default.SFX".into(),
            description: gui_desc.into(),
            path: stub.clone(),
            is_console: false,
        },
        SfxModuleInfo {
            name: con_name.into(),
            description: con_desc.into(),
            path: stub.clone(),
            is_console: true,
        },
        SfxModuleInfo {
            name: "Zip.SFX".into(),
            description: zip_desc.into(),
            path: stub,
            is_console: false,
        },
    ]
}

pub fn find_sfx_stub_exe() -> Option<PathBuf> {
    #[cfg(windows)]
    const LOCAL_CANDIDATES: &[&str] = &["rarust-sfx.exe", "Default.SFX", "../rarust-sfx.exe"];
    #[cfg(not(windows))]
    const LOCAL_CANDIDATES: &[&str] = &["rarust-sfx", "Default.SFX", "../rarust-sfx"];

    #[cfg(windows)]
    const ANCESTOR_SUBS: &[&str] = &["rarust-sfx.exe", "debug/rarust-sfx.exe", "release/rarust-sfx.exe"];
    #[cfg(not(windows))]
    const ANCESTOR_SUBS: &[&str] = &["rarust-sfx", "debug/rarust-sfx", "release/rarust-sfx"];

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in LOCAL_CANDIDATES {
                let p = dir.join(candidate);
                if p.is_file() {
                    return Some(p);
                }
            }
            let mut cur = Some(dir);
            while let Some(d) = cur {
                for sub in ANCESTOR_SUBS {
                    let p = d.join(sub);
                    if p.is_file() {
                        return Some(p);
                    }
                }
                cur = d.parent();
            }
        }
    }
    #[cfg(windows)]
    let fallbacks = [
        "target/release/rarust-sfx.exe",
        "target/debug/rarust-sfx.exe",
        "rarust-sfx.exe",
    ];
    #[cfg(not(windows))]
    let fallbacks = [
        "target/release/rarust-sfx",
        "target/debug/rarust-sfx",
        "rarust-sfx",
        "/usr/lib/rarust/rarust-sfx",
        "/usr/local/lib/rarust/rarust-sfx",
        "/usr/local/bin/rarust-sfx",
        "/usr/bin/rarust-sfx",
    ];
    for p in fallbacks {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(home) = std::env::var("HOME") {
            for rel in [".local/lib/rarust/rarust-sfx", ".local/bin/rarust-sfx"] {
                let pb = PathBuf::from(&home).join(rel);
                if pb.is_file() {
                    return Some(pb);
                }
            }
        }
    }
    None
}

pub fn build_sfx_prefix(stub_path: Option<&Path>, cfg: &SfxConfig) -> anyhow::Result<Vec<u8>> {
    let stub = match stub_path {
        Some(p) => p.to_path_buf(),
        None => find_sfx_stub_exe().ok_or_else(|| {
            anyhow::anyhow!("rarust-sfx stub not found. Build rarust-sfx first.")
        })?,
    };
    let mut prefix = Vec::new();
    File::open(&stub)?.read_to_end(&mut prefix)?;
    let cfg_json = serde_json::to_vec(cfg)?;
    prefix.extend_from_slice(SFX_MARKER);
    prefix.extend_from_slice(&(cfg_json.len() as u32).to_le_bytes());
    prefix.extend_from_slice(&cfg_json);
    Ok(prefix)
}

pub fn convert_archive_to_sfx(
    archive_path: &Path,
    out_exe_path: &Path,
    cfg: &SfxConfig,
    stub_path: Option<&Path>,
) -> anyhow::Result<()> {
    let mut payload = Vec::new();
    File::open(archive_path)?.read_to_end(&mut payload)?;

    let clean_payload = strip_sfx_slice(&payload);
    let prefix = build_sfx_prefix(stub_path, cfg)?;

    let mut f = File::create(out_exe_path)?;
    f.write_all(&prefix)?;
    f.write_all(clean_payload)?;
    f.flush()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(out_exe_path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

pub fn remove_sfx_module(sfx_path: &Path, out_archive_path: &Path) -> anyhow::Result<()> {
    let mut bytes = Vec::new();
    File::open(sfx_path)?.read_to_end(&mut bytes)?;
    let clean = strip_sfx_slice(&bytes);
    if clean.len() == bytes.len() {
        anyhow::bail!("File does not contain a removable SFX stub");
    }
    let mut f = File::create(out_archive_path)?;
    f.write_all(clean)?;
    f.flush()?;
    Ok(())
}

fn strip_sfx_slice(bytes: &[u8]) -> &[u8] {
    if let Some(pos) = bytes.windows(8).rposition(|w| w == SFX_MARKER) {
        if pos + 12 <= bytes.len() {
            let cfg_len = u32::from_le_bytes(bytes[pos + 8..pos + 12].try_into().unwrap()) as usize;
            let start = pos + 12 + cfg_len;
            if start <= bytes.len() {
                return &bytes[start..];
            }
        }
    }
    if let Some(pos) = bytes
        .windows(8)
        .position(|w| w == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00])
    {
        return &bytes[pos..];
    }
    if let Some(pos) = bytes
        .windows(7)
        .position(|w| w == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x00])
    {
        return &bytes[pos..];
    }
    if let Some(pos) = bytes.windows(4).position(|w| w == b"PK\x03\x04") {
        return &bytes[pos..];
    }
    bytes
}
