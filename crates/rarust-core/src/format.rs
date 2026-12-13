use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArchiveFormat {
    Rar5,
    Rar4,
    Zip,
    SevenZ,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    TarLz,
    Gz,
    Bz2,
    Xz,
    Lzma,
    Lz,
    Zst,
    UnixZ,
    Cab,
    Lzh,
    Arj,
    Iso,
    Uue,
    Split001,
}

impl ArchiveFormat {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Rar5 => "RAR5",
            Self::Rar4 => "RAR4",
            Self::Zip => "ZIP",
            Self::SevenZ => "7Z",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarBz2 => "TAR.BZ2",
            Self::TarXz => "TAR.XZ",
            Self::TarZst => "TAR.ZST",
            Self::TarLz => "TAR.LZ",
            Self::Gz => "GZ",
            Self::Bz2 => "BZ2",
            Self::Xz => "XZ",
            Self::Lzma => "LZMA",
            Self::Lz => "LZ",
            Self::Zst => "ZST",
            Self::UnixZ => "Z",
            Self::Cab => "CAB",
            Self::Lzh => "LZH",
            Self::Arj => "ARJ",
            Self::Iso => "ISO",
            Self::Uue => "UUE",
            Self::Split001 => "001",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Rar5 | Self::Rar4 => "rar",
            Self::Zip => "zip",
            Self::SevenZ => "7z",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarBz2 => "tar.bz2",
            Self::TarXz => "tar.xz",
            Self::TarZst => "tar.zst",
            Self::TarLz => "tar.lz",
            Self::Gz => "gz",
            Self::Bz2 => "bz2",
            Self::Xz => "xz",
            Self::Lzma => "lzma",
            Self::Lz => "lz",
            Self::Zst => "zst",
            Self::UnixZ => "z",
            Self::Cab => "cab",
            Self::Lzh => "lzh",
            Self::Arj => "arj",
            Self::Iso => "iso",
            Self::Uue => "uue",
            Self::Split001 => "001",
        }
    }

    pub fn can_create(self) -> bool {
        matches!(
            self,
            Self::Rar5
                | Self::Zip
                | Self::SevenZ
                | Self::Tar
                | Self::TarGz
                | Self::TarBz2
                | Self::TarXz
                | Self::TarZst
        )
    }

    pub fn can_modify(self) -> bool {
        matches!(self, Self::Rar5 | Self::Zip | Self::SevenZ)
    }

    pub fn supports_encryption(self) -> bool {
        matches!(self, Self::Rar5 | Self::Rar4 | Self::Zip | Self::SevenZ)
    }

    pub fn supports_comment(self) -> bool {
        matches!(self, Self::Rar5 | Self::Zip)
    }

    pub fn supports_solid(self) -> bool {
        matches!(self, Self::Rar5 | Self::SevenZ)
    }

    pub fn supports_recovery(self) -> bool {
        matches!(self, Self::Rar5)
    }

    pub fn supports_sfx(self) -> bool {
        matches!(self, Self::Rar5 | Self::Zip)
    }

    pub fn creatable_formats() -> &'static [ArchiveFormat] {
        &[
            Self::Rar5,
            Self::Zip,
            Self::SevenZ,
            Self::Tar,
            Self::TarGz,
            Self::TarBz2,
            Self::TarXz,
            Self::TarZst,
        ]
    }
}

pub fn is_known_archive_extension(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    const EXTS: &[&str] = &[
        ".rar", ".zip", ".zipx", ".jar", ".7z", ".tar", ".tgz", ".tar.gz", ".tbz", ".tbz2",
        ".tar.bz2", ".txz", ".tar.xz", ".tzst", ".tar.zst", ".tar.lz", ".gz", ".bz2", ".xz",
        ".lzma", ".lz", ".zst", ".z", ".cab", ".lzh", ".lha", ".arj", ".iso", ".uue", ".uu",
        ".001",
    ];
    EXTS.iter().any(|e| lower.ends_with(e))
}

