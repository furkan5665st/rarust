#[cfg(windows)]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotwMode {
    Never,
    OfficeAndExecutables,
    AllFiles,
    Custom,
}

impl Default for MotwMode {
    fn default() -> Self {
        Self::OfficeAndExecutables
    }
}

pub fn sanitize_extract_path(archive_member: &str, allow_incompatible: bool) -> Option<PathBuf> {
    let normalized = archive_member.replace('\\', "/");
    let nb = normalized.as_bytes();
    if nb.len() >= 2 && nb[0].is_ascii_alphabetic() && nb[1] == b':' {
        return None;
    }
    if normalized.starts_with('/') {
        return None;
    }
    let mut out = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(os) => {
                let s = os.to_string_lossy();
                let cleaned = if allow_incompatible {
                    s.to_string()
                } else {
                    s.chars()
                        .map(|c| match c {
                            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
                            c if (c as u32) < 32 => '_',
                            _ => c,
                        })
                        .collect::<String>()
                        .trim_end_matches(|c| c == '.' || c == ' ')
                        .to_string()
                };
                if cleaned.is_empty() || is_windows_reserved(&cleaned) {
                    return None;
                }
                out.push(cleaned);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn build_mask_set(masks_spec: &str) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for token in masks_spec.split(|c| c == ';' || c == ',' || c == ' ' || c == '\n') {
        let t = token.trim();
        if t.is_empty() {
            continue;
        }
        let pat = t.replace('\\', "/").to_ascii_lowercase();
        if let Ok(g) = Glob::new(&pat) {
            builder.add(g);
        }
        if !pat.contains('/') {
            if let Ok(g2) = Glob::new(&format!("**/{pat}")) {
                builder.add(g2);
            }
        }
    }
    builder.build().unwrap_or_else(|_| GlobSet::empty())
}

pub fn is_prohibited_file(rel_path: &Path, prohibited_masks: &str) -> bool {
    if prohibited_masks.trim().is_empty() {
        return false;
    }
    let set = build_mask_set(prohibited_masks);
    let lower = rel_path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    set.is_match(&lower)
}

#[cfg(windows)]
pub fn apply_motw(dest_file: &Path, source_archive: &Path, zone_only: bool) {
    let ads_path = format!("{}:Zone.Identifier", dest_file.display());
    let mut content = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    if !zone_only {
        let src_ads = format!("{}:Zone.Identifier", source_archive.display());
        if let Ok(existing) = std::fs::read_to_string(&src_ads) {
            if !existing.trim().is_empty() {
                content = existing;
            }
        }
    }
    if let Ok(mut f) = File::create(&ads_path) {
        let _ = f.write_all(content.as_bytes());
    }
}

#[cfg(not(windows))]
pub fn apply_motw(_dest_file: &Path, _source_archive: &Path, _zone_only: bool) {}

pub fn should_apply_motw(dest_file: &Path, mode: MotwMode, custom_masks: &str) -> bool {
    match mode {
        MotwMode::Never => false,
        MotwMode::AllFiles => true,
        MotwMode::Custom => is_prohibited_file(dest_file, custom_masks),
        MotwMode::OfficeAndExecutables => is_prohibited_file(
            dest_file,
            "*.exe;*.dll;*.bat;*.cmd;*.ps1;*.vbs;*.js;*.jse;*.wsf;*.scr;*.msi;*.lnk;*.doc*;*.xls*;*.ppt*;*.pdf;*.hta;*.chm",
        ),
    }
}

pub fn secure_wipe_file(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        for entry in walkdir::WalkDir::new(path).contents_first(true) {
            if let Ok(e) = entry {
                if e.file_type().is_file() {
                    let _ = wipe_single_file(e.path());
                } else if e.file_type().is_dir() {
                    let _ = std::fs::remove_dir(e.path());
                }
            }
        }
        let _ = std::fs::remove_dir_all(path);
        return Ok(());
    }
    wipe_single_file(path)
}

fn wipe_single_file(path: &Path) -> std::io::Result<()> {
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
        let len = meta.len() as usize;
        if len > 0 {
            if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
                let zeros = vec![0u8; len.min(65536)];
                let mut written = 0usize;
                while written < len {
                    let chunk = (len - written).min(zeros.len());
                    if f.write_all(&zeros[..chunk]).is_err() {
                        break;
                    }
                    written += chunk;
                }
                let _ = f.flush();
                let _ = f.seek(SeekFrom::Start(0));
                let mut rand_buf = vec![0u8; len.min(65536)];
                let _ = getrandom::fill(&mut rand_buf);
                written = 0;
                while written < len {
                    let chunk = (len - written).min(rand_buf.len());
                    if f.write_all(&rand_buf[..chunk]).is_err() {
                        break;
                    }
                    written += chunk;
                }
                let _ = f.sync_all();
            }
        }
    }
    std::fs::remove_file(path)
}

pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| e.to_string())
}
