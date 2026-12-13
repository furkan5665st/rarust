use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

use crate::compress::CompressionMethod;
use crate::crypto::{decrypt_aes256_cbc_inplace, derive_rar5_material};
use crate::error::{Rar5Error, Result};
use crate::vint::{
    RAR5_SIGNATURE, file_flags, find_rar5_signature, header_type, main_flags, read_raw_block,
    read_vint,
};
use crate::writer::{Rar5InputEntry, Rar5WriteOptions, write_rar5_archive};

#[derive(Debug, Clone)]
pub struct Rar5ArchiveMetadata {
    pub is_rar5: bool,
    pub is_volume: bool,
    pub is_solid: bool,
    pub is_locked: bool,
    pub has_recovery_record: bool,
    pub headers_encrypted: bool,
    pub sfx_offset: u64,
    pub comment: Option<String>,
    pub file_count: usize,
    pub total_unpacked: u64,
    pub total_packed: u64,
    pub dict_size: u64,
    pub original_name: Option<String>,
    pub original_time: Option<SystemTime>,
    pub encryption_desc: String,
}

fn open_unrar(path: &Path, password: Option<&str>) -> Result<unrar_rs::RarArchive> {
    let f = File::open(path)?;
    match password {
        Some(pw) => unrar_rs::RarArchive::open_with_password(f, pw)
            .map_err(|e| Rar5Error::Corrupt(e.to_string())),
        None => unrar_rs::RarArchive::open(f).map_err(|e| Rar5Error::Corrupt(e.to_string())),
    }
}

pub fn read_rar5_comment(path: &Path, password: Option<&str>) -> Result<Option<String>> {
    let mut f = File::open(path)?;
    let sig_off = find_rar5_signature(&mut f)?;
    f.seek(SeekFrom::Start(sig_off + 8))?;

    let first = match read_raw_block(&mut f)? {
        Some(b) => b,
        None => return Ok(None),
    };

    let mut header_key: Option<[u8; 32]> = None;
    if first.header_type == header_type::ENCRYPTION {
        let Some(pw) = password else {
            return Ok(None);
        };
        let ts = first.type_specific_slice();
        let (_ver, n1) = read_vint(ts)?;
        let (_eflags, n2) = read_vint(&ts[n1..])?;
        let kdf_pos = n1 + n2;
        if kdf_pos + 17 <= ts.len() {
            let kdf_count = ts[kdf_pos];
            let mut salt = [0u8; 16];
            salt.copy_from_slice(&ts[kdf_pos + 1..kdf_pos + 17]);
            let mat = derive_rar5_material(pw, &salt, kdf_count)?;
            header_key = Some(mat.key);
        } else {
            return Ok(None);
        }
    } else {
        f.seek(SeekFrom::Start(sig_off + 8))?;
    }

    loop {
        let blk = if let Some(key) = header_key {
            let mut iv = [0u8; 16];
            if f.read_exact(&mut iv).is_err() {
                break;
            }
            let mut first_enc = [0u8; 16];
            if f.read_exact(&mut first_enc).is_err() {
                break;
            }
            let mut dec_first = first_enc;
            decrypt_aes256_cbc_inplace(&key, &iv, &mut dec_first)?;
            let (hsize, n) = read_vint(&dec_first[4..])?;
            let total_plain = 4 + n + hsize as usize;
            let padded_total = total_plain.div_ceil(16) * 16;
            let mut full = Vec::with_capacity(padded_total);
            full.extend_from_slice(&first_enc);
            if padded_total > 16 {
                let mut rest = vec![0u8; padded_total - 16];
                if f.read_exact(&mut rest).is_err() {
                    break;
                }
                full.extend_from_slice(&rest);
            }
            decrypt_aes256_cbc_inplace(&key, &iv, &mut full)?;
            let mut cur = Cursor::new(&full[..total_plain]);
            match read_raw_block(&mut cur)? {
                Some(b) => b,
                None => break,
            }
        } else {
            match read_raw_block(&mut f)? {
                Some(b) => b,
                None => break,
            }
        };

        if blk.header_type == header_type::SERVICE {
            if let Some((name, data_len)) = parse_service_name_and_len(&blk) {
                if name == "CMT" && data_len > 0 {
                    let mut cmt = vec![0u8; data_len];
                    f.read_exact(&mut cmt)?;
                    return Ok(Some(String::from_utf8_lossy(&cmt).to_string()));
                }
            }
        }
        if blk.header_type == header_type::END {
            break;
        }
        if blk.data_area_size > 0 {
            f.seek(SeekFrom::Current(blk.data_area_size as i64))?;
        }
    }

    Ok(None)
}

