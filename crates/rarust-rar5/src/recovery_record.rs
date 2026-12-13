use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crc_turbo::CrcAlgorithm;
use reedsolomon_rs::rar5::Rar5RsCoder;

use crate::crypto::random_bytes;
use crate::error::{Rar5Error, Result};
use crate::vint::{
    RAR5_SIGNATURE, build_block, end_flags, extra_type, find_rar5_signature,
    header_flags, header_type, push_vint, read_raw_block, read_vint,
};

const RR_MAGIC: [u8; 4] = *b"{RB}";
const SLICE_SIZE: usize = 65536;
const MAX_DATA_UNITS: usize = 200;

const CRC64_POLY_REFLECTED: u64 = 0xC96C_5795_D787_0F42;

const fn make_crc64_table() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u64;
        let mut j = 0;
        while j < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ CRC64_POLY_REFLECTED;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

static CRC64_TABLE: [u64; 256] = make_crc64_table();

fn crc64_rar5_raw(data: &[u8]) -> u64 {
    let mut crc = 0u64;
    for &b in data {
        let idx = ((crc ^ (b as u64)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC64_TABLE[idx];
    }
    crc
}

pub fn build_rr_service_block(protected_bytes: &[u8], percent: u16) -> Result<Vec<u8>> {
    let pct = percent.clamp(1, 1000) as usize;
    let p = protected_bytes.len();
    if p == 0 {
        return Err(Rar5Error::RecoveryFailed("Cannot protect empty volume".into()));
    }

    let nd = p.div_ceil(1024).clamp(1, MAX_DATA_UNITS);
    let mut u = p.div_ceil(nd);
    if !u.is_multiple_of(2) {
        u += 1;
    }
    let nr = ((nd * pct) / 100).max(1).min(65535 - nd);

    let coder = Rar5RsCoder::new_encoder(nd, nr)
        .ok_or_else(|| Rar5Error::RecoveryFailed("Failed to initialize RAR5 RS encoder".into()))?;

    let slices = u.div_ceil(SLICE_SIZE);
    let header_size = 0x48 + 8 * nd;
    let row_size = slices * header_size + u;
    let record_id: [u8; 8] = random_bytes()?;

    let mut record_payload = Vec::with_capacity(nr * row_size);
    let mut parity_slice_bufs: Vec<Vec<u8>> = Vec::with_capacity(nr);

    for slice_idx in 0..slices {
        let slice_off = slice_idx * SLICE_SIZE;
        let slice_len = SLICE_SIZE.min(u - slice_off);

        let mut slice_crcs = Vec::with_capacity(nd);
        let mut unit_slices: Vec<Vec<u8>> = Vec::with_capacity(nd);

        for unit_idx in 0..nd {
            let u_start = unit_idx * u;
            let u_end = (u_start + u).min(p);
            let s_start = u_start + slice_off;
            let raw_slice = if s_start < u_end {
                let s_end = (s_start + slice_len).min(u_end);
                &protected_bytes[s_start..s_end]
            } else {
                &[]
            };
            slice_crcs.push(crc64_rar5_raw(raw_slice));

            let mut padded = vec![0u8; slice_len];
            padded[..raw_slice.len()].copy_from_slice(raw_slice);
            unit_slices.push(padded);
        }

        parity_slice_bufs.clear();
        for _ in 0..nr {
            parity_slice_bufs.push(vec![0u8; slice_len]);
        }
        let unit_refs: Vec<&[u8]> = unit_slices.iter().map(|v| v.as_slice()).collect();
        let mut out_refs: Vec<&mut [u8]> = parity_slice_bufs
            .iter_mut()
            .map(|v| v.as_mut_slice())
            .collect();
        coder.apply_units(&unit_refs, &mut out_refs);

        if record_payload.is_empty() {
            record_payload.resize(nr * row_size, 0u8);
        }
        let last_unit_len = p - (nd - 1) * u;
        let last_slice_len = (last_unit_len.wrapping_sub(slice_off)).min(SLICE_SIZE) as u32;

        for row in 0..nr {
            let chunk_off = row * row_size + slice_idx * (header_size + SLICE_SIZE);
            let chunk = &mut record_payload[chunk_off..chunk_off + header_size + slice_len];
            chunk[0..4].copy_from_slice(&RR_MAGIC);
            chunk[12..16].copy_from_slice(&((header_size + slice_len) as u32).to_le_bytes());
            chunk[16..20].copy_from_slice(&(header_size as u32).to_le_bytes());
            chunk[20..22].copy_from_slice(&[0x01, 0x01]);
            chunk[22..30].copy_from_slice(&(slice_off as u64).to_le_bytes());
            chunk[30..34].copy_from_slice(&last_slice_len.to_le_bytes());
            chunk[34..42].copy_from_slice(&(p as u64).to_le_bytes());
            chunk[42..50].copy_from_slice(&(u as u64).to_le_bytes());
            chunk[50..58].copy_from_slice(&(row_size as u64).to_le_bytes());
            chunk[58..60].copy_from_slice(&(nd as u16).to_le_bytes());
            chunk[60..62].copy_from_slice(&(nr as u16).to_le_bytes());
            chunk[62..64].copy_from_slice(&(row as u16).to_le_bytes());
            for (du, &dcrc) in slice_crcs.iter().enumerate() {
                let off = 64 + du * 8;
                chunk[off..off + 8].copy_from_slice(&dcrc.to_le_bytes());
            }
            let id_off = 64 + nd * 8;
            chunk[id_off..id_off + 8].copy_from_slice(&record_id);
            chunk[header_size..].copy_from_slice(&parity_slice_bufs[row]);

            let c_crc = crc_turbo::checksum(CrcAlgorithm::Crc64Xz, &chunk[12..]);
            chunk[4..12].copy_from_slice(&c_crc.to_le_bytes());
        }
    }

    let mut tbody = Vec::new();
    push_vint(&mut tbody, 0);
    push_vint(&mut tbody, record_payload.len() as u64);
    push_vint(&mut tbody, 0);
    push_vint(&mut tbody, 0);
    push_vint(&mut tbody, 0);
    push_vint(&mut tbody, 2);
    tbody.extend_from_slice(b"RR");

    let mut out = build_block(
        header_type::SERVICE,
        header_flags::SKIP_IF_UNKNOWN | header_flags::DATA_AREA,
        &tbody,
        &[],
        Some(record_payload.len() as u64),
    );
    out.extend_from_slice(&record_payload);
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct RepairReport {
    pub repaired_path: PathBuf,
    pub used_recovery_record: bool,
    pub sectors_recovered: usize,
    pub files_reconstructed: usize,
    pub log: Vec<String>,
}

pub fn repair_rar5_archive(archive_path: &Path, out_dir: &Path) -> Result<RepairReport> {
    let file_name = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("archive.rar");
    let rebuilt_name = format!("rebuilt.{file_name}");
    let out_path = out_dir.join(rebuilt_name);
    let mut log = Vec::new();
    log.push(format!("Detecting archive type: {}", archive_path.display()));

    std::fs::copy(archive_path, &out_path)?;

    let mut probe_f = File::open(archive_path)?;
    match unrar_rs::recovery::locate_recovery_record(&mut probe_f, None) {
        Ok(Some(layout)) => {
            log.push(format!(
                "Recovery record found (offset={}, protected={} bytes, data_units={}, parity_units={})",
                layout.record_offset,
                layout.protected_size,
                layout.data_units,
                layout.parity_units
            ));
            let mut f = OpenOptions::new().read(true).write(true).open(&out_path)?;
            match unrar_rs::recovery::repair_from_recovery_record(&mut f, None) {
                Ok(Some(rep)) => {
                    let count = rep.patches.len();
                    let damaged_units = rep.assessment.damaged_units.len();
                    for p in &rep.patches {
                        f.seek(SeekFrom::Start(p.offset))?;
                        f.write_all(&p.bytes)?;
                    }
                    f.flush()?;
                    if rep.assessment.is_repairable() && damaged_units > 0 {
                        log.push(format!(
                            "Recovered {damaged_units} damaged units across {count} patches using recovery record"
                        ));
                        return Ok(RepairReport {
                            repaired_path: out_path,
                            used_recovery_record: true,
                            sectors_recovered: count,
                            files_reconstructed: 0,
                            log,
                        });
                    } else if damaged_units == 0 {
                        log.push("Archive matches recovery record with 0 damaged units".into());
                        return Ok(RepairReport {
                            repaired_path: out_path,
                            used_recovery_record: true,
                            sectors_recovered: 0,
                            files_reconstructed: 0,
                            log,
                        });
                    } else {
                        log.push(format!(
                            "Damage ({} units) exceeds recovery record capacity; falling back to structure reconstruction",
                            rep.assessment.unrepairable_units.len()
                        ));
                    }
                }
                Ok(None) => {
                    log.push("No recovery record found during repair; falling back to structural scan".into());
                }
                Err(e) => {
                    log.push(format!("Recovery record check error: {e}; falling back to structural scan"));
                }
            }
        }
        Ok(None) => {
            log.push("Recovery record not found; scanning archive structure".into());
        }
        Err(e) => {
            log.push(format!("Recovery record probe note: {e}; scanning archive structure"));
        }
    }

    let mut src = File::open(archive_path)?;
    let sig_off = find_rar5_signature(&mut src).unwrap_or(0);
    let file_len = src.metadata()?.len();

    let mut out_buf = Vec::new();
    out_buf.extend_from_slice(&RAR5_SIGNATURE);
    let mut main_body = Vec::new();
    push_vint(&mut main_body, 0);
    out_buf.extend_from_slice(&build_block(header_type::MAIN, 0, &main_body, &[], None));

    let mut pos = sig_off + 8;
    let mut files_reconstructed = 0usize;
    let mut raw_data = Vec::new();
    src.seek(SeekFrom::Start(0))?;
    src.read_to_end(&mut raw_data)?;

    while pos + 6 < file_len {
        let mut cur = std::io::Cursor::new(&raw_data[pos as usize..]);
        match read_raw_block(&mut cur) {
            Ok(Some(blk)) => {
                let abs_data_off = pos + blk.total_header_bytes;
                let next_pos = abs_data_off.saturating_add(blk.data_area_size);
                if blk.header_type == header_type::FILE && next_pos <= file_len {
                    let block_end = abs_data_off + blk.data_area_size;
                    out_buf.extend_from_slice(&raw_data[pos as usize..block_end as usize]);
                    files_reconstructed += 1;
                    if let Ok((name, _)) = parse_file_name_from_raw(&blk) {
                        log.push(format!("Recovered file entry: {name}"));
                    }
                }
                if blk.header_type == header_type::END {
                    break;
                }
                pos = next_pos.max(pos + 1);
            }
            _ => {
                pos += 1;
            }
        }
    }

    let mut end_body = Vec::new();
    push_vint(&mut end_body, end_flags::MORE_VOLUMES * 0);
    out_buf.extend_from_slice(&build_block(header_type::END, 0, &end_body, &[], None));

    std::fs::write(&out_path, out_buf)?;
    log.push(format!(
        "Structural reconstruction complete ({files_reconstructed} file entries) -> {}",
        out_path.display()
    ));

    Ok(RepairReport {
        repaired_path: out_path,
        used_recovery_record: false,
        sectors_recovered: 0,
        files_reconstructed,
        log,
    })
}

fn parse_file_name_from_raw(blk: &crate::vint::ParsedRawBlock) -> Result<(String, usize)> {
    let slice = blk.type_specific_slice();
    let mut p = 0usize;
    let (fflags, n) = read_vint(&slice[p..])?;
    p += n;
    let (_unpacked, n) = read_vint(&slice[p..])?;
    p += n;
    let (_attrs, n) = read_vint(&slice[p..])?;
    p += n;
    if (fflags & crate::vint::file_flags::TIME_PRESENT) != 0 {
        p += 4;
    }
    if (fflags & crate::vint::file_flags::CRC32_PRESENT) != 0 {
        p += 4;
    }
    let (_comp, n) = read_vint(&slice[p..])?;
    p += n;
    let (_host, n) = read_vint(&slice[p..])?;
    p += n;
    let (name_len, n) = read_vint(&slice[p..])?;
    p += n;
    let end = p + name_len as usize;
    let name = String::from_utf8_lossy(&slice[p..end.min(slice.len())]).to_string();
    Ok((name, end))
}

#[allow(dead_code)]
fn _unused_extra_type_ref() -> u64 {
    extra_type::MAIN_LOCATOR
}
