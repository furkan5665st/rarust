use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, bail};
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const PAYLOAD_MAGIC: &[u8; 8] = b"RRSET01\0";
pub const TRAILER_LEN: usize = 28;

#[derive(Debug, Clone)]
pub struct PayloadEntryInfo {
    pub name: String,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
}

#[derive(Debug, Clone)]
pub struct EmbeddedPayload {
    pub stub_len: u64,
    pub zip_bytes: Vec<u8>,
    pub entries: Vec<PayloadEntryInfo>,
    pub total_uncompressed: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PackSummary {
    pub file_count: usize,
    pub stub_len: u64,
    pub payload_len: u64,
    pub total_uncompressed: u64,
    pub output_len: u64,
}

pub fn sanitize_rel_path(name: &str) -> Option<PathBuf> {
    let clean = name.replace('\\', "/");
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

fn parse_trailer(trailer: &[u8; TRAILER_LEN], file_len: u64) -> Option<(u64, u64, u32)> {
    if &trailer[20..28] != PAYLOAD_MAGIC {
        return None;
    }
    let offset = u64::from_le_bytes(trailer[0..8].try_into().ok()?);
    let len = u64::from_le_bytes(trailer[8..16].try_into().ok()?);
    let crc = u32::from_le_bytes(trailer[16..20].try_into().ok()?);
    let expected_total = offset.checked_add(len)?.checked_add(TRAILER_LEN as u64)?;
    if expected_total != file_len || len == 0 {
        return None;
    }
    Some((offset, len, crc))
}

pub fn detect_stub_len(exe_path: &Path) -> anyhow::Result<u64> {
    let mut f = File::open(exe_path)
        .with_context(|| format!("Failed to open executable {}", exe_path.display()))?;
    let file_len = f.metadata()?.len();
    if file_len < TRAILER_LEN as u64 {
        return Ok(file_len);
    }
    f.seek(SeekFrom::End(-(TRAILER_LEN as i64)))?;
    let mut trailer = [0u8; TRAILER_LEN];
    f.read_exact(&mut trailer)?;
    if let Some((offset, _, _)) = parse_trailer(&trailer, file_len) {
        Ok(offset)
    } else {
        Ok(file_len)
    }
}

pub fn read_embedded_payload(exe_path: &Path) -> anyhow::Result<Option<EmbeddedPayload>> {
    let mut f = File::open(exe_path)
        .with_context(|| format!("Failed to open setup executable {}", exe_path.display()))?;
    let file_len = f.metadata()?.len();
    if file_len < TRAILER_LEN as u64 {
        return Ok(None);
    }
    f.seek(SeekFrom::End(-(TRAILER_LEN as i64)))?;
    let mut trailer = [0u8; TRAILER_LEN];
    f.read_exact(&mut trailer)?;
    let Some((offset, len, expected_crc)) = parse_trailer(&trailer, file_len) else {
        return Ok(None);
    };
    f.seek(SeekFrom::Start(offset))?;
    let mut zip_bytes = vec![0u8; len as usize];
    f.read_exact(&mut zip_bytes)?;
    let actual_crc = crc32fast::hash(&zip_bytes);
    if actual_crc != expected_crc {
        bail!(
            "Embedded setup payload checksum mismatch (expected {expected_crc:08X}, got {actual_crc:08X})"
        );
    }

    let mut archive = ZipArchive::new(Cursor::new(&zip_bytes))
        .context("Failed to parse embedded ZIP payload")?;
    let mut entries = Vec::with_capacity(archive.len());
    let mut total_uncompressed = 0u64;
    for i in 0..archive.len() {
        let item = archive.by_index(i)?;
        if item.is_dir() {
            continue;
        }
        let name = item
            .name()
            .map(|c| c.into_owned())
            .unwrap_or_default();
        let uncompressed_size = item.size();
        let compressed_size = item.compressed_size();
        total_uncompressed = total_uncompressed.saturating_add(uncompressed_size);
        entries.push(PayloadEntryInfo {
            name,
            uncompressed_size,
            compressed_size,
        });
    }

    Ok(Some(EmbeddedPayload {
        stub_len: offset,
        zip_bytes,
        entries,
        total_uncompressed,
    }))
}

pub fn pack_payload(
    staging_dir: &Path,
    stub_exe: &Path,
    output_exe: &Path,
) -> anyhow::Result<PackSummary> {
    if !staging_dir.is_dir() {
        bail!("Staging directory does not exist: {}", staging_dir.display());
    }
    if !stub_exe.is_file() {
        bail!("Stub executable does not exist: {}", stub_exe.display());
    }

    let stub_len = detect_stub_len(stub_exe)?;
    let mut stub_bytes = vec![0u8; stub_len as usize];
    {
        let mut sf = File::open(stub_exe)?;
        sf.read_exact(&mut stub_bytes)?;
    }

    let mut rel_files: Vec<(String, PathBuf)> = Vec::new();
    for entry in WalkDir::new(staging_dir).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path().to_path_buf();
        let rel = path
            .strip_prefix(staging_dir)
            .context("Failed to compute relative staging path")?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        rel_files.push((rel_str, path));
    }
    rel_files.sort_by(|a, b| a.0.cmp(&b.0));
    if rel_files.is_empty() {
        bail!("Staging directory is empty: {}", staging_dir.display());
    }

    let mut zip_buf = Vec::new();
    let mut total_uncompressed = 0u64;
    {
        let mut writer = ZipWriter::new(Cursor::new(&mut zip_buf));
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Zstd)
            .compression_level(Some(6));
        for (rel_name, full_path) in &rel_files {
            writer.start_file(rel_name, opts)?;
            let data = std::fs::read(full_path)
                .with_context(|| format!("Failed to read {}", full_path.display()))?;
            total_uncompressed = total_uncompressed.saturating_add(data.len() as u64);
            writer.write_all(&data)?;
        }
        writer.finish()?;
    }

