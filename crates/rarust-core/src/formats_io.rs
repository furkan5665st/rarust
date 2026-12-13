use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use bzip2::Compression as BzCompression;
use bzip2::read::{BzDecoder, BzEncoder};
use flate2::Compression as GzCompression;
use flate2::read::{GzDecoder, GzEncoder};
use globset::GlobSet;
use iso9660::{DirectoryEntry, ISO9660};
use lzma_rust2::{LzmaOptions, LzmaReader, XzOptions, XzReader, XzWriter};
use rarust_rar5::{
    CompressionMethod as Rar5Method, Rar5InputEntry, Rar5UpdateMode, Rar5WriteOptions,
    add_recovery_record, delete_entries as rar5_delete, inspect_rar5, lock_archive as rar5_lock,
    rename_entry as rar5_rename, repair_rar5_archive, set_comment as rar5_set_comment,
    set_sfx_stub as rar5_set_sfx, update_entries as rar5_update, write_rar5_archive,
};
use ruzstd::decoding::StreamingDecoder as ZstdStreamingDecoder;
use sevenz_rust2::{ArchiveEntry as SzEntry, ArchiveWriter as SzWriter, EncoderConfiguration, EncoderMethod, Password as SzPassword};
use unarj_rs::arj_archive::ArjArchieve;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod as ZipMethod, ZipArchive, ZipWriter};

use crate::archive::{
    ArchiveEntry, ArchiveInfo, CreateOptions, DeleteArchiveAfter, DeleteSourceMode,
    ExtractOptions, ExtractUpdateMode, OperationControl, OperationProgress, OverwriteDecision,
    OverwriteMode, PathMode, ProgressSink, UpdateMode, format_archive_name_mask,
    system_time_from_dos,
};
use crate::format::{ArchiveFormat, detect_format};
use crate::security::{
    apply_motw, build_mask_set, is_prohibited_file, move_to_recycle_bin, sanitize_extract_path,
    secure_wipe_file, should_apply_motw,
};
use crate::sfx::{SfxConfig, build_sfx_prefix, convert_archive_to_sfx, remove_sfx_module};
use crate::unix_z::decompress_unix_z;

fn collect_split001_bytes(first_path: &Path) -> anyhow::Result<Vec<u8>> {
    let s = first_path.to_string_lossy().to_string();
    let base = s.strip_suffix(".001").unwrap_or(&s);
    let mut out = Vec::new();
    for idx in 1..=9999usize {
        let part = PathBuf::from(format!("{base}.{idx:03}"));
        if !part.exists() {
            if idx == 1 {
                anyhow::bail!("Split volume {} not found", part.display());
            }
            break;
        }
        File::open(&part)?.read_to_end(&mut out)?;
    }
    Ok(out)
}

fn load_rarfiles_order(lst_path: Option<&Path>) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(p) = lst_path {
        candidates.push(p.to_path_buf());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            candidates.push(d.join("RarFiles.lst"));
        }
    }
    candidates.push(PathBuf::from("RarFiles.lst"));

    for p in candidates {
        if let Ok(txt) = std::fs::read_to_string(&p) {
            return txt
                .lines()
                .map(|l| l.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
                .filter(|l| !l.is_empty())
                .collect();
        }
    }
    Vec::new()
}

fn rarfiles_rank(name: &str, patterns: &[String]) -> usize {
    if patterns.is_empty() {
        return 0;
    }
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_ascii_lowercase();
    let default_idx = patterns.iter().position(|p| p == "$default").unwrap_or(patterns.len());
    for (i, pat) in patterns.iter().enumerate() {
        if pat == "$default" {
            continue;
        }
        if let Ok(g) = globset::Glob::new(pat) {
            if g.compile_matcher().is_match(&base) {
                return i;
            }
        }
    }
    default_idx
}

#[cfg(windows)]
fn is_archive_attr_set(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let attrs = unsafe { windows_sys::Win32::Storage::FileSystem::GetFileAttributesW(wide.as_ptr()) };
    attrs != u32::MAX && (attrs & 0x20) != 0
}

#[cfg(not(windows))]
fn is_archive_attr_set(_path: &Path) -> bool {
    true
}

#[cfg(windows)]
fn clear_archive_attr_flag(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let attrs = windows_sys::Win32::Storage::FileSystem::GetFileAttributesW(wide.as_ptr());
        if attrs != u32::MAX && (attrs & 0x20) != 0 {
            windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(wide.as_ptr(), attrs & !0x20);
        }
    }
}

#[cfg(not(windows))]
fn clear_archive_attr_flag(_path: &Path) {}

