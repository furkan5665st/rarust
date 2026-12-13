use crate::error::{Rar5Error, Result};
use std::io::{Read, Seek, SeekFrom};

pub const RAR5_SIGNATURE: [u8; 8] = [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00];

pub mod header_type {
    pub const MAIN: u64 = 1;
    pub const FILE: u64 = 2;
    pub const SERVICE: u64 = 3;
    pub const ENCRYPTION: u64 = 4;
    pub const END: u64 = 5;
}

pub mod header_flags {
    pub const EXTRA_AREA: u64 = 0x0001;
    pub const DATA_AREA: u64 = 0x0002;
    pub const SKIP_IF_UNKNOWN: u64 = 0x0004;
    pub const SPLIT_BEFORE: u64 = 0x0008;
    pub const SPLIT_AFTER: u64 = 0x0010;
    pub const CHILD: u64 = 0x0020;
    pub const INHERITED: u64 = 0x0040;
}

pub mod main_flags {
    pub const VOLUME: u64 = 0x0001;
    pub const VOLUME_NUMBER: u64 = 0x0002;
    pub const SOLID: u64 = 0x0004;
    pub const RECOVERY_RECORD: u64 = 0x0008;
    pub const LOCKED: u64 = 0x0010;
}

pub mod file_flags {
    pub const DIRECTORY: u64 = 0x0001;
    pub const TIME_PRESENT: u64 = 0x0002;
    pub const CRC32_PRESENT: u64 = 0x0004;
    pub const UNPACKED_SIZE_UNKNOWN: u64 = 0x0008;
}

pub mod extra_type {
    pub const MAIN_LOCATOR: u64 = 0x01;
    pub const MAIN_METADATA: u64 = 0x02;

    pub const FILE_ENCRYPTION: u64 = 0x01;
    pub const FILE_HASH: u64 = 0x02;
    pub const FILE_TIME: u64 = 0x03;
    pub const FILE_VERSION: u64 = 0x04;
    pub const FILE_REDIRECTION: u64 = 0x05;
    pub const FILE_UNIX_OWNER: u64 = 0x06;
    pub const FILE_SERVICE_DATA: u64 = 0x07;
}

pub mod end_flags {
    pub const MORE_VOLUMES: u64 = 0x0001;
}

pub fn encode_vint(mut val: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    loop {
        let byte = (val & 0x7F) as u8;
        val >>= 7;
        if val == 0 {
            out.push(byte);
            break;
        } else {
            out.push(byte | 0x80);
        }
    }
    out
}

pub fn push_vint(out: &mut Vec<u8>, val: u64) {
    let mut v = val;
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        } else {
            out.push(byte | 0x80);
        }
    }
}

pub fn read_vint(data: &[u8]) -> Result<(u64, usize)> {
    let mut res = 0u64;
    for i in 0..10 {
        let b = *data
            .get(i)
            .ok_or_else(|| Rar5Error::Corrupt("Unexpected EOF in vint".into()))?;
        res |= u64::from(b & 0x7F) << (i * 7);
        if b & 0x80 == 0 {
            return Ok((res, i + 1));
        }
    }
    Err(Rar5Error::Corrupt("Vint exceeds 10 bytes".into()))
}

pub fn read_vint_from<R: Read>(r: &mut R) -> Result<(u64, Vec<u8>)> {
    let mut res = 0u64;
    let mut raw = Vec::with_capacity(4);
    for i in 0..10 {
        let mut buf = [0u8; 1];
        r.read_exact(&mut buf)?;
        let b = buf[0];
        raw.push(b);
        res |= u64::from(b & 0x7F) << (i * 7);
        if b & 0x80 == 0 {
            return Ok((res, raw));
        }
    }
    Err(Rar5Error::Corrupt("Vint exceeds 10 bytes".into()))
}

