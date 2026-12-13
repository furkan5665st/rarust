use std::path::{Path, PathBuf};

use encoding_rs::WINDOWS_1254;
use walkdir::WalkDir;

use crate::archive::OperationControl;
use crate::format::{detect_format, is_known_archive_extension};
use crate::formats_io::{inspect_archive, read_archive_entry_bytes};
use crate::security::build_mask_set;

#[derive(Debug, Clone)]
pub struct FindOptions {
    pub file_masks: String,
    pub search_text: String,
    pub match_case: bool,
    pub use_all_tables: bool,
    pub hex_search: bool,
    pub search_area: PathBuf,
    pub archive_types: String,
    pub in_subfolders: bool,
    pub in_files: bool,
    pub in_archives: bool,
    pub skip_encrypted: bool,
    pub password: Option<String>,
}

impl Default for FindOptions {
    fn default() -> Self {
        Self {
            file_masks: "*.*".into(),
            search_text: String::new(),
            match_case: false,
            use_all_tables: true,
            hex_search: false,
            search_area: PathBuf::from("."),
            archive_types: "*.rar;*.zip;*.7z;*.tar*;*.cab;*.lzh;*.arj;*.iso".into(),
            in_subfolders: true,
            in_files: true,
            in_archives: true,
            skip_encrypted: false,
            password: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FindHit {
    pub file_path: String,
    pub archive_path: Option<PathBuf>,
    pub entry_name: Option<String>,
    pub size: u64,
    pub match_offset: Option<usize>,
}

pub fn parse_hex_pattern(s: &str) -> Option<Vec<u8>> {
    let hex_only: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if hex_only.is_empty() || !hex_only.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(hex_only.len() / 2);
    for i in (0..hex_only.len()).step_by(2) {
        let b = u8::from_str_radix(&hex_only[i..i + 2], 16).ok()?;
        out.push(b);
    }
    Some(out)
}

fn find_pattern_in_bytes(data: &[u8], opts: &FindOptions) -> Option<usize> {
    if opts.search_text.is_empty() {
        return Some(0);
    }
    if opts.hex_search {
        let pat = parse_hex_pattern(&opts.search_text)?;
        return data.windows(pat.len()).position(|w| w == pat.as_slice());
    }

    let query = &opts.search_text;
    if opts.match_case {
        let q = query.as_bytes();
        if let Some(p) = data.windows(q.len()).position(|w| w == q) {
            return Some(p);
        }
    } else {
        let text_lossy = String::from_utf8_lossy(data).to_lowercase();
        let q_low = query.to_lowercase();
        if let Some(p) = text_lossy.find(&q_low) {
            return Some(p);
        }
    }

    if opts.use_all_tables {
        let utf16_bytes: Vec<u8> = query
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        if !utf16_bytes.is_empty() {
            if let Some(p) = data.windows(utf16_bytes.len()).position(|w| w == utf16_bytes.as_slice()) {
                return Some(p);
            }
        }
        let (ansi, _, _) = WINDOWS_1254.encode(query);
        if !ansi.is_empty() {
            if let Some(p) = data.windows(ansi.len()).position(|w| w == ansi.as_ref()) {
                return Some(p);
            }
        }
    }

    None
}

pub fn find_files<F>(opts: &FindOptions, ctrl: &OperationControl, mut on_hit: F) -> anyhow::Result<Vec<FindHit>>
where
    F: FnMut(&FindHit),
{
    let mask_str = if opts.file_masks.trim().is_empty() {
        "*"
    } else {
        &opts.file_masks
    };
    let name_set = build_mask_set(mask_str);
    let arc_set = build_mask_set(&opts.archive_types);
    let max_depth = if opts.in_subfolders { usize::MAX } else { 1 };
    let mut hits = Vec::new();

    for entry in WalkDir::new(&opts.search_area)
        .max_depth(max_depth)
        .into_iter()
        .filter_map(|r| r.ok())
    {
        if !ctrl.wait_if_paused() {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let full_str = path.to_string_lossy().to_string();
        let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);

        if opts.in_files && name_set.is_match(&fname) {
            if opts.search_text.is_empty() {
                let hit = FindHit {
                    file_path: full_str.clone(),
                    archive_path: None,
                    entry_name: None,
                    size: sz,
                    match_offset: None,
                };
                on_hit(&hit);
                hits.push(hit);
            } else if let Ok(bytes) = std::fs::read(path) {
                if let Some(off) = find_pattern_in_bytes(&bytes, opts) {
                    let hit = FindHit {
                        file_path: full_str.clone(),
                        archive_path: None,
                        entry_name: None,
                        size: sz,
                        match_offset: Some(off),
                    };
                    on_hit(&hit);
                    hits.push(hit);
                }
            }
        }

        if opts.in_archives && (arc_set.is_match(&fname) || is_known_archive_extension(path)) && detect_format(path).is_some() {
            if let Ok(info) = inspect_archive(path, opts.password.as_deref()) {
                if opts.skip_encrypted && info.headers_encrypted {
                    continue;
                }
                for m in &info.entries {
                    if !ctrl.wait_if_paused() {
                        break;
                    }
                    if m.is_dir {
                        continue;
                    }
                    if opts.skip_encrypted && m.is_encrypted {
                        continue;
                    }
                    let m_base = Path::new(&m.name)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&m.name)
                        .to_ascii_lowercase();
                    let m_full = m.name.replace('\\', "/").to_ascii_lowercase();
                    if !(name_set.is_match(&m_base) || name_set.is_match(&m_full)) {
                        continue;
                    }
                    if opts.search_text.is_empty() {
                        let hit = FindHit {
                            file_path: format!("{} -> {}", path.display(), m.name),
                            archive_path: Some(path.to_path_buf()),
                            entry_name: Some(m.name.clone()),
                            size: m.size,
                            match_offset: None,
                        };
                        on_hit(&hit);
                        hits.push(hit);
                    } else if let Ok(bytes) = read_archive_entry_bytes(path, &m.name, opts.password.as_deref()) {
                        if let Some(off) = find_pattern_in_bytes(&bytes, opts) {
                            let hit = FindHit {
                                file_path: format!("{} -> {}", path.display(), m.name),
                                archive_path: Some(path.to_path_buf()),
                                entry_name: Some(m.name.clone()),
                                size: m.size,
                                match_offset: Some(off),
                            };
                            on_hit(&hit);
                            hits.push(hit);
                        }
                    }
                }
            }
        }
    }

    Ok(hits)
}