fn read_single_stream_decompressed(path: &Path, fmt: ArchiveFormat) -> anyhow::Result<Vec<u8>> {
    let raw = std::fs::read(path)?;
    match fmt {
        ArchiveFormat::Gz => {
            let mut dec = GzDecoder::new(Cursor::new(raw));
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::Bz2 => {
            let mut dec = BzDecoder::new(Cursor::new(raw));
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::Xz => {
            let mut dec = XzReader::new(Cursor::new(raw), false);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::Lzma => {
            let mut dec = LzmaReader::new_mem_limit(Cursor::new(raw), u32::MAX, None)?;
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::Lz => {
            let mut dec = lzma_rust2::LzipReader::new(Cursor::new(raw));
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::Zst => {
            let mut dec = ZstdStreamingDecoder::new(Cursor::new(raw))?;
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::UnixZ => Ok(decompress_unix_z(&raw)?),
        _ => anyhow::bail!("Not a single-stream format"),
    }
}

fn single_stream_inner_name(path: &Path) -> String {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("data");
    for ext in [".gz", ".bz2", ".xz", ".lzma", ".lz", ".zst", ".Z", ".z"] {
        if let Some(stripped) = name.strip_suffix(ext) {
            if !stripped.is_empty() {
                return stripped.to_string();
            }
        }
    }
    format!("{name}.out")
}

fn tar_entries_from_reader<R: Read>(r: R) -> anyhow::Result<Vec<(ArchiveEntry, Vec<u8>)>> {
    let mut arch = tar::Archive::new(r);
    let mut out = Vec::new();
    for item in arch.entries()? {
        let mut entry = item?;
        let path_str = entry.path()?.to_string_lossy().replace('\\', "/");
        let is_dir = entry.header().entry_type().is_dir();
        let size = entry.header().size().unwrap_or(0);
        let mtime = entry
            .header()
            .mtime()
            .ok()
            .and_then(|s| std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(s)));
        let mut data = Vec::new();
        if !is_dir {
            entry.read_to_end(&mut data)?;
        }
        out.push((
            ArchiveEntry {
                name: path_str,
                size,
                packed_size: size,
                is_dir,
                is_encrypted: false,
                mtime,
                ctime: None,
                atime: None,
                attributes: if is_dir { 0x10 } else { 0x20 },
                crc32: if !is_dir { Some(crc32fast::hash(&data)) } else { None },
                blake2sp: None,
                method: "TAR".into(),
            },
            data,
        ));
    }
    Ok(out)
}

fn read_tar_variant(path: &Path, fmt: ArchiveFormat) -> anyhow::Result<Vec<(ArchiveEntry, Vec<u8>)>> {
    let f = File::open(path)?;
    match fmt {
        ArchiveFormat::Tar => tar_entries_from_reader(f),
        ArchiveFormat::TarGz => tar_entries_from_reader(GzDecoder::new(f)),
        ArchiveFormat::TarBz2 => tar_entries_from_reader(BzDecoder::new(f)),
        ArchiveFormat::TarXz => tar_entries_from_reader(XzReader::new(f, false)),
        ArchiveFormat::TarZst => tar_entries_from_reader(ZstdStreamingDecoder::new(f)?),
        ArchiveFormat::TarLz => tar_entries_from_reader(lzma_rust2::LzipReader::new(f)),
        _ => anyhow::bail!("Unsupported tar variant"),
    }
}

pub fn inspect_archive(path: &Path, password: Option<&str>) -> anyhow::Result<ArchiveInfo> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown archive format: {}", path.display()))?;

    if fmt == ArchiveFormat::Split001 {
        let joined = collect_split001_bytes(path)?;
        let tmp = tempfile::NamedTempFile::new()?;
        std::fs::write(tmp.path(), &joined)?;
        let mut info = inspect_archive(tmp.path(), password)?;
        info.path = path.to_path_buf();
        info.is_volume = true;
        return Ok(info);
    }

    match fmt {
        ArchiveFormat::Rar5 | ArchiveFormat::Rar4 => {
            let f = File::open(path)?;
            let arch = match password {
                Some(pw) => unrar_rs::RarArchive::open_with_password(f, pw)?,
                None => unrar_rs::RarArchive::open(f)?,
            };
            let umeta = arch.metadata();
            let rar5_meta = if fmt == ArchiveFormat::Rar5 {
                inspect_rar5(path, password).ok()
            } else {
                None
            };
            let mut entries = Vec::new();
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut total_size = 0u64;
            let mut total_packed = 0u64;
            let mut dict_size = 0u64;

            for m in &umeta.members {
                if m.is_directory {
                    folder_count += 1;
                } else {
                    file_count += 1;
                    total_size += m.unpacked_size.unwrap_or(0);
                    total_packed += m.compressed_size;
                }
                if m.compression.dict_size > dict_size {
                    dict_size = m.compression.dict_size;
                }
                entries.push(ArchiveEntry {
                    name: m.name.clone(),
                    size: m.unpacked_size.unwrap_or(0),
                    packed_size: m.compressed_size,
                    is_dir: m.is_directory,
                    is_encrypted: m.is_encrypted,
                    mtime: m.mtime,
                    ctime: m.ctime,
                    atime: m.atime,
                    attributes: m.attributes.0 as u32,
                    crc32: m.crc32,
                    blake2sp: None,
                    method: format!("{:?}", m.compression.method),
                });
            }

            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: fmt,
                is_solid: umeta.is_solid,
                is_locked: umeta.is_locked,
                is_volume: rar5_meta.as_ref().map(|r| r.is_volume).unwrap_or(umeta.volume_count.unwrap_or(1) > 1),
                has_recovery_record: umeta.has_recovery_record,
                headers_encrypted: umeta.is_encrypted,
                sfx_offset: rar5_meta.as_ref().map(|r| r.sfx_offset).unwrap_or(0),
                comment: rar5_meta.as_ref().and_then(|r| r.comment.clone()),
                file_count,
                folder_count,
                total_size,
                total_packed,
                dict_size,
                encryption_desc: rar5_meta
                    .map(|r| r.encryption_desc)
                    .unwrap_or_else(|| if umeta.is_encrypted { "Encrypted".into() } else { "Absent".into() }),
                original_name: umeta.original_name,
                original_time: umeta.original_creation_time,
                entries,
            })
        }
        ArchiveFormat::Zip => {
            let raw = std::fs::read(path)?;
            let start = if let Some(pos) = raw.windows(8).rposition(|w| w == crate::sfx::SFX_MARKER) {
                let cfg_len = u32::from_le_bytes(raw[pos + 8..pos + 12].try_into().unwrap()) as usize;
                pos + 12 + cfg_len
            } else {
                0
            };
            let mut zip = ZipArchive::new(Cursor::new(&raw[start..]))?;
            let comment_str = {
                let c = zip.comment();
                if c.is_empty() { None } else { Some(String::from_utf8_lossy(c).to_string()) }
            };
            let mut entries = Vec::new();
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut total_size = 0u64;
            let mut total_packed = 0u64;
            let mut any_enc = false;

            for i in 0..zip.len() {
                let zf = zip.by_index_raw(i)?;
                let name = zf.name().map(|c| c.into_owned()).unwrap_or_default();
                let is_dir = zf.is_dir();
                let sz = zf.size();
                let pk = zf.compressed_size();
                let enc = zf.encrypted();
                any_enc |= enc;
                if is_dir {
                    folder_count += 1;
                } else {
                    file_count += 1;
                    total_size += sz;
                    total_packed += pk;
                }
                entries.push(ArchiveEntry {
                    name,
                    size: sz,
                    packed_size: pk,
                    is_dir,
                    is_encrypted: enc,
                    mtime: zf.last_modified().and_then(|dt| {
                        let nd = chrono::NaiveDate::from_ymd_opt(dt.year() as i32, dt.month() as u32, dt.day() as u32)?;
                        let nt = chrono::NaiveTime::from_hms_opt(dt.hour() as u32, dt.minute() as u32, dt.second() as u32)?;
                        let ts = nd.and_time(nt).and_utc().timestamp();
                        if ts >= 0 { std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(ts as u64)) } else { None }
                    }),
                    ctime: None,
                    atime: None,
                    attributes: zf.unix_mode().unwrap_or(0),
                    crc32: Some(zf.crc32()),
                    blake2sp: None,
                    method: format!("{:?}", zf.compression()),
                });
            }

            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: ArchiveFormat::Zip,
                is_solid: false,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: start as u64,
                comment: comment_str,
                file_count,
                folder_count,
                total_size,
                total_packed,
                dict_size: 32 * 1024,
                encryption_desc: if any_enc { "ZIP Encryption".into() } else { "Absent".into() },
                original_name: None,
                original_time: None,
                entries,
            })
        }
        ArchiveFormat::SevenZ => {
            let f = File::open(path)?;
            let pw = SzPassword::from(password.unwrap_or(""));
            let reader = sevenz_rust2::ArchiveReader::new(f, pw)?;
            let arch = reader.archive();
            let mut entries = Vec::new();
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut total_size = 0u64;
            let mut total_packed: u64 = arch.pack_sizes().iter().sum();
            let mut any_enc = false;

            for (idx, item) in arch.files.iter().enumerate() {
                if item.is_directory {
                    folder_count += 1;
                } else {
                    file_count += 1;
                    total_size += item.size;
                }
                let is_enc = arch.is_file_encrypted(idx);
                if is_enc {
                    any_enc = true;
                }
                entries.push(ArchiveEntry {
                    name: item.name.clone(),
                    size: item.size,
                    packed_size: item.compressed_size,
                    is_dir: item.is_directory,
                    is_encrypted: is_enc,
                    mtime: if item.has_last_modified_date {
                        Some(SystemTime::from(item.last_modified_date))
                    } else {
                        None
                    },
                    ctime: None,
                    atime: None,
                    attributes: item.windows_attributes,
                    crc32: if item.has_crc { Some(item.crc as u32) } else { None },
                    blake2sp: None,
                    method: "7z".into(),
                });
            }
            if total_packed == 0 {
                total_packed = std::fs::metadata(path)?.len();
            }

            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: ArchiveFormat::SevenZ,
                is_solid: arch.is_solid,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count,
                folder_count,
                total_size,
                total_packed,
                dict_size: 16 * 1024 * 1024,
                encryption_desc: if any_enc { "7z AES-256".into() } else { "Absent".into() },
                original_name: None,
                original_time: None,
                entries,
            })
        }
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst
        | ArchiveFormat::TarLz => {
            let list = read_tar_variant(path, fmt)?;
            let mut entries = Vec::with_capacity(list.len());
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut total_size = 0u64;
            for (e, _) in list {
                if e.is_dir {
                    folder_count += 1;
                } else {
                    file_count += 1;
                    total_size += e.size;
                }
                entries.push(e);
            }
            let total_packed = std::fs::metadata(path)?.len();
            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: fmt,
                is_solid: fmt != ArchiveFormat::Tar,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count,
                folder_count,
                total_size,
                total_packed,
                dict_size: 0,
                encryption_desc: "Absent".into(),
                original_name: None,
                original_time: None,
                entries,
            })
        }
        ArchiveFormat::Gz
        | ArchiveFormat::Bz2
        | ArchiveFormat::Xz
        | ArchiveFormat::Lzma
        | ArchiveFormat::Lz
        | ArchiveFormat::Zst
        | ArchiveFormat::UnixZ => {
            let data = read_single_stream_decompressed(path, fmt)?;
            let packed = std::fs::metadata(path)?.len();
            let entry = ArchiveEntry {
                name: single_stream_inner_name(path),
                size: data.len() as u64,
                packed_size: packed,
                is_dir: false,
                is_encrypted: false,
                mtime: std::fs::metadata(path).ok().and_then(|m| m.modified().ok()),
                ctime: None,
                atime: None,
                attributes: 0x20,
                crc32: Some(crc32fast::hash(&data)),
                blake2sp: None,
                method: fmt.display_name().into(),
            };
            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: fmt,
                is_solid: false,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count: 1,
                folder_count: 0,
                total_size: data.len() as u64,
                total_packed: packed,
                dict_size: 0,
                encryption_desc: "Absent".into(),
                original_name: None,
                original_time: None,
                entries: vec![entry],
            })
        }
        ArchiveFormat::Cab => {
            let cab = cab::Cabinet::new(File::open(path)?)?;
            let mut entries = Vec::new();
            let mut total_size = 0u64;
            for folder in cab.folder_entries() {
                for file in folder.file_entries() {
                    let sz = u64::from(file.uncompressed_size());
                    total_size += sz;
                    entries.push(ArchiveEntry {
                        name: file.name().replace('\\', "/"),
                        size: sz,
                        packed_size: sz,
                        is_dir: false,
                        is_encrypted: false,
                        mtime: None,
                        ctime: None,
                        atime: None,
                        attributes: 0x20,
                        crc32: None,
                        blake2sp: None,
                        method: format!("{:?}", folder.compression_type()),
                    });
                }
            }
            let packed = std::fs::metadata(path)?.len();
            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: ArchiveFormat::Cab,
                is_solid: true,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count: entries.len(),
                folder_count: 0,
                total_size,
                total_packed: packed,
                dict_size: 0,
                encryption_desc: "Absent".into(),
                original_name: None,
                original_time: None,
                entries,
            })
        }
        ArchiveFormat::Lzh => {
            let mut lha = delharc::LhaDecodeReader::new(File::open(path)?)?;
            let mut entries = Vec::new();
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut total_size = 0u64;
            let mut total_packed = 0u64;
            loop {
                let h = lha.header();
                let name = h.parse_pathname().to_string_lossy().replace('\\', "/");
                let is_dir = h.is_directory();
                if is_dir {
                    folder_count += 1;
                } else {
                    file_count += 1;
                    total_size += h.original_size;
                    total_packed += h.compressed_size;
                }
                entries.push(ArchiveEntry {
                    name,
                    size: h.original_size,
                    packed_size: h.compressed_size,
                    is_dir,
                    is_encrypted: false,
                    mtime: None,
                    ctime: None,
                    atime: None,
                    attributes: if is_dir { 0x10 } else { 0x20 },
                    crc32: Some(u32::from(h.file_crc)),
                    blake2sp: None,
                    method: format!("{:?}", h.compression_method()),
                });
                if !lha.next_file()? {
                    break;
                }
            }
            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: ArchiveFormat::Lzh,
                is_solid: false,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count,
                folder_count,
                total_size,
                total_packed,
                dict_size: 0,
                encryption_desc: "Absent".into(),
                original_name: None,
                original_time: None,
                entries,
            })
        }
        ArchiveFormat::Arj => {
            let mut arj = ArjArchieve::new(File::open(path)?)?;
            let mut entries = Vec::new();
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut total_size = 0u64;
            let mut total_packed = 0u64;
            while let Some(h) = arj.get_next_entry()? {
                let is_dir = matches!(h.file_type, unarj_rs::local_file_header::FileType::Directory);
                if is_dir {
                    folder_count += 1;
                } else {
                    file_count += 1;
                    total_size += u64::from(h.original_size);
                    total_packed += u64::from(h.compressed_size);
                }
                entries.push(ArchiveEntry {
                    name: h.name.replace('\\', "/"),
                    size: u64::from(h.original_size),
                    packed_size: u64::from(h.compressed_size),
                    is_dir,
                    is_encrypted: h.is_garbled(),
                    mtime: None,
                    ctime: None,
                    atime: None,
                    attributes: if is_dir { 0x10 } else { 0x20 },
                    crc32: Some(h.original_crc32),
                    blake2sp: None,
                    method: format!("{:?}", h.compression_method),
                });
                arj.skip(&h)?;
            }
            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: ArchiveFormat::Arj,
                is_solid: false,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count,
                folder_count,
                total_size,
                total_packed,
                dict_size: 0,
                encryption_desc: "Absent".into(),
                original_name: None,
                original_time: None,
                entries,
            })
        }
        ArchiveFormat::Iso => {
            let iso = ISO9660::new(File::open(path)?)?;
            let mut entries = Vec::new();
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut total_size = 0u64;
            walk_iso_dir(&iso.root, "", &mut entries, &mut file_count, &mut folder_count, &mut total_size)?;
            let packed = std::fs::metadata(path)?.len();
            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: ArchiveFormat::Iso,
                is_solid: false,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count,
                folder_count,
                total_size,
                total_packed: packed,
                dict_size: 0,
                encryption_desc: "Absent".into(),
                original_name: None,
                original_time: None,
                entries,
            })
        }
        ArchiveFormat::Uue => {
            let raw = std::fs::read(path)?;
            let decoded = uuencoding::decode(&raw).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let packed = raw.len() as u64;
            let sz = decoded.data.len() as u64;
            let entry = ArchiveEntry {
                name: decoded.metadata.filename,
                size: sz,
                packed_size: packed,
                is_dir: false,
                is_encrypted: false,
                mtime: None,
                ctime: None,
                atime: None,
                attributes: 0x20,
                crc32: Some(crc32fast::hash(&decoded.data)),
                blake2sp: None,
                method: "UUE".into(),
            };
            Ok(ArchiveInfo {
                path: path.to_path_buf(),
                format: ArchiveFormat::Uue,
                is_solid: false,
                is_locked: false,
                is_volume: false,
                has_recovery_record: false,
                headers_encrypted: false,
                sfx_offset: 0,
                comment: None,
                file_count: 1,
                folder_count: 0,
                total_size: sz,
                total_packed: packed,
                dict_size: 0,
                encryption_desc: "Absent".into(),
                original_name: None,
                original_time: None,
                entries: vec![entry],
            })
        }
        ArchiveFormat::Split001 => unreachable!(),
    }
}

