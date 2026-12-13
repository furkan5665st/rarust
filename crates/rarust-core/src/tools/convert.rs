use std::path::{Path, PathBuf};

use crate::archive::{
    CreateOptions, ExtractOptions, NoopProgress, OperationControl, OverwriteMode, ProgressSink,
};
use crate::format::{ArchiveFormat, detect_format};
use crate::formats_io::{create_or_update_archive, extract_archive, inspect_archive};

#[derive(Debug, Clone)]
pub struct ConvertOptions {
    pub archives: Vec<PathBuf>,
    pub target_format: ArchiveFormat,
    pub create_options: CreateOptions,
    pub dest_folder: Option<PathBuf>,
    pub delete_originals: bool,
    pub skip_encrypted: bool,
    pub lowest_allowed_ratio_pct: Option<u32>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ConvertStats {
    pub found: usize,
    pub converted: usize,
    pub skipped: usize,
    pub failed: usize,
    pub old_total_bytes: u64,
    pub new_total_bytes: u64,
    pub output_paths: Vec<PathBuf>,
    pub log: Vec<String>,
}

pub fn convert_archives(
    opts: &ConvertOptions,
    ctrl: &OperationControl,
    progress: &dyn ProgressSink,
) -> anyhow::Result<ConvertStats> {
    let mut stats = ConvertStats {
        found: opts.archives.len(),
        ..Default::default()
    };

    for src in &opts.archives {
        if !ctrl.wait_if_paused() {
            break;
        }
        let Some(fmt) = detect_format(src) else {
            stats.failed += 1;
            stats.log.push(format!("Skipped unknown format: {}", src.display()));
            continue;
        };
        if opts.skip_encrypted {
            if let Ok(info) = inspect_archive(src, opts.password.as_deref()) {
                if info.headers_encrypted || info.entries.iter().any(|e| e.is_encrypted) {
                    stats.skipped += 1;
                    stats.log.push(format!("Skipped encrypted: {}", src.display()));
                    continue;
                }
            }
        }

        let old_sz = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
        let staging = tempfile::tempdir()?;
        let ext_opts = ExtractOptions {
            dest_dir: staging.path().to_path_buf(),
            overwrite_mode: OverwriteMode::OverwriteAll,
            password: opts.password.clone(),
            ..Default::default()
        };
        if let Err(e) = extract_archive(src, &ext_opts, ctrl, &NoopProgress) {
            stats.failed += 1;
            stats.log.push(format!("Extract failed for {}: {e}", src.display()));
            continue;
        }

        let out_dir = opts
            .dest_folder
            .as_deref()
            .unwrap_or_else(|| src.parent().unwrap_or_else(|| Path::new(".")));
        std::fs::create_dir_all(out_dir)?;
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("converted");
        let mut dest = out_dir.join(format!("{stem}.{}", opts.target_format.extension()));
        if dest == *src && fmt == opts.target_format {
            dest = out_dir.join(format!("{stem}_converted.{}", opts.target_format.extension()));
        }

        let entries: Vec<PathBuf> = std::fs::read_dir(staging.path())?
            .filter_map(|r| r.ok().map(|e| e.path()))
            .collect();
        let mut c_opts = opts.create_options.clone();
        c_opts.format = opts.target_format;

        match create_or_update_archive(&dest, &entries, Some(staging.path()), &c_opts, ctrl, progress) {
            Ok(created) => {
                let new_sz: u64 = created
                    .iter()
                    .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
                    .sum();
                if let Some(min_pct) = opts.lowest_allowed_ratio_pct {
                    if old_sz > 0 {
                        let savings_pct = if new_sz < old_sz {
                            ((old_sz - new_sz) * 100 / old_sz) as u32
                        } else {
                            0
                        };
                        if savings_pct < min_pct {
                            for p in &created {
                                let _ = std::fs::remove_file(p);
                            }
                            stats.skipped += 1;
                            stats.log.push(format!(
                                "Skipped {} (savings {savings_pct}% < {min_pct}%)",
                                src.display()
                            ));
                            continue;
                        }
                    }
                }
                stats.converted += 1;
                stats.old_total_bytes += old_sz;
                stats.new_total_bytes += new_sz;
                stats.output_paths.extend(created.clone());
                stats.log.push(format!(
                    "Converted {} ({old_sz} B) -> {} ({new_sz} B)",
                    src.display(),
                    dest.display()
                ));
                if opts.delete_originals && dest != *src {
                    let _ = std::fs::remove_file(src);
                }
            }
            Err(e) => {
                stats.failed += 1;
                stats.log.push(format!("Pack failed for {}: {e}", src.display()));
            }
        }
    }

    Ok(stats)
}