pub fn build_block(
    htype: u64,
    mut common_flags: u64,
    type_body: &[u8],
    extra_area: &[u8],
    data_area_size: Option<u64>,
) -> Vec<u8> {
    if !extra_area.is_empty() {
        common_flags |= header_flags::EXTRA_AREA;
    } else {
        common_flags &= !header_flags::EXTRA_AREA;
    }
    if let Some(ds) = data_area_size {
        if ds > 0 || (common_flags & header_flags::DATA_AREA) != 0 {
            common_flags |= header_flags::DATA_AREA;
        }
    }

    let mut body = Vec::with_capacity(16 + type_body.len() + extra_area.len());
    push_vint(&mut body, htype);
    push_vint(&mut body, common_flags);
    if (common_flags & header_flags::EXTRA_AREA) != 0 {
        push_vint(&mut body, extra_area.len() as u64);
    }
    if (common_flags & header_flags::DATA_AREA) != 0 {
        push_vint(&mut body, data_area_size.unwrap_or(0));
    }
    body.extend_from_slice(type_body);
    body.extend_from_slice(extra_area);

    let size_vint = encode_vint(body.len() as u64);
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&size_vint);
    hasher.update(&body);
    let crc = hasher.finalize();

    let mut block = Vec::with_capacity(4 + size_vint.len() + body.len());
    block.extend_from_slice(&crc.to_le_bytes());
    block.extend_from_slice(&size_vint);
    block.extend_from_slice(&body);
    block
}

pub fn build_extra_record(record_type: u64, payload: &[u8]) -> Vec<u8> {
    let type_vint = encode_vint(record_type);
    let total_size = type_vint.len() + payload.len();
    let mut out = encode_vint(total_size as u64);
    out.extend_from_slice(&type_vint);
    out.extend_from_slice(payload);
    out
}

#[derive(Debug, Clone)]
pub struct ParsedRawBlock {
    pub offset: u64,
    pub total_header_bytes: u64,
    pub crc32: u32,
    pub header_type: u64,
    pub common_flags: u64,
    pub extra_area_size: u64,
    pub data_area_size: u64,
    pub body: Vec<u8>,
    pub type_specific_offset: usize,
    pub data_offset: u64,
}

impl ParsedRawBlock {
    pub fn type_specific_slice(&self) -> &[u8] {
        let end = self.body.len().saturating_sub(self.extra_area_size as usize);
        &self.body[self.type_specific_offset..end]
    }

    pub fn extra_area_slice(&self) -> &[u8] {
        let start = self.body.len().saturating_sub(self.extra_area_size as usize);
        &self.body[start..]
    }
}

pub fn read_raw_block<R: Read + Seek>(r: &mut R) -> Result<Option<ParsedRawBlock>> {
    let offset = r.stream_position()?;
    let mut crc_buf = [0u8; 4];
    match r.read_exact(&mut crc_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let crc32 = u32::from_le_bytes(crc_buf);
    let (header_size, size_raw) = read_vint_from(r)?;
    if header_size == 0 || header_size > 2 * 1024 * 1024 {
        return Err(Rar5Error::Corrupt(format!(
            "Invalid RAR5 header size {header_size} at offset {offset}"
        )));
    }
    let mut body = vec![0u8; header_size as usize];
    r.read_exact(&mut body)?;

    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&size_raw);
    hasher.update(&body);
    if hasher.finalize() != crc32 {
        return Err(Rar5Error::Corrupt(format!(
            "Header CRC32 mismatch at offset {offset}"
        )));
    }

    let mut pos = 0usize;
    let (header_type, n) = read_vint(&body[pos..])?;
    pos += n;
    let (common_flags, n) = read_vint(&body[pos..])?;
    pos += n;
    let extra_area_size = if (common_flags & header_flags::EXTRA_AREA) != 0 {
        let (sz, n) = read_vint(&body[pos..])?;
        pos += n;
        sz
    } else {
        0
    };
    let data_area_size = if (common_flags & header_flags::DATA_AREA) != 0 {
        let (sz, n) = read_vint(&body[pos..])?;
        pos += n;
        sz
    } else {
        0
    };

    let data_offset = r.stream_position()?;
    let total_header_bytes = data_offset - offset;

    Ok(Some(ParsedRawBlock {
        offset,
        total_header_bytes,
        crc32,
        header_type,
        common_flags,
        extra_area_size,
        data_area_size,
        body,
        type_specific_offset: pos,
        data_offset,
    }))
}

pub fn find_rar5_signature<R: Read + Seek>(r: &mut R) -> Result<u64> {
    r.seek(SeekFrom::Start(0))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 65536];
    let mut total_read = 0usize;
    while total_read < 4 * 1024 * 1024 {
        let n = r.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        total_read += n;
        if let Some(pos) = buf.windows(8).position(|w| w == RAR5_SIGNATURE) {
            return Ok(pos as u64);
        }
    }
    Err(Rar5Error::Corrupt("RAR5 signature not found".into()))
}
