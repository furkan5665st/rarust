use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use rarust_core::archive::{
    ArchiveInfo, CreateOptions, DeleteSourceMode, ExtractOptions, ExtractUpdateMode,
    OperationControl, OperationProgress, OverwriteDecision, OverwriteMode, PathMode,
    ProgressSink, UpdateMode, format_system_time,
};
use rarust_core::format::ArchiveFormat;
use rarust_core::formats_io::{
    create_or_update_archive, delete_archive_entries, extract_archive, inspect_archive,
    lock_archive_file, protect_archive_file, read_archive_entry_bytes, rename_archive_entry,
    repair_archive, set_archive_comment, test_archive, toggle_archive_sfx,
};
use rarust_core::logger::append_log_to;
use rarust_core::security::build_mask_set;
use rarust_core::tools::benchmark::{get_hardware_info, run_benchmark_loop};
use rarust_core::tools::convert::{ConvertOptions, convert_archives};
use rarust_core::tools::find::{FindOptions, find_files};
use rarust_core::tools::report::{ReportFormat, ReportOptions, ReportSortBy, generate_report};
use rarust_rar5::{create_recovery_volumes, reconstruct_volumes};

pub mod exit_code {
    pub const SUCCESS: i32 = 0;
    pub const WARNING: i32 = 1;
    pub const FATAL_ERROR: i32 = 2;
    pub const CRC_ERROR: i32 = 3;
    pub const LOCKED_ARCHIVE: i32 = 4;
    pub const WRITE_ERROR: i32 = 5;
    pub const OPEN_ERROR: i32 = 6;
    pub const USER_ERROR: i32 = 7;
    pub const MEMORY_ERROR: i32 = 8;
    pub const CREATE_ERROR: i32 = 9;
    pub const NO_FILES: i32 = 10;
    pub const WRONG_PASSWORD: i32 = 11;
    pub const READ_ERROR: i32 = 12;
    pub const BAD_ARCHIVE: i32 = 13;
    pub const USER_BREAK: i32 = 255;
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum OutputChannel {
    Normal,
    Stderr,
    Null,
}

#[derive(Debug, Clone)]
struct CliState {
    command: String,
    sfx_arg: Option<String>,
    rr_percent: Option<u16>,
    rv_count: usize,
    method: u8,
    dict_size: usize,
    solid: bool,
    volume_size: Option<u64>,
    password: Option<String>,
    encrypt_headers: bool,
    use_blake2: bool,
    overwrite: OverwriteMode,
    assume_yes: bool,
    recurse: bool,
    path_mode: PathMode,
    ep1_strip_base: bool,
    delete_sources: DeleteSourceMode,
    exclude_empty_dirs: bool,
    lock: bool,
    keep_broken: bool,
    test_after: bool,
    time_newest: bool,
    create_sfx: bool,
    comment_file: Option<String>,
    clear_comment: bool,
    exclude_masks: Vec<String>,
    include_masks: Vec<String>,
    archive_prefix: Option<String>,
    output_path: Option<PathBuf>,
    log_file: Option<PathBuf>,
    out_channel: OutputChannel,
    lower_case: bool,
    upper_case: bool,
    format_override: Option<ArchiveFormat>,
    disable_cfg: bool,
    high_precision_time: bool,
    archive_attr_only: bool,
    clear_archive_attr: bool,
    update_mode: UpdateMode,
    extract_update_mode: ExtractUpdateMode,
    bench_secs: u64,
    bench_threads: usize,
    bench_mt: bool,
    find_text: String,
    find_hex: bool,
    find_case: bool,
    report_fmt: ReportFormat,
    positionals: Vec<String>,
}

impl Default for CliState {
    fn default() -> Self {
        Self {
            command: String::new(),
            sfx_arg: None,
            rr_percent: None,
            rv_count: 0,
            method: 3,
            dict_size: 32 * 1024 * 1024,
            solid: false,
            volume_size: None,
            password: None,
            encrypt_headers: false,
            use_blake2: false,
            overwrite: OverwriteMode::Ask,
            assume_yes: false,
            recurse: false,
            path_mode: PathMode::Relative,
            ep1_strip_base: false,
            delete_sources: DeleteSourceMode::Keep,
            exclude_empty_dirs: false,
            lock: false,
            keep_broken: false,
            test_after: false,
            time_newest: false,
            create_sfx: false,
            comment_file: None,
            clear_comment: false,
            exclude_masks: Vec::new(),
            include_masks: Vec::new(),
            archive_prefix: None,
            output_path: None,
            log_file: None,
            out_channel: OutputChannel::Normal,
            lower_case: false,
            upper_case: false,
            format_override: None,
            disable_cfg: false,
            high_precision_time: true,
            archive_attr_only: false,
            clear_archive_attr: false,
            update_mode: UpdateMode::AddAndReplace,
            extract_update_mode: ExtractUpdateMode::ExtractAndReplace,
            bench_secs: 2,
            bench_threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4),
            bench_mt: true,
            find_text: String::new(),
            find_hex: false,
            find_case: false,
            report_fmt: ReportFormat::Utf8,
            positionals: Vec::new(),
        }
    }
}

struct CliProgress {
    out_channel: OutputChannel,
    assume_yes: bool,
    overwrite: OverwriteMode,
    log_file: Option<PathBuf>,
    warnings: std::sync::Mutex<usize>,
}

impl CliProgress {
    fn log_msg(&self, s: &str) {
        if let Some(ref lf) = self.log_file {
            append_log_to(lf, s);
        }
        match self.out_channel {
            OutputChannel::Null => {}
            OutputChannel::Stderr => eprintln!("{s}"),
            OutputChannel::Normal => println!("{s}"),
        }
    }
}

impl ProgressSink for CliProgress {
    fn on_progress(&self, _p: &OperationProgress) {}

    fn on_warning(&self, msg: &str) {
        if let Ok(mut w) = self.warnings.lock() {
            *w += 1;
        }
        self.log_msg(&format!("WARNING: {msg}"));
    }

    fn on_overwrite(
        &self,
        dest_path: &Path,
        _src_size: u64,
        _src_time: Option<std::time::SystemTime>,
    ) -> OverwriteDecision {
        match self.overwrite {
            OverwriteMode::OverwriteAll => OverwriteDecision::YesToAll,
            OverwriteMode::SkipExisting => OverwriteDecision::NoToAll,
            OverwriteMode::AutoRename => OverwriteDecision::RenameAll,
            OverwriteMode::Ask => {
                if self.assume_yes {
                    return OverwriteDecision::YesToAll;
                }
                eprint!(
                    "File {} exists. Overwrite? [Y]es / [N]o / [A]ll / Ne[v]er / [R]ename / [Q]uit: ",
                    dest_path.display()
                );
                let _ = std::io::stderr().flush();
                let mut line = String::new();
                if std::io::stdin().read_line(&mut line).is_err() {
                    return OverwriteDecision::No;
                }
                match line.trim().to_ascii_lowercase().as_str() {
                    "y" | "yes" | "" => OverwriteDecision::Yes,
                    "a" | "all" => OverwriteDecision::YesToAll,
                    "n" | "no" => OverwriteDecision::No,
                    "v" | "never" => OverwriteDecision::NoToAll,
                    "r" | "rename" => OverwriteDecision::Rename,
                    "q" | "quit" => OverwriteDecision::Cancel,
                    _ => OverwriteDecision::No,
                }
            }
        }
    }
}