pub fn detect_format(path: &Path) -> Option<ArchiveFormat> {
    let lower = path.to_string_lossy().to_ascii_lowercase();

    if lower.ends_with(".001") {
        return Some(ArchiveFormat::Split001);
    }

    if let Ok(mut f) = File::open(path) {
        let mut head = [0u8; 64];
        let n = f.read(&mut head).unwrap_or(0);
        let h = &head[..n];

        if h.len() >= 8 && h[..8] == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00] {
            return Some(ArchiveFormat::Rar5);
        }
        if h.len() >= 7 && h[..7] == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x00] {
            return Some(ArchiveFormat::Rar4);
        }
        if h.len() >= 6 && h[..6] == [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C] {
            return Some(ArchiveFormat::SevenZ);
        }
        if h.len() >= 4
            && (h[..4] == [0x50, 0x4B, 0x03, 0x04]
                || h[..4] == [0x50, 0x4B, 0x05, 0x06]
                || h[..4] == [0x50, 0x4B, 0x01, 0x02])
        {
            return Some(ArchiveFormat::Zip);
        }
        if h.len() >= 4 && &h[..4] == b"MSCF" {
            return Some(ArchiveFormat::Cab);
        }
        if h.len() >= 2 && h[0] == 0x60 && h[1] == 0xEA {
            return Some(ArchiveFormat::Arj);
        }
        if h.len() >= 4 && &h[..4] == b"LZIP" {
            if lower.ends_with(".tar.lz") || lower.ends_with(".tlz") {
                return Some(ArchiveFormat::TarLz);
            }
            return Some(ArchiveFormat::Lz);
        }
        if h.len() >= 6 && h[..6] == [0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00] {
            if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
                return Some(ArchiveFormat::TarXz);
            }
            return Some(ArchiveFormat::Xz);
        }
        if h.len() >= 4 && h[..4] == [0x28, 0xB5, 0x2F, 0xFD] {
            if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
                return Some(ArchiveFormat::TarZst);
            }
            return Some(ArchiveFormat::Zst);
        }
        if h.len() >= 3 && &h[..3] == b"BZh" {
            if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") || lower.ends_with(".tbz") {
                return Some(ArchiveFormat::TarBz2);
            }
            return Some(ArchiveFormat::Bz2);
        }
        if h.len() >= 2 && h[0] == 0x1F && h[1] == 0x8B {
            if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
                return Some(ArchiveFormat::TarGz);
            }
            return Some(ArchiveFormat::Gz);
        }
        if h.len() >= 2 && h[0] == 0x1F && h[1] == 0x9D {
            return Some(ArchiveFormat::UnixZ);
        }
        if h.len() >= 7 && &h[2..5] == b"-lh" {
            return Some(ArchiveFormat::Lzh);
        }

        if f.seek(SeekFrom::Start(0x8001)).is_ok() {
            let mut cd = [0u8; 5];
            if f.read_exact(&mut cd).is_ok() && &cd == b"CD001" {
                return Some(ArchiveFormat::Iso);
            }
        }

        if f.seek(SeekFrom::Start(257)).is_ok() {
            let mut ustar = [0u8; 5];
            if f.read_exact(&mut ustar).is_ok() && &ustar == b"ustar" {
                return Some(ArchiveFormat::Tar);
            }
        }

        if is_executable_header(h) {
            if let Some(fmt) = detect_sfx_payload_format(&mut f) {
                return Some(fmt);
            }
        }
    }

    if lower.ends_with(".rar") {
        Some(ArchiveFormat::Rar5)
    } else if lower.ends_with(".zip") || lower.ends_with(".zipx") || lower.ends_with(".jar") {
        Some(ArchiveFormat::Zip)
    } else if lower.ends_with(".7z") {
        Some(ArchiveFormat::SevenZ)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(ArchiveFormat::TarGz)
    } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") || lower.ends_with(".tbz") {
        Some(ArchiveFormat::TarBz2)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Some(ArchiveFormat::TarXz)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        Some(ArchiveFormat::TarZst)
    } else if lower.ends_with(".tar.lz") {
        Some(ArchiveFormat::TarLz)
    } else if lower.ends_with(".tar") {
        Some(ArchiveFormat::Tar)
    } else if lower.ends_with(".gz") {
        Some(ArchiveFormat::Gz)
    } else if lower.ends_with(".bz2") {
        Some(ArchiveFormat::Bz2)
    } else if lower.ends_with(".xz") {
        Some(ArchiveFormat::Xz)
    } else if lower.ends_with(".lzma") {
        Some(ArchiveFormat::Lzma)
    } else if lower.ends_with(".lz") {
        Some(ArchiveFormat::Lz)
    } else if lower.ends_with(".zst") {
        Some(ArchiveFormat::Zst)
    } else if lower.ends_with(".z") {
        Some(ArchiveFormat::UnixZ)
    } else if lower.ends_with(".cab") {
        Some(ArchiveFormat::Cab)
    } else if lower.ends_with(".lzh") || lower.ends_with(".lha") {
        Some(ArchiveFormat::Lzh)
    } else if lower.ends_with(".arj") {
        Some(ArchiveFormat::Arj)
    } else if lower.ends_with(".iso") {
        Some(ArchiveFormat::Iso)
    } else if lower.ends_with(".uue") || lower.ends_with(".uu") {
        Some(ArchiveFormat::Uue)
    } else {
        None
    }
}