fn walk_iso_dir<T: iso9660::ISO9660Reader>(
    dir: &iso9660::ISODirectory<T>,
    prefix: &str,
    out: &mut Vec<ArchiveEntry>,
    file_count: &mut usize,
    folder_count: &mut usize,
    total_size: &mut u64,
) -> anyhow::Result<()> {
    for item in dir.contents() {
        let ent = item?;
        let ident = ent.identifier();
        if ident == "." || ident == ".." || ident == "\u{0}" || ident == "\u{1}" {
            continue;
        }
        let full = if prefix.is_empty() {
            ident.to_string()
        } else {
            format!("{prefix}/{ident}")
        };
        match ent {
            DirectoryEntry::Directory(sub) => {
                *folder_count += 1;
                out.push(ArchiveEntry {
                    name: full.clone(),
                    size: 0,
                    packed_size: 0,
                    is_dir: true,
                    is_encrypted: false,
                    mtime: None,
                    ctime: None,
                    atime: None,
                    attributes: 0x10,
                    crc32: None,
                    blake2sp: None,
                    method: "ISO9660".into(),
                });
                walk_iso_dir(&sub, &full, out, file_count, folder_count, total_size)?;
            }
            DirectoryEntry::File(f) => {
                let sz = u64::from(f.size());
                *file_count += 1;
                *total_size += sz;
                out.push(ArchiveEntry {
                    name: full,
                    size: sz,
                    packed_size: sz,
                    is_dir: false,
                    is_encrypted: false,
                    mtime: None,
                    ctime: None,
                    atime: None,
                    attributes: 0x20,
                    crc32: None,
                    blake2sp: None,
                    method: "ISO9660".into(),
                });
            }
        }
    }
    Ok(())
}