fn emit(st: &CliState, msg: &str) {
    match st.out_channel {
        OutputChannel::Null => {}
        OutputChannel::Stderr => eprintln!("{msg}"),
        OutputChannel::Normal => println!("{msg}"),
    }
}

fn emit_err(st: &CliState, msg: &str) {
    if let Some(ref lf) = st.log_file {
        append_log_to(lf, &format!("ERROR: {msg}"));
    }
    if st.out_channel != OutputChannel::Null {
        eprintln!("ERROR: {msg}");
    }
}

fn parse_size_suffix(s: &str, default_mult: u64) -> Option<u64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (num_str, mult) = if let Some(n) = lower.strip_suffix("gb") {
        (n, 1024 * 1024 * 1024u64)
    } else if let Some(n) = lower.strip_suffix("mb") {
        (n, 1024 * 1024u64)
    } else if let Some(n) = lower.strip_suffix("kb") {
        (n, 1024u64)
    } else if let Some(n) = lower.strip_suffix('g') {
        (n, 1024 * 1024 * 1024u64)
    } else if let Some(n) = lower.strip_suffix('m') {
        (n, 1024 * 1024u64)
    } else if let Some(n) = lower.strip_suffix('k') {
        (n, 1024u64)
    } else if let Some(n) = lower.strip_suffix('b') {
        (n, 1u64)
    } else {
        (lower.as_str(), default_mult)
    };
    num_str.trim().parse::<u64>().ok().map(|v| v.saturating_mul(mult))
}

fn parse_format_str(s: &str) -> Option<ArchiveFormat> {
    match s.trim().to_ascii_lowercase().as_str() {
        "rar" | "rar5" => Some(ArchiveFormat::Rar5),
        "zip" => Some(ArchiveFormat::Zip),
        "7z" => Some(ArchiveFormat::SevenZ),
        "tar" => Some(ArchiveFormat::Tar),
        "tar.gz" | "tgz" | "gz" => Some(ArchiveFormat::TarGz),
        "tar.bz2" | "tbz2" | "bz2" => Some(ArchiveFormat::TarBz2),
        "tar.xz" | "txz" | "xz" => Some(ArchiveFormat::TarXz),
        "tar.zst" | "tzst" | "zst" => Some(ArchiveFormat::TarZst),
        _ => None,
    }
}

fn load_list_file(path_spec: &str) -> anyhow::Result<Vec<String>> {
    let mut lines_out = Vec::new();
    if path_spec.is_empty() {
        let stdin = std::io::stdin();
        for l in stdin.lock().lines() {
            let line = l?;
            let clean = line.split("//").next().unwrap_or("").trim();
            if !clean.is_empty() {
                lines_out.push(clean.to_string());
            }
        }
    } else {
        let raw = std::fs::read_to_string(path_spec)?;
        for line in raw.lines() {
            let clean = line.split("//").next().unwrap_or("").trim();
            if !clean.is_empty() {
                lines_out.push(clean.to_string());
            }
        }
    }
    Ok(lines_out)
}

fn load_ini_switches(command: &str) -> Vec<String> {
    let mut switches = Vec::new();
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("rarust.ini"));
            candidates.push(dir.join("rar.ini"));
        }
    }
    candidates.push(rarust_core::config::app_data_dir().join("rarust.ini"));
    for p in candidates {
        if let Ok(txt) = std::fs::read_to_string(&p) {
            for line in txt.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with(';') || t.starts_with("//") {
                    continue;
                }
                if let Some(rest) = t.strip_prefix("switches_") {
                    if let Some((cmd_part, sw_part)) = rest.split_once('=') {
                        if cmd_part.trim().eq_ignore_ascii_case(command) {
                            switches.extend(sw_part.split_whitespace().map(|s| s.to_string()));
                        }
                    }
                } else if let Some(rest) = t.strip_prefix("switches=") {
                    switches.extend(rest.split_whitespace().map(|s| s.to_string()));
                }
            }
            break;
        }
    }
    if let Ok(env_sw) = std::env::var("RARINISWITCHES") {
        switches.extend(env_sw.split_whitespace().map(|s| s.to_string()));
    }
    switches
}

fn is_switch_token(tok: &str) -> bool {
    #[cfg(windows)]
    {
        (tok.starts_with('-') || tok.starts_with('/')) && tok.len() > 1
    }
    #[cfg(not(windows))]
    {
        tok.starts_with('-') && tok.len() > 1
    }
}

