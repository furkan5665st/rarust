use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rarust_rar5::{CompressionMethod, Rar5LzEncoder};
use walkdir::WalkDir;

use crate::format::{detect_format, is_known_archive_extension};

#[derive(Debug, Clone, Default)]
pub struct FolderStats {
    pub files: usize,
    pub folders: usize,
    pub archives: usize,
    pub total_size: u64,
    pub cluster_size: u64,
    pub real_size_on_disk: u64,
    pub slack_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CompressionPrognosis {
    pub ratio_percent: f64,
    pub estimated_packed_size: u64,
    pub estimated_duration: Duration,
}

#[cfg(windows)]
fn query_cluster_size(path: &Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy();
    let root = if let Some(rest) = s.strip_prefix("\\\\?\\") {
        rest.get(..3).unwrap_or("C:\\").to_string()
    } else {
        s.get(..3).unwrap_or("C:\\").to_string()
    };
    let wide: Vec<u16> = std::ffi::OsStr::new(&root)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut spc = 0u32;
    let mut bps = 0u32;
    let mut free_c = 0u32;
    let mut tot_c = 0u32;
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceW(
            wide.as_ptr(),
            &mut spc,
            &mut bps,
            &mut free_c,
            &mut tot_c,
        )
    };
    if ok != 0 && spc > 0 && bps > 0 {
        u64::from(spc) * u64::from(bps)
    } else {
        4096
    }
}

#[cfg(not(windows))]
fn query_cluster_size(_path: &Path) -> u64 {
    4096
}

pub fn compute_folder_stats(paths: &[PathBuf]) -> FolderStats {
    let cluster = paths
        .first()
        .map(|p| query_cluster_size(p))
        .unwrap_or(4096)
        .max(512);
    let mut stats = FolderStats {
        cluster_size: cluster,
        ..Default::default()
    };

    for root in paths {
        if root.is_file() {
            stats.files += 1;
            if is_known_archive_extension(root) || detect_format(root).is_some() {
                stats.archives += 1;
            }
            let sz = std::fs::metadata(root).map(|m| m.len()).unwrap_or(0);
            stats.total_size += sz;
            let on_disk = sz.div_ceil(cluster) * cluster;
            stats.real_size_on_disk += on_disk;
        } else if root.is_dir() {
            for ent in WalkDir::new(root).into_iter().filter_map(|r| r.ok()) {
                let p = ent.path();
                if ent.file_type().is_dir() {
                    if p != root {
                        stats.folders += 1;
                    }
                } else {
                    stats.files += 1;
                    if is_known_archive_extension(p) || detect_format(p).is_some() {
                        stats.archives += 1;
                    }
                    let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
                    stats.total_size += sz;
                    let on_disk = sz.div_ceil(cluster) * cluster;
                    stats.real_size_on_disk += on_disk;
                }
            }
        }
    }

    stats.slack_bytes = stats.real_size_on_disk.saturating_sub(stats.total_size);
    stats
}

pub fn estimate_compression_prognosis(paths: &[PathBuf], total_size: u64) -> CompressionPrognosis {
    const SAMPLE_CAP: usize = 4 * 1024 * 1024;
    let mut sample = Vec::new();

    'outer: for root in paths {
        for ent in WalkDir::new(root).into_iter().filter_map(|r| r.ok()) {
            if ent.file_type().is_file() {
                if let Ok(mut f) = std::fs::File::open(ent.path()) {
                    let take = SAMPLE_CAP.saturating_sub(sample.len()).min(512 * 1024);
                    if take == 0 {
                        break 'outer;
                    }
                    let mut buf = vec![0u8; take];
                    if let Ok(n) = std::io::Read::read(&mut f, &mut buf) {
                        sample.extend_from_slice(&buf[..n]);
                    }
                    if sample.len() >= SAMPLE_CAP {
                        break 'outer;
                    }
                }
            }
        }
    }

    if sample.is_empty() || total_size == 0 {
        return CompressionPrognosis {
            ratio_percent: 100.0,
            estimated_packed_size: total_size,
            estimated_duration: Duration::from_secs(0),
        };
    }

    let t0 = Instant::now();
    let mut enc = Rar5LzEncoder::new(CompressionMethod::Normal, 1024 * 1024);
    let packed = enc.compress_file(&sample);
    let dt = t0.elapsed().as_secs_f64().max(0.001);

    let ratio = (packed.len() as f64) / (sample.len() as f64);
    let est_packed = ((total_size as f64) * ratio) as u64;
    let speed = (sample.len() as f64) / dt;
    let est_secs = ((total_size as f64) / speed.max(1.0)).max(0.1);

    CompressionPrognosis {
        ratio_percent: ratio * 100.0,
        estimated_packed_size: est_packed,
        estimated_duration: Duration::from_secs_f64(est_secs),
    }
}