pub fn read_archive_entry_bytes(
    path: &Path,
    member_name: &str,
    password: Option<&str>,
) -> anyhow::Result<Vec<u8>> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown format"))?;
    if fmt == ArchiveFormat::Split001 {
        let joined = collect_split001_bytes(path)?;
        let tmp = tempfile::NamedTempFile::new()?;
        std::fs::write(tmp.path(), &joined)?;
        return read_archive_entry_bytes(tmp.path(), member_name, password);
    }

    match fmt {
        ArchiveFormat::Rar5 | ArchiveFormat::Rar4 => {
            let f = File::open(path)?;
            let mut arch = match password {
                Some(pw) => unrar_rs::RarArchive::open_with_password(f, pw)?,
                None => unrar_rs::RarArchive::open(f)?,
            };
            let mut out = Vec::new();
            arch.by_name(member_name)?.copy_to(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::Zip => {
            let raw = std::fs::read(path)?;
            let start = if let Some(pos) = raw.windows(8).rposition(|w| w == crate::sfx::SFX_MARKER) {
                let cfg_len = u32::from_le_bytes(raw[pos + 8..pos + 12].try_into().unwrap()) as usize;
                pos + 12 + cfg_len
            } else {
                0
            };
            let mut zip = ZipArchive::new(Cursor::new(&raw[start..]))?;
            let mut zf = match password {
                Some(pw) => zip.by_name_decrypt(member_name, pw.as_bytes())?,
                None => zip.by_name(member_name)?,
            };
            let mut out = Vec::new();
            zf.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::SevenZ => {
            let f = File::open(path)?;
            let pw = SzPassword::from(password.unwrap_or(""));
            let mut reader = sevenz_rust2::ArchiveReader::new(f, pw)?;
            let mut result: Option<Vec<u8>> = None;
            reader.for_each_entries(|entry, r| {
                if entry.name == member_name {
                    let mut buf = Vec::new();
                    r.read_to_end(&mut buf)?;
                    result = Some(buf);
                    Ok(false)
                } else {
                    Ok(true)
                }
            })?;
            result.ok_or_else(|| anyhow::anyhow!("Entry not found: {member_name}"))
        }
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst
        | ArchiveFormat::TarLz => {
            for (e, data) in read_tar_variant(path, fmt)? {
                if e.name == member_name {
                    return Ok(data);
                }
            }
            anyhow::bail!("Entry not found: {member_name}")
        }
        ArchiveFormat::Gz
        | ArchiveFormat::Bz2
        | ArchiveFormat::Xz
        | ArchiveFormat::Lzma
        | ArchiveFormat::Lz
        | ArchiveFormat::Zst
        | ArchiveFormat::UnixZ => read_single_stream_decompressed(path, fmt),
        ArchiveFormat::Cab => {
            let mut cab = cab::Cabinet::new(File::open(path)?)?;
            let win_name = member_name.replace('/', "\\");
            let target = if cab.get_file_entry(member_name).is_some() {
                member_name
            } else {
                win_name.as_str()
            };
            let mut r = cab.read_file(target)?;
            let mut out = Vec::new();
            r.read_to_end(&mut out)?;
            Ok(out)
        }
        ArchiveFormat::Lzh => {
            let mut lha = delharc::LhaDecodeReader::new(File::open(path)?)?;
            loop {
                let name = lha.header().parse_pathname().to_string_lossy().replace('\\', "/");
                if name == member_name {
                    let mut out = Vec::new();
                    lha.read_to_end(&mut out)?;
                    return Ok(out);
                }
                if !lha.next_file()? {
                    break;
                }
            }
            anyhow::bail!("Entry not found: {member_name}")
        }
        ArchiveFormat::Arj => {
            let mut arj = ArjArchieve::new(File::open(path)?)?;
            while let Some(h) = arj.get_next_entry()? {
                if h.name.replace('\\', "/") == member_name {
                    return Ok(arj.read(&h)?);
                }
                arj.skip(&h)?;
            }
            anyhow::bail!("Entry not found: {member_name}")
        }
        ArchiveFormat::Iso => {
            let iso = ISO9660::new(File::open(path)?)?;
            if let Some(DirectoryEntry::File(f)) = iso.open(member_name)? {
                let mut out = Vec::new();
                f.read().read_to_end(&mut out)?;
                return Ok(out);
            }
            anyhow::bail!("Entry not found: {member_name}")
        }
        ArchiveFormat::Uue => {
            let raw = std::fs::read(path)?;
            let decoded = uuencoding::decode(&raw).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            Ok(decoded.data)
        }
        ArchiveFormat::Split001 => unreachable!(),
    }
}

pub fn extract_archive(
    archive_path: &Path,
    opts: &ExtractOptions,
    ctrl: &OperationControl,
    progress: &dyn ProgressSink,
) -> anyhow::Result<usize> {
    let info = inspect_archive(archive_path, opts.password.as_deref())?;
    let start_time = Instant::now();
    std::fs::create_dir_all(&opts.dest_dir)?;

    let selected_set: HashSet<String> = opts
        .selected_only
        .iter()
        .map(|s| s.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase())
        .collect();

    let redundant_root: Option<String> = if opts.remove_redundant_folders {
        let roots: HashSet<String> = info
            .entries
            .iter()
            .filter_map(|e| e.name.replace('\\', "/").split('/').next().map(|s| s.to_string()))
            .collect();
        if roots.len() == 1 {
            roots.into_iter().next()
        } else {
            None
        }
    } else {
        None
    };

    let mut extracted = 0usize;
    let mut total_done = 0u64;
    let mut overwrite_mode = opts.overwrite_mode;
    let mut rename_all = false;
    let total_bytes = info.total_size;

    let mut items_to_extract: Vec<(usize, ArchiveEntry)> = Vec::new();
    for (idx, e) in info.entries.iter().enumerate() {
        let norm = e.name.replace('\\', "/").trim_end_matches('/').to_string();
        if !selected_set.is_empty() {
            let nl = norm.to_ascii_lowercase();
            let matched = selected_set
                .iter()
                .any(|s| nl == *s || nl.starts_with(&format!("{s}/")));
            if !matched {
                continue;
            }
        }
        items_to_extract.push((idx, e.clone()));
    }

    for (_idx, e) in &items_to_extract {
        if !ctrl.wait_if_paused() {
            anyhow::bail!("Operation cancelled by user");
        }

        let mut logical_name = e.name.replace('\\', "/");
        if let Some(ref root) = redundant_root {
            if let Some(rest) = logical_name.strip_prefix(&format!("{root}/")) {
                logical_name = rest.to_string();
            } else if logical_name == *root && e.is_dir {
                continue;
            }
        }

        let mapped_rel = match opts.path_mode {
            PathMode::None => Path::new(&logical_name)
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_default(),
            PathMode::Relative | PathMode::Full | PathMode::FullWithDrive => {
                let Some(clean) = sanitize_extract_path(&logical_name, opts.allow_incompatible_names) else {
                    progress.on_warning(&format!("Blocked unsafe path: {}", e.name));
                    continue;
                };
                clean
            }
        };
        if mapped_rel.as_os_str().is_empty() {
            continue;
        }

        if !e.is_dir && is_prohibited_file(&mapped_rel, &opts.prohibited_masks) {
            progress.on_warning(&format!("Skipped prohibited file type: {}", mapped_rel.display()));
            continue;
        }

        let mut dest_path = opts.dest_dir.join(&mapped_rel);
        if e.is_dir {
            std::fs::create_dir_all(&dest_path)?;
            continue;
        }

        progress.on_progress(&OperationProgress {
            current_file: e.name.clone(),
            phase: "Extracting".into(),
            file_done: 0,
            file_total: e.size,
            total_done,
            total_bytes,
            packed_done: 0,
            elapsed: start_time.elapsed(),
            errors: 0,
        });

        if dest_path.exists() {
            if matches!(opts.update_mode, ExtractUpdateMode::ExtractAndUpdate) {
                if let (Some(src_t), Ok(md)) = (e.mtime, std::fs::metadata(&dest_path)) {
                    if let Ok(dst_t) = md.modified() {
                        if src_t <= dst_t {
                            total_done += e.size;
                            continue;
                        }
                    }
                }
            }
        } else if matches!(opts.update_mode, ExtractUpdateMode::FreshenOnly) {
            total_done += e.size;
            continue;
        }

        if dest_path.exists() {
            if rename_all || overwrite_mode == OverwriteMode::AutoRename {
                dest_path = auto_rename_path(&dest_path);
            } else {
                match overwrite_mode {
                    OverwriteMode::OverwriteAll => {}
                    OverwriteMode::SkipExisting => {
                        total_done += e.size;
                        continue;
                    }
                    OverwriteMode::AutoRename => unreachable!(),
                    OverwriteMode::Ask => {
                        match progress.on_overwrite(&dest_path, e.size, e.mtime) {
                            OverwriteDecision::Yes => {}
                            OverwriteDecision::YesToAll => overwrite_mode = OverwriteMode::OverwriteAll,
                            OverwriteDecision::Rename => dest_path = auto_rename_path(&dest_path),
                            OverwriteDecision::RenameAll => {
                                rename_all = true;
                                dest_path = auto_rename_path(&dest_path);
                            }
                            OverwriteDecision::No => {
                                total_done += e.size;
                                continue;
                            }
                            OverwriteDecision::NoToAll => {
                                overwrite_mode = OverwriteMode::SkipExisting;
                                total_done += e.size;
                                continue;
                            }
                            OverwriteDecision::Cancel => anyhow::bail!("Cancelled by user"),
                        }
                    }
                }
            }
        }

        if let Some(parent) = dest_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        match read_archive_entry_bytes(archive_path, &e.name, opts.password.as_deref()) {
            Ok(data) => {
                std::fs::write(&dest_path, &data)?;
                if let Some(mt) = e.mtime {
                    let _ = OpenOptions::new()
                        .write(true)
                        .open(&dest_path)
                        .and_then(|f| f.set_modified(mt));
                }
                if opts.clear_archive_attr {
                    clear_archive_attr_flag(&dest_path);
                }
                if should_apply_motw(&dest_path, opts.motw_mode, &opts.motw_custom_masks) {
                    apply_motw(&dest_path, archive_path, opts.motw_zone_only);
                }
                extracted += 1;
            }
            Err(err) => {
                if opts.keep_broken {
                    progress.on_warning(&format!("Error in {} (keep_broken): {err}", e.name));
                } else {
                    return Err(err);
                }
            }
        }

        total_done += e.size;
        progress.on_progress(&OperationProgress {
            current_file: e.name.clone(),
            phase: "Extracting".into(),
            file_done: e.size,
            file_total: e.size,
            total_done,
            total_bytes,
            packed_done: e.packed_size,
            elapsed: start_time.elapsed(),
            errors: 0,
        });
    }

    match opts.delete_archive_after {
        DeleteArchiveAfter::Never | DeleteArchiveAfter::Ask => {}
        DeleteArchiveAfter::Always => {
            let _ = std::fs::remove_file(archive_path);
        }
        DeleteArchiveAfter::RecycleBin => {
            let _ = move_to_recycle_bin(archive_path);
        }
    }

    Ok(extracted)
}

fn auto_rename_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str());
    for i in 1..10000usize {
        let candidate = match ext {
            Some(ex) => parent.join(format!("{stem} ({i}).{ex}")),
            None => parent.join(format!("{stem} ({i})")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}

pub fn test_archive(
    archive_path: &Path,
    password: Option<&str>,
    ctrl: &OperationControl,
    progress: &dyn ProgressSink,
) -> anyhow::Result<(usize, usize)> {
    let info = inspect_archive(archive_path, password)?;
    let start = Instant::now();
    let mut tested = 0usize;
    let mut errors = 0usize;
    let mut done_bytes = 0u64;

    for e in &info.entries {
        if !ctrl.wait_if_paused() {
            anyhow::bail!("Cancelled");
        }
        if e.is_dir {
            continue;
        }
        progress.on_progress(&OperationProgress {
            current_file: e.name.clone(),
            phase: "Testing".into(),
            file_done: 0,
            file_total: e.size,
            total_done: done_bytes,
            total_bytes: info.total_size,
            packed_done: 0,
            elapsed: start.elapsed(),
            errors,
        });
        match read_archive_entry_bytes(archive_path, &e.name, password) {
            Ok(data) => {
                if let Some(expected_crc) = e.crc32 {
                    if !e.is_encrypted && crc32fast::hash(&data) != expected_crc {
                        errors += 1;
                        progress.on_warning(&format!("CRC mismatch in {}", e.name));
                    }
                }
                tested += 1;
            }
            Err(err) => {
                errors += 1;
                progress.on_warning(&format!("Test error in {}: {err}", e.name));
            }
        }
        done_bytes += e.size;
    }

    if errors > 0 {
        anyhow::bail!("Archive test completed with {errors} error(s)");
    }
    Ok((tested, errors))
}

struct CollectedInput {
    disk_path: PathBuf,
    archive_name: String,
    is_dir: bool,
    mtime: Option<SystemTime>,
    ctime: Option<SystemTime>,
    atime: Option<SystemTime>,
    attributes: u32,
}

fn collect_inputs(
    sources: &[PathBuf],
    base_dir: Option<&Path>,
    opts: &CreateOptions,
) -> anyhow::Result<Vec<CollectedInput>> {
    let inc: Option<GlobSet> = if opts.include_masks.trim().is_empty() {
        None
    } else {
        Some(build_mask_set(&opts.include_masks))
    };
    let exc: Option<GlobSet> = if opts.exclude_masks.trim().is_empty() {
        None
    } else {
        Some(build_mask_set(&opts.exclude_masks))
    };

    let mut out = Vec::new();
    for src in sources {
        if !src.exists() {
            continue;
        }
        let default_base = src.parent().unwrap_or_else(|| Path::new("."));
        let eff_base = base_dir.unwrap_or(default_base);

        if src.is_file() {
            let rel = compute_archive_path(src, eff_base, opts.path_mode);
            if matches_filters(&rel, inc.as_ref(), exc.as_ref())
                && (!opts.archive_attr_only || is_archive_attr_set(src))
            {
                let md = std::fs::metadata(src)?;
                out.push(CollectedInput {
                    disk_path: src.clone(),
                    archive_name: rel,
                    is_dir: false,
                    mtime: md.modified().ok(),
                    ctime: md.created().ok(),
                    atime: md.accessed().ok(),
                    attributes: 0x20,
                });
            }
        } else if src.is_dir() {
            for ent in WalkDir::new(src).into_iter().filter_map(|r| r.ok()) {
                let p = ent.path();
                if p == eff_base {
                    continue;
                }
                let rel = compute_archive_path(p, eff_base, opts.path_mode);
                if rel.is_empty() {
                    continue;
                }
                if ent.file_type().is_dir() {
                    if opts.path_mode != PathMode::None {
                        out.push(CollectedInput {
                            disk_path: p.to_path_buf(),
                            archive_name: rel,
                            is_dir: true,
                            mtime: ent.metadata().ok().and_then(|m| m.modified().ok()),
                            ctime: None,
                            atime: None,
                            attributes: 0x10,
                        });
                    }
                } else if matches_filters(&rel, inc.as_ref(), exc.as_ref())
                    && (!opts.archive_attr_only || is_archive_attr_set(p))
                {
                    let md = ent.metadata()?;
                    out.push(CollectedInput {
                        disk_path: p.to_path_buf(),
                        archive_name: rel,
                        is_dir: false,
                        mtime: md.modified().ok(),
                        ctime: md.created().ok(),
                        atime: md.accessed().ok(),
                        attributes: 0x20,
                    });
                }
            }
        }
    }

    if opts.solid {
        let lst = load_rarfiles_order(opts.rarfiles_lst_path.as_deref());
        if !lst.is_empty() {
            out.sort_by_key(|c| (c.is_dir, rarfiles_rank(&c.archive_name, &lst), c.archive_name.clone()));
        }
    }

    Ok(out)
}

fn matches_filters(rel: &str, inc: Option<&GlobSet>, exc: Option<&GlobSet>) -> bool {
    let lower = rel.replace('\\', "/").to_ascii_lowercase();
    if let Some(ex) = exc {
        if ex.is_match(&lower) {
            return false;
        }
    }
    if let Some(in_set) = inc {
        return in_set.is_match(&lower);
    }
    true
}

fn compute_archive_path(path: &Path, base: &Path, mode: PathMode) -> String {
    match mode {
        PathMode::None => path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string(),
        PathMode::Relative => path
            .strip_prefix(base)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_string(),
        PathMode::Full => {
            let s = path.to_string_lossy().replace('\\', "/");
            if s.len() >= 3 && s.as_bytes()[1] == b':' {
                s[3..].trim_start_matches('/').to_string()
            } else {
                s.trim_start_matches('/').to_string()
            }
        }
        PathMode::FullWithDrive => path
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_string(),
    }
}

pub fn create_or_update_archive(
    dest_archive: &Path,
    sources: &[PathBuf],
    base_dir: Option<&Path>,
    opts: &CreateOptions,
    ctrl: &OperationControl,
    progress: &dyn ProgressSink,
) -> anyhow::Result<Vec<PathBuf>> {
    if opts.separate_archives && sources.len() > 1 {
        let mut created = Vec::new();
        let parent = dest_archive.parent().unwrap_or_else(|| Path::new("."));
        let ext = opts.format.extension();
        for src in sources {
            let stem = if opts.double_extensions {
                src.file_name().and_then(|s| s.to_str()).unwrap_or("file")
            } else {
                src.file_stem().and_then(|s| s.to_str()).unwrap_or("file")
            };
            let single_dest = parent.join(format!("{stem}.{ext}"));
            let mut sub_opts = opts.clone();
            sub_opts.separate_archives = false;
            created.extend(create_or_update_archive(
                &single_dest,
                std::slice::from_ref(src),
                base_dir,
                &sub_opts,
                ctrl,
                progress,
            )?);
        }
        return Ok(created);
    }

    let final_dest = if let Some(ref mask) = opts.archive_name_mask {
        if !mask.trim().is_empty() {
            format_archive_name_mask(dest_archive, mask, opts.format.extension())
        } else {
            dest_archive.to_path_buf()
        }
    } else {
        dest_archive.to_path_buf()
    };

    let collected = collect_inputs(sources, base_dir, opts)?;
    let store_set = build_mask_set(&opts.store_without_compression_masks);
    let start = Instant::now();
    let total_bytes: u64 = collected
        .iter()
        .filter(|c| !c.is_dir)
        .filter_map(|c| std::fs::metadata(&c.disk_path).ok().map(|m| m.len()))
        .sum();
    let mut newest_mtime: Option<SystemTime> = None;
    for c in &collected {
        if let Some(mt) = c.mtime {
            if newest_mtime.is_none_or(|cur| mt > cur) {
                newest_mtime = Some(mt);
            }
        }
    }

    let sfx_prefix = if opts.create_sfx && opts.format.supports_sfx() {
        let cfg = opts.sfx_config.clone().unwrap_or_default();
        Some(build_sfx_prefix(None, &cfg)?)
    } else {
        None
    };

    let out_paths: Vec<PathBuf> = match opts.format {
        ArchiveFormat::Rar5 | ArchiveFormat::Rar4 => {
            let mut entries = Vec::with_capacity(collected.len());
            let mut done = 0u64;
            for c in &collected {
                if !ctrl.wait_if_paused() {
                    anyhow::bail!("Cancelled");
                }
                if c.is_dir {
                    let mut e = Rar5InputEntry::dir(&c.archive_name);
                    e.mtime = c.mtime;
                    entries.push(e);
                } else {
                    let data = std::fs::read(&c.disk_path)?;
                    done += data.len() as u64;
                    progress.on_progress(&OperationProgress {
                        current_file: c.archive_name.clone(),
                        phase: "Adding".into(),
                        file_done: data.len() as u64,
                        file_total: data.len() as u64,
                        total_done: done,
                        total_bytes,
                        packed_done: 0,
                        elapsed: start.elapsed(),
                        errors: 0,
                    });
                    let mut e = Rar5InputEntry::file(&c.archive_name, data);
                    e.mtime = c.mtime;
                    e.ctime = c.ctime;
                    e.atime = c.atime;
                    e.attributes = c.attributes;
                    e.store_only = store_set.is_match(&c.archive_name.to_ascii_lowercase());
                    entries.push(e);
                }
            }

            let r5_opts = Rar5WriteOptions {
                method: Rar5Method::from_u8(opts.method),
                dict_size: opts.dict_size_bytes,
                solid: opts.solid,
                password: opts.password.clone(),
                encrypt_headers: opts.encrypt_headers,
                use_blake2: opts.use_blake2,
                high_precision_time: opts.high_precision_time,
                comment: opts.comment.clone(),
                recovery_percent: opts.recovery_percent,
                recovery_volumes: opts.recovery_volumes,
                volume_size: opts.volume_size,
                lock_archive: opts.lock_archive,
                store_original_meta: opts.store_original_meta,
                sfx_stub: sfx_prefix,
            };

            let umode = match opts.update_mode {
                UpdateMode::AddAndReplace => Rar5UpdateMode::AddAndReplace,
                UpdateMode::AddAndUpdate => Rar5UpdateMode::AddAndUpdate,
                UpdateMode::FreshenOnly => Rar5UpdateMode::FreshenOnly,
                UpdateMode::Synchronize => Rar5UpdateMode::Synchronize,
            };

            if final_dest.exists() && opts.volume_size.is_none() {
                rar5_update(&final_dest, &entries, umode, &r5_opts)?;
                vec![final_dest.clone()]
            } else {
                let res = write_rar5_archive(&final_dest, &entries, &r5_opts)?;
                let mut all = res.volume_paths;
                all.extend(res.recovery_volume_paths);
                all
            }
        }
        ArchiveFormat::Zip => {
            if let Some(par) = final_dest.parent() {
                if !par.as_os_str().is_empty() {
                    std::fs::create_dir_all(par)?;
                }
            }
            let tmp_buf = Vec::new();
            let mut zw = ZipWriter::new(Cursor::new(tmp_buf));
            if let Some(ref cmt) = opts.comment {
                zw.set_comment(cmt.as_str())?;
            }

            let base_zip_method = match opts.method {
                0 => ZipMethod::Stored,
                1..=4 => ZipMethod::Deflated,
                _ => ZipMethod::Zstd,
            };

            let mut done = 0u64;
            for c in &collected {
                if !ctrl.wait_if_paused() {
                    anyhow::bail!("Cancelled");
                }
                if c.is_dir {
                    zw.add_directory(&c.archive_name, SimpleFileOptions::default())?;
                } else {
                    let data = std::fs::read(&c.disk_path)?;
                    let m = if store_set.is_match(&c.archive_name.to_ascii_lowercase()) {
                        ZipMethod::Stored
                    } else {
                        base_zip_method
                    };
                    let mut fopts = SimpleFileOptions::default().compression_method(m);
                    if let Some(ref pw) = opts.password {
                        fopts = fopts.with_aes_encryption(zip::AesMode::Aes256, pw);
                    }
                    zw.start_file(&c.archive_name, fopts)?;
                    zw.write_all(&data)?;
                    done += data.len() as u64;
                    progress.on_progress(&OperationProgress {
                        current_file: c.archive_name.clone(),
                        phase: "Adding".into(),
                        file_done: data.len() as u64,
                        file_total: data.len() as u64,
                        total_done: done,
                        total_bytes,
                        packed_done: 0,
                        elapsed: start.elapsed(),
                        errors: 0,
                    });
                }
            }
            let mut zip_bytes = zw.finish()?.into_inner();
            if let Some(ref prefix) = sfx_prefix {
                let mut combined = Vec::with_capacity(prefix.len() + zip_bytes.len());
                combined.extend_from_slice(prefix);
                combined.extend_from_slice(&zip_bytes);
                zip_bytes = combined;
            }
            std::fs::write(&final_dest, &zip_bytes)?;
            vec![final_dest.clone()]
        }
        ArchiveFormat::SevenZ => {
            if let Some(par) = final_dest.parent() {
                if !par.as_os_str().is_empty() {
                    std::fs::create_dir_all(par)?;
                }
            }
            let mut sz = SzWriter::create(&final_dest)?;
            if let Some(ref pw) = opts.password {
                sz.set_content_methods(vec![
                    EncoderConfiguration::new(EncoderMethod::LZMA2),
                    EncoderMethod::AES256_SHA256.into(),
                ]);
                let _ = pw;
            } else if opts.method == 0 {
                sz.set_content_methods(vec![EncoderConfiguration::new(EncoderMethod::COPY)]);
            } else {
                sz.set_content_methods(vec![EncoderConfiguration::new(EncoderMethod::LZMA2)]);
            }
            if let Some(ref pw) = opts.password {
                sz.set_content_methods(vec![
                    sevenz_rust2::encoder_options::AesEncoderOptions::new(SzPassword::from(pw.as_str())).into(),
                    EncoderConfiguration::new(EncoderMethod::LZMA2),
                ]);
            }
            let mut done = 0u64;
            for c in &collected {
                if !ctrl.wait_if_paused() {
                    anyhow::bail!("Cancelled");
                }
                if c.is_dir {
                    sz.push_archive_entry::<File>(SzEntry::new_directory(&c.archive_name), None)?;
                } else {
                    let f = File::open(&c.disk_path)?;
                    let len = f.metadata()?.len();
                    let ent = SzEntry::from_path(&c.disk_path, c.archive_name.clone());
                    sz.push_archive_entry(ent, Some(f))?;
                    done += len;
                    progress.on_progress(&OperationProgress {
                        current_file: c.archive_name.clone(),
                        phase: "Adding".into(),
                        file_done: len,
                        file_total: len,
                        total_done: done,
                        total_bytes,
                        packed_done: 0,
                        elapsed: start.elapsed(),
                        errors: 0,
                    });
                }
            }
            sz.finish()?;
            vec![final_dest.clone()]
        }
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarZst => {
            if let Some(par) = final_dest.parent() {
                if !par.as_os_str().is_empty() {
                    std::fs::create_dir_all(par)?;
                }
            }
            let mut tar_raw = Vec::new();
            {
                let mut builder = tar::Builder::new(&mut tar_raw);
                for c in &collected {
                    if c.is_dir {
                        let _ = builder.append_dir(&c.archive_name, &c.disk_path);
                    } else {
                        builder.append_path_with_name(&c.disk_path, &c.archive_name)?;
                    }
                }
                builder.finish()?;
            }
            let final_bytes = match opts.format {
                ArchiveFormat::Tar => tar_raw,
                ArchiveFormat::TarGz => {
                    let mut enc = GzEncoder::new(Cursor::new(tar_raw), GzCompression::default());
                    let mut out = Vec::new();
                    enc.read_to_end(&mut out)?;
                    out
                }
                ArchiveFormat::TarBz2 => {
                    let mut enc = BzEncoder::new(Cursor::new(tar_raw), BzCompression::default());
                    let mut out = Vec::new();
                    enc.read_to_end(&mut out)?;
                    out
                }
                ArchiveFormat::TarXz => {
                    let mut out = Vec::new();
                    let mut xzw = XzWriter::new(&mut out, XzOptions::with_preset(6))?;
                    xzw.write_all(&tar_raw)?;
                    xzw.finish()?;
                    out
                }
                ArchiveFormat::TarZst => {
                    let lvl = (i32::from(opts.method) * 3).clamp(1, 19);
                    zstd::stream::encode_all(Cursor::new(tar_raw), lvl)?
                }
                _ => unreachable!(),
            };
            std::fs::write(&final_dest, final_bytes)?;
            vec![final_dest.clone()]
        }
        _ => anyhow::bail!("Format {} is read/extract only", opts.format.display_name()),
    };

    if opts.set_archive_time_newest {
        if let Some(nt) = newest_mtime {
            for p in &out_paths {
                let _ = OpenOptions::new().write(true).open(p).and_then(|f| f.set_modified(nt));
            }
        }
    }

    if opts.test_after && !out_paths.is_empty() {
        test_archive(&out_paths[0], opts.password.as_deref(), ctrl, progress)?;
    }

    if opts.clear_archive_attr {
        for c in &collected {
            if !c.is_dir {
                clear_archive_attr_flag(&c.disk_path);
            }
        }
    }

    match opts.delete_sources {
        DeleteSourceMode::Keep => {}
        DeleteSourceMode::Delete => {
            for c in &collected {
                if !c.is_dir {
                    let _ = std::fs::remove_file(&c.disk_path);
                }
            }
        }
        DeleteSourceMode::RecycleBin => {
            for c in &collected {
                if !c.is_dir {
                    let _ = move_to_recycle_bin(&c.disk_path);
                }
            }
        }
        DeleteSourceMode::Wipe => {
            for c in &collected {
                if !c.is_dir {
                    let _ = secure_wipe_file(&c.disk_path);
                }
            }
        }
    }

    Ok(out_paths)
}

pub fn set_archive_comment(path: &Path, comment: Option<String>, password: Option<&str>) -> anyhow::Result<()> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown format"))?;
    match fmt {
        ArchiveFormat::Rar5 => Ok(rar5_set_comment(path, comment, password)?),
        ArchiveFormat::Zip => {
            let mut zip = ZipArchive::new(File::open(path)?)?;
            let tmp = path.with_extension("zip.tmp");
            {
                let mut zw = ZipWriter::new(File::create(&tmp)?);
                if let Some(ref c) = comment {
                    zw.set_comment(c.as_str())?;
                }
                for i in 0..zip.len() {
                    let file = zip.by_index_raw(i)?;
                    zw.raw_copy_file(file)?;
                }
                zw.finish()?;
            }
            std::fs::rename(&tmp, path)?;
            Ok(())
        }
        _ => anyhow::bail!("Comments not supported for {}", fmt.display_name()),
    }
}

pub fn lock_archive_file(path: &Path, password: Option<&str>) -> anyhow::Result<()> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown format"))?;
    match fmt {
        ArchiveFormat::Rar5 => Ok(rar5_lock(path, password)?),
        _ => anyhow::bail!("Locking is supported only for RAR5 archives"),
    }
}

pub fn protect_archive_file(path: &Path, percent: u16, password: Option<&str>) -> anyhow::Result<()> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown format"))?;
    match fmt {
        ArchiveFormat::Rar5 => Ok(add_recovery_record(path, percent, password)?),
        _ => anyhow::bail!("Recovery record is supported only for RAR5 archives"),
    }
}