fn apply_switch(st: &mut CliState, sw: &str) -> Result<(), String> {
    #[cfg(windows)]
    let body = sw.strip_prefix('-').or_else(|| sw.strip_prefix('/')).unwrap_or(sw);
    #[cfg(not(windows))]
    let body = sw.strip_prefix('-').unwrap_or(sw);
    if body == "cfg-" {
        st.disable_cfg = true;
        return Ok(());
    }
    if body == "iver" {
        println!("RaRust CLI 7.23-compat (RAR5 / ZIP / 7Z / TAR engine)");
        return Ok(());
    }
    if body == "inul" {
        st.out_channel = OutputChannel::Null;
        return Ok(());
    }
    if body == "ierr" {
        st.out_channel = OutputChannel::Stderr;
        return Ok(());
    }
    if body == "ilog" {
        st.log_file = Some(PathBuf::from("rarust.log"));
        return Ok(());
    }
    if let Some(f) = body.strip_prefix("ilog") {
        let p = if f.is_empty() { "rarust.log" } else { f };
        st.log_file = Some(PathBuf::from(p));
        return Ok(());
    }
    if body == "y" {
        st.assume_yes = true;
        return Ok(());
    }
    if body == "o+" {
        st.overwrite = OverwriteMode::OverwriteAll;
        return Ok(());
    }
    if body == "o-" {
        st.overwrite = OverwriteMode::SkipExisting;
        return Ok(());
    }
    if body == "or" {
        st.overwrite = OverwriteMode::AutoRename;
        return Ok(());
    }
    if body == "r" || body == "r+" {
        st.recurse = true;
        return Ok(());
    }
    if body == "r-" {
        st.recurse = false;
        return Ok(());
    }
    if body == "s" {
        st.solid = true;
        return Ok(());
    }
    if body == "s-" {
        st.solid = false;
        return Ok(());
    }
    if body == "ep" {
        st.path_mode = PathMode::None;
        return Ok(());
    }
    if body == "ep1" {
        st.path_mode = PathMode::Relative;
        st.ep1_strip_base = true;
        return Ok(());
    }
    if body == "ep2" {
        st.path_mode = PathMode::Full;
        return Ok(());
    }
    if body == "ep3" {
        st.path_mode = PathMode::FullWithDrive;
        return Ok(());
    }
    if body == "df" {
        st.delete_sources = DeleteSourceMode::Delete;
        return Ok(());
    }
    if body == "dr" {
        st.delete_sources = DeleteSourceMode::RecycleBin;
        return Ok(());
    }
    if body == "dw" {
        st.delete_sources = DeleteSourceMode::Wipe;
        return Ok(());
    }
    if body == "ed" {
        st.exclude_empty_dirs = true;
        return Ok(());
    }
    if body == "k" {
        st.lock = true;
        return Ok(());
    }
    if body == "kb" {
        st.keep_broken = true;
        return Ok(());
    }
    if body == "t" {
        st.test_after = true;
        return Ok(());
    }
    if body == "tl" {
        st.time_newest = true;
        return Ok(());
    }
    if body == "ao" {
        st.archive_attr_only = true;
        return Ok(());
    }
    if body == "ac" {
        st.clear_archive_attr = true;
        return Ok(());
    }
    if body == "htb" {
        st.use_blake2 = true;
        return Ok(());
    }
    if body == "htc" {
        st.use_blake2 = false;
        return Ok(());
    }
    if body == "cl" {
        st.lower_case = true;
        st.upper_case = false;
        return Ok(());
    }
    if body == "cu" {
        st.upper_case = true;
        st.lower_case = false;
        return Ok(());
    }
    if body == "u" {
        st.update_mode = UpdateMode::AddAndUpdate;
        st.extract_update_mode = ExtractUpdateMode::ExtractAndUpdate;
        return Ok(());
    }
    if body == "f" {
        st.update_mode = UpdateMode::FreshenOnly;
        st.extract_update_mode = ExtractUpdateMode::FreshenOnly;
        return Ok(());
    }
    if body == "sync" {
        st.update_mode = UpdateMode::Synchronize;
        return Ok(());
    }
    if body == "hex" {
        st.find_hex = true;
        return Ok(());
    }
    if body == "ic" || body == "matchcase" {
        st.find_case = true;
        return Ok(());
    }
    if body == "mt" {
        st.bench_mt = true;
        return Ok(());
    }
    if body == "st" {
        st.bench_mt = false;
        return Ok(());
    }
    if let Some(m) = body.strip_prefix('m') {
        if let Ok(lvl) = m.parse::<u8>() {
            if lvl <= 5 {
                st.method = lvl;
                return Ok(());
            }
        }
    }
    if let Some(d) = body.strip_prefix("md") {
        if let Some(sz) = parse_size_suffix(d, 1024 * 1024) {
            st.dict_size = (sz as usize).clamp(128 * 1024, 1024 * 1024 * 1024);
            return Ok(());
        }
    }
    if let Some(v) = body.strip_prefix('v') {
        if let Some(sz) = parse_size_suffix(v, 1024) {
            st.volume_size = Some(sz.max(64 * 1024));
            return Ok(());
        }
    }
    if let Some(hp) = body.strip_prefix("hp") {
        st.encrypt_headers = true;
        st.password = Some(if hp.is_empty() {
            prompt_password("Enter password: ")
        } else {
            hp.to_string()
        });
        return Ok(());
    }
    if let Some(p) = body.strip_prefix('p') {
        if p == "-" {
            st.password = None;
        } else {
            st.encrypt_headers = false;
            st.password = Some(if p.is_empty() {
                prompt_password("Enter password: ")
            } else {
                p.to_string()
            });
        }
        return Ok(());
    }
    if let Some(rr) = body.strip_prefix("rr") {
        let pct = if rr.is_empty() {
            3u16
        } else {
            rr.trim_end_matches('p').parse::<u16>().unwrap_or(3)
        };
        st.rr_percent = Some(pct.clamp(1, 50));
        return Ok(());
    }
    if let Some(rv) = body.strip_prefix("rv") {
        let cnt = if rv.is_empty() {
            1usize
        } else {
            rv.trim_end_matches('p').parse::<usize>().unwrap_or(1)
        };
        st.rv_count = cnt.max(1);
        return Ok(());
    }
    if body == "sfx" || body.starts_with("sfx") {
        st.create_sfx = true;
        if let Some(arg) = body.strip_prefix("sfx") {
            if !arg.is_empty() {
                st.sfx_arg = Some(arg.to_string());
            }
        }
        return Ok(());
    }
    if let Some(z) = body.strip_prefix('z') {
        if z.is_empty() {
            st.clear_comment = true;
        } else {
            st.comment_file = Some(z.to_string());
        }
        return Ok(());
    }
    if let Some(x) = body.strip_prefix('x') {
        if let Some(list_path) = x.strip_prefix('@') {
            let items = load_list_file(list_path).map_err(|e| format!("Bad exclude list: {e}"))?;
            st.exclude_masks.extend(items);
        } else if !x.is_empty() {
            st.exclude_masks.push(x.to_string());
        }
        return Ok(());
    }
    if let Some(n) = body.strip_prefix('n') {
        if let Some(list_path) = n.strip_prefix('@') {
            let items = load_list_file(list_path).map_err(|e| format!("Bad include list: {e}"))?;
            st.include_masks.extend(items);
        } else if !n.is_empty() {
            st.include_masks.push(n.to_string());
        }
        return Ok(());
    }
    if let Some(ap) = body.strip_prefix("ap") {
        st.archive_prefix = Some(ap.to_string());
        return Ok(());
    }
    if let Some(op) = body.strip_prefix("op") {
        st.output_path = Some(PathBuf::from(op));
        return Ok(());
    }
    if let Some(fmt_s) = body.strip_prefix("fmt=").or_else(|| body.strip_prefix("af")) {
        if let Some(f) = parse_format_str(fmt_s) {
            st.format_override = Some(f);
            return Ok(());
        }
        return Err(format!("Unsupported format: {fmt_s}"));
    }
    if let Some(secs_s) = body.strip_prefix("-secs=").or_else(|| body.strip_prefix("secs=")) {
        if let Ok(s) = secs_s.parse::<u64>() {
            st.bench_secs = s.max(1);
            return Ok(());
        }
    }
    if let Some(thr_s) = body.strip_prefix("-threads=").or_else(|| body.strip_prefix("threads=")) {
        if let Ok(t) = thr_s.parse::<usize>() {
            st.bench_threads = t.max(1);
            return Ok(());
        }
    }
    if let Some(text_s) = body.strip_prefix("-text=").or_else(|| body.strip_prefix("text=")) {
        st.find_text = text_s.to_string();
        return Ok(());
    }
    if let Some(rf) = body.strip_prefix("report=") {
        st.report_fmt = match rf.to_ascii_lowercase().as_str() {
            "html" => ReportFormat::Html,
            "utf8" => ReportFormat::Utf8,
            "utf16" | "utf16le" => ReportFormat::Utf16Le,
            "ansi" => ReportFormat::Ansi,
            _ => ReportFormat::Utf8,
        };
        return Ok(());
    }
    if body.starts_with("ts") {
        st.high_precision_time = !body.ends_with('-');
        return Ok(());
    }
    Err(format!("Unknown switch: {sw}"))
}