fn is_executable_header(h: &[u8]) -> bool {
    (h.len() >= 2 && &h[..2] == b"MZ")
        || (h.len() >= 4 && &h[..4] == b"\x7FELF")
        || (h.len() >= 4
            && matches!(
                &h[..4],
                b"\xFE\xED\xFA\xCE"
                    | b"\xCE\xFA\xED\xFE"
                    | b"\xFE\xED\xFA\xCF"
                    | b"\xCF\xFA\xED\xFE"
                    | b"\xCA\xFE\xBA\xBE"
            ))
}

pub fn detect_sfx_payload_format(f: &mut File) -> Option<ArchiveFormat> {
    if f.seek(SeekFrom::Start(0)).is_err() {
        return None;
    }
    let mut buf = Vec::new();
    let mut chunk = [0u8; 65536];
    let mut read_total = 0usize;
    while read_total < 64 * 1024 * 1024 {
        let n = f.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        read_total += n;
    }
    if let Some(pos) = buf.windows(8).rposition(|w| w == b"RRSFX01\0") {
        if pos + 12 <= buf.len() {
            let cfg_len = u32::from_le_bytes(buf[pos + 8..pos + 12].try_into().ok()?) as usize;
            let payload_start = pos + 12 + cfg_len;
            if payload_start + 8 <= buf.len()
                && buf[payload_start..payload_start + 8]
                    == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00]
            {
                return Some(ArchiveFormat::Rar5);
            }
            if payload_start + 7 <= buf.len()
                && buf[payload_start..payload_start + 7]
                    == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x00]
            {
                return Some(ArchiveFormat::Rar4);
            }
            if payload_start + 4 <= buf.len()
                && &buf[payload_start..payload_start + 4] == b"PK\x03\x04"
            {
                return Some(ArchiveFormat::Zip);
            }
        }
    }
    if buf
        .windows(8)
        .any(|w| w == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00])
    {
        return Some(ArchiveFormat::Rar5);
    }
    if buf
        .windows(7)
        .any(|w| w == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x00])
    {
        return Some(ArchiveFormat::Rar4);
    }
    if let Ok(len) = f.seek(SeekFrom::End(0)) {
        let tail_start = len.saturating_sub(65557);
        if f.seek(SeekFrom::Start(tail_start)).is_ok() {
            let mut tail = Vec::new();
            if f.read_to_end(&mut tail).is_ok() && tail.windows(4).any(|w| w == b"PK\x05\x06") {
                return Some(ArchiveFormat::Zip);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn detect_format_handles_elf_and_pe_sfx_headers() {
        let dir = tempfile::tempdir().unwrap();
        let elf_rar = dir.path().join("linux_sfx_rar");
        let mut f = File::create(&elf_rar).unwrap();
        f.write_all(b"\x7FELF_FAKE_STUB_BYTES").unwrap();
        f.write_all(b"RRSFX01\0").unwrap();
        f.write_all(&2u32.to_le_bytes()).unwrap();
        f.write_all(b"{}").unwrap();
        f.write_all(&[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00, 0x00])
            .unwrap();
        drop(f);
        assert_eq!(detect_format(&elf_rar), Some(ArchiveFormat::Rar5));

        let elf_zip = dir.path().join("linux_sfx_zip");
        let mut fz = File::create(&elf_zip).unwrap();
        fz.write_all(b"\x7FELF_FAKE_STUB_BYTESRar!\x1a\x07\x01\x00").unwrap();
        fz.write_all(b"RRSFX01\0").unwrap();
        fz.write_all(&2u32.to_le_bytes()).unwrap();
        fz.write_all(b"{}").unwrap();
        fz.write_all(b"PK\x03\x04_ZIP_BODY").unwrap();
        drop(fz);
        assert_eq!(detect_format(&elf_zip), Some(ArchiveFormat::Zip));

        let pe_rar = dir.path().join("win_sfx.exe");
        let mut fp = File::create(&pe_rar).unwrap();
        fp.write_all(b"MZ_FAKE_STUB_BYTES").unwrap();
        fp.write_all(b"RRSFX01\0").unwrap();
        fp.write_all(&2u32.to_le_bytes()).unwrap();
        fp.write_all(b"{}").unwrap();
        fp.write_all(&[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00])
            .unwrap();
        drop(fp);
        assert_eq!(detect_format(&pe_rar), Some(ArchiveFormat::Rar5));
    }
}
