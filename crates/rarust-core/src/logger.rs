use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Local;

use crate::config::app_data_dir;

pub fn log_file_path() -> PathBuf {
    app_data_dir().join("rarust.log")
}

pub fn append_log(level: &str, message: &str, max_kb: usize, enabled: bool) {
    if !enabled {
        return;
    }
    let path = log_file_path();
    if let Ok(meta) = std::fs::metadata(&path) {
        if max_kb > 0 && meta.len() > (max_kb as u64) * 1024 {
            if let Ok(txt) = std::fs::read_to_string(&path) {
                let half = txt.len() / 2;
                let cut = txt[half..].find('\n').map(|i| half + i + 1).unwrap_or(half);
                let _ = std::fs::write(&path, &txt[cut..]);
            }
        }
    }
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{ts}] [{level}] {message}");
    }
}

pub fn append_log_to(path: &Path, message: &str) {
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{ts}] {message}");
    }
}

pub fn read_log() -> String {
    let path = log_file_path();
    std::fs::read_to_string(path).unwrap_or_default()
}

pub fn clear_log() -> std::io::Result<()> {
    let path = log_file_path();
    if path.exists() {
        File::create(path)?;
    }
    Ok(())
}
