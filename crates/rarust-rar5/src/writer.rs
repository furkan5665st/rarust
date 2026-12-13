use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::compress::{CompressionMethod, Rar5LzEncoder, encode_compression_info};
use crate::crypto::{
    DEFAULT_KDF_COUNT, blake2sp_digest, convert_blake2_to_mac, convert_crc32_to_mac,
    derive_rar5_material, encrypt_aes256_cbc_padded, random_bytes,
};
use crate::error::Result;
use crate::recovery_record::build_rr_service_block;
use crate::rev::create_recovery_volumes;
use crate::vint::{
    RAR5_SIGNATURE, build_block, build_extra_record, end_flags, extra_type, file_flags,
    header_flags, header_type, main_flags, push_vint,
};

const WINDOWS_TICKS_PER_SECOND: u64 = 10_000_000;
const WINDOWS_TO_UNIX_SECONDS: u64 = 11_644_473_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectionKind {
    UnixSymlink = 1,
    WindowsSymlink = 2,
    WindowsJunction = 3,
    Hardlink = 4,
}

#[derive(Debug, Clone)]
pub struct Rar5Redirection {
    pub kind: RedirectionKind,
    pub target: String,
    pub target_is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct Rar5InputEntry {
    pub archive_path: String,
    pub is_dir: bool,
    pub data: Vec<u8>,
    pub attributes: u32,
    pub mtime: Option<SystemTime>,
    pub ctime: Option<SystemTime>,
    pub atime: Option<SystemTime>,
    pub store_only: bool,
    pub redirection: Option<Rar5Redirection>,
}

impl Rar5InputEntry {
    pub fn file(archive_path: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            archive_path: archive_path.into().replace('\\', "/"),
            is_dir: false,
            data,
            attributes: 0x20,
            mtime: Some(SystemTime::now()),
            ctime: None,
            atime: None,
            store_only: false,
            redirection: None,
        }
    }