    let crc = crc32fast::hash(&zip_buf);
    let payload_len = zip_buf.len() as u64;

    if let Some(parent) = output_exe.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = File::create(output_exe)
        .with_context(|| format!("Failed to create {}", output_exe.display()))?;
    out.write_all(&stub_bytes)?;
    out.write_all(&zip_buf)?;
    out.write_all(&stub_len.to_le_bytes())?;
    out.write_all(&payload_len.to_le_bytes())?;
    out.write_all(&crc.to_le_bytes())?;
    out.write_all(PAYLOAD_MAGIC)?;
    out.flush()?;

    Ok(PackSummary {
        file_count: rel_files.len(),
        stub_len,
        payload_len,
        total_uncompressed,
        output_len: stub_len + payload_len + TRAILER_LEN as u64,
    })
}

pub fn extract_payload_to<F>(
    payload: &EmbeddedPayload,
    dest_dir: &Path,
    mut on_progress: F,
) -> anyhow::Result<Vec<String>>
where
    F: FnMut(f32, &str),
{
    std::fs::create_dir_all(dest_dir)
        .with_context(|| format!("Cannot create directory {}", dest_dir.display()))?;
    let mut archive = ZipArchive::new(Cursor::new(&payload.zip_bytes))
        .context("Failed to open embedded payload archive")?;
    let total = archive.len().max(1);
    let mut extracted = Vec::new();

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let raw_name = entry
            .name()
            .map(|c| c.into_owned())
            .unwrap_or_default();
        let Some(rel) = sanitize_rel_path(&raw_name) else {
            continue;
        };
        let out_path = dest_dir.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            on_progress(i as f32 / total as f32, &rel_str);
            let mut out = File::create(&out_path)
                .with_context(|| format!("Failed to write {}", out_path.display()))?;
            std::io::copy(&mut entry, &mut out)?;
            out.flush()?;
            extracted.push(rel_str);
        }
    }
    on_progress(1.0, "");
    Ok(extracted)
}

