use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use reedsolomon_rs::rar5::Rar5RsCoder;

use crate::error::{Rar5Error, Result};

const REV5_SIGN: &[u8; 8] = b"Rar!\x1aRev";

pub fn create_recovery_volumes(data_volumes: &[PathBuf], rev_count: usize) -> Result<Vec<PathBuf>> {
    if data_volumes.is_empty() || rev_count == 0 {
        return Err(Rar5Error::RecoveryFailed(
            "Need at least 1 data volume and 1 recovery volume".into(),
        ));
    }
    let data_count = data_volumes.len();
    if data_count + rev_count > 65535 {
        return Err(Rar5Error::RecoveryFailed(
            "Total volume count exceeds RAR5 limit (65535)".into(),
        ));
    }

    let mut vol_infos = Vec::with_capacity(data_count);
    let mut vol_bytes: Vec<Vec<u8>> = Vec::with_capacity(data_count);
    let mut max_len = 0usize;

    for path in data_volumes {
        let mut bytes = Vec::new();
        File::open(path)?.read_to_end(&mut bytes)?;
        let crc = crc32fast::hash(&bytes);
        max_len = max_len.max(bytes.len());
        vol_infos.push((bytes.len() as u64, crc));
        vol_bytes.push(bytes);
    }

    if !max_len.is_multiple_of(2) {
        max_len += 1;
    }
    for buf in &mut vol_bytes {
        buf.resize(max_len, 0);
    }

    let coder = Rar5RsCoder::new_encoder(data_count, rev_count)
        .ok_or_else(|| Rar5Error::RecoveryFailed("Failed to init RAR5 .rev RS encoder".into()))?;

    let mut rev_payloads: Vec<Vec<u8>> = (0..rev_count).map(|_| vec![0u8; max_len]).collect();
    let in_refs: Vec<&[u8]> = vol_bytes.iter().map(|v| v.as_slice()).collect();
    let mut out_refs: Vec<&mut [u8]> = rev_payloads.iter_mut().map(|v| v.as_mut_slice()).collect();
    coder.apply_units(&in_refs, &mut out_refs);

    let first_path = &data_volumes[0];
    let parent = first_path.parent().unwrap_or_else(|| Path::new("."));
    let base_stem = strip_part_suffix(
        first_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("archive"),
    );

    let total_width = (data_count + rev_count).to_string().len();
    let mut created = Vec::with_capacity(rev_count);

    for (r_idx, payload) in rev_payloads.iter().enumerate() {
        let rec_num = data_count + r_idx;
        let rev_crc = crc32fast::hash(payload);

        let mut body = Vec::with_capacity(11 + data_count * 12);
        body.push(1u8);
        body.extend_from_slice(&(data_count as u16).to_le_bytes());
        body.extend_from_slice(&(rev_count as u16).to_le_bytes());
        body.extend_from_slice(&(rec_num as u16).to_le_bytes());
        body.extend_from_slice(&rev_crc.to_le_bytes());
        for &(sz, crc) in &vol_infos {
            body.extend_from_slice(&sz.to_le_bytes());
            body.extend_from_slice(&crc.to_le_bytes());
        }

        let header_size = body.len() as u32;
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&header_size.to_le_bytes());
        hasher.update(&body);
        let block_crc = hasher.finalize();

        let num_str = format!("{:0width$}", r_idx + 1, width = total_width);
        let rev_name = format!("{base_stem}.part{num_str}.rev");
        let rev_path = parent.join(rev_name);

        let mut f = File::create(&rev_path)?;
        f.write_all(REV5_SIGN)?;
        f.write_all(&block_crc.to_le_bytes())?;
        f.write_all(&header_size.to_le_bytes())?;
        f.write_all(&body)?;
        f.write_all(payload)?;
        f.flush()?;
        created.push(rev_path);
    }

    Ok(created)
}

pub fn reconstruct_volumes(paths: &[PathBuf], overwrite: bool) -> Result<Vec<PathBuf>> {
    let mut opts = unrar_rs::recovery::RecoveryOptions::default();
    opts.overwrite_existing = overwrite;
    opts.verify_restored = true;
    let report = unrar_rs::recovery::restore_volumes_from_paths(paths, &opts)
        .map_err(|e| Rar5Error::RecoveryFailed(e.to_string()))?;
    Ok(report.restored_paths)
}

fn strip_part_suffix(stem: &str) -> &str {
    if let Some(idx) = stem.rfind(".part") {
        let suffix = &stem[idx + 5..];
        if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
            return &stem[..idx];
        }
    }
    stem
}