fn prompt_password(prompt: &str) -> String {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.trim_end_matches(&['\r', '\n'][..]).to_string()
}

fn map_anyhow_exit(e: &anyhow::Error) -> i32 {
    let s = format!("{e:#}").to_ascii_lowercase();
    if s.contains("locked") {
        exit_code::LOCKED_ARCHIVE
    } else if s.contains("password") || s.contains("decrypt") || s.contains("mac") {
        exit_code::WRONG_PASSWORD
    } else if s.contains("crc") || s.contains("blake2") || s.contains("checksum") {
        exit_code::CRC_ERROR
    } else if s.contains("cancel") {
        exit_code::USER_BREAK
    } else if s.contains("no such file") || s.contains("not found") || s.contains("open") {
        exit_code::OPEN_ERROR
    } else if s.contains("write") || s.contains("permission denied") {
        exit_code::WRITE_ERROR
    } else if s.contains("create") {
        exit_code::CREATE_ERROR
    } else if s.contains("corrupt") || s.contains("magic") || s.contains("truncated") {
        exit_code::BAD_ARCHIVE
    } else {
        exit_code::FATAL_ERROR
    }
}

fn expand_source_specs(specs: &[String], st: &CliState) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for spec in specs {
        let p = PathBuf::from(spec);
        if p.exists() {
            out.push(p);
        } else if spec.contains('*') || spec.contains('?') {
            let parent = p.parent().filter(|x| !x.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
            let pat = p.file_name().and_then(|s| s.to_str()).unwrap_or("*.*");
            let gs = build_mask_set(pat);
            if st.recurse {
                for ent in walkdir::WalkDir::new(parent).into_iter().filter_map(|r| r.ok()) {
                    let fname = ent.file_name().to_string_lossy();
                    if gs.is_match(fname.as_ref()) {
                        out.push(ent.into_path());
                    }
                }
            } else if let Ok(rd) = std::fs::read_dir(parent) {
                for ent in rd.filter_map(|r| r.ok()) {
                    let fname = ent.file_name().to_string_lossy().to_string();
                    if gs.is_match(&fname) {
                        out.push(ent.path());
                    }
                }
            }
        } else if let Some(ext_added) = resolve_missing_archive_ext(spec) {
            out.push(ext_added);
        }
    }
    out
}

fn resolve_missing_archive_ext(spec: &str) -> Option<PathBuf> {
    let p = PathBuf::from(spec);
    if p.exists() {
        return Some(p);
    }
    for ext in ["rar", "zip", "7z"] {
        let cand = PathBuf::from(format!("{spec}.{ext}"));
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}

fn detect_create_format(archive_path: &Path, override_fmt: Option<ArchiveFormat>) -> ArchiveFormat {
    if let Some(f) = override_fmt {
        return f;
    }
    let name = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        ArchiveFormat::TarGz
    } else if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") {
        ArchiveFormat::TarBz2
    } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        ArchiveFormat::TarXz
    } else if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
        ArchiveFormat::TarZst
    } else if name.ends_with(".tar") {
        ArchiveFormat::Tar
    } else if name.ends_with(".zip") {
        ArchiveFormat::Zip
    } else if name.ends_with(".7z") {
        ArchiveFormat::SevenZ
    } else {
        ArchiveFormat::Rar5
    }
}

fn format_list_output(st: &CliState, info: &ArchiveInfo, cmd: &str) {
    let bare = cmd == "lb" || cmd == "vb";
    let verbose = cmd.starts_with('v');
    let tech = cmd.ends_with('t');
    if !bare {
        emit(
            st,
            &format!(
                "Archive: {} ({}, {} files, {} bytes)",
                info.path.display(),
                info.format.display_name(),
                info.file_count,
                info.total_size
            ),
        );
        if let Some(ref c) = info.comment {
            emit(st, &format!("Comment:\n{c}"));
        }
        if verbose {
            emit(
                st,
                &format!(
                    "{:>12} {:>12} {:>6} {:>19} {:>10} Name",
                    "Size", "Packed", "Ratio", "Modified", "Checksum"
                ),
            );
            emit(st, &"-".repeat(80));
        }
    }

    for e in &info.entries {
        let mut display_name = e.name.clone();
        if st.lower_case {
            display_name = display_name.to_ascii_lowercase();
        } else if st.upper_case {
            display_name = display_name.to_ascii_uppercase();
        }
        if bare {
            emit(st, &display_name);
            continue;
        }
        let ratio = if e.size > 0 {
            format!("{}%", (e.packed_size * 100 / e.size).min(999))
        } else {
            "100%".into()
        };
        let dt = format_system_time(e.mtime, tech);
        let csum = e
            .blake2sp
            .as_deref()
            .map(|b| &b[..b.len().min(8)])
            .map(|s| s.to_string())
            .or_else(|| e.crc32.map(|c| format!("{c:08X}")))
            .unwrap_or_else(|| "--------".into());
        if verbose {
            let enc = if e.is_encrypted { "*" } else { " " };
            emit(
                st,
                &format!(
                    "{:>12} {:>12} {:>6} {:>19} {:>10} {enc}{display_name}",
                    e.size, e.packed_size, ratio, dt, csum
                ),
            );
            if tech {
                emit(
                    st,
                    &format!("    Method: {} | Attr: {:#010X} | Dir: {}", e.method, e.attributes, e.is_dir),
                );
            }
        } else {
            emit(st, &format!("{:>12}  {:>19}  {display_name}", e.size, dt));
        }
    }
}

