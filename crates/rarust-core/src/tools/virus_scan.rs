use std::path::{Path, PathBuf};
use std::process::Command;

use crate::archive::{ExtractOptions, NoopProgress, OperationControl, OverwriteMode};
use crate::formats_io::extract_archive;
use crate::security::secure_wipe_file;

#[derive(Debug, Clone)]
pub struct DetectedScanner {
    pub name: String,
    pub exe_path: PathBuf,
    pub default_params: String,
}

pub fn detect_installed_scanners() -> Vec<DetectedScanner> {
    let mut found = Vec::new();
    #[cfg(windows)]
    {
        let candidates = [
            (
                "Windows Defender (MpCmdRun)",
                r"C:\Program Files\Windows Defender\MpCmdRun.exe",
                "-Scan -ScanType 3 -File \"%f\"",
            ),
            (
                "Windows Defender (Platform)",
                r"C:\ProgramData\Microsoft\Windows Defender\Platform",
                "-Scan -ScanType 3 -File \"%f\"",
            ),
            ("ClamAV (clamscan)", r"C:\Program Files\ClamAV\clamscan.exe", "-r \"%f\""),
            ("ESET (ecls)", r"C:\Program Files\ESET\ESET Security\ecls.exe", "\"%f\""),
            ("Kaspersky (avp)", r"C:\Program Files (x86)\Kaspersky Lab\Kaspersky Internet Security\avp.com", "SCAN \"%f\""),
        ];

        for (name, path_str, params) in candidates {
            let p = PathBuf::from(path_str);
            if p.is_file() {
                found.push(DetectedScanner {
                    name: name.to_string(),
                    exe_path: p,
                    default_params: params.to_string(),
                });
            } else if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    let mut subdirs: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|x| x.path())).collect();
                    subdirs.sort();
                    if let Some(latest) = subdirs.last() {
                        let mp = latest.join("MpCmdRun.exe");
                        if mp.is_file() {
                            found.push(DetectedScanner {
                                name: name.to_string(),
                                exe_path: mp,
                                default_params: params.to_string(),
                            });
                        }
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let candidates: &[(&str, &[&str], &str)] = &[
            (
                "ClamAV (clamdscan)",
                &["/usr/bin/clamdscan", "/usr/local/bin/clamdscan"],
                "--fdpass --multiscan \"%f\"",
            ),
            (
                "ClamAV (clamscan)",
                &["/usr/bin/clamscan", "/usr/local/bin/clamscan"],
                "-r \"%f\"",
            ),
            (
                "Sophos (savscan)",
                &["/usr/local/bin/savscan", "/opt/sophos-av/bin/savscan"],
                "-all \"%f\"",
            ),
            (
                "ESET (esets_scan)",
                &["/opt/eset/esets/sbin/esets_scan", "/usr/bin/esets_scan"],
                "\"%f\"",
            ),
            (
                "Bitdefender (bdscan)",
                &["/usr/bin/bdscan", "/opt/BitDefender-scanner/bin/bdscan"],
                "\"%f\"",
            ),
        ];

        for (name, paths, params) in candidates {
            let mut matched: Option<PathBuf> = paths.iter().map(PathBuf::from).find(|p| p.is_file());
            if matched.is_none() {
                if let Some(bin_name) = paths.first().and_then(|s| Path::new(s).file_name()).and_then(|s| s.to_str()) {
                    matched = find_in_path(bin_name);
                }
            }
            if let Some(p) = matched {
                found.push(DetectedScanner {
                    name: (*name).to_string(),
                    exe_path: p,
                    default_params: (*params).to_string(),
                });
            }
        }
    }
    found
}

#[cfg(not(windows))]
fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct VirusScanResult {
    pub clean: bool,
    pub exit_code: i32,
    pub output: String,
}

pub fn scan_archive_for_viruses(
    archive_path: &Path,
    scanner_exe: &Path,
    params_template: &str,
    password: Option<&str>,
) -> anyhow::Result<VirusScanResult> {
    let tmp = tempfile::tempdir()?;
    let ext_opts = ExtractOptions {
        dest_dir: tmp.path().to_path_buf(),
        overwrite_mode: OverwriteMode::OverwriteAll,
        password: password.map(|s| s.to_string()),
        ..Default::default()
    };
    extract_archive(archive_path, &ext_opts, &OperationControl::new(), &NoopProgress)?;

    let folder_str = tmp.path().to_string_lossy().to_string();
    let expanded = if params_template.contains("%f") {
        params_template.replace("%f", &folder_str)
    } else if params_template.trim().is_empty() {
        format!("\"{folder_str}\"")
    } else {
        format!("{params_template} \"{folder_str}\"")
    };

    let args = split_args_cmdline(&expanded);
    let out = Command::new(scanner_exe).args(&args).output()?;
    let code = out.status.code().unwrap_or(-1);
    let mut combined = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        combined.push('\n');
        combined.push_str(&err);
    }

    let _ = secure_wipe_file(tmp.path());

    Ok(VirusScanResult {
        clean: out.status.success(),
        exit_code: code,
        output: combined,
    })
}

fn split_args_cmdline(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote_char: Option<char> = None;
    for ch in s.chars() {
        match (quote_char, ch) {
            (None, '"') | (None, '\'') => quote_char = Some(ch),
            (Some(q), c) if q == c => quote_char = None,
            (None, ' ' | '\t') => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}