fn parse_service_name_and_len(blk: &crate::vint::ParsedRawBlock) -> Option<(String, usize)> {
    let slice = blk.type_specific_slice();
    let mut p = 0usize;
    let (fflags, n) = read_vint(slice.get(p..)?) .ok()?;
    p += n;
    let (_unpacked, n) = read_vint(slice.get(p..)?).ok()?;
    p += n;
    let (_attrs, n) = read_vint(slice.get(p..)?).ok()?;
    p += n;
    if (fflags & file_flags::TIME_PRESENT) != 0 {
        p += 4;
    }
    if (fflags & file_flags::CRC32_PRESENT) != 0 {
        p += 4;
    }
    let (_comp, n) = read_vint(slice.get(p..)?).ok()?;
    p += n;
    let (_host, n) = read_vint(slice.get(p..)?).ok()?;
    p += n;
    let (name_len, n) = read_vint(slice.get(p..)?).ok()?;
    p += n;
    let end = p + name_len as usize;
    let name = String::from_utf8_lossy(slice.get(p..end)?).to_string();
    Some((name, blk.data_area_size as usize))
}

pub fn inspect_rar5(path: &Path, password: Option<&str>) -> Result<Rar5ArchiveMetadata> {
    let mut f = File::open(path)?;
    let sig_off = find_rar5_signature(&mut f)?;
    f.seek(SeekFrom::Start(sig_off + 8))?;

    let mut is_volume = false;
    let mut is_solid = false;
    let mut is_locked = false;
    let mut has_rr = false;
    let mut headers_encrypted = false;

    if let Ok(Some(first)) = read_raw_block(&mut f) {
        if first.header_type == header_type::ENCRYPTION {
            headers_encrypted = true;
        } else if first.header_type == header_type::MAIN {
            if let Ok((aflags, _)) = read_vint(first.type_specific_slice()) {
                is_volume = (aflags & main_flags::VOLUME) != 0;
                is_solid = (aflags & main_flags::SOLID) != 0;
                has_rr = (aflags & main_flags::RECOVERY_RECORD) != 0;
                is_locked = (aflags & main_flags::LOCKED) != 0;
            }
        }
    }

    let arch = open_unrar(path, password)?;
    let umeta = arch.metadata();
    is_solid |= umeta.is_solid;
    is_locked |= umeta.is_locked;
    has_rr |= umeta.has_recovery_record;

    let mut file_count = 0usize;
    let mut total_unpacked = 0u64;
    let mut total_packed = 0u64;
    let mut dict_size = 0u64;
    let mut any_file_encrypted = false;

    for e in &umeta.members {
        if !e.is_directory {
            file_count += 1;
            total_unpacked += e.unpacked_size.unwrap_or(0);
            total_packed += e.compressed_size;
        }
        if e.compression.dict_size > dict_size {
            dict_size = e.compression.dict_size;
        }
        if e.is_encrypted {
            any_file_encrypted = true;
        }
    }

    let comment = read_rar5_comment(path, password).ok().flatten();

    let encryption_desc = if headers_encrypted {
        "Names and data (AES-256)".to_string()
    } else if any_file_encrypted {
        "Data (AES-256)".to_string()
    } else {
        "Absent".to_string()
    };

    Ok(Rar5ArchiveMetadata {
        is_rar5: true,
        is_volume,
        is_solid,
        is_locked,
        has_recovery_record: has_rr,
        headers_encrypted,
        sfx_offset: sig_off,
        comment,
        file_count,
        total_unpacked,
        total_packed,
        dict_size,
        original_name: umeta.original_name,
        original_time: umeta.original_creation_time,
        encryption_desc,
    })
}

fn ensure_unlocked(path: &Path, password: Option<&str>) -> Result<Rar5ArchiveMetadata> {
    let meta = inspect_rar5(path, password)?;
    if meta.is_locked {
        return Err(Rar5Error::LockedArchive);
    }
    if meta.is_volume {
        return Err(Rar5Error::Unsupported("Cannot modify multi-volume archive".into()));
    }
    Ok(meta)
}