pub fn delete_archive_entries(path: &Path, targets: &[String], password: Option<&str>) -> anyhow::Result<usize> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown format"))?;
    match fmt {
        ArchiveFormat::Rar5 => Ok(rar5_delete(path, targets, password)?),
        ArchiveFormat::Zip => {
            let norm_targets: Vec<String> = targets.iter().map(|t| t.replace('\\', "/").trim_end_matches('/').to_string()).collect();
            let mut zip = ZipArchive::new(File::open(path)?)?;
            let tmp = path.with_extension("zip.tmp");
            let mut removed = 0usize;
            {
                let mut zw = ZipWriter::new(File::create(&tmp)?);
                let cmt = zip.comment().to_vec();
                if !cmt.is_empty() {
                    zw.set_comment(String::from_utf8_lossy(&cmt))?;
                }
                for i in 0..zip.len() {
                    let file = zip.by_index_raw(i)?;
                    let name = file.name().map(|c| c.into_owned()).unwrap_or_default();
                    let p = name.replace('\\', "/").trim_end_matches('/').to_string();
                    let is_hit = norm_targets.iter().any(|t| {
                        p.eq_ignore_ascii_case(t)
                            || p.to_ascii_lowercase().starts_with(&format!("{}/", t.to_ascii_lowercase()))
                    });
                    if is_hit {
                        removed += 1;
                    } else {
                        zw.raw_copy_file(file)?;
                    }
                }
                zw.finish()?;
            }
            if removed > 0 {
                std::fs::rename(&tmp, path)?;
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
            Ok(removed)
        }
        _ => anyhow::bail!("Delete not supported for {}", fmt.display_name()),
    }
}

