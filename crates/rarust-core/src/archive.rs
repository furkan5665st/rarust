use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::config::WipeTempMode;
use crate::format::ArchiveFormat;
use crate::power::WhenDoneAction;
use crate::security::MotwMode;
use crate::sfx::SfxConfig;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub name: String,
    pub size: u64,
    pub packed_size: u64,
    pub is_dir: bool,
    pub is_encrypted: bool,
    pub mtime: Option<SystemTime>,
    pub ctime: Option<SystemTime>,
    pub atime: Option<SystemTime>,
    pub attributes: u32,
    pub crc32: Option<u32>,
    pub blake2sp: Option<String>,
    pub method: String,
}

#[derive(Debug, Clone)]
pub struct ArchiveInfo {
    pub path: PathBuf,
    pub format: ArchiveFormat,
    pub is_solid: bool,
    pub is_locked: bool,
    pub is_volume: bool,
    pub has_recovery_record: bool,
    pub headers_encrypted: bool,
    pub sfx_offset: u64,
    pub comment: Option<String>,
    pub file_count: usize,
    pub folder_count: usize,
    pub total_size: u64,
    pub total_packed: u64,
    pub dict_size: u64,
    pub encryption_desc: String,
    pub original_name: Option<String>,
    pub original_time: Option<SystemTime>,
    pub entries: Vec<ArchiveEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode {
    AddAndReplace,
    AddAndUpdate,
    FreshenOnly,
    Synchronize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractUpdateMode {
    ExtractAndReplace,
    ExtractAndUpdate,
    FreshenOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwriteMode {
    Ask,
    OverwriteAll,
    SkipExisting,
    AutoRename,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwriteDecision {
    Yes,
    YesToAll,
    Rename,
    RenameAll,
    No,
    NoToAll,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathMode {
    Relative,
    Full,
    FullWithDrive,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteSourceMode {
    Keep,
    Delete,
    RecycleBin,
    Wipe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteArchiveAfter {
    Never,
    Ask,
    Always,
    RecycleBin,
}

#[derive(Debug, Clone)]
pub struct OperationProgress {
    pub current_file: String,
    pub phase: String,
    pub file_done: u64,
    pub file_total: u64,
    pub total_done: u64,
    pub total_bytes: u64,
    pub packed_done: u64,
    pub elapsed: Duration,
    pub errors: usize,
}

#[derive(Clone, Default)]
pub struct OperationControl {
    pub paused: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
}

impl OperationControl {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn wait_if_paused(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) {
            if self.cancelled.load(Ordering::Relaxed) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !self.cancelled.load(Ordering::Relaxed)
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

pub trait ProgressSink: Send + Sync {
    fn on_progress(&self, p: &OperationProgress);
    fn on_warning(&self, msg: &str);
    fn on_overwrite(&self, _dest_path: &Path, _src_size: u64, _src_time: Option<SystemTime>) -> OverwriteDecision {
        OverwriteDecision::YesToAll
    }
}

pub struct NoopProgress;
impl ProgressSink for NoopProgress {
    fn on_progress(&self, _p: &OperationProgress) {}
    fn on_warning(&self, _msg: &str) {}
}

#[derive(Debug, Clone)]
pub struct CreateOptions {
    pub format: ArchiveFormat,
    pub method: u8,
    pub dict_size_bytes: usize,
    pub solid: bool,
    pub update_mode: UpdateMode,
    pub path_mode: PathMode,
    pub password: Option<String>,
    pub encrypt_headers: bool,
    pub use_blake2: bool,
    pub recovery_percent: Option<u16>,
    pub recovery_volumes: usize,
    pub volume_size: Option<u64>,
    pub lock_archive: bool,
    pub test_after: bool,
    pub create_sfx: bool,
    pub sfx_config: Option<SfxConfig>,
    pub comment: Option<String>,
    pub delete_sources: DeleteSourceMode,
    pub store_without_compression_masks: String,
    pub exclude_masks: String,
    pub include_masks: String,
    pub separate_archives: bool,
    pub double_extensions: bool,
    pub archive_name_mask: Option<String>,
    pub set_archive_time_newest: bool,
    pub archive_attr_only: bool,
    pub clear_archive_attr: bool,
    pub store_original_meta: bool,
    pub high_precision_time: bool,
    pub when_done: WhenDoneAction,
    pub rarfiles_lst_path: Option<PathBuf>,
}

impl Default for CreateOptions {
    fn default() -> Self {
        Self {
            format: ArchiveFormat::Rar5,
            method: 3,
            dict_size_bytes: 32 * 1024 * 1024,
            solid: false,
            update_mode: UpdateMode::AddAndReplace,
            path_mode: PathMode::Relative,
            password: None,
            encrypt_headers: false,
            use_blake2: false,
            recovery_percent: None,
            recovery_volumes: 0,
            volume_size: None,
            lock_archive: false,
            test_after: false,
            create_sfx: false,
            sfx_config: None,
            comment: None,
            delete_sources: DeleteSourceMode::Keep,
            store_without_compression_masks: "*.zip;*.rar;*.7z;*.jpg;*.png;*.mp3;*.mp4".into(),
            exclude_masks: String::new(),
            include_masks: String::new(),
            separate_archives: false,
            double_extensions: false,
            archive_name_mask: None,
            set_archive_time_newest: false,
            archive_attr_only: false,
            clear_archive_attr: false,
            store_original_meta: false,
            high_precision_time: true,
            when_done: WhenDoneAction::DoNothing,
            rarfiles_lst_path: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub dest_dir: PathBuf,
    pub update_mode: ExtractUpdateMode,
    pub overwrite_mode: OverwriteMode,
    pub path_mode: PathMode,
    pub remove_redundant_folders: bool,
    pub keep_broken: bool,
    pub password: Option<String>,
    pub prohibited_masks: String,
    pub motw_mode: MotwMode,
    pub motw_custom_masks: String,
    pub motw_zone_only: bool,
    pub wipe_temp_mode: WipeTempMode,
    pub allow_incompatible_names: bool,
    pub clear_archive_attr: bool,
    pub delete_archive_after: DeleteArchiveAfter,
    pub open_in_explorer: bool,
    pub selected_only: Vec<String>,
    pub when_done: WhenDoneAction,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            dest_dir: PathBuf::from("."),
            update_mode: ExtractUpdateMode::ExtractAndReplace,
            overwrite_mode: OverwriteMode::Ask,
            path_mode: PathMode::Relative,
            remove_redundant_folders: false,
            keep_broken: false,
            password: None,
            prohibited_masks: String::new(),
            motw_mode: MotwMode::OfficeAndExecutables,
            motw_custom_masks: String::new(),
            motw_zone_only: false,
            wipe_temp_mode: WipeTempMode::EncryptedOnly,
            allow_incompatible_names: false,
            clear_archive_attr: false,
            delete_archive_after: DeleteArchiveAfter::Never,
            open_in_explorer: false,
            selected_only: Vec::new(),
            when_done: WhenDoneAction::DoNothing,
        }
    }
}

pub fn format_archive_name_mask(base: &Path, mask: &str, ext: &str) -> PathBuf {
    let now: DateTime<Local> = Local::now();
    let stamp = mask
        .replace("YYYY", &now.format("%Y").to_string())
        .replace("YY", &now.format("%y").to_string())
        .replace("MM", &now.format("%m").to_string())
        .replace("DD", &now.format("%d").to_string())
        .replace("HH", &now.format("%H").to_string())
        .replace("mm", &now.format("%M").to_string())
        .replace("SS", &now.format("%S").to_string());
    let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("archive");
    let parent = base.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!("{stem}_{stamp}.{ext}"))
}

pub fn format_system_time(t: Option<SystemTime>, show_seconds: bool) -> String {
    let Some(st) = t else {
        return String::new();
    };
    let dt: DateTime<Local> = st.into();
    if show_seconds {
        dt.format("%d.%m.%Y %H:%M:%S").to_string()
    } else {
        dt.format("%d.%m.%Y %H:%M").to_string()
    }
}

pub fn system_time_from_dos(date: u16, time: u16) -> Option<SystemTime> {
    let year = ((date >> 9) & 0x7F) as i32 + 1980;
    let month = ((date >> 5) & 0x0F) as u32;
    let day = (date & 0x1F) as u32;
    let hour = ((time >> 11) & 0x1F) as u32;
    let min = ((time >> 5) & 0x3F) as u32;
    let sec = ((time & 0x1F) * 2) as u32;
    let nd = chrono::NaiveDate::from_ymd_opt(year, month.max(1), day.max(1))?;
    let nt = chrono::NaiveTime::from_hms_opt(hour.min(23), min.min(59), sec.min(59))?;
    let ndt = nd.and_time(nt);
    let secs = ndt.and_utc().timestamp();
    if secs >= 0 {
        UNIX_EPOCH.checked_add(Duration::from_secs(secs as u64))
    } else {
        None
    }
}