pub fn extract_from_source_dir<F>(
    src_dir: &Path,
    dest_dir: &Path,
    mut on_progress: F,
) -> anyhow::Result<Vec<String>>
where
    F: FnMut(f32, &str),
{
    if !src_dir.is_dir() {
        bail!("Source directory does not exist: {}", src_dir.display());
    }
    std::fs::create_dir_all(dest_dir)?;
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in WalkDir::new(src_dir).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path().to_path_buf();
        let rel = p.strip_prefix(src_dir)?;
        files.push((rel.to_string_lossy().replace('\\', "/"), p));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let total = files.len().max(1);
    let mut extracted = Vec::new();
    for (idx, (rel_str, src_path)) in files.iter().enumerate() {
        let Some(rel) = sanitize_rel_path(rel_str) else {
            continue;
        };
        let out_path = dest_dir.join(&rel);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        on_progress(idx as f32 / total as f32, rel_str);
        std::fs::copy(src_path, &out_path)
            .with_context(|| format!("Failed to copy {} to {}", src_path.display(), out_path.display()))?;
        extracted.push(rel_str.clone());
    }
    on_progress(1.0, "");
    Ok(extracted)
}

pub fn write_clean_stub(current_exe: &Path, dest_uninstaller: &Path) -> anyhow::Result<()> {
    let stub_len = detect_stub_len(current_exe)?;
    if let Some(parent) = dest_uninstaller.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let src = File::open(current_exe)
        .with_context(|| format!("Failed to read {}", current_exe.display()))?;
    let mut dst = File::create(dest_uninstaller)
        .with_context(|| format!("Failed to create {}", dest_uninstaller.display()))?;
    let mut limited = std::io::Read::take(src, stub_len);
    std::io::copy(&mut limited, &mut dst)?;
    dst.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pack_read_extract_and_strip_stub() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let stub = tmp.path().join("stub.exe");
        let stub_data = b"MZ_FAKE_PE_STUB_CONTENT_FOR_UNIT_TEST_0123456789";
        std::fs::write(&stub, stub_data).expect("write stub");

        let staging = tmp.path().join("staging");
        std::fs::create_dir_all(&staging).expect("mkdir staging");
        std::fs::write(staging.join("RaRust.exe"), b"GUI_BIN_DATA_1234").expect("write gui");
        std::fs::write(staging.join("rarust-cli.exe"), b"CLI_BIN_DATA_5678").expect("write cli");
        std::fs::write(staging.join("rarust-sfx.exe"), b"SFX_BIN_DATA_9012").expect("write sfx");
        std::fs::write(staging.join("RarFiles.lst"), b"*.txt\n$default\n").expect("write lst");

        let out_exe = tmp.path().join("RaRust-Setup-x64.exe");
        let summary = pack_payload(&staging, &stub, &out_exe).expect("pack");
        assert_eq!(summary.file_count, 4);
        assert_eq!(summary.stub_len, stub_data.len() as u64);

        let loaded = read_embedded_payload(&out_exe)
            .expect("read")
            .expect("some payload");
        assert_eq!(loaded.entries.len(), 4);
        assert_eq!(loaded.stub_len, stub_data.len() as u64);

        let dest = tmp.path().join("installed");
        let extracted = extract_payload_to(&loaded, &dest, |_, _| {}).expect("extract");
        assert_eq!(extracted.len(), 4);
        assert_eq!(std::fs::read(dest.join("RaRust.exe")).unwrap(), b"GUI_BIN_DATA_1234");
        assert_eq!(std::fs::read(dest.join("RarFiles.lst")).unwrap(), b"*.txt\n$default\n");

        let uninst = dest.join("Uninstall.exe");
        write_clean_stub(&out_exe, &uninst).expect("write clean stub");
        assert_eq!(std::fs::read(&uninst).unwrap(), stub_data);
        assert!(read_embedded_payload(&uninst).expect("read uninst").is_none());
    }

    #[test]
    fn test_corrupt_crc_rejected() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let stub = tmp.path().join("stub.exe");
        std::fs::write(&stub, b"STUB").expect("write stub");
        let staging = tmp.path().join("staging");
        std::fs::create_dir_all(&staging).expect("mkdir");
        std::fs::write(staging.join("RarFiles.lst"), b"hello world").expect("write");

        let out_exe = tmp.path().join("setup.exe");
        pack_payload(&staging, &stub, &out_exe).expect("pack");
        let mut bytes = std::fs::read(&out_exe).expect("read");
        bytes[6] ^= 0xFF;
        std::fs::write(&out_exe, &bytes).expect("corrupt");

        assert!(read_embedded_payload(&out_exe).is_err());
    }
}