pub fn print_usage() {
    println!(
        "RaRust CLI — Archive Manager (RAR5, ZIP, 7Z, TAR/GZ/BZ2/XZ/ZST)\n\
         Usage: rarust-cli <command> -<switch1> -<switchN> <archive> <@listfiles...> <files...>\n\n\
         Commands:\n\
           a        Add files to archive               c        Add archive comment\n\
           ch       Change archive parameters          cw       Write archive comment to file\n\
           d        Delete files from archive          e        Extract without paths\n\
           f        Freshen files in archive           k        Lock archive\n\
           l[t|b]   List contents [technical|bare]     v[t|b]   Verbosely list contents\n\
           m[f]     Move [files only] to archive       p        Print file to stdout\n\
           r        Repair damaged archive             rc       Reconstruct missing volumes (.rev)\n\
           rn       Rename archived files              rr[N]    Add N% data recovery record\n\
           rv[N]    Create N recovery volumes (.rev)   s[name]  Convert archive to SFX (s- removes)\n\
           t        Test archive integrity             u        Update files in archive\n\
           x        Extract files with full paths\n\
         Extended RaRust Commands:\n\
           bench    Run multithreaded compression benchmark\n\
           convert  Convert archives to -fmt=rar5|zip|7z|tar|tar.gz|tar.bz2|tar.xz|tar.zst\n\
           find     Find files or text/hex inside folders and archives\n\
           info     Print detailed archive properties\n\
           report   Generate HTML/UTF-8/UTF-16LE/ANSI report\n\n\
         Key Switches:\n\
           -m<0..5> Compression level   -md<size> Dict (128k..1g)   -s/-s- Solid archive\n\
           -v<size> Split volumes       -p[pw] Encrypt files        -hp[pw] Encrypt headers\n\
           -htb/-htc BLAKE2sp / CRC32   -o+/-o-/-or Overwrite mode   -y Assume Yes\n\
           -r/-r- Recurse subfolders    -ep/-ep1/-ep2/-ep3 Paths    -df/-dr/-dw Delete sources\n\
           -k Lock   -kb Keep broken    -t Test after   -tl Latest time   -ed Skip empty dirs\n\
           -rr[N] Recovery record       -rv[N] Recovery volumes     -sfx Build self-extracting EXE\n\
           -z[file] Comment from file   -x<mask> Exclude   -n<mask> Include   -ap<path> Path prefix\n\
           -op<dir> Output folder       -ilog[file] Log    -inul Silent  -ierr Stderr  -cfg- No INI\n"
    );
}