pub fn rename_archive_entry(
    path: &Path,
    old_name: &str,
    new_name: &str,
    password: Option<&str>,
) -> anyhow::Result<bool> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown format"))?;
    match fmt {
        ArchiveFormat::Rar5 => Ok(rar5_rename(path, old_name, new_name, password)?),
        ArchiveFormat::Zip => {
            let old_norm = old_name.replace('\\', "/").trim_end_matches('/').to_string();
            let new_norm = new_name.replace('\\', "/").trim_end_matches('/').to_string();
            let mut zip = ZipArchive::new(File::open(path)?)?;
            let tmp = path.with_extension("zip.tmp");
            let mut changed = false;
            {
                let mut zw = ZipWriter::new(File::create(&tmp)?);
                for i in 0..zip.len() {
                    let mut file = zip.by_index(i)?;
                    let name = file.name().map(|c| c.into_owned()).unwrap_or_default();
                    let p = name.replace('\\', "/").trim_end_matches('/').to_string();
                    let new_entry_name = if p.eq_ignore_ascii_case(&old_norm) {
                        changed = true;
                        new_norm.clone()
                    } else if p.to_ascii_lowercase().starts_with(&format!("{}/", old_norm.to_ascii_lowercase())) {
                        changed = true;
                        format!("{new_norm}{}", &p[old_norm.len()..])
                    } else {
                        name
                    };
                    if file.is_dir() {
                        zw.add_directory(new_entry_name, SimpleFileOptions::default())?;
                    } else {
                        let mut buf = Vec::new();
                        file.read_to_end(&mut buf)?;
                        zw.start_file(new_entry_name, SimpleFileOptions::default())?;
                        zw.write_all(&buf)?;
                    }
                }
                zw.finish()?;
            }
            if changed {
                std::fs::rename(&tmp, path)?;
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
            Ok(changed)
        }
        _ => anyhow::bail!("Rename not supported for {}", fmt.display_name()),
    }
}