fn load_all_entries(path: &Path, password: Option<&str>) -> Result<(Rar5ArchiveMetadata, Vec<Rar5InputEntry>)> {
    let meta = inspect_rar5(path, password)?;
    let mut arch = open_unrar(path, password)?;
    let list: Vec<_> = arch.entries().collect();
    let mut out = Vec::with_capacity(list.len());

    for (idx, item) in list.iter().enumerate() {
        if item.is_directory {
            let mut e = Rar5InputEntry::dir(&item.name);
            e.attributes = item.attributes.0 as u32;
            e.mtime = item.mtime;
            out.push(e);
        } else {
            let mut data = Vec::new();
            arch.by_index(idx)
                .map_err(|e| Rar5Error::Corrupt(e.to_string()))?
                .copy_to(&mut data)
                .map_err(|e| Rar5Error::Corrupt(e.to_string()))?;
            let mut e = Rar5InputEntry::file(&item.name, data);
            e.attributes = item.attributes.0 as u32;
            e.mtime = item.mtime;
            e.ctime = item.ctime;
            e.atime = item.atime;
            out.push(e);
        }
    }

    Ok((meta, out))
}

fn rewrite_from_meta(
    path: &Path,
    meta: &Rar5ArchiveMetadata,
    entries: &[Rar5InputEntry],
    password: Option<&str>,
    new_comment: Option<Option<String>>,
    new_lock: Option<bool>,
    new_rr: Option<Option<u16>>,
    new_sfx: Option<Option<Vec<u8>>>,
) -> Result<()> {
    let existing_sfx = if meta.sfx_offset > 0 {
        let mut f = File::open(path)?;
        let mut stub = vec![0u8; meta.sfx_offset as usize];
        f.read_exact(&mut stub)?;
        Some(stub)
    } else {
        None
    };

    let sfx_stub = match new_sfx {
        Some(s) => s,
        None => existing_sfx,
    };

    let opts = Rar5WriteOptions {
        method: CompressionMethod::Normal,
        dict_size: (meta.dict_size as usize).max(4 * 1024 * 1024),
        solid: meta.is_solid,
        password: password.map(|s| s.to_string()),
        encrypt_headers: meta.headers_encrypted,
        use_blake2: false,
        high_precision_time: true,
        comment: new_comment.unwrap_or_else(|| meta.comment.clone()),
        recovery_percent: new_rr.unwrap_or(if meta.has_recovery_record { Some(3) } else { None }),
        recovery_volumes: 0,
        volume_size: None,
        lock_archive: new_lock.unwrap_or(meta.is_locked),
        store_original_meta: false,
        sfx_stub,
    };

    let tmp = path.with_extension("rar.tmp");
    write_rar5_archive(&tmp, entries, &opts)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn lock_archive(path: &Path, password: Option<&str>) -> Result<()> {
    let (meta, entries) = load_all_entries(path, password)?;
    if meta.is_locked {
        return Ok(());
    }
    rewrite_from_meta(path, &meta, &entries, password, None, Some(true), None, None)
}

pub fn set_comment(path: &Path, comment: Option<String>, password: Option<&str>) -> Result<()> {
    let meta = ensure_unlocked(path, password)?;
    let (_, entries) = load_all_entries(path, password)?;
    rewrite_from_meta(path, &meta, &entries, password, Some(comment), None, None, None)
}

pub fn add_recovery_record(path: &Path, percent: u16, password: Option<&str>) -> Result<()> {
    let meta = ensure_unlocked(path, password)?;
    let (_, entries) = load_all_entries(path, password)?;
    rewrite_from_meta(path, &meta, &entries, password, None, None, Some(Some(percent)), None)
}

pub fn delete_entries(path: &Path, targets: &[String], password: Option<&str>) -> Result<usize> {
    let meta = ensure_unlocked(path, password)?;
    let (_, entries) = load_all_entries(path, password)?;
    let norm_targets: Vec<String> = targets.iter().map(|t| t.replace('\\', "/")).collect();
    let before = entries.len();
    let kept: Vec<Rar5InputEntry> = entries
        .into_iter()
        .filter(|e| {
            let p = e.archive_path.trim_end_matches('/');
            !norm_targets.iter().any(|t| {
                let tn = t.trim_end_matches('/');
                p.eq_ignore_ascii_case(tn)
                    || p.to_ascii_lowercase().starts_with(&format!("{}/", tn.to_ascii_lowercase()))
            })
        })
        .collect();
    let removed = before - kept.len();
    if removed > 0 {
        rewrite_from_meta(path, &meta, &kept, password, None, None, None, None)?;
    }
    Ok(removed)
}

pub fn rename_entry(path: &Path, old_name: &str, new_name: &str, password: Option<&str>) -> Result<bool> {
    let meta = ensure_unlocked(path, password)?;
    let (_, mut entries) = load_all_entries(path, password)?;
    let old_norm = old_name.replace('\\', "/").trim_end_matches('/').to_string();
    let new_norm = new_name.replace('\\', "/").trim_end_matches('/').to_string();
    let mut changed = false;
    for e in &mut entries {
        let p = e.archive_path.trim_end_matches('/');
        if p.eq_ignore_ascii_case(&old_norm) {
            e.archive_path = new_norm.clone();
            changed = true;
        } else if p.to_ascii_lowercase().starts_with(&format!("{}/", old_norm.to_ascii_lowercase())) {
            let suffix = &p[old_norm.len()..];
            e.archive_path = format!("{new_norm}{suffix}");
            changed = true;
        }
    }
    if changed {
        rewrite_from_meta(path, &meta, &entries, password, None, None, None, None)?;
    }
    Ok(changed)
}

pub fn set_sfx_stub(path: &Path, stub: Option<Vec<u8>>, password: Option<&str>) -> Result<()> {
    let meta = ensure_unlocked(path, password)?;
    let (_, entries) = load_all_entries(path, password)?;
    rewrite_from_meta(path, &meta, &entries, password, None, None, None, Some(stub))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rar5UpdateMode {
    AddAndReplace,
    AddAndUpdate,
    FreshenOnly,
    Synchronize,
}

pub fn update_entries(
    path: &Path,
    new_entries: &[Rar5InputEntry],
    mode: Rar5UpdateMode,
    opts: &Rar5WriteOptions,
) -> Result<()> {
    if !path.exists() {
        if matches!(mode, Rar5UpdateMode::FreshenOnly) {
            return Ok(());
        }
        write_rar5_archive(path, new_entries, opts)?;
        return Ok(());
    }

    let meta = ensure_unlocked(path, opts.password.as_deref())?;
    let (_, mut existing) = load_all_entries(path, opts.password.as_deref())?;

    let mut incoming_map: std::collections::HashMap<String, &Rar5InputEntry> =
        std::collections::HashMap::new();
    for ne in new_entries {
        incoming_map.insert(ne.archive_path.to_ascii_lowercase(), ne);
    }

    match mode {
        Rar5UpdateMode::AddAndReplace => {
            existing.retain(|e| !incoming_map.contains_key(&e.archive_path.to_ascii_lowercase()));
            existing.extend(new_entries.iter().cloned());
        }
        Rar5UpdateMode::AddAndUpdate => {
            let mut seen = std::collections::HashSet::new();
            for e in &mut existing {
                let key = e.archive_path.to_ascii_lowercase();
                if let Some(ne) = incoming_map.get(&key) {
                    seen.insert(key);
                    let newer = match (ne.mtime, e.mtime) {
                        (Some(nt), Some(ot)) => nt > ot,
                        _ => true,
                    };
                    if newer {
                        *e = (*ne).clone();
                    }
                }
            }
            for ne in new_entries {
                if !seen.contains(&ne.archive_path.to_ascii_lowercase()) {
                    existing.push(ne.clone());
                }
            }
        }
        Rar5UpdateMode::FreshenOnly => {
            for e in &mut existing {
                let key = e.archive_path.to_ascii_lowercase();
                if let Some(ne) = incoming_map.get(&key) {
                    let newer = match (ne.mtime, e.mtime) {
                        (Some(nt), Some(ot)) => nt > ot,
                        _ => true,
                    };
                    if newer {
                        *e = (*ne).clone();
                    }
                }
            }
        }
        Rar5UpdateMode::Synchronize => {
            existing.clear();
            existing.extend(new_entries.iter().cloned());
        }
    }

    let _ = RAR5_SIGNATURE;
    let tmp = path.with_extension("rar.tmp");
    let mut final_opts = opts.clone();
    if final_opts.comment.is_none() {
        final_opts.comment = meta.comment;
    }
    write_rar5_archive(&tmp, &existing, &final_opts)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