pub fn run_cli(args: &[String]) -> i32 {
    if args.is_empty() {
        print_usage();
        return exit_code::SUCCESS;
    }

    let mut st = CliState::default();
    let mut raw_tokens = Vec::new();
    for a in args {
        if a == "-?" || a == "-h" || a == "--help" || a == "/?" {
            print_usage();
            return exit_code::SUCCESS;
        }
        if let Some(list_path) = a.strip_prefix('@') {
            match load_list_file(list_path) {
                Ok(items) => raw_tokens.extend(items),
                Err(e) => {
                    eprintln!("Failed to read listfile {a}: {e}");
                    return exit_code::OPEN_ERROR;
                }
            }
        } else {
            raw_tokens.push(a.clone());
        }
    }

    let mut pre_cfg_disable = false;
    for t in &raw_tokens {
        if t == "-cfg-" || t == "/cfg-" {
            pre_cfg_disable = true;
        }
    }

    let mut parsed_pos = Vec::new();
    let mut stop_switches = false;
    for tok in &raw_tokens {
        if !stop_switches && tok == "--" {
            stop_switches = true;
            continue;
        }
        if !stop_switches && is_switch_token(tok) {
            if st.command.is_empty() && tok == "-iver" {
                println!("RaRust CLI 7.23-compat (RAR5 / ZIP / 7Z / TAR engine)");
                return exit_code::SUCCESS;
            }
            if let Err(err) = apply_switch(&mut st, tok) {
                eprintln!("{err}");
                return exit_code::USER_ERROR;
            }
        } else if st.command.is_empty() {
            st.command = tok.to_ascii_lowercase();
        } else {
            parsed_pos.push(tok.clone());
        }
    }

    if !pre_cfg_disable && !st.disable_cfg && !st.command.is_empty() {
        let ini_sw = load_ini_switches(&st.command);
        let mut temp = CliState::default();
        for sw in ini_sw {
            let _ = apply_switch(&mut temp, &sw);
        }
        for tok in &raw_tokens {
            if tok == "--" {
                break;
            }
            if is_switch_token(tok) {
                let _ = apply_switch(&mut temp, tok);
            }
        }
        temp.command = st.command.clone();
        st = temp;
    }
    st.positionals = parsed_pos;

    if st.command.is_empty() {
        print_usage();
        return exit_code::USER_ERROR;
    }

    let raw_cmd = st.command.clone();
    let cmd: &str = if raw_cmd.starts_with("rr") {
        let pct_str = &raw_cmd[2..];
        if !pct_str.is_empty() {
            st.rr_percent = Some(pct_str.trim_end_matches('p').parse::<u16>().unwrap_or(3).clamp(1, 50));
        }
        "rr"
    } else if raw_cmd.starts_with("rv") {
        let rv_str = &raw_cmd[2..];
        if !rv_str.is_empty() {
            st.rv_count = rv_str.trim_end_matches('p').parse::<usize>().unwrap_or(1).max(1);
        }
        "rv"
    } else if raw_cmd == "s-" {
        "s-"
    } else if raw_cmd.starts_with('s') && raw_cmd != "sync" {
        if raw_cmd.len() > 1 {
            st.sfx_arg = Some(raw_cmd[1..].to_string());
        }
        "s"
    } else {
        raw_cmd.as_str()
    };

    let ctrl = OperationControl::new();
    let prog = CliProgress {
        out_channel: st.out_channel.clone(),
        assume_yes: st.assume_yes,
        overwrite: st.overwrite,
        log_file: st.log_file.clone(),
        warnings: std::sync::Mutex::new(0),
    };

    match cmd {
        "a" | "u" | "f" | "m" | "mf" => {
            if st.positionals.len() < 2 {
                emit_err(&st, "Usage: rarust-cli a <archive> <files...>");
                return exit_code::USER_ERROR;
            }
            let archive_arg = &st.positionals[0];
            let mut archive_path = PathBuf::from(archive_arg);
            let fmt = detect_create_format(&archive_path, st.format_override);
            if archive_path.extension().is_none() {
                #[cfg(windows)]
                let sfx_ext = "exe";
                #[cfg(not(windows))]
                let sfx_ext = "sfx";
                archive_path.set_extension(if st.create_sfx { sfx_ext } else { fmt.extension() });
            }
            let sources = expand_source_specs(&st.positionals[1..], &st);
            if sources.is_empty() {
                emit_err(&st, "No files found matching input specification.");
                return exit_code::NO_FILES;
            }

            let comment = if st.clear_comment {
                None
            } else if let Some(ref cf) = st.comment_file {
                match std::fs::read_to_string(cf) {
                    Ok(txt) => Some(txt),
                    Err(e) => {
                        emit_err(&st, &format!("Cannot read comment file {cf}: {e}"));
                        return exit_code::OPEN_ERROR;
                    }
                }
            } else {
                None
            };

            let update_mode = match cmd {
                "u" => UpdateMode::AddAndUpdate,
                "f" => UpdateMode::FreshenOnly,
                _ => st.update_mode,
            };
            let delete_sources = if cmd == "m" || cmd == "mf" {
                DeleteSourceMode::Delete
            } else {
                st.delete_sources
            };

            let opts = CreateOptions {
                format: fmt,
                method: st.method,
                dict_size_bytes: st.dict_size,
                solid: st.solid,
                update_mode,
                path_mode: st.path_mode,
                password: st.password.clone(),
                encrypt_headers: st.encrypt_headers,
                use_blake2: st.use_blake2,
                recovery_percent: st.rr_percent,
                recovery_volumes: st.rv_count,
                volume_size: st.volume_size,
                lock_archive: st.lock,
                test_after: st.test_after,
                create_sfx: st.create_sfx,
                sfx_config: None,
                comment,
                delete_sources,
                exclude_masks: st.exclude_masks.join(";"),
                include_masks: st.include_masks.join(";"),
                set_archive_time_newest: st.time_newest,
                archive_attr_only: st.archive_attr_only,
                clear_archive_attr: st.clear_archive_attr,
                high_precision_time: st.high_precision_time,
                ..Default::default()
            };

            let base_dir = if st.ep1_strip_base {
                sources.first().and_then(|s| s.parent()).map(|p| p.to_path_buf())
            } else {
                None
            };

            emit(&st, &format!("Creating {} ({})...", archive_path.display(), fmt.display_name()));
            match create_or_update_archive(
                &archive_path,
                &sources,
                base_dir.as_deref(),
                &opts,
                &ctrl,
                &prog,
            ) {
                Ok(created) => {
                    for p in &created {
                        emit(&st, &format!("  Written: {}", p.display()));
                    }
                    if st.test_after && fmt != ArchiveFormat::Rar5 {
                        if let Some(first) = created.first() {
                            if let Err(e) = test_archive(first, st.password.as_deref(), &ctrl, &prog) {
                                emit_err(&st, &format!("Post-create test failed: {e}"));
                                return map_anyhow_exit(&e);
                            }
                        }
                    }
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "x" | "e" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli x|e <archive> [files...] [dest_dir]");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                emit_err(&st, &format!("Archive not found: {}", st.positionals[0]));
                return exit_code::OPEN_ERROR;
            };
            let mut selected_only = Vec::new();
            let mut dest_dir = st.output_path.clone();
            if st.positionals.len() > 1 {
                let last = &st.positionals[st.positionals.len() - 1];
                let last_p = PathBuf::from(last);
                if dest_dir.is_none() && (last.ends_with('\\') || last.ends_with('/') || last_p.is_dir() || st.positionals.len() == 2) {
                    if last.contains('*') || last.contains('?') {
                        selected_only.extend(st.positionals[1..].iter().cloned());
                    } else {
                        dest_dir = Some(last_p);
                        if st.positionals.len() > 2 {
                            selected_only.extend(st.positionals[1..st.positionals.len() - 1].iter().cloned());
                        }
                    }
                } else {
                    selected_only.extend(st.positionals[1..].iter().cloned());
                }
            }
            if let Some(ref ap) = st.archive_prefix {
                selected_only.push(format!("{ap}*"));
            }

            let opts = ExtractOptions {
                dest_dir: dest_dir.unwrap_or_else(|| PathBuf::from(".")),
                update_mode: st.extract_update_mode,
                overwrite_mode: if st.assume_yes && st.overwrite == OverwriteMode::Ask {
                    OverwriteMode::OverwriteAll
                } else {
                    st.overwrite
                },
                path_mode: if cmd == "e" { PathMode::None } else { st.path_mode },
                keep_broken: st.keep_broken,
                password: st.password.clone(),
                clear_archive_attr: st.clear_archive_attr,
                selected_only,
                ..Default::default()
            };

            match extract_archive(&arc, &opts, &ctrl, &prog) {
                Ok(n) => {
                    emit(&st, &format!("Extracted {n} item(s) to {}", opts.dest_dir.display()));
                    if *prog.warnings.lock().unwrap() > 0 {
                        exit_code::WARNING
                    } else {
                        exit_code::SUCCESS
                    }
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "t" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli t <archive...>");
                return exit_code::USER_ERROR;
            }
            let mut overall = exit_code::SUCCESS;
            for arg in &st.positionals {
                let Some(arc) = resolve_missing_archive_ext(arg) else {
                    emit_err(&st, &format!("Archive not found: {arg}"));
                    overall = exit_code::OPEN_ERROR;
                    continue;
                };
                match test_archive(&arc, st.password.as_deref(), &ctrl, &prog) {
                    Ok((tested, errs)) => {
                        emit(&st, &format!("{}: tested {tested} files, {errs} errors", arc.display()));
                        if errs > 0 {
                            overall = exit_code::CRC_ERROR;
                        }
                    }
                    Err(e) => {
                        emit_err(&st, &format!("{}: {e:#}", arc.display()));
                        overall = map_anyhow_exit(&e);
                    }
                }
            }
            overall
        }

        "l" | "lt" | "lb" | "v" | "vt" | "vb" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli l|v <archive...>");
                return exit_code::USER_ERROR;
            }
            for arg in &st.positionals {
                let Some(arc) = resolve_missing_archive_ext(arg) else {
                    emit_err(&st, &format!("Archive not found: {arg}"));
                    return exit_code::OPEN_ERROR;
                };
                match inspect_archive(&arc, st.password.as_deref()) {
                    Ok(info) => format_list_output(&st, &info, cmd),
                    Err(e) => {
                        emit_err(&st, &format!("{e:#}"));
                        return map_anyhow_exit(&e);
                    }
                }
            }
            exit_code::SUCCESS
        }

        "p" => {
            if st.positionals.len() < 2 {
                emit_err(&st, "Usage: rarust-cli p <archive> <file_in_archive...>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                emit_err(&st, &format!("Archive not found: {}", st.positionals[0]));
                return exit_code::OPEN_ERROR;
            };
            let mask_set = build_mask_set(&st.positionals[1..].join(";"));
            match inspect_archive(&arc, st.password.as_deref()) {
                Ok(info) => {
                    let mut printed = 0usize;
                    for e in &info.entries {
                        if !e.is_dir && (mask_set.is_match(&e.name) || st.positionals[1..].iter().any(|t| t.eq_ignore_ascii_case(&e.name))) {
                            match read_archive_entry_bytes(&arc, &e.name, st.password.as_deref()) {
                                Ok(data) => {
                                    let _ = std::io::stdout().write_all(&data);
                                    printed += 1;
                                }
                                Err(err) => {
                                    emit_err(&st, &format!("{}: {err:#}", e.name));
                                    return map_anyhow_exit(&err);
                                }
                            }
                        }
                    }
                    if printed == 0 { exit_code::NO_FILES } else { exit_code::SUCCESS }
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "d" => {
            if st.positionals.len() < 2 {
                emit_err(&st, "Usage: rarust-cli d <archive> <entries...>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            match delete_archive_entries(&arc, &st.positionals[1..], st.password.as_deref()) {
                Ok(removed) => {
                    emit(&st, &format!("Deleted {removed} item(s) from {}", arc.display()));
                    if removed == 0 { exit_code::NO_FILES } else { exit_code::SUCCESS }
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "rn" => {
            if st.positionals.len() < 3 || (st.positionals.len() - 1) % 2 != 0 {
                emit_err(&st, "Usage: rarust-cli rn <archive> <old1> <new1> [...]");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            for pair in st.positionals[1..].chunks_exact(2) {
                match rename_archive_entry(&arc, &pair[0], &pair[1], st.password.as_deref()) {
                    Ok(true) => emit(&st, &format!("Renamed {} -> {}", pair[0], pair[1])),
                    Ok(false) => {
                        emit_err(&st, &format!("Entry not found: {}", pair[0]));
                        return exit_code::NO_FILES;
                    }
                    Err(e) => {
                        emit_err(&st, &format!("{e:#}"));
                        return map_anyhow_exit(&e);
                    }
                }
            }
            exit_code::SUCCESS
        }

        "c" | "ch" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli c -z<comment_file> <archive>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            let new_cmt = if st.clear_comment {
                Some(None)
            } else if let Some(ref cf) = st.comment_file {
                match std::fs::read_to_string(cf) {
                    Ok(txt) => Some(Some(txt)),
                    Err(e) => {
                        emit_err(&st, &format!("Comment file error: {e}"));
                        return exit_code::OPEN_ERROR;
                    }
                }
            } else if cmd == "c" {
                let mut buf = String::new();
                #[cfg(windows)]
                eprintln!("Enter comment (Ctrl+Z then Enter to finish):");
                #[cfg(not(windows))]
                eprintln!("Enter comment (Ctrl+D to finish):");
                let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf);
                Some(Some(buf))
            } else {
                None
            };
            if let Some(cmt) = new_cmt {
                if let Err(e) = set_archive_comment(&arc, cmt, st.password.as_deref()) {
                    emit_err(&st, &format!("{e:#}"));
                    return map_anyhow_exit(&e);
                }
            }
            if st.lock {
                if let Err(e) = lock_archive_file(&arc, st.password.as_deref()) {
                    emit_err(&st, &format!("{e:#}"));
                    return map_anyhow_exit(&e);
                }
            }
            if let Some(pct) = st.rr_percent {
                if let Err(e) = protect_archive_file(&arc, pct, st.password.as_deref()) {
                    emit_err(&st, &format!("{e:#}"));
                    return map_anyhow_exit(&e);
                }
            }
            emit(&st, &format!("Updated {}", arc.display()));
            exit_code::SUCCESS
        }

        "cw" => {
            if st.positionals.len() < 2 {
                emit_err(&st, "Usage: rarust-cli cw <archive> <out_comment_file>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            match inspect_archive(&arc, st.password.as_deref()) {
                Ok(info) => {
                    let text = info.comment.unwrap_or_default();
                    if let Err(e) = std::fs::write(&st.positionals[1], &text) {
                        emit_err(&st, &format!("Write failed: {e}"));
                        return exit_code::WRITE_ERROR;
                    }
                    emit(&st, &format!("Comment written to {}", st.positionals[1]));
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "k" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli k <archive...>");
                return exit_code::USER_ERROR;
            }
            for arg in &st.positionals {
                let Some(arc) = resolve_missing_archive_ext(arg) else {
                    return exit_code::OPEN_ERROR;
                };
                if let Err(e) = lock_archive_file(&arc, st.password.as_deref()) {
                    emit_err(&st, &format!("{e:#}"));
                    return map_anyhow_exit(&e);
                }
                emit(&st, &format!("Locked {}", arc.display()));
            }
            exit_code::SUCCESS
        }

        "rr" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli rr[N] <archive>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            let pct = st.rr_percent.unwrap_or(3);
            match protect_archive_file(&arc, pct, st.password.as_deref()) {
                Ok(()) => {
                    emit(&st, &format!("Added {pct}% recovery record to {}", arc.display()));
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "rv" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli rv[N] <first_volume.part1.rar>");
                return exit_code::USER_ERROR;
            }
            let first = PathBuf::from(&st.positionals[0]);
            let parent = first.parent().unwrap_or_else(|| Path::new("."));
            let stem = first.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let base = stem.split(".part").next().unwrap_or(stem);
            let mut vols = Vec::new();
            for i in 1..=999usize {
                let p = parent.join(format!("{base}.part{i}.rar"));
                if p.exists() {
                    vols.push(p);
                } else if !vols.is_empty() {
                    break;
                }
            }
            if vols.is_empty() {
                vols.push(first);
            }
            let cnt = st.rv_count.max(1);
            match create_recovery_volumes(&vols, cnt) {
                Ok(revs) => {
                    emit(&st, &format!("Created {} recovery volume(s)", revs.len()));
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e}"));
                    exit_code::FATAL_ERROR
                }
            }
        }

        "r" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli r <archive>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            let out_dir = st
                .output_path
                .clone()
                .unwrap_or_else(|| arc.parent().unwrap_or_else(|| Path::new(".")).to_path_buf());
            match repair_archive(&arc, &out_dir, None) {
                Ok(rep) => {
                    for line in &rep.log {
                        emit(&st, line);
                    }
                    emit(&st, &format!("Repaired archive -> {}", rep.repaired_path.display()));
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "rc" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli rc <any_volume_or_rev>");
                return exit_code::USER_ERROR;
            }
            let p = PathBuf::from(&st.positionals[0]);
            let dir = p
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let target_name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let base_prefix = target_name.split(".part").next().unwrap_or(&target_name);
            let mut files = Vec::new();
            if let Ok(rd) = std::fs::read_dir(dir) {
                for ent in rd.filter_map(|r| r.ok()) {
                    let ep = ent.path();
                    if !ep.is_file() {
                        continue;
                    }
                    let fn_low = ep
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if fn_low.starts_with(&format!("{base_prefix}.part"))
                        && (fn_low.ends_with(".rar") || fn_low.ends_with(".rev"))
                    {
                        files.push(ep);
                    }
                }
            }
            files.sort();
            let overwrite = st.assume_yes || matches!(st.overwrite, OverwriteMode::OverwriteAll);
            match reconstruct_volumes(&files, overwrite) {
                Ok(rebuilt) => {
                    for f in &rebuilt {
                        emit(&st, &format!("Reconstructed volume: {}", f.display()));
                    }
                    if rebuilt.is_empty() {
                        emit(&st, "No missing volumes needed reconstruction.");
                    }
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e}"));
                    exit_code::FATAL_ERROR
                }
            }
        }

        "s" | "s-" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli s|s- <archive>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            let add_sfx = cmd == "s";
            match toggle_archive_sfx(&arc, add_sfx, None, st.password.as_deref()) {
                Ok(out) => {
                    emit(&st, &format!("Output: {}", out.display()));
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "bench" | "benchmark" => {
            let hw = get_hardware_info();
            emit(
                &st,
                &format!(
                    "CPU: {} | Cores: {}/{} | RAM: {} MB",
                    hw.cpu_brand, hw.physical_cores, hw.logical_cores, hw.total_memory_mb
                ),
            );
            let paused = Arc::new(AtomicBool::new(false));
            let cancelled = Arc::new(AtomicBool::new(false));
            let mut last_kbps = 0u64;
            let mut processed_mb = 0.0f64;
            run_benchmark_loop(
                st.bench_mt,
                st.bench_threads,
                paused,
                cancelled,
                Some(Duration::from_secs(st.bench_secs.max(1))),
                |snap| {
                    last_kbps = snap.resulting_kbps;
                    processed_mb = snap.processed_mb;
                },
            );
            emit(
                &st,
                &format!("Benchmark complete: {} KB/s ({:.2} MB processed, {} threads)", last_kbps, processed_mb, if st.bench_mt { st.bench_threads } else { 1 }),
            );
            exit_code::SUCCESS
        }

        "convert" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli convert -fmt=rar5|zip|7z|tar.zst <archives...>");
                return exit_code::USER_ERROR;
            }
            let archives: Vec<PathBuf> = st.positionals.iter().map(PathBuf::from).collect();
            let target = st.format_override.unwrap_or(ArchiveFormat::Rar5);
            let opts = ConvertOptions {
                archives,
                target_format: target,
                create_options: CreateOptions {
                    format: target,
                    method: st.method,
                    solid: st.solid,
                    password: st.password.clone(),
                    encrypt_headers: st.encrypt_headers,
                    ..Default::default()
                },
                dest_folder: st.output_path.clone(),
                delete_originals: matches!(st.delete_sources, DeleteSourceMode::Delete),
                skip_encrypted: false,
                lowest_allowed_ratio_pct: None,
                password: st.password.clone(),
            };
            match convert_archives(&opts, &ctrl, &prog) {
                Ok(stats) => {
                    for line in &stats.log {
                        emit(&st, line);
                    }
                    emit(&st, &format!("Converted: {}, Skipped: {}, Failed: {}", stats.converted, stats.skipped, stats.failed));
                    if stats.failed > 0 { exit_code::WARNING } else { exit_code::SUCCESS }
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "find" => {
            let area = st
                .positionals
                .first()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let mask = st.positionals.get(1).cloned().unwrap_or_else(|| "*.*".into());
            let text = if !st.find_text.is_empty() {
                st.find_text.clone()
            } else {
                st.positionals.get(2).cloned().unwrap_or_default()
            };
            let opts = FindOptions {
                file_masks: mask,
                search_text: text,
                match_case: st.find_case,
                hex_search: st.find_hex,
                search_area: area,
                in_subfolders: st.recurse,
                password: st.password.clone(),
                ..Default::default()
            };
            match find_files(&opts, &ctrl, |_| {}) {
                Ok(hits) => {
                    for h in &hits {
                        if let (Some(arc), Some(ent)) = (&h.archive_path, &h.entry_name) {
                            emit(&st, &format!("{} :: {} ({} B)", arc.display(), ent, h.size));
                        } else {
                            emit(&st, &format!("{} ({} B)", h.file_path, h.size));
                        }
                    }
                    emit(&st, &format!("Total hits: {}", hits.len()));
                    if hits.is_empty() { exit_code::NO_FILES } else { exit_code::SUCCESS }
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "info" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli info <archive>");
                return exit_code::USER_ERROR;
            }
            let Some(arc) = resolve_missing_archive_ext(&st.positionals[0]) else {
                return exit_code::OPEN_ERROR;
            };
            match inspect_archive(&arc, st.password.as_deref()) {
                Ok(info) => {
                    emit(&st, &format!("Path: {}", info.path.display()));
                    emit(&st, &format!("Format: {}", info.format.display_name()));
                    emit(&st, &format!("Files: {} | Folders: {}", info.file_count, info.folder_count));
                    emit(&st, &format!("Total size: {} | Packed: {}", info.total_size, info.total_packed));
                    emit(&st, &format!("Solid: {} | Locked: {} | Volume: {} | RR: {} | EncHdr: {}",
                        info.is_solid, info.is_locked, info.is_volume, info.has_recovery_record, info.headers_encrypted));
                    emit(&st, &format!("Encryption: {} | Dict: {} KiB", info.encryption_desc, info.dict_size / 1024));
                    if let Some(ref c) = info.comment {
                        emit(&st, &format!("Comment: {c}"));
                    }
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        "report" => {
            if st.positionals.is_empty() {
                emit_err(&st, "Usage: rarust-cli report [-report=html|utf8|utf16|ansi] [-op<out>] <targets...>");
                return exit_code::USER_ERROR;
            }
            let targets: Vec<PathBuf> = st.positionals.iter().map(PathBuf::from).collect();
            let opts = ReportOptions {
                output_file: st.output_path.clone(),
                format: st.report_fmt,
                sort_by: ReportSortBy::Name,
                password: st.password.clone(),
                ..Default::default()
            };
            match generate_report(&targets, &opts) {
                Ok(txt) => {
                    if opts.output_file.is_none() {
                        emit(&st, &txt);
                    } else if let Some(ref out) = opts.output_file {
                        emit(&st, &format!("Report saved to {}", out.display()));
                    }
                    exit_code::SUCCESS
                }
                Err(e) => {
                    emit_err(&st, &format!("{e:#}"));
                    map_anyhow_exit(&e)
                }
            }
        }

        other => {
            emit_err(&st, &format!("Unknown command: {other}"));
            exit_code::USER_ERROR
        }
    }
}