pub fn toggle_archive_sfx(
    path: &Path,
    add_sfx: bool,
    cfg: Option<&SfxConfig>,
    password: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let fmt = detect_format(path).ok_or_else(|| anyhow::anyhow!("Unknown format"))?;
    if add_sfx {
        let out_exe = path.with_extension("exe");
        let c = cfg.cloned().unwrap_or_default();
        if fmt == ArchiveFormat::Rar5 && path == out_exe {
            let prefix = build_sfx_prefix(None, &c)?;
            rar5_set_sfx(path, Some(prefix), password)?;
            return Ok(out_exe);
        }
        convert_archive_to_sfx(path, &out_exe, &c, None)?;
        Ok(out_exe)
    } else {
        let out_arc = path.with_extension(fmt.extension());
        remove_sfx_module(path, &out_arc)?;
        Ok(out_arc)
    }
}

#[derive(Debug, Clone)]
pub struct GenericRepairReport {
    pub repaired_path: PathBuf,
    pub log: Vec<String>,
}

pub fn repair_archive(
    path: &Path,
    out_dir: &Path,
    treat_as_zip: Option<bool>,
) -> anyhow::Result<GenericRepairReport> {
    std::fs::create_dir_all(out_dir)?;
    let detected = detect_format(path);
    let is_zip = match treat_as_zip {
        Some(z) => z,
        None => matches!(detected, Some(ArchiveFormat::Zip)),
    };

    if !is_zip {
        let rep = repair_rar5_archive(path, out_dir)?;
        return Ok(GenericRepairReport {
            repaired_path: rep.repaired_path,
            log: rep.log,
        });
    }

    let raw = std::fs::read(path)?;
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("archive.zip");
    let out_path = out_dir.join(format!("rebuilt.{fname}"));
    let mut log = Vec::new();
    log.push(format!("Scanning ZIP local headers in {}", path.display()));

    let mut tmp = Vec::new();
    let mut recovered = 0usize;
    {
        let mut zw = ZipWriter::new(Cursor::new(&mut tmp));
        let mut i = 0usize;
        while i + 30 <= raw.len() {
            if &raw[i..i + 4] == b"PK\x03\x04" {
                let method = u16::from_le_bytes([raw[i + 8], raw[i + 9]]);
                let mtime = u16::from_le_bytes([raw[i + 10], raw[i + 11]]);
                let mdate = u16::from_le_bytes([raw[i + 12], raw[i + 13]]);
                let _crc = u32::from_le_bytes(raw[i + 14..i + 18].try_into().unwrap());
                let comp_sz = u32::from_le_bytes(raw[i + 18..i + 22].try_into().unwrap()) as usize;
                let uncomp_sz = u32::from_le_bytes(raw[i + 22..i + 26].try_into().unwrap()) as usize;
                let name_len = u16::from_le_bytes([raw[i + 26], raw[i + 27]]) as usize;
                let extra_len = u16::from_le_bytes([raw[i + 28], raw[i + 29]]) as usize;
                let data_start = i + 30 + name_len + extra_len;
                let data_end = data_start.saturating_add(comp_sz);

                if name_len > 0 && data_end <= raw.len() {
                    let name = String::from_utf8_lossy(&raw[i + 30..i + 30 + name_len]).to_string();
                    let payload = &raw[data_start..data_end];
                    let plain_opt: Option<Vec<u8>> = match method {
                        0 => Some(payload.to_vec()),
                        8 => {
                            let mut dec = flate2::read::DeflateDecoder::new(Cursor::new(payload));
                            let mut out = Vec::with_capacity(uncomp_sz);
                            dec.read_to_end(&mut out).ok().map(|_| out)
                        }
                        _ => None,
                    };
                    if let Some(plain) = plain_opt {
                        let _ = system_time_from_dos(mdate, mtime);
                        if name.ends_with('/') {
                            let _ = zw.add_directory(&name, SimpleFileOptions::default());
                        } else {
                            let _ = zw.start_file(&name, SimpleFileOptions::default());
                            let _ = zw.write_all(&plain);
                        }
                        recovered += 1;
                        log.push(format!("Recovered ZIP entry: {name} ({} bytes)", plain.len()));
                        i = data_end;
                        continue;
                    }
                }
            }
            i += 1;
        }
        zw.finish()?;
    }

    std::fs::write(&out_path, tmp)?;
    log.push(format!("ZIP rebuild complete: {recovered} entries -> {}", out_path.display()));
    Ok(GenericRepairReport {
        repaired_path: out_path,
        log,
    })
}

#[allow(dead_code)]
fn _lzma_opts_ref() -> LzmaOptions {
    LzmaOptions::default()
}