    pub fn dir(archive_path: impl Into<String>) -> Self {
        Self {
            archive_path: archive_path.into().replace('\\', "/"),
            is_dir: true,
            data: Vec::new(),
            attributes: 0x10,
            mtime: Some(SystemTime::now()),
            ctime: None,
            atime: None,
            store_only: false,
            redirection: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Rar5WriteOptions {
    pub method: CompressionMethod,
    pub dict_size: usize,
    pub solid: bool,
    pub password: Option<String>,
    pub encrypt_headers: bool,
    pub use_blake2: bool,
    pub high_precision_time: bool,
    pub comment: Option<String>,
    pub recovery_percent: Option<u16>,
    pub recovery_volumes: usize,
    pub volume_size: Option<u64>,
    pub lock_archive: bool,
    pub store_original_meta: bool,
    pub sfx_stub: Option<Vec<u8>>,
}

impl Default for Rar5WriteOptions {
    fn default() -> Self {
        Self {
            method: CompressionMethod::Normal,
            dict_size: 4 * 1024 * 1024,
            solid: false,
            password: None,
            encrypt_headers: false,
            use_blake2: false,
            high_precision_time: true,
            comment: None,
            recovery_percent: None,
            recovery_volumes: 0,
            volume_size: None,
            lock_archive: false,
            store_original_meta: false,
            sfx_stub: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Rar5WriteResult {
    pub volume_paths: Vec<PathBuf>,
    pub recovery_volume_paths: Vec<PathBuf>,
    pub total_unpacked: u64,
    pub total_packed: u64,
}

fn system_time_to_unix_secs(t: SystemTime) -> u32 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().min(u64::from(u32::MAX)) as u32)
        .unwrap_or(0)
}

fn system_time_to_windows_filetime(t: SystemTime) -> u64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => {
            let secs = d.as_secs() + WINDOWS_TO_UNIX_SECONDS;
            secs * WINDOWS_TICKS_PER_SECOND + (u64::from(d.subsec_nanos()) / 100)
        }
        Err(_) => WINDOWS_TO_UNIX_SECONDS * WINDOWS_TICKS_PER_SECOND,
    }
}

fn build_file_time_extra(
    mtime: Option<SystemTime>,
    ctime: Option<SystemTime>,
    atime: Option<SystemTime>,
) -> Vec<u8> {
    let mut flags = 0u64;
    if mtime.is_some() {
        flags |= 0x02;
    }
    if ctime.is_some() {
        flags |= 0x04;
    }
    if atime.is_some() {
        flags |= 0x08;
    }
    if flags == 0 {
        return Vec::new();
    }
    let mut payload = Vec::new();
    push_vint(&mut payload, flags);
    if let Some(t) = mtime {
        payload.extend_from_slice(&system_time_to_windows_filetime(t).to_le_bytes());
    }
    if let Some(t) = ctime {
        payload.extend_from_slice(&system_time_to_windows_filetime(t).to_le_bytes());
    }
    if let Some(t) = atime {
        payload.extend_from_slice(&system_time_to_windows_filetime(t).to_le_bytes());
    }
    build_extra_record(extra_type::FILE_TIME, &payload)
}

fn build_redirection_extra(redir: &Rar5Redirection) -> Vec<u8> {
    let mut payload = Vec::new();
    push_vint(&mut payload, redir.kind as u64);
    let rflags = if redir.target_is_dir { 0x01 } else { 0x00 };
    push_vint(&mut payload, rflags);
    let target_bytes = redir.target.replace('\\', "/").into_bytes();
    push_vint(&mut payload, target_bytes.len() as u64);
    payload.extend_from_slice(&target_bytes);
    build_extra_record(extra_type::FILE_REDIRECTION, &payload)
}

fn build_encryption_header(password: &str) -> Result<(Vec<u8>, [u8; 32])> {
    let salt: [u8; 16] = random_bytes()?;
    let mat = derive_rar5_material(password, &salt, DEFAULT_KDF_COUNT)?;
    let check = mat.check_data_12();

    let mut tbody = Vec::new();
    push_vint(&mut tbody, 0);
    push_vint(&mut tbody, 0x0001);
    tbody.push(DEFAULT_KDF_COUNT);
    tbody.extend_from_slice(&salt);
    tbody.extend_from_slice(&check);

    let blk = build_block(header_type::ENCRYPTION, 0, &tbody, &[], None);
    Ok((blk, mat.key))
}

fn wrap_header_if_encrypted(raw_block: &[u8], header_key: Option<&[u8; 32]>) -> Result<Vec<u8>> {
    match header_key {
        None => Ok(raw_block.to_vec()),
        Some(key) => {
            let iv: [u8; 16] = random_bytes()?;
            let enc = encrypt_aes256_cbc_padded(key, &iv, raw_block);
            let mut out = Vec::with_capacity(16 + enc.len());
            out.extend_from_slice(&iv);
            out.extend_from_slice(&enc);
            Ok(out)
        }
    }
}

fn build_main_header(
    is_volume: bool,
    vol_idx: usize,
    solid: bool,
    has_rr: bool,
    locked: bool,
    orig_name: Option<&str>,
    orig_time: Option<SystemTime>,
    rr_rel_offset: Option<u64>,
) -> Vec<u8> {
    let mut aflags = 0u64;
    if is_volume {
        aflags |= main_flags::VOLUME;
        if vol_idx > 0 {
            aflags |= main_flags::VOLUME_NUMBER;
        }
    }
    if solid {
        aflags |= main_flags::SOLID;
    }
    if has_rr {
        aflags |= main_flags::RECOVERY_RECORD;
    }
    if locked {
        aflags |= main_flags::LOCKED;
    }

    let mut tbody = Vec::new();
    push_vint(&mut tbody, aflags);
    if is_volume && vol_idx > 0 {
        push_vint(&mut tbody, vol_idx as u64);
    }

    let mut extra = Vec::new();
    if let Some(rr_off) = rr_rel_offset {
        let mut loc = Vec::new();
        push_vint(&mut loc, 0x02);
        push_vint(&mut loc, rr_off);
        extra.extend_from_slice(&build_extra_record(extra_type::MAIN_LOCATOR, &loc));
    }
    if orig_name.is_some() || orig_time.is_some() {
        let mut meta = Vec::new();
        let mut mflags = 0u64;
        if orig_name.is_some() {
            mflags |= 0x01;
        }
        if orig_time.is_some() {
            mflags |= 0x02;
        }
        push_vint(&mut meta, mflags);
        if let Some(name) = orig_name {
            let nb = name.as_bytes();
            push_vint(&mut meta, nb.len() as u64);
            meta.extend_from_slice(nb);
        }
        if let Some(t) = orig_time {
            meta.extend_from_slice(&system_time_to_windows_filetime(t).to_le_bytes());
        }
        extra.extend_from_slice(&build_extra_record(extra_type::MAIN_METADATA, &meta));
    }

    build_block(header_type::MAIN, 0, &tbody, &extra, None)
}

fn build_cmt_service_block(comment: &str, header_key: Option<&[u8; 32]>) -> Result<Vec<u8>> {
    let data = comment.as_bytes();
    let crc = crc32fast::hash(data);
    let mut tbody = Vec::new();
    push_vint(&mut tbody, file_flags::CRC32_PRESENT);
    push_vint(&mut tbody, data.len() as u64);
    push_vint(&mut tbody, 0);
    tbody.extend_from_slice(&crc.to_le_bytes());
    push_vint(&mut tbody, 0);
    push_vint(&mut tbody, 0);
    push_vint(&mut tbody, 3);
    tbody.extend_from_slice(b"CMT");

    let mut extra = Vec::new();
    let (data_out, data_size) = if let Some(key) = header_key {
        let _ = key;
        (data.to_vec(), data.len() as u64)
    } else {
        (data.to_vec(), data.len() as u64)
    };

    let hdr = build_block(
        header_type::SERVICE,
        header_flags::SKIP_IF_UNKNOWN | header_flags::DATA_AREA,
        &tbody,
        &mut extra,
        Some(data_size),
    );
    let mut wrapped_hdr = wrap_header_if_encrypted(&hdr, header_key)?;
    wrapped_hdr.extend_from_slice(&data_out);
    Ok(wrapped_hdr)
}

fn build_end_header(more_volumes: bool, header_key: Option<&[u8; 32]>) -> Result<Vec<u8>> {
    let mut tbody = Vec::new();
    let eflags = if more_volumes {
        end_flags::MORE_VOLUMES
    } else {
        0
    };
    push_vint(&mut tbody, eflags);
    let blk = build_block(header_type::END, 0, &tbody, &[], None);
    wrap_header_if_encrypted(&blk, header_key)
}

struct PreparedMember {
    entry: Rar5InputEntry,
    packed_data: Vec<u8>,
    comp_info: u64,
    crc32: u32,
    blake2sp: Option<[u8; 32]>,
    enc_salt: Option<[u8; 16]>,
    enc_iv: Option<[u8; 16]>,
    enc_check: Option<[u8; 12]>,
    hash_key: Option<[u8; 32]>,
}

fn prepare_members(entries: &[Rar5InputEntry], opts: &Rar5WriteOptions) -> Result<Vec<PreparedMember>> {
    let mut encoder = Rar5LzEncoder::new(opts.method, opts.dict_size);
    let dict_size = encoder.dict_size();
    let mut out = Vec::with_capacity(entries.len());
    let mut first_compressed_seen = false;

    for entry in entries {
        if entry.is_dir || entry.redirection.is_some() {
            let comp_info = encode_compression_info(CompressionMethod::Store, dict_size, false);
            out.push(PreparedMember {
                entry: entry.clone(),
                packed_data: Vec::new(),
                comp_info,
                crc32: 0,
                blake2sp: None,
                enc_salt: None,
                enc_iv: None,
                enc_check: None,
                hash_key: None,
            });
            continue;
        }

        let effective_method = if entry.store_only || entry.data.is_empty() {
            CompressionMethod::Store
        } else {
            opts.method
        };

        let is_solid_continuation =
            opts.solid && effective_method != CompressionMethod::Store && first_compressed_seen;

        let mut packed = if effective_method == CompressionMethod::Store {
            entry.data.clone()
        } else {
            if !opts.solid {
                encoder.reset();
            }
            let c = encoder.compress_file(&entry.data);
            if !opts.solid && c.len() >= entry.data.len() {
                entry.data.clone()
            } else {
                first_compressed_seen = true;
                c
            }
        };

        let actual_method = if effective_method == CompressionMethod::Store
            || (!opts.solid && packed.len() == entry.data.len() && packed == entry.data)
        {
            CompressionMethod::Store
        } else {
            effective_method
        };

        let comp_info = encode_compression_info(
            actual_method,
            dict_size,
            is_solid_continuation && actual_method != CompressionMethod::Store,
        );

        let raw_crc = crc32fast::hash(&entry.data);
        let raw_b2 = if opts.use_blake2 {
            Some(blake2sp_digest(&entry.data))
        } else {
            None
        };

        let mut enc_salt = None;
        let mut enc_iv = None;
        let mut enc_check = None;
        let mut hash_key = None;
        let mut final_crc = raw_crc;
        let mut final_b2 = raw_b2;

        if let Some(ref pw) = opts.password {
            let salt: [u8; 16] = random_bytes()?;
            let iv: [u8; 16] = random_bytes()?;
            let mat = derive_rar5_material(pw, &salt, DEFAULT_KDF_COUNT)?;
            if !packed.is_empty() {
                packed = encrypt_aes256_cbc_padded(&mat.key, &iv, &packed);
            }
            final_crc = convert_crc32_to_mac(raw_crc, &mat.hash_key);
            if let Some(b2) = raw_b2 {
                final_b2 = Some(convert_blake2_to_mac(b2, &mat.hash_key));
            }
            enc_salt = Some(salt);
            enc_iv = Some(iv);
            enc_check = Some(mat.check_data_12());
            hash_key = Some(mat.hash_key);
        }

        out.push(PreparedMember {
            entry: entry.clone(),
            packed_data: packed,
            comp_info,
            crc32: final_crc,
            blake2sp: final_b2,
            enc_salt,
            enc_iv,
            enc_check,
            hash_key,
        });
    }

    Ok(out)
}

fn build_file_header_block(
    m: &PreparedMember,
    data_chunk_len: u64,
    split_before: bool,
    split_after: bool,
    opts: &Rar5WriteOptions,
    header_key: Option<&[u8; 32]>,
) -> Result<Vec<u8>> {
    let mut cflags = 0u64;
    if split_before {
        cflags |= header_flags::SPLIT_BEFORE;
    }
    if split_after {
        cflags |= header_flags::SPLIT_AFTER;
    }
    if data_chunk_len > 0 {
        cflags |= header_flags::DATA_AREA;
    }

    let mut fflags = 0u64;
    if m.entry.is_dir {
        fflags |= file_flags::DIRECTORY;
    }
    if m.entry.mtime.is_some() {
        fflags |= file_flags::TIME_PRESENT;
    }
    if !m.entry.is_dir && m.entry.redirection.is_none() && !split_after {
        fflags |= file_flags::CRC32_PRESENT;
    }

    let mut tbody = Vec::new();
    push_vint(&mut tbody, fflags);
    push_vint(&mut tbody, m.entry.data.len() as u64);
    push_vint(&mut tbody, u64::from(m.entry.attributes));
    if let Some(mt) = m.entry.mtime {
        tbody.extend_from_slice(&system_time_to_unix_secs(mt).to_le_bytes());
    }
    if (fflags & file_flags::CRC32_PRESENT) != 0 {
        tbody.extend_from_slice(&m.crc32.to_le_bytes());
    }
    push_vint(&mut tbody, m.comp_info);
    push_vint(&mut tbody, 0);
    let name_bytes = m.entry.archive_path.as_bytes();
    push_vint(&mut tbody, name_bytes.len() as u64);
    tbody.extend_from_slice(name_bytes);

    let mut extra = Vec::new();
    if let (Some(salt), Some(iv), Some(check)) = (m.enc_salt, m.enc_iv, m.enc_check) {
        let _ = &m.hash_key;
        let mut epayload = Vec::new();
        push_vint(&mut epayload, 0);
        push_vint(&mut epayload, 0x01 | 0x02);
        epayload.push(DEFAULT_KDF_COUNT);
        epayload.extend_from_slice(&salt);
        epayload.extend_from_slice(&iv);
        epayload.extend_from_slice(&check);
        extra.extend_from_slice(&build_extra_record(extra_type::FILE_ENCRYPTION, &epayload));
    }
    if let Some(b2) = m.blake2sp {
        if !split_after {
            let mut hpayload = Vec::new();
            push_vint(&mut hpayload, 0);
            hpayload.extend_from_slice(&b2);
            extra.extend_from_slice(&build_extra_record(extra_type::FILE_HASH, &hpayload));
        }
    }
    if opts.high_precision_time {
        extra.extend_from_slice(&build_file_time_extra(
            m.entry.mtime,
            m.entry.ctime,
            m.entry.atime,
        ));
    }
    if let Some(ref redir) = m.entry.redirection {
        extra.extend_from_slice(&build_redirection_extra(redir));
    }

    let blk = build_block(
        header_type::FILE,
        cflags,
        &tbody,
        &extra,
        if data_chunk_len > 0 {
            Some(data_chunk_len)
        } else {
            None
        },
    );
    wrap_header_if_encrypted(&blk, header_key)
}

pub fn volume_path_for(base_path: &Path, vol_idx: usize, total_hint_width: usize) -> PathBuf {
    let parent = base_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("archive");
    let ext = base_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("rar");
    let clean_stem = if let Some(p) = stem.rfind(".part") {
        if stem[p + 5..].chars().all(|c| c.is_ascii_digit()) {
            &stem[..p]
        } else {
            stem
        }
    } else {
        stem
    };
    let num = format!("{:0width$}", vol_idx + 1, width = total_hint_width.max(1));
    parent.join(format!("{clean_stem}.part{num}.{ext}"))
}

pub fn write_rar5_archive(
    dest_path: &Path,
    entries: &[Rar5InputEntry],
    opts: &Rar5WriteOptions,
) -> Result<Rar5WriteResult> {
    let prepared = prepare_members(entries, opts)?;
    let total_unpacked: u64 = prepared.iter().map(|m| m.entry.data.len() as u64).sum();
    let total_packed: u64 = prepared.iter().map(|m| m.packed_data.len() as u64).sum();

    let (enc_hdr_bytes, header_key) = if opts.encrypt_headers {
        if let Some(ref pw) = opts.password {
            let (eh, hk) = build_encryption_header(pw)?;
            (Some(eh), Some(hk))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let orig_name = if opts.store_original_meta {
        dest_path.file_name().and_then(|s| s.to_str())
    } else {
        None
    };
    let orig_time = if opts.store_original_meta {
        Some(SystemTime::now())
    } else {
        None
    };

    let vol_limit = opts.volume_size.filter(|&v| v > 0);

    if vol_limit.is_none() {
        let mut vol_buf = assemble_single_volume(
            &prepared,
            0,
            false,
            opts,
            &enc_hdr_bytes,
            header_key.as_ref(),
            orig_name,
            orig_time,
        )?;
        if let Some(ref stub) = opts.sfx_stub {
            let mut combined = Vec::with_capacity(stub.len() + vol_buf.len());
            combined.extend_from_slice(stub);
            combined.extend_from_slice(&vol_buf);
            vol_buf = combined;
        }
        if let Some(parent) = dest_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut f = File::create(dest_path)?;
        f.write_all(&vol_buf)?;
        f.flush()?;
        return Ok(Rar5WriteResult {
            volume_paths: vec![dest_path.to_path_buf()],
            recovery_volume_paths: Vec::new(),
            total_unpacked,
            total_packed,
        });
    }

    let max_vol = vol_limit.unwrap().max(64 * 1024) as usize;
    let mut raw_volumes: Vec<Vec<u8>> = Vec::new();
    let mut vol_idx = 0usize;
    let mut m_idx = 0usize;
    let mut m_offset = 0usize;
    let mut comment_written = false;

    while m_idx < prepared.len() || vol_idx == 0 {
        let mut prefix = Vec::new();
        if vol_idx == 0 {
            if let Some(ref stub) = opts.sfx_stub {
                prefix.extend_from_slice(stub);
            }
        }
        prefix.extend_from_slice(&RAR5_SIGNATURE);
        if let Some(ref eh) = enc_hdr_bytes {
            prefix.extend_from_slice(eh);
        }

        let main_hdr_plain = build_main_header(
            true,
            vol_idx,
            opts.solid,
            opts.recovery_percent.is_some(),
            opts.lock_archive,
            if vol_idx == 0 { orig_name } else { None },
            if vol_idx == 0 { orig_time } else { None },
            None,
        );
        let main_hdr = wrap_header_if_encrypted(&main_hdr_plain, header_key.as_ref())?;
        let main_off = prefix.len();
        prefix.extend_from_slice(&main_hdr);

        let mut body = Vec::new();
        if !comment_written {
            if let Some(ref cmt) = opts.comment {
                let cmt_blk = build_cmt_service_block(cmt, header_key.as_ref())?;
                body.extend_from_slice(&cmt_blk);
                comment_written = true;
            }
        }

        let mut budget = max_vol.saturating_sub(prefix.len() + body.len() + 64);

        let mut wrote_any = false;
        while m_idx < prepared.len() {
            let m = &prepared[m_idx];
            if m.entry.is_dir || m.entry.redirection.is_some() || m.packed_data.is_empty() {
                let fh = build_file_header_block(m, 0, false, false, opts, header_key.as_ref())?;
                if wrote_any && fh.len() > budget {
                    break;
                }
                body.extend_from_slice(&fh);
                budget = budget.saturating_sub(fh.len());
                m_idx += 1;
                m_offset = 0;
                wrote_any = true;
                continue;
            }

            let remaining = m.packed_data.len() - m_offset;
            let split_before = m_offset > 0;
            let est_hdr = 128usize;
            if wrote_any && budget <= est_hdr + 16 {
                break;
            }
            let avail_data = budget.saturating_sub(est_hdr).max(16);
            let mut take = remaining.min(avail_data);
            if m.enc_iv.is_some() && take < remaining {
                take = (take / 16) * 16;
                if take == 0 {
                    if wrote_any {
                        break;
                    }
                    take = remaining.min(16);
                }
            }
            let split_after = m_offset + take < m.packed_data.len();
            let fh = build_file_header_block(
                m,
                take as u64,
                split_before,
                split_after,
                opts,
                header_key.as_ref(),
            )?;
            body.extend_from_slice(&fh);
            body.extend_from_slice(&m.packed_data[m_offset..m_offset + take]);
            budget = budget.saturating_sub(fh.len() + take);
            wrote_any = true;
            m_offset += take;
            if m_offset >= m.packed_data.len() {
                m_idx += 1;
                m_offset = 0;
            }
            if split_after || budget < 128 {
                break;
            }
        }

        let has_more = m_idx < prepared.len();
        let mut vol_bytes = Vec::with_capacity(prefix.len() + body.len() + 64);
        vol_bytes.extend_from_slice(&prefix);
        vol_bytes.extend_from_slice(&body);

        if let Some(pct) = opts.recovery_percent {
            let rr_rel_hint = (vol_bytes.len() - main_off) as u64;
            let main_with_loc = build_main_header(
                true,
                vol_idx,
                opts.solid,
                true,
                opts.lock_archive,
                if vol_idx == 0 { orig_name } else { None },
                if vol_idx == 0 { orig_time } else { None },
                if header_key.is_none() { Some(rr_rel_hint) } else { None },
            );
            let main_wrapped = wrap_header_if_encrypted(&main_with_loc, header_key.as_ref())?;
            if main_wrapped.len() == main_hdr.len() {
                vol_bytes[main_off..main_off + main_hdr.len()].copy_from_slice(&main_wrapped);
            } else {
                let mut new_vol = Vec::new();
                new_vol.extend_from_slice(&prefix[..main_off]);
                let new_rr_rel = (main_wrapped.len() + body.len()) as u64;
                let mh2 = build_main_header(
                    true,
                    vol_idx,
                    opts.solid,
                    true,
                    opts.lock_archive,
                    if vol_idx == 0 { orig_name } else { None },
                    if vol_idx == 0 { orig_time } else { None },
                    if header_key.is_none() { Some(new_rr_rel) } else { None },
                );
                let mw2 = wrap_header_if_encrypted(&mh2, header_key.as_ref())?;
                new_vol.extend_from_slice(&mw2);
                new_vol.extend_from_slice(&body);
                vol_bytes = new_vol;
            }
            let rr_blk = build_rr_service_block(&vol_bytes, pct)?;
            vol_bytes.extend_from_slice(&rr_blk);
        }

        let end_blk = build_end_header(has_more, header_key.as_ref())?;
        vol_bytes.extend_from_slice(&end_blk);
        raw_volumes.push(vol_bytes);

        if !has_more {
            break;
        }
        vol_idx += 1;
    }

    let width = raw_volumes.len().to_string().len();
    let mut vol_paths = Vec::with_capacity(raw_volumes.len());
    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    for (idx, bytes) in raw_volumes.into_iter().enumerate() {
        let p = volume_path_for(dest_path, idx, width);
        let mut f = File::create(&p)?;
        f.write_all(&bytes)?;
        f.flush()?;
        vol_paths.push(p);
    }

    let rev_paths = if opts.recovery_volumes > 0 {
        create_recovery_volumes(&vol_paths, opts.recovery_volumes)?
    } else {
        Vec::new()
    };

    Ok(Rar5WriteResult {
        volume_paths: vol_paths,
        recovery_volume_paths: rev_paths,
        total_unpacked,
        total_packed,
    })
}

fn assemble_single_volume(
    prepared: &[PreparedMember],
    vol_idx: usize,
    is_volume: bool,
    opts: &Rar5WriteOptions,
    enc_hdr_bytes: &Option<Vec<u8>>,
    header_key: Option<&[u8; 32]>,
    orig_name: Option<&str>,
    orig_time: Option<SystemTime>,
) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    if let Some(ref cmt) = opts.comment {
        body.extend_from_slice(&build_cmt_service_block(cmt, header_key)?);
    }
    for m in prepared {
        let fh = build_file_header_block(
            m,
            m.packed_data.len() as u64,
            false,
            false,
            opts,
            header_key,
        )?;
        body.extend_from_slice(&fh);
        body.extend_from_slice(&m.packed_data);
    }

    let mut prefix = Vec::new();
    prefix.extend_from_slice(&RAR5_SIGNATURE);
    if let Some(eh) = enc_hdr_bytes {
        prefix.extend_from_slice(eh);
    }

    let mut rr_rel: Option<u64> = if opts.recovery_percent.is_some() && header_key.is_none() {
        Some(64 + body.len() as u64)
    } else {
        None
    };

    let mut main_wrapped = Vec::new();
    for _ in 0..3 {
        let mh = build_main_header(
            is_volume,
            vol_idx,
            opts.solid,
            opts.recovery_percent.is_some(),
            opts.lock_archive,
            orig_name,
            orig_time,
            rr_rel,
        );
        main_wrapped = wrap_header_if_encrypted(&mh, header_key)?;
        if let Some(old) = rr_rel {
            let new_rel = (main_wrapped.len() + body.len()) as u64;
            if new_rel == old {
                break;
            }
            rr_rel = Some(new_rel);
        } else {
            break;
        }
    }

    let mut vol = Vec::with_capacity(prefix.len() + main_wrapped.len() + body.len() + 128);
    vol.extend_from_slice(&prefix);
    vol.extend_from_slice(&main_wrapped);
    vol.extend_from_slice(&body);

    if let Some(pct) = opts.recovery_percent {
        let rr_blk = build_rr_service_block(&vol, pct)?;
        vol.extend_from_slice(&rr_blk);
    }
    vol.extend_from_slice(&build_end_header(false, header_key)?);
    Ok(vol)
}
