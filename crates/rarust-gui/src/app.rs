use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::SystemTime;

use eframe::egui;
use egui::{Color32, RichText, Vec2};
use rarust_core::archive::{
    ArchiveInfo, CreateOptions, ExtractOptions, NoopProgress, OperationControl, PathMode,
    format_system_time,
};
use rarust_core::config::{
    AppConfig, ColorMode, FavoriteItem, Language, ListViewMode, ToolbarSize, create_portable_ini,
    export_settings_to, import_settings_from, load_config, save_config, user_home_dir,
};
use rarust_core::format::{detect_format, is_known_archive_extension};
use rarust_core::formats_io::{
    create_or_update_archive, delete_archive_entries, extract_archive, inspect_archive,
    lock_archive_file, protect_archive_file, read_archive_entry_bytes, rename_archive_entry,
    set_archive_comment, test_archive, toggle_archive_sfx,
};
use rarust_core::logger::{append_log, clear_log, read_log};
use rarust_core::passwords::{candidate_passwords_for_archive, load_vault};
use rarust_core::power::{WhenDoneAction, execute_power_action};
use rarust_core::security::{build_mask_set, move_to_recycle_bin};
use rarust_core::shell::{
    ClipboardEffect, InstallScope, IntegrationOptions, apply_integration,
    archive_extract_folder_name, copy_or_move_paths, get_clipboard_files, list_root_drives,
    load_shell_prefs, open_folder_in_file_manager, print_file_native, quick_rar_output_path,
    relaunch_elevated_for_integration, save_shell_prefs, set_clipboard_files,
    should_prompt_startup_elevation, stage_archive_entries_for_clipboard,
};
use rarust_rar5::create_recovery_volumes;

use crate::dialogs::{
    AddDialogState, BenchmarkDialogState, ConvertDialogState, ExtractDialogState, FindDialogState,
    GuiAction, GuiProgressSink, InfoDialogState, JobMsg, OrganizePasswordsState,
    PasswordPromptState, ProgressDialogState, RepairDialogState, ReportDialogState,
    SettingsDialogState, SfxDialogState, SimpleManagersState, ViewerDialogState, WizardDialogState,
    format_bytes,
};
use crate::i18n::{context_menu_labels, ensure_fonts_for_language, tr};
use crate::icons::{IconId, IconSet};
use crate::theme::{ThemePalette, apply_theme_to_ctx, resolve_theme};

#[derive(Debug, Clone)]
pub struct StartupOptions {
    pub open_path: Option<PathBuf>,
    pub ctx_targets: Vec<PathBuf>,
    pub lang_override: Option<Language>,
    pub theme_override: Option<ColorMode>,
    pub initial_dialog: Option<String>,
    pub show_tree_override: bool,
    pub screenshot_path: Option<PathBuf>,
    pub force_elevation_prompt: bool,
}

#[derive(Debug, Clone)]
struct DisplayRow {
    is_parent: bool,
    name: String,
    full_path_or_member: String,
    is_dir: bool,
    is_archive: bool,
    is_encrypted: bool,
    size: u64,
    packed_size: u64,
    kind: String,
    modified: Option<SystemTime>,
    checksum: String,
    attributes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Size,
    Packed,
    Type,
    Modified,
}

pub struct RaRustApp {
    pub config: AppConfig,
    pub palette: ThemePalette,
    pub icons: Option<IconSet>,
    fonts_loaded: bool,
    initial_dialog_applied: bool,
    initial_dialog_name: Option<String>,
    ctx_targets: Vec<PathBuf>,
    elevation_prompt_open: bool,
    elevation_dont_ask: bool,
    elevation_error: Option<String>,
    screenshot_out: Option<PathBuf>,
    screenshot_frames: u32,
    screenshot_requested: bool,

    pub current_dir: PathBuf,
    pub address_input: String,
    pub filter_text: String,
    pub nav_back: Vec<PathBuf>,
    pub nav_forward: Vec<PathBuf>,
    pub open_archive: Option<ArchiveInfo>,
    pub archive_inner_dir: String,
    rows: Vec<DisplayRow>,
    pub selected: HashSet<usize>,
    clipboard_files: Vec<PathBuf>,
    clipboard_effect: ClipboardEffect,
    cut_disk_paths: Vec<PathBuf>,
    cut_archive_source: Option<(PathBuf, Vec<String>, Vec<PathBuf>)>,
    pub last_clicked_row: Option<usize>,
    selection_anchor: Option<usize>,
    scroll_to_row_idx: Option<usize>,
    marquee_start: Option<egui::Pos2>,
    marquee_current: Option<egui::Pos2>,
    marquee_ctrl_base: HashSet<usize>,
    marquee_active: bool,
    file_icon_cache: HashMap<String, Option<egui::TextureHandle>>,
    row_drag_origin: Option<(usize, egui::Pos2)>,
    sort_col: SortCol,
    sort_asc: bool,
    col_widths: [f32; 7],
    last_window_title: String,
    pub default_password: Option<String>,
    pending_archive_retry: Option<PathBuf>,
    pub status_message: Option<String>,

    pub add_dlg: AddDialogState,
    pub extract_dlg: ExtractDialogState,
    pub progress_dlg: ProgressDialogState,
    pub viewer_dlg: ViewerDialogState,
    pub info_dlg: InfoDialogState,
    pub sfx_dlg: SfxDialogState,
    pub settings_dlg: SettingsDialogState,
    pub wizard_dlg: WizardDialogState,
    pub find_dlg: FindDialogState,
    pub convert_dlg: ConvertDialogState,
    pub repair_dlg: RepairDialogState,
    pub report_dlg: ReportDialogState,
    pub bench_dlg: BenchmarkDialogState,
    pub virus_dlg: crate::dialogs::VirusScanDialogState,
    pub pwd_prompt: PasswordPromptState,
    pub org_passwords: OrganizePasswordsState,
    pub managers: SimpleManagersState,
    pending_when_done: Option<(WhenDoneAction, std::time::Instant)>,
}

impl RaRustApp {
    pub fn new(ctx: &egui::Context, startup: StartupOptions) -> Self {
        let mut config = load_config();
        if let Some(l) = startup.lang_override {
            config.language = l;
        }
        ensure_fonts_for_language(ctx, config.language);
        if let Some(c) = startup.theme_override {
            config.color_mode = c;
            config.active_theme = match c {
                ColorMode::Light => "RaRust Light".into(),
                _ => "RaRust Dark".into(),
            };
        }
        let palette = resolve_theme(config.color_mode, &config.active_theme);
        apply_theme_to_ctx(ctx, &palette);
        let icons = Some(IconSet::load_all(ctx));

        let start_dir = if !config.startup_folder.is_empty() && Path::new(&config.startup_folder).is_dir() {
            PathBuf::from(&config.startup_folder)
        } else if config.restore_last_folder && Path::new(&config.last_working_folder).is_dir() {
            PathBuf::from(&config.last_working_folder)
        } else {
            user_home_dir()
        };

        let elevation_prompt_open =
            startup.force_elevation_prompt || should_prompt_startup_elevation(&config, None);

        let mut app = Self {
            config: config.clone(),
            palette,
            icons,
            fonts_loaded: true,
            initial_dialog_applied: false,
            initial_dialog_name: startup.initial_dialog,
            ctx_targets: startup.ctx_targets,
            elevation_prompt_open,
            elevation_dont_ask: false,
            elevation_error: None,
            screenshot_out: startup.screenshot_path,
            screenshot_frames: 0,
            screenshot_requested: false,
            current_dir: start_dir.clone(),
            address_input: start_dir.to_string_lossy().to_string(),
            filter_text: String::new(),
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            open_archive: None,
            archive_inner_dir: String::new(),
            rows: Vec::new(),
            selected: HashSet::new(),
            last_clicked_row: None,
            selection_anchor: None,
            scroll_to_row_idx: None,
            marquee_start: None,
            marquee_current: None,
            marquee_ctrl_base: HashSet::new(),
            marquee_active: false,
            file_icon_cache: HashMap::new(),
            row_drag_origin: None,
            clipboard_files: Vec::new(),
            clipboard_effect: ClipboardEffect::Copy,
            cut_disk_paths: Vec::new(),
            cut_archive_source: None,
            sort_col: SortCol::Name,
            sort_asc: true,
            col_widths: [210.0, 92.0, 92.0, 128.0, 122.0, 68.0, 82.0],
            last_window_title: String::new(),
            default_password: None,
            pending_archive_retry: None,
            status_message: None,
            add_dlg: AddDialogState::default(),
            extract_dlg: ExtractDialogState::default(),
            progress_dlg: ProgressDialogState::default(),
            viewer_dlg: ViewerDialogState::default(),
            info_dlg: InfoDialogState::default(),
            sfx_dlg: SfxDialogState::default(),
            settings_dlg: SettingsDialogState::default(),
            wizard_dlg: WizardDialogState::default(),
            find_dlg: FindDialogState::default(),
            convert_dlg: ConvertDialogState::default(),
            repair_dlg: RepairDialogState::default(),
            report_dlg: ReportDialogState::default(),
            bench_dlg: BenchmarkDialogState::default(),
            virus_dlg: crate::dialogs::VirusScanDialogState::default(),
            pwd_prompt: PasswordPromptState::default(),
            org_passwords: OrganizePasswordsState::default(),
            managers: SimpleManagersState::default(),
            pending_when_done: None,
        };

        if let Some(open_p) = startup.open_path {
            if open_p.is_file() {
                app.open_archive_path(&open_p, false);
            } else if open_p.is_dir() {
                app.navigate_disk(open_p, false);
            } else {
                app.refresh_listing();
            }
        } else {
            app.refresh_listing();
        }
        if startup.show_tree_override {
            app.config.show_disk_tree = true;
            app.config.show_archive_tree = true;
        }
        if config.activate_wizard_on_start && app.initial_dialog_name.is_none() {
            app.wizard_dlg.open = true;
        }
        app
    }

    fn apply_initial_dialog_once(&mut self, ctx: &egui::Context) {
        if self.initial_dialog_applied {
            return;
        }
        self.initial_dialog_applied = true;
        let Some(ref name) = self.initial_dialog_name.clone() else {
            return;
        };
        match name.to_ascii_lowercase().as_str() {
            "add" => {
                if !self.ctx_targets.is_empty() {
                    let sources = self.ctx_targets.clone();
                    let dest = quick_rar_output_path(&sources);
                    let base = sources[0].parent().map(Path::to_path_buf);
                    self.add_dlg.open_with(dest, sources, base, &self.config);
                } else {
                    self.open_add_dialog();
                }
            }
            "extract" => {
                if self.open_archive.is_some() {
                    self.open_extract_dialog();
                } else if let Some(first) = self.ctx_targets.first().cloned() {
                    let folder = archive_extract_folder_name(&first);
                    let dest = first
                        .parent()
                        .unwrap_or(&self.current_dir)
                        .join(folder);
                    self.extract_dlg.open_with(first, dest, Vec::new(), &self.config);
                } else {
                    self.open_extract_dialog();
                }
            }
            "test" => {
                if let Some(target) = self
                    .open_archive
                    .as_ref()
                    .map(|a| a.path.clone())
                    .or_else(|| self.ctx_targets.first().cloned())
                {
                    self.spawn_test_job(ctx, target);
                }
            }
            "settings" => self.settings_dlg.open_with(&self.config),
            "integration" => self.settings_dlg.open_tab(&self.config, 7),
            "info" => self.open_info_dialog(),
            "benchmark" | "bench" => {
                self.bench_dlg.open = true;
                self.bench_dlg.start(ctx);
            }
            "wizard" => {
                self.wizard_dlg.step = 0;
                self.wizard_dlg.open = true;
            }
            "find" => {
                self.find_dlg.area_str = self.current_dir.to_string_lossy().to_string();
                self.find_dlg.open = true;
            }
            "convert" => {
                if !self.ctx_targets.is_empty() {
                    self.convert_dlg.archives = self.ctx_targets.clone();
                }
                self.convert_dlg.open = true;
            }
            "about" => {
                self.managers.about_open = true;
            }
            "viewer" => {
                let sample = "RaRust Internal Viewer\nUnicode test: English, Deutsch (äöüß), Français (éèê), Español (ñ), Türkçe (ğüşıöç), 日本語.\nArchive verification ready.";
                self.viewer_dlg.open_bytes(
                    ctx,
                    "sample.txt".into(),
                    sample.as_bytes().to_vec(),
                    true,
                    14.0,
                );
            }
            _ => {}
        }
    }

    fn lang(&self) -> Language {
        self.config.language
    }

    fn sync_window_title(&mut self, ctx: &egui::Context) {
        let title = if let Some(ref info) = self.open_archive {
            if self.config.full_paths_in_title {
                info.path.to_string_lossy().to_string()
            } else {
                info.path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| info.path.to_string_lossy().to_string())
            }
        } else if self.config.full_paths_in_title {
            self.current_dir.to_string_lossy().to_string()
        } else {
            self.current_dir
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| self.current_dir.to_string_lossy().to_string())
        };
        if self.last_window_title != title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    pub fn refresh_listing(&mut self) {
        self.selected.clear();
        self.last_clicked_row = None;
        self.selection_anchor = None;
        self.rows.clear();
        let lang = self.lang();
        let filter = self.filter_text.trim().to_ascii_lowercase();

        if let Some(ref info) = self.open_archive {
            self.address_input = if self.archive_inner_dir.is_empty() {
                info.path.to_string_lossy().to_string()
            } else {
                format!("{} :: {}", info.path.display(), self.archive_inner_dir)
            };
            self.rows.push(DisplayRow {
                is_parent: true,
                name: "..".into(),
                full_path_or_member: String::new(),
                is_dir: true,
                is_archive: false,
                is_encrypted: false,
                size: 0,
                packed_size: 0,
                kind: tr(lang, "type_folder").into(),
                modified: None,
                checksum: String::new(),
                attributes: 0,
            });

            if self.config.flat_view {
                for e in &info.entries {
                    if !filter.is_empty() && !e.name.to_ascii_lowercase().contains(&filter) {
                        continue;
                    }
                    self.rows.push(DisplayRow {
                        is_parent: false,
                        name: e.name.clone(),
                        full_path_or_member: e.name.clone(),
                        is_dir: e.is_dir,
                        is_archive: false,
                        is_encrypted: e.is_encrypted,
                        size: e.size,
                        packed_size: e.packed_size,
                        kind: if e.is_dir {
                            tr(lang, "type_folder").into()
                        } else {
                            extension_type_label(&e.name, lang)
                        },
                        modified: e.mtime,
                        checksum: e
                            .blake2sp
                            .as_deref()
                            .map(|s| s[..s.len().min(8)].to_string())
                            .or_else(|| e.crc32.map(|c| format!("{c:08X}")))
                            .unwrap_or_default(),
                        attributes: e.attributes,
                    });
                }
            } else {
                let prefix = if self.archive_inner_dir.is_empty() {
                    String::new()
                } else {
                    format!("{}/", self.archive_inner_dir.trim_end_matches('/'))
                };
                let mut seen_dirs = HashSet::new();
                for e in &info.entries {
                    let norm = e.name.replace('\\', "/");
                    let clean = norm.trim_matches('/');
                    let Some(rest) = clean.strip_prefix(&prefix) else {
                        continue;
                    };
                    if rest.is_empty() {
                        continue;
                    }
                    if let Some((first_seg, _after)) = rest.split_once('/') {
                        if seen_dirs.insert(first_seg.to_ascii_lowercase()) {
                            if filter.is_empty() || first_seg.to_ascii_lowercase().contains(&filter) {
                                let member = format!("{prefix}{first_seg}");
                                self.rows.push(DisplayRow {
                                    is_parent: false,
                                    name: first_seg.to_string(),
                                    full_path_or_member: member,
                                    is_dir: true,
                                    is_archive: false,
                                    is_encrypted: e.is_encrypted,
                                    size: 0,
                                    packed_size: 0,
                                    kind: tr(lang, "type_folder").into(),
                                    modified: e.mtime,
                                    checksum: String::new(),
                                    attributes: 0x10,
                                });
                            }
                        }
                    } else if e.is_dir {
                        if seen_dirs.insert(rest.to_ascii_lowercase())
                            && (filter.is_empty() || rest.to_ascii_lowercase().contains(&filter))
                        {
                            self.rows.push(DisplayRow {
                                is_parent: false,
                                name: rest.to_string(),
                                full_path_or_member: clean.to_string(),
                                is_dir: true,
                                is_archive: false,
                                is_encrypted: e.is_encrypted,
                                size: 0,
                                packed_size: 0,
                                kind: tr(lang, "type_folder").into(),
                                modified: e.mtime,
                                checksum: String::new(),
                                attributes: e.attributes,
                            });
                        }
                    } else if filter.is_empty() || rest.to_ascii_lowercase().contains(&filter) {
                        self.rows.push(DisplayRow {
                            is_parent: false,
                            name: rest.to_string(),
                            full_path_or_member: clean.to_string(),
                            is_dir: false,
                            is_archive: false,
                            is_encrypted: e.is_encrypted,
                            size: e.size,
                            packed_size: e.packed_size,
                            kind: extension_type_label(rest, lang),
                            modified: e.mtime,
                            checksum: e
                                .blake2sp
                                .as_deref()
                                .map(|s| s[..s.len().min(8)].to_string())
                                .or_else(|| e.crc32.map(|c| format!("{c:08X}")))
                                .unwrap_or_default(),
                            attributes: e.attributes,
                        });
                    }
                }
            }
        } else {
            self.address_input = self.current_dir.to_string_lossy().to_string();
            if self.current_dir.parent().is_some() {
                self.rows.push(DisplayRow {
                    is_parent: true,
                    name: "..".into(),
                    full_path_or_member: String::new(),
                    is_dir: true,
                    is_archive: false,
                    is_encrypted: false,
                    size: 0,
                    packed_size: 0,
                    kind: tr(lang, "type_folder").into(),
                    modified: None,
                    checksum: String::new(),
                    attributes: 0,
                });
            }
            if let Ok(rd) = std::fs::read_dir(&self.current_dir) {
                for ent in rd.filter_map(|r| r.ok()) {
                    let p = ent.path();
                    let name = ent.file_name().to_string_lossy().to_string();
                    if !filter.is_empty() && !name.to_ascii_lowercase().contains(&filter) {
                        continue;
                    }
                    let meta = ent.metadata().ok();
                    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                    let is_arc = !is_dir && is_known_archive_extension(&p);
                    let size = if is_dir {
                        0
                    } else {
                        meta.as_ref().map(|m| m.len()).unwrap_or(0)
                    };
                    let modified = meta.as_ref().and_then(|m| m.modified().ok());
                    let kind = if is_dir {
                        tr(lang, "type_folder").into()
                    } else if is_arc {
                        detect_format(&p)
                            .map(|f| format!("{} {}", f.display_name(), tr(lang, "type_archive")))
                            .unwrap_or_else(|| tr(lang, "type_archive").into())
                    } else {
                        extension_type_label(&name, lang)
                    };
                    self.rows.push(DisplayRow {
                        is_parent: false,
                        name,
                        full_path_or_member: p.to_string_lossy().to_string(),
                        is_dir,
                        is_archive: is_arc,
                        is_encrypted: false,
                        size,
                        packed_size: size,
                        kind,
                        modified,
                        checksum: String::new(),
                        attributes: 0,
                    });
                }
            }
        }

        self.sort_rows();
        if !self.rows.is_empty() {
            let initial_idx = if self.rows.first().is_some_and(|r| r.is_parent) && self.rows.len() > 1 {
                1
            } else {
                0
            };
            self.selected.insert(initial_idx);
            self.last_clicked_row = Some(initial_idx);
            self.selection_anchor = Some(initial_idx);
        }
    }

    fn sort_rows(&mut self) {
        let asc = self.sort_asc;
        let col = self.sort_col;
        let arc_first = self.config.show_archives_first;
        let parent_row = if self.rows.first().is_some_and(|r| r.is_parent) {
            Some(self.rows.remove(0))
        } else {
            None
        };
        self.rows.sort_by(|a, b| {
            match (a.is_dir, b.is_dir) {
                (true, false) => return std::cmp::Ordering::Less,
                (false, true) => return std::cmp::Ordering::Greater,
                _ => {}
            }
            if arc_first && !a.is_dir && !b.is_dir {
                match (a.is_archive, b.is_archive) {
                    (true, false) => return std::cmp::Ordering::Less,
                    (false, true) => return std::cmp::Ordering::Greater,
                    _ => {}
                }
            }
            let ord = match col {
                SortCol::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
                SortCol::Size => a.size.cmp(&b.size),
                SortCol::Packed => a.packed_size.cmp(&b.packed_size),
                SortCol::Type => a.kind.to_ascii_lowercase().cmp(&b.kind.to_ascii_lowercase()),
                SortCol::Modified => a.modified.cmp(&b.modified),
            };
            if asc { ord } else { ord.reverse() }
        });
        if let Some(p) = parent_row {
            self.rows.insert(0, p);
        }
    }

    pub fn navigate_disk(&mut self, dir: PathBuf, push_history: bool) {
        if !dir.is_dir() {
            return;
        }
        if push_history && self.open_archive.is_none() && self.current_dir != dir {
            self.nav_back.push(self.current_dir.clone());
            self.nav_forward.clear();
        }
        self.open_archive = None;
        self.archive_inner_dir.clear();
        self.current_dir = dir.clone();
        self.config.last_working_folder = dir.to_string_lossy().to_string();
        if self.config.allow_dialog_history && !self.config.path_history.contains(&self.config.last_working_folder) {
            self.config.path_history.insert(0, self.config.last_working_folder.clone());
            self.config.path_history.truncate(20);
        }
        let _ = save_config(&self.config);
        self.refresh_listing();
    }

    pub fn open_archive_path(&mut self, path: &Path, push_history: bool) {
        let mut candidates = Vec::new();
        if let Some(ref dp) = self.default_password {
            candidates.push(Some(dp.as_str()));
        }
        let vault_pwds = if let Ok(v) = load_vault(None) {
            candidate_passwords_for_archive(&v, path)
        } else {
            Vec::new()
        };
        candidates.push(None);

        let mut loaded = inspect_archive(path, candidates[0]);
        if loaded.is_err() {
            for vp in &vault_pwds {
                if let Ok(info) = inspect_archive(path, Some(vp.as_str())) {
                    loaded = Ok(info);
                    break;
                }
            }
        }
        if loaded.is_err() && candidates[0].is_some() {
            loaded = inspect_archive(path, None);
        }

        match loaded {
            Ok(info) => {
                if push_history {
                    self.nav_back.push(self.current_dir.clone());
                }
                if let Some(par) = path.parent() {
                    self.current_dir = par.to_path_buf();
                }
                self.archive_inner_dir.clear();
                self.open_archive = Some(info);
                if self.config.keep_archive_history {
                    let s = path.to_string_lossy().to_string();
                    self.config.recent_archives.retain(|x| x != &s);
                    self.config.recent_archives.insert(0, s);
                    self.config.recent_archives.truncate(15);
                    let _ = save_config(&self.config);
                }
                self.status_message = Some(format!("Opened {}", path.display()));
                self.refresh_listing();
            }
            Err(e) => {
                let msg = format!("{e:#}");
                if msg.to_ascii_lowercase().contains("password") || msg.to_ascii_lowercase().contains("encrypt") {
                    self.pending_archive_retry = Some(path.to_path_buf());
                    self.pwd_prompt.is_default_pwd_mode = false;
                    self.pwd_prompt.retry_label = path.to_string_lossy().to_string();
                    self.pwd_prompt.open = true;
                } else {
                    let err_msg = format!("Failed to open: {msg}");
                    append_log("ERROR", &err_msg, self.config.max_log_kb, self.config.log_errors_to_file);
                    self.status_message = Some(err_msg);
                }
            }
        }
    }

    fn go_up(&mut self) {
        if self.open_archive.is_some() {
            if self.archive_inner_dir.is_empty() {
                let cur = self.current_dir.clone();
                self.navigate_disk(cur, true);
            } else {
                if let Some(pos) = self.archive_inner_dir.rfind('/') {
                    self.archive_inner_dir.truncate(pos);
                } else {
                    self.archive_inner_dir.clear();
                }
                self.refresh_listing();
            }
        } else if let Some(par) = self.current_dir.parent().map(|p| p.to_path_buf()) {
            self.navigate_disk(par, true);
        }
    }

    fn selected_disk_paths(&self) -> Vec<PathBuf> {
        self.selected
            .iter()
            .filter_map(|&idx| self.rows.get(idx))
            .filter(|r| !r.is_parent)
            .map(|r| PathBuf::from(&r.full_path_or_member))
            .collect()
    }

    fn selected_archive_members(&self) -> Vec<String> {
        self.selected
            .iter()
            .filter_map(|&idx| self.rows.get(idx))
            .filter(|r| !r.is_parent)
            .map(|r| r.full_path_or_member.clone())
            .collect()
    }

    fn open_add_dialog(&mut self) {
        if let Some(ref info) = self.open_archive {
            if let Some(files) = rfd::FileDialog::new().pick_files() {
                if !files.is_empty() {
                    self.add_dlg.open_with(info.path.clone(), files, None, &self.config);
                }
            }
            return;
        }
        let mut sources = self.selected_disk_paths();
        if sources.is_empty() {
            sources.push(self.current_dir.clone());
        }
        let base_name = sources
            .first()
            .and_then(|p| p.file_stem().or_else(|| p.file_name()))
            .and_then(|s| s.to_str())
            .unwrap_or("archive");
        let dest_dir = if !self.config.default_archive_folder.is_empty() {
            PathBuf::from(&self.config.default_archive_folder)
        } else {
            self.current_dir.clone()
        };
        let dest = dest_dir.join(format!("{base_name}.rar"));
        self.add_dlg.open_with(dest, sources, Some(self.current_dir.clone()), &self.config);
    }

    fn open_extract_dialog(&mut self) {
        if let Some(ref info) = self.open_archive {
            let stem = archive_extract_folder_name(&info.path);
            let base_out = if !self.config.default_extract_folder.is_empty() {
                PathBuf::from(&self.config.default_extract_folder)
            } else {
                info.path.parent().unwrap_or(&self.current_dir).to_path_buf()
            };
            let dest = base_out.join(stem);
            let sel = self.selected_archive_members();
            self.extract_dlg.open_with(info.path.clone(), dest, sel, &self.config);
        } else if let Some(first_arc) = self.selected.iter().filter_map(|&i| self.rows.get(i)).find(|r| r.is_archive) {
            let p = PathBuf::from(&first_arc.full_path_or_member);
            let stem = archive_extract_folder_name(&p);
            let dest = self.current_dir.join(stem);
            self.extract_dlg.open_with(p, dest, Vec::new(), &self.config);
        } else {
            self.status_message = Some(tr(self.lang(), "ui_select_or_open_an_archive_first").into());
        }
    }

    fn extract_without_confirmation(&mut self, ctx: &egui::Context) {
        let Some(arc) = self
            .open_archive
            .as_ref()
            .map(|a| a.path.clone())
            .or_else(|| {
                self.selected
                    .iter()
                    .filter_map(|&i| self.rows.get(i))
                    .find(|r| r.is_archive)
                    .map(|r| PathBuf::from(&r.full_path_or_member))
            })
        else {
            return;
        };
        let stem = archive_extract_folder_name(&arc);
        let opts = ExtractOptions {
            dest_dir: arc.parent().unwrap_or(&self.current_dir).join(stem),
            password: self.default_password.clone(),
            selected_only: if self.open_archive.is_some() {
                self.selected_archive_members()
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        self.spawn_extract_job(ctx, arc, opts);
    }

    fn spawn_create_job(
        &mut self,
        ctx: &egui::Context,
        dest: PathBuf,
        sources: Vec<PathBuf>,
        base_dir: Option<PathBuf>,
        mut opts: CreateOptions,
    ) {
        if opts.password.is_none() {
            opts.password = self.default_password.clone();
        }
        let ctrl = OperationControl::new();
        let (tx, rx) = mpsc::channel();
        let sink = GuiProgressSink {
            tx: tx.clone(),
            ctx: ctx.clone(),
        };
        let wd = opts.when_done;
        self.progress_dlg.start_job(
            format!("Creating {}", dest.display()),
            wd,
            rx,
            ctrl.clone(),
        );
        let ctx2 = ctx.clone();
        let log_kb = self.config.max_log_kb;
        let log_en = self.config.log_errors_to_file;
        std::thread::spawn(move || {
            let res = create_or_update_archive(&dest, &sources, base_dir.as_deref(), &opts, &ctrl, &sink);
            let msg = match res {
                Ok(created) => {
                    if opts.test_after {
                        if let Some(first) = created.first() {
                            let _ = test_archive(first, opts.password.as_deref(), &ctrl, &sink);
                        }
                    }
                    JobMsg::Finished {
                        ok: true,
                        message: format!("Created {} file(s): {}", created.len(), dest.display()),
                    }
                }
                Err(e) => {
                    let s = format!("Create failed: {e:#}");
                    append_log("ERROR", &s, log_kb, log_en);
                    JobMsg::Finished { ok: false, message: s }
                }
            };
            let _ = tx.send(msg);
            ctx2.request_repaint();
        });
    }

    fn spawn_extract_job(&mut self, ctx: &egui::Context, archive: PathBuf, mut opts: ExtractOptions) {
        if opts.password.is_none() {
            opts.password = self.default_password.clone();
        }
        let ctrl = OperationControl::new();
        let (tx, rx) = mpsc::channel();
        let sink = GuiProgressSink {
            tx: tx.clone(),
            ctx: ctx.clone(),
        };
        let wd = opts.when_done;
        self.progress_dlg.start_job(
            format!("Extracting {}", archive.display()),
            wd,
            rx,
            ctrl.clone(),
        );
        let ctx2 = ctx.clone();
        let log_kb = self.config.max_log_kb;
        let log_en = self.config.log_errors_to_file;
        std::thread::spawn(move || {
            let res = extract_archive(&archive, &opts, &ctrl, &sink);
            let msg = match res {
                Ok(cnt) => {
                    if opts.open_in_explorer {
                        let _ = open_folder_in_file_manager(&opts.dest_dir);
                    }
                    JobMsg::Finished {
                        ok: true,
                        message: format!("Extracted {cnt} item(s) to {}", opts.dest_dir.display()),
                    }
                }
                Err(e) => {
                    let s = format!("Extract failed: {e:#}");
                    append_log("ERROR", &s, log_kb, log_en);
                    JobMsg::Finished { ok: false, message: s }
                }
            };
            let _ = tx.send(msg);
            ctx2.request_repaint();
        });
    }

    fn spawn_test_job(&mut self, ctx: &egui::Context, archive: PathBuf) {
        let pwd = self.default_password.clone();
        let ctrl = OperationControl::new();
        let (tx, rx) = mpsc::channel();
        let sink = GuiProgressSink {
            tx: tx.clone(),
            ctx: ctx.clone(),
        };
        self.progress_dlg.start_job(
            format!("Testing {}", archive.display()),
            WhenDoneAction::DoNothing,
            rx,
            ctrl.clone(),
        );
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = test_archive(&archive, pwd.as_deref(), &ctrl, &sink);
            let msg = match res {
                Ok((tested, errs)) => JobMsg::Finished {
                    ok: errs == 0,
                    message: format!("Tested {tested} file(s), {errs} error(s)"),
                },
                Err(e) => JobMsg::Finished {
                    ok: false,
                    message: format!("Test error: {e:#}"),
                },
            };
            let _ = tx.send(msg);
            ctx2.request_repaint();
        });
    }

    fn action_test_selected(&mut self, ctx: &egui::Context) {
        if let Some(ref info) = self.open_archive {
            self.spawn_test_job(ctx, info.path.clone());
        } else if let Some(first_arc) = self.selected.iter().filter_map(|&i| self.rows.get(i)).find(|r| r.is_archive) {
            self.spawn_test_job(ctx, PathBuf::from(&first_arc.full_path_or_member));
        }
    }

    fn resolve_file_icon_texture(
        &mut self,
        ctx: &egui::Context,
        r: &DisplayRow,
        in_arc: bool,
    ) -> Option<egui::TextureId> {
        let ext = Path::new(&r.name)
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let cache_key = if !in_arc && matches!(ext.as_str(), "exe" | "ico" | "lnk") {
            format!("file:{}", r.full_path_or_member)
        } else if ext.is_empty() {
            "ext:_none".to_string()
        } else {
            format!("ext:{ext}")
        };
        if let Some(cached) = self.file_icon_cache.get(&cache_key) {
            return cached.as_ref().map(|t| t.id());
        }
        if self.file_icon_cache.len() > 1024 {
            self.file_icon_cache.clear();
        }
        let disk_path = if !in_arc {
            Some(Path::new(&r.full_path_or_member))
        } else {
            None
        };
        let img = if let Some((w, h, rgba)) =
            rarust_core::os_shell_ux::load_file_icon_rgba(disk_path, &r.name, r.is_dir)
        {
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)
        } else {
            let rgba = rarust_core::os_shell_ux::render_extension_fallback_icon(&r.name, 32);
            egui::ColorImage::from_rgba_unmultiplied([32, 32], &rgba)
        };
        let tex = ctx.load_texture(
            format!("ficon_{cache_key}"),
            img,
            egui::TextureOptions::LINEAR,
        );
        let tid = tex.id();
        self.file_icon_cache.insert(cache_key, Some(tex));
        Some(tid)
    }

    fn row_icon_texture(
        &mut self,
        ctx: &egui::Context,
        r: &DisplayRow,
        in_arc: bool,
    ) -> Option<egui::TextureId> {
        if r.is_parent || r.is_dir {
            self.icons.as_ref().and_then(|s| s.get(IconId::Folder)).map(|t| t.id())
        } else if r.is_archive {
            self.icons.as_ref().and_then(|s| s.get(IconId::Archive)).map(|t| t.id())
        } else {
            self.resolve_file_icon_texture(ctx, r, in_arc)
                .or_else(|| self.icons.as_ref().and_then(|s| s.get(IconId::File)).map(|t| t.id()))
        }
    }

    fn action_activate_row(&mut self, idx: usize) {
        let Some(r) = self.rows.get(idx).cloned() else {
            return;
        };
        if r.is_parent {
            self.go_up();
            return;
        }
        self.selected.clear();
        self.selected.insert(idx);
        self.last_clicked_row = Some(idx);
        self.selection_anchor = Some(idx);

        if let Some(ref info) = self.open_archive {
            if r.is_dir {
                self.archive_inner_dir = r.full_path_or_member;
                self.refresh_listing();
                return;
            }
            let arc_path = info.path.clone();
            let pwd = self.resolve_archive_password(&arc_path);
            let member = r.full_path_or_member.clone();
            let prohibited = self.config.prohibited_extract_types.clone();
            match stage_archive_entries_for_clipboard(
                &arc_path,
                &[member],
                pwd.as_deref(),
                &prohibited,
                false,
            ) {
                Ok(staged) => {
                    if let Some(staged_file) = staged.into_iter().next() {
                        if is_known_archive_extension(&staged_file) {
                            self.open_archive_path(&staged_file, true);
                        } else if let Err(e) = rarust_core::os_shell_ux::open_with_os_default(&staged_file) {
                            self.status_message = Some(format!("Launch failed: {e:#}"));
                        }
                    }
                }
                Err(e) => {
                    self.status_message = Some(format!("Extract preview failed: {e:#}"));
                }
            }
        } else {
            let p = PathBuf::from(&r.full_path_or_member);
            if r.is_dir {
                self.navigate_disk(p, true);
            } else if r.is_archive {
                self.open_archive_path(&p, true);
            } else if let Err(e) = rarust_core::os_shell_ux::open_with_os_default(&p) {
                self.status_message = Some(format!("Open failed: {e:#}"));
            }
        }
    }

    fn trigger_outbound_drag(&mut self, ctx: &egui::Context) {
        let in_arc = self.open_archive.is_some();
        let paths = if let Some(ref info) = self.open_archive {
            let members = self.selected_archive_members();
            if members.is_empty() {
                return;
            }
            let arc_path = info.path.clone();
            let pwd = self.resolve_archive_password(&arc_path);
            match stage_archive_entries_for_clipboard(
                &arc_path,
                &members,
                pwd.as_deref(),
                &self.config.prohibited_extract_types,
                false,
            ) {
                Ok(staged) => staged,
                Err(e) => {
                    self.status_message = Some(format!("Drag extract failed: {e:#}"));
                    return;
                }
            }
        } else {
            self.selected_disk_paths()
        };
        if paths.is_empty() {
            return;
        }
        match rarust_core::os_shell_ux::start_drag_drop_files(&paths, !in_arc) {
            Ok(moved) => {
                if moved && !in_arc {
                    self.refresh_listing();
                    self.status_message = Some(format!("Moved {} item(s)", paths.len()));
                }
                ctx.request_repaint();
            }
            Err(e) => {
                self.status_message = Some(format!("Drag-and-drop failed: {e:#}"));
            }
        }
    }

    fn action_view_selected(&mut self, ctx: &egui::Context) {
        let Some(&idx) = self.selected.iter().next() else {
            return;
        };
        let Some(row) = self.rows.get(idx).cloned() else {
            return;
        };
        if row.is_parent {
            return;
        }
        if let Some(ref info) = self.open_archive {
            if row.is_dir {
                self.archive_inner_dir = row.full_path_or_member;
                self.refresh_listing();
                return;
            }
            match read_archive_entry_bytes(&info.path, &row.full_path_or_member, self.default_password.as_deref()) {
                Ok(bytes) => {
                    self.viewer_dlg.open_bytes(
                        ctx,
                        row.name,
                        bytes,
                        self.config.viewer_word_wrap,
                        self.config.viewer_font_size,
                    );
                }
                Err(e) => {
                    self.status_message = Some(format!("View error: {e:#}"));
                }
            }
        } else {
            let p = PathBuf::from(&row.full_path_or_member);
            if row.is_dir {
                self.navigate_disk(p, true);
            } else if row.is_archive {
                self.open_archive_path(&p, true);
            } else if let Ok(bytes) = std::fs::read(&p) {
                self.viewer_dlg.open_bytes(
                    ctx,
                    row.name,
                    bytes,
                    self.config.viewer_word_wrap,
                    self.config.viewer_font_size,
                );
            }
        }
    }

    fn action_delete_selected(&mut self) {
        if let Some(ref info) = self.open_archive {
            let targets = self.selected_archive_members();
            if targets.is_empty() {
                return;
            }
            match delete_archive_entries(&info.path, &targets, self.default_password.as_deref()) {
                Ok(n) => {
                    self.status_message = Some(format!("Deleted {n} item(s) from archive"));
                    let p = info.path.clone();
                    self.open_archive_path(&p, false);
                }
                Err(e) => self.status_message = Some(format!("Delete failed: {e:#}")),
            }
        } else {
            let paths = self.selected_disk_paths();
            let mut removed = 0usize;
            for p in paths {
                if move_to_recycle_bin(&p).is_ok() {
                    removed += 1;
                }
            }
            if removed > 0 {
                self.status_message = Some(format!("Moved {removed} item(s) to Recycle Bin"));
                self.refresh_listing();
            }
        }
    }

    fn any_modal_open(&self) -> bool {
        self.add_dlg.open
            || self.extract_dlg.open
            || (self.progress_dlg.active && !self.progress_dlg.minimized)
            || self.viewer_dlg.open
            || self.info_dlg.open
            || self.sfx_dlg.open
            || self.settings_dlg.open
            || self.wizard_dlg.open
            || self.find_dlg.open
            || self.convert_dlg.open
            || self.repair_dlg.open
            || self.report_dlg.open
            || self.bench_dlg.open
            || self.virus_dlg.open
            || self.pwd_prompt.open
            || self.org_passwords.open
            || self.elevation_prompt_open
            || self.managers.profiles_open
            || self.managers.favorites_open
            || self.managers.fav_add_open
            || self.managers.themes_open
            || self.managers.group_select_open
            || self.managers.rename_open
            || self.managers.comment_open
            || self.managers.log_open
            || self.managers.about_open
            || self.managers.help_open
    }

    fn resolve_archive_password(&self, path: &Path) -> Option<String> {
        if let Some(ref dp) = self.default_password {
            return Some(dp.clone());
        }
        if let Ok(v) = load_vault(None) {
            if let Some(first) = candidate_passwords_for_archive(&v, path).into_iter().next() {
                return Some(first);
            }
        }
        None
    }

    fn action_copy_or_cut(&mut self, effect: ClipboardEffect) {
        if let Some(ref info) = self.open_archive {
            let members = self.selected_archive_members();
            if members.is_empty() {
                return;
            }
            if effect == ClipboardEffect::Move
                && (info.is_locked
                    || !matches!(
                        info.format,
                        rarust_core::format::ArchiveFormat::Rar5
                            | rarust_core::format::ArchiveFormat::Zip
                    ))
            {
                self.status_message = Some(
                    "Cut is not supported on locked or read-only archives (use Copy instead)."
                        .into(),
                );
                return;
            }
            let arc_path = info.path.clone();
            let pwd = self.resolve_archive_password(&arc_path);
            match stage_archive_entries_for_clipboard(
                &arc_path,
                &members,
                pwd.as_deref(),
                &self.config.prohibited_extract_types,
                false,
            ) {
                Ok(staged) => {
                    let clip_res = set_clipboard_files(&staged, effect);
                    self.clipboard_files = staged.clone();
                    self.clipboard_effect = effect;
                    self.cut_disk_paths.clear();
                    self.cut_archive_source = if effect == ClipboardEffect::Move {
                        Some((arc_path, members.clone(), staged.clone()))
                    } else {
                        None
                    };
                    let verb = if effect == ClipboardEffect::Move {
                        "Cut"
                    } else {
                        "Copied"
                    };
                    let suffix = if clip_res.is_ok() { "" } else { " (internal clipboard)" };
                    self.status_message =
                        Some(format!("{verb} {} archive item(s){suffix}", staged.len()));
                }
                Err(e) => {
                    self.status_message = Some(format!("Clipboard stage failed: {e:#}"));
                }
            }
        } else {
            let paths = self.selected_disk_paths();
            if paths.is_empty() {
                return;
            }
            let clip_res = set_clipboard_files(&paths, effect);
            self.clipboard_files = paths.clone();
            self.clipboard_effect = effect;
            self.cut_archive_source = None;
            self.cut_disk_paths = if effect == ClipboardEffect::Move {
                paths.clone()
            } else {
                Vec::new()
            };
            let verb = if effect == ClipboardEffect::Move {
                "Cut"
            } else {
                "Copied"
            };
            let suffix = if clip_res.is_ok() { "" } else { " (internal clipboard)" };
            self.status_message = Some(format!("{verb} {} item(s){suffix}", paths.len()));
        }
    }

    fn action_paste(&mut self) {
        let (sources, os_effect) = match get_clipboard_files() {
            Ok(Some((paths, eff))) if !paths.is_empty() => (paths, eff),
            _ => {
                if self.clipboard_files.is_empty() {
                    self.status_message = Some("Clipboard has no files to paste.".into());
                    return;
                }
                (self.clipboard_files.clone(), self.clipboard_effect)
            }
        };

        let cut_archive_matches = self
            .cut_archive_source
            .as_ref()
            .is_some_and(|(_, _, staged)| {
                sources.len() == staged.len()
                    && sources.iter().zip(staged.iter()).all(|(a, b)| a == b)
            });
        let effective_mode = if cut_archive_matches {
            ClipboardEffect::Move
        } else {
            os_effect
        };

        if let Some(info) = self.open_archive.clone() {
            if info.is_locked || !info.format.can_create() {
                self.status_message =
                    Some("Cannot paste into locked or read-only archive.".into());
                return;
            }
            let pwd = self.resolve_archive_password(&info.path);
            let inner = self.archive_inner_dir.trim_matches('/').to_string();
            let same_archive_same_dir = if let Some((ref src_arc, ref members, _)) = self.cut_archive_source {
                cut_archive_matches
                    && *src_arc == info.path
                    && members.iter().all(|m| {
                        let norm = m.replace('\\', "/");
                        let trimmed = norm.trim_matches('/');
                        let parent = trimmed.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                        parent.eq_ignore_ascii_case(&inner)
                    })
            } else {
                false
            };
            if same_archive_same_dir {
                self.cut_archive_source = None;
                self.status_message = Some("Items are already in this archive folder.".into());
                return;
            }

            let res = self.paste_paths_into_archive(&info, &inner, &sources, pwd.as_deref());
            match res {
                Ok(cnt) => {
                    if effective_mode == ClipboardEffect::Move {
                        if let Some((src_arc, members, _)) = self.cut_archive_source.take() {
                            let src_pwd = self.resolve_archive_password(&src_arc);
                            let _ = delete_archive_entries(&src_arc, &members, src_pwd.as_deref());
                        } else {
                            for src in &sources {
                                if src.is_dir() {
                                    let _ = std::fs::remove_dir_all(src);
                                } else if src.is_file() {
                                    let _ = std::fs::remove_file(src);
                                }
                            }
                        }
                        self.cut_disk_paths.clear();
                        self.clipboard_files.clear();
                    }
                    self.open_archive_path(&info.path, false);
                    self.status_message = Some(format!("Added {cnt} item(s) into archive."));
                }
                Err(e) => {
                    self.status_message = Some(format!("Paste into archive failed: {e:#}"));
                }
            }
        } else {
            let dest_dir = self.current_dir.clone();
            if cut_archive_matches {
                match copy_or_move_paths(&sources, &dest_dir, ClipboardEffect::Copy) {
                    Ok(cnt) => {
                        if let Some((src_arc, members, _)) = self.cut_archive_source.take() {
                            let src_pwd = self.resolve_archive_password(&src_arc);
                            let _ = delete_archive_entries(&src_arc, &members, src_pwd.as_deref());
                        }
                        self.cut_disk_paths.clear();
                        self.clipboard_files.clear();
                        self.refresh_listing();
                        self.status_message =
                            Some(format!("Moved {cnt} item(s) from archive to folder."));
                    }
                    Err(e) => {
                        self.status_message = Some(format!("Paste failed: {e:#}"));
                    }
                }
            } else {
                match copy_or_move_paths(&sources, &dest_dir, effective_mode) {
                    Ok(cnt) => {
                        if effective_mode == ClipboardEffect::Move {
                            self.cut_disk_paths.clear();
                            self.clipboard_files.clear();
                        }
                        self.refresh_listing();
                        let verb = if effective_mode == ClipboardEffect::Move {
                            "Moved"
                        } else {
                            "Pasted"
                        };
                        self.status_message = Some(format!("{verb} {cnt} item(s)."));
                    }
                    Err(e) => {
                        self.status_message = Some(format!("Paste failed: {e:#}"));
                    }
                }
            }
        }
    }

    fn paste_paths_into_archive(
        &self,
        info: &ArchiveInfo,
        inner_dir: &str,
        sources: &[PathBuf],
        pwd: Option<&str>,
    ) -> anyhow::Result<usize> {
        let existing: Vec<PathBuf> = sources.iter().filter(|p| p.exists()).cloned().collect();
        if existing.is_empty() {
            anyhow::bail!("No existing files or folders on clipboard");
        }
        let ctrl = OperationControl::new();
        let sink = NoopProgress;
        let opts = CreateOptions {
            format: info.format,
            method: 3,
            path_mode: PathMode::Relative,
            password: pwd.map(str::to_string),
            ..Default::default()
        };

        if info.format == rarust_core::format::ArchiveFormat::Rar5 {
            if inner_dir.is_empty() {
                create_or_update_archive(&info.path, &existing, None, &opts, &ctrl, &sink)?;
            } else {
                let wrap = rarust_core::shell::allocate_clipboard_staging_dir()?;
                let target_sub = wrap.join(inner_dir);
                copy_or_move_paths(&existing, &target_sub, ClipboardEffect::Copy)?;
                let mut staged_items = Vec::new();
                for ent in std::fs::read_dir(&target_sub)? {
                    staged_items.push(ent?.path());
                }
                let res = create_or_update_archive(
                    &info.path,
                    &staged_items,
                    Some(&wrap),
                    &opts,
                    &ctrl,
                    &sink,
                );
                let _ = std::fs::remove_dir_all(&wrap);
                res?;
            }
        } else {
            let rebuild = rarust_core::shell::allocate_clipboard_staging_dir()?;
            if !info.entries.is_empty() {
                let ext_opts = ExtractOptions {
                    dest_dir: rebuild.clone(),
                    overwrite_mode: rarust_core::archive::OverwriteMode::OverwriteAll,
                    path_mode: PathMode::Relative,
                    remove_redundant_folders: false,
                    password: pwd.map(str::to_string),
                    ..Default::default()
                };
                if let Err(e) = extract_archive(&info.path, &ext_opts, &ctrl, &sink) {
                    let _ = std::fs::remove_dir_all(&rebuild);
                    return Err(e);
                }
            }
            let target_sub = if inner_dir.is_empty() {
                rebuild.clone()
            } else {
                rebuild.join(inner_dir)
            };
            copy_or_move_paths(&existing, &target_sub, ClipboardEffect::Copy)?;
            let mut children = Vec::new();
            for ent in std::fs::read_dir(&rebuild)? {
                children.push(ent?.path());
            }
            let res = create_or_update_archive(
                &info.path,
                &children,
                Some(&rebuild),
                &opts,
                &ctrl,
                &sink,
            );
            let _ = std::fs::remove_dir_all(&rebuild);
            res?;
        }
        Ok(existing.len())
    }

    fn action_copy_full_names(&self) {
        let list: Vec<String> = self
            .selected
            .iter()
            .filter_map(|&i| self.rows.get(i))
            .map(|r| r.full_path_or_member.clone())
            .collect();
        if !list.is_empty() {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(list.join("\n"));
            }
        }
    }

    fn move_row_selection(&mut self, target: usize, shift: bool) {
        if self.rows.is_empty() {
            return;
        }
        let target = target.min(self.rows.len() - 1);
        if shift {
            let anchor = self.selection_anchor.or(self.last_clicked_row).unwrap_or(target);
            self.selection_anchor = Some(anchor);
            let lo = anchor.min(target);
            let hi = anchor.max(target);
            self.selected.clear();
            for j in lo..=hi {
                if self.rows.get(j).is_some_and(|r| !r.is_parent) {
                    self.selected.insert(j);
                }
            }
            if self.selected.is_empty() {
                self.selected.insert(target);
            }
        } else {
            self.selected.clear();
            self.selected.insert(target);
            self.selection_anchor = Some(target);
        }
        self.last_clicked_row = Some(target);
        self.scroll_to_row_idx = Some(target);
    }

    fn open_info_dialog(&mut self) {
        if let Some(ref info) = self.open_archive {
            self.info_dlg.open_archive_info(info.clone());
        } else if let Some(first_arc) = self.selected.iter().filter_map(|&i| self.rows.get(i)).find(|r| r.is_archive) {
            if let Ok(info) = inspect_archive(Path::new(&first_arc.full_path_or_member), self.default_password.as_deref()) {
                self.info_dlg.open_archive_info(info);
            }
        } else {
            let paths = self.selected_disk_paths();
            let targets = if paths.is_empty() {
                vec![self.current_dir.clone()]
            } else {
                paths
            };
            self.info_dlg.open_folder_info(targets);
        }
    }

    fn active_archive_target(&self) -> Option<PathBuf> {
        self.open_archive
            .as_ref()
            .map(|a| a.path.clone())
            .or_else(|| {
                self.selected
                    .iter()
                    .filter_map(|&i| self.rows.get(i))
                    .find(|r| r.is_archive)
                    .map(|r| PathBuf::from(&r.full_path_or_member))
            })
    }

    fn execute_toolbar_action(&mut self, ctx: &egui::Context, name: &str) {
        match name {
            "Add" => self.open_add_dialog(),
            "ExtractTo" => self.open_extract_dialog(),
            "Extract" => self.extract_without_confirmation(ctx),
            "Test" => self.action_test_selected(ctx),
            "View" => self.action_view_selected(ctx),
            "Delete" => self.action_delete_selected(),
            "Find" => {
                self.find_dlg.area_str = self.current_dir.to_string_lossy().to_string();
                self.find_dlg.open = true;
            }
            "Wizard" => {
                self.wizard_dlg.step = 0;
                self.wizard_dlg.open = true;
            }
            "Info" => self.open_info_dialog(),
            "Repair" => {
                if let Some(arc) = self.active_archive_target() {
                    self.repair_dlg.archive_path = arc.to_string_lossy().to_string();
                }
                self.repair_dlg.open = true;
            }
            "Comment" => {
                if let Some(arc) = self.active_archive_target() {
                    self.managers.comment_archive = arc;
                    self.managers.comment_text = self.open_archive.as_ref().and_then(|i| i.comment.clone()).unwrap_or_default();
                    self.managers.comment_open = true;
                }
            }
            "Protect" => {
                if let Some(arc) = self.active_archive_target() {
                    let _ = protect_archive_file(&arc, 3, self.default_password.as_deref());
                    self.refresh_active_after_modify(&arc);
                }
            }
            "Lock" => {
                if let Some(arc) = self.active_archive_target() {
                    let _ = lock_archive_file(&arc, self.default_password.as_deref());
                    self.refresh_active_after_modify(&arc);
                }
            }
            "SFX" => {
                if let Some(arc) = self.active_archive_target() {
                    self.sfx_dlg.open_for_archive(arc);
                }
            }
            "Convert" => {
                if let Some(arc) = self.active_archive_target() {
                    self.convert_dlg.archives = vec![arc];
                } else {
                    self.convert_dlg.archives = self.selected_disk_paths().into_iter().filter(|p| is_known_archive_extension(p)).collect();
                }
                self.convert_dlg.open = true;
            }
            "Benchmark" => {
                self.bench_dlg.open = true;
                self.bench_dlg.start(ctx);
            }
            "VirusScan" => {
                if let Some(arc) = self.active_archive_target() {
                    self.virus_dlg.open_for(arc, &self.config);
                }
            }
            "Report" => {
                let t = if let Some(arc) = self.active_archive_target() {
                    vec![arc]
                } else {
                    let s = self.selected_disk_paths();
                    if s.is_empty() { vec![self.current_dir.clone()] } else { s }
                };
                self.report_dlg.targets = t;
                self.report_dlg.open = true;
            }
            "Print" => self.action_print_selected(),
            "Exit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
    }

    fn action_print_selected(&mut self) {
        if let Some(info) = &self.open_archive {
            if let Some(member) = self.selected_archive_members().first() {
                if let Ok(bytes) = read_archive_entry_bytes(&info.path, member, self.default_password.as_deref()) {
                    let tmp = std::env::temp_dir().join("rarust_print.txt");
                    if std::fs::write(&tmp, &bytes).is_ok() {
                        let _ = print_file_native(&tmp);
                    }
                }
            }
        } else if let Some(first) = self.selected_disk_paths().first() {
            if first.is_file() {
                let _ = print_file_native(first);
            }
        }
    }

    fn refresh_active_after_modify(&mut self, arc: &Path) {
        if self.open_archive.as_ref().is_some_and(|a| a.path == arc) {
            self.open_archive_path(arc, false);
        } else {
            self.refresh_listing();
        }
    }

    fn handle_gui_action(&mut self, ctx: &egui::Context, action: GuiAction) {
        match action {
            GuiAction::StartCreate { dest, sources, base_dir, options } => {
                self.spawn_create_job(ctx, dest, sources, base_dir, options);
            }
            GuiAction::StartExtract { archive, options } => {
                self.spawn_extract_job(ctx, archive, options);
            }
            GuiAction::OpenSfxForAdd => {
                self.sfx_dlg.open_for_add(self.add_dlg.sfx_config.clone());
            }
            GuiAction::OpenSfxForArchive(arc) => {
                self.sfx_dlg.open_for_archive(arc);
            }
            GuiAction::ApplySfxToArchive { archive, add_sfx, cfg } => {
                match toggle_archive_sfx(&archive, add_sfx, Some(&cfg), self.default_password.as_deref()) {
                    Ok(out) => {
                        self.status_message = Some(format!("SFX output: {}", out.display()));
                        self.refresh_listing();
                    }
                    Err(e) => self.status_message = Some(format!("SFX failed: {e:#}")),
                }
            }
            GuiAction::RefreshCurrentView => {
                if let Some(p) = self.open_archive.as_ref().map(|a| a.path.clone()) {
                    self.open_archive_path(&p, false);
                } else {
                    self.refresh_listing();
                }
            }
            GuiAction::NavigateTo(p) => {
                if p.is_file() && (is_known_archive_extension(&p) || detect_format(&p).is_some()) {
                    self.open_archive_path(&p, true);
                } else if p.is_dir() {
                    self.navigate_disk(p, true);
                }
            }
            GuiAction::OpenFindHit(hit) => {
                if let (Some(arc), Some(ent)) = (hit.archive_path, hit.entry_name) {
                    if let Ok(bytes) = read_archive_entry_bytes(&arc, &ent, self.default_password.as_deref()) {
                        self.viewer_dlg.open_bytes(ctx, ent, bytes, self.config.viewer_word_wrap, self.config.viewer_font_size);
                    }
                } else {
                    let p = PathBuf::from(&hit.file_path);
                    if let Ok(bytes) = std::fs::read(&p) {
                        self.viewer_dlg.open_bytes(ctx, hit.file_path, bytes, self.config.viewer_word_wrap, self.config.viewer_font_size);
                    }
                }
            }
            GuiAction::SaveArchiveComment { archive, comment } => {
                match set_archive_comment(&archive, comment, self.default_password.as_deref()) {
                    Ok(()) => {
                        self.status_message = Some("Comment updated.".into());
                        self.refresh_active_after_modify(&archive);
                    }
                    Err(e) => self.status_message = Some(format!("Comment error: {e:#}")),
                }
            }
            GuiAction::ProtectArchive { archive, percent } => {
                match protect_archive_file(&archive, percent, self.default_password.as_deref()) {
                    Ok(()) => {
                        self.status_message = Some(format!("Added {percent}% recovery record."));
                        self.refresh_active_after_modify(&archive);
                    }
                    Err(e) => self.status_message = Some(format!("Protect error: {e:#}")),
                }
            }
            GuiAction::CreateRecoveryVolumes { archive, count } => {
                let _ = create_recovery_volumes(&[archive.clone()], count);
                self.refresh_active_after_modify(&archive);
            }
            GuiAction::LockArchive(archive) => {
                match lock_archive_file(&archive, self.default_password.as_deref()) {
                    Ok(()) => {
                        self.status_message = Some("Archive locked.".into());
                        self.refresh_active_after_modify(&archive);
                    }
                    Err(e) => self.status_message = Some(format!("Lock error: {e:#}")),
                }
            }
            GuiAction::RenameItem { old_name, new_name } => {
                if let Some(ref info) = self.open_archive {
                    let p = info.path.clone();
                    match rename_archive_entry(&p, &old_name, &new_name, self.default_password.as_deref()) {
                        Ok(_) => self.open_archive_path(&p, false),
                        Err(e) => self.status_message = Some(format!("Rename error: {e:#}")),
                    }
                } else {
                    let src = self.current_dir.join(&old_name);
                    let dst = self.current_dir.join(&new_name);
                    if std::fs::rename(src, dst).is_ok() {
                        self.refresh_listing();
                    }
                }
            }
            GuiAction::SelectByMask { mask, select } => {
                let gs = build_mask_set(&mask);
                for (i, r) in self.rows.iter().enumerate() {
                    if !r.is_parent && gs.is_match(&r.name) {
                        if select {
                            self.selected.insert(i);
                        } else {
                            self.selected.remove(&i);
                        }
                    }
                }
            }
            GuiAction::ApplyConfig(new_cfg) => {
                self.config = new_cfg;
                let _ = save_config(&self.config);
                ensure_fonts_for_language(ctx, self.config.language);
                self.palette = resolve_theme(self.config.color_mode, &self.config.active_theme);
                apply_theme_to_ctx(ctx, &self.palette);
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.config.always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                }));
                self.refresh_listing();
            }
            GuiAction::SaveProfile(prof) => {
                self.config.profiles.push(prof);
                let _ = save_config(&self.config);
            }
            GuiAction::AddFavorite(fav) => {
                self.config.favorites.push(fav);
                let _ = save_config(&self.config);
            }
            GuiAction::SetDefaultPassword(p) => {
                self.default_password = p;
            }
            GuiAction::RetryWithPassword(p) => {
                self.default_password = Some(p);
                if let Some(arc) = self.pending_archive_retry.take() {
                    self.open_archive_path(&arc, true);
                }
            }
            GuiAction::TriggerWhenDone(wd) => {
                if wd == WhenDoneAction::ExitRaRust {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.pending_when_done = Some((wd, std::time::Instant::now()));
                }
            }
            GuiAction::OpenProfilesManager => {
                self.managers.profiles_open = true;
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let modal_open = self.any_modal_open();
        let mut trigger_tb: Option<&'static str> = None;
        let mut alt_c = false;
        ctx.input(|i| {
            if i.modifiers.alt && !modal_open {
                if i.key_pressed(egui::Key::A) { trigger_tb = Some("Add"); }
                if i.key_pressed(egui::Key::E) { trigger_tb = Some("ExtractTo"); }
                if i.key_pressed(egui::Key::T) { trigger_tb = Some("Test"); }
                if i.key_pressed(egui::Key::V) { trigger_tb = Some("View"); }
                if i.key_pressed(egui::Key::W) { trigger_tb = Some("Extract"); }
                if i.key_pressed(egui::Key::M) { trigger_tb = Some("Comment"); }
                if i.key_pressed(egui::Key::P) { trigger_tb = Some("Protect"); }
                if i.key_pressed(egui::Key::L) { trigger_tb = Some("Lock"); }
                if i.key_pressed(egui::Key::D) { trigger_tb = Some("VirusScan"); }
                if i.key_pressed(egui::Key::Q) { trigger_tb = Some("Convert"); }
                if i.key_pressed(egui::Key::R) { trigger_tb = Some("Repair"); }
                if i.key_pressed(egui::Key::X) { trigger_tb = Some("SFX"); }
                if i.key_pressed(egui::Key::I) { trigger_tb = Some("Info"); }
                if i.key_pressed(egui::Key::G) { trigger_tb = Some("Report"); }
                if i.key_pressed(egui::Key::B) { trigger_tb = Some("Benchmark"); }
                if i.key_pressed(egui::Key::C) { alt_c = true; }
            }
        });
        if let Some(tb) = trigger_tb {
            self.execute_toolbar_action(ctx, tb);
        }
        if alt_c {
            self.action_copy_full_names();
        }

        if modal_open || ctx.egui_wants_keyboard_input() {
            return;
        }

        let (
            ctrl_o,
            ctrl_p,
            ctrl_a,
            ctrl_c,
            ctrl_x,
            ctrl_v,
            ctrl_s,
            ctrl_f,
            ctrl_t,
            ctrl_h,
            ctrl_l,
            f2,
            f3,
            del,
            plus,
            minus,
            enter,
            backspace,
            arrow_up,
            arrow_down,
            home,
            end,
            shift_held,
        ) = ctx.input(|i| {
            let cmd = i.modifiers.ctrl || i.modifiers.mac_cmd;
            (
                cmd && i.key_pressed(egui::Key::O),
                cmd && i.key_pressed(egui::Key::P),
                cmd && i.key_pressed(egui::Key::A),
                cmd && i.key_pressed(egui::Key::C),
                cmd && i.key_pressed(egui::Key::X),
                cmd && i.key_pressed(egui::Key::V),
                cmd && i.key_pressed(egui::Key::S),
                cmd && i.key_pressed(egui::Key::F),
                cmd && i.key_pressed(egui::Key::T),
                cmd && i.key_pressed(egui::Key::H),
                cmd && i.key_pressed(egui::Key::L),
                i.key_pressed(egui::Key::F2),
                i.key_pressed(egui::Key::F3),
                i.key_pressed(egui::Key::Delete),
                i.key_pressed(egui::Key::Plus),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Backspace),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Home),
                i.key_pressed(egui::Key::End),
                i.modifiers.shift,
            )
        });

        if ctrl_o {
            if let Some(p) = rfd::FileDialog::new().pick_file() {
                self.open_archive_path(&p, true);
            }
        }
        if ctrl_p {
            self.pwd_prompt.is_default_pwd_mode = true;
            self.pwd_prompt.open = true;
        }
        if ctrl_a {
            self.selected.clear();
            for (i, r) in self.rows.iter().enumerate() {
                if !r.is_parent {
                    self.selected.insert(i);
                }
            }
        }
        if ctrl_c {
            self.action_copy_or_cut(ClipboardEffect::Copy);
        }
        if ctrl_x {
            self.action_copy_or_cut(ClipboardEffect::Move);
        }
        if ctrl_v {
            self.action_paste();
        }
        if ctrl_s {
            self.settings_dlg.open_with(&self.config);
        }
        if ctrl_f {
            self.managers.fav_draft.folder_or_archive = self.address_input.clone();
            self.managers.fav_draft.description = self.current_dir.file_name().and_then(|s| s.to_str()).unwrap_or("Favorite").into();
            self.managers.fav_add_open = true;
        }
        if ctrl_t {
            if self.open_archive.is_some() {
                self.config.show_archive_tree = !self.config.show_archive_tree;
            } else {
                self.config.show_disk_tree = !self.config.show_disk_tree;
            }
            let _ = save_config(&self.config);
        }
        if ctrl_h {
            self.config.flat_view = !self.config.flat_view;
            self.refresh_listing();
        }
        if ctrl_l {
            self.managers.log_text = read_log();
            self.managers.log_open = true;
        }
        if f2 {
            if let Some(&idx) = self.selected.iter().next() {
                if let Some(r) = self.rows.get(idx) {
                    if !r.is_parent {
                        self.managers.rename_old = if self.open_archive.is_some() { r.full_path_or_member.clone() } else { r.name.clone() };
                        self.managers.rename_new = self.managers.rename_old.clone();
                        self.managers.rename_open = true;
                    }
                }
            }
        }
        if f3 {
            self.execute_toolbar_action(ctx, "Find");
        }
        if del {
            self.action_delete_selected();
        }
        if plus {
            self.managers.group_select_mode = true;
            self.managers.group_select_open = true;
        }
        if minus {
            self.managers.group_select_mode = false;
            self.managers.group_select_open = true;
        }
        if backspace {
            self.go_up();
        }
        if enter {
            let focus_idx = self.last_clicked_row.or_else(|| self.selected.iter().copied().min());
            if let Some(idx) = focus_idx {
                self.action_activate_row(idx);
            }
        }
        if !self.rows.is_empty() {
            let cur = self
                .last_clicked_row
                .or_else(|| self.selected.iter().copied().min())
                .unwrap_or(0)
                .min(self.rows.len() - 1);
            if arrow_up {
                self.move_row_selection(cur.saturating_sub(1), shift_held);
            } else if arrow_down {
                self.move_row_selection((cur + 1).min(self.rows.len() - 1), shift_held);
            } else if home {
                let first = if self.rows.first().is_some_and(|r| r.is_parent) && self.rows.len() > 1 {
                    1
                } else {
                    0
                };
                self.move_row_selection(first, shift_held);
            } else if end {
                self.move_row_selection(self.rows.len() - 1, shift_held);
            }
        }
    }

    fn render_menu_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang();
        let in_arc = self.open_archive.is_some();

        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
        ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::ZERO;
        ui.visuals_mut().widgets.hovered.corner_radius = egui::CornerRadius::ZERO;
        ui.visuals_mut().widgets.open.corner_radius = egui::CornerRadius::ZERO;

        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr(lang, "menu_file"), |ui| {
                if ui.button(format!("{} (Ctrl+O)", tr(lang, "open_archive"))).clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_file() {
                        self.open_archive_path(&p, true);
                    }
                    ui.close();
                }
                if ui.add_enabled(in_arc, egui::Button::new(tr(lang, "save_copy_as"))).clicked() {
                    if let Some(ref info) = self.open_archive {
                        if let Some(dest) = rfd::FileDialog::new().set_file_name("copy.rar").save_file() {
                            let _ = std::fs::copy(&info.path, dest);
                        }
                    }
                    ui.close();
                }
                ui.menu_button(format!("{} (Ctrl+D)", tr(lang, "change_drive")), |ui| {
                    for root in list_root_drives() {
                        let label = root.to_string_lossy().to_string();
                        if ui.button(&label).clicked() {
                            self.navigate_disk(root, true);
                            ui.close();
                        }
                    }
                });
                if ui.button(format!("{} (Ctrl+P)", tr(lang, "set_default_pwd"))).clicked() {
                    self.pwd_prompt.is_default_pwd_mode = true;
                    self.pwd_prompt.open = true;
                    ui.close();
                }
                ui.separator();
                let has_non_parent_sel = self
                    .selected
                    .iter()
                    .any(|&i| self.rows.get(i).is_some_and(|r| !r.is_parent));
                if ui
                    .add_enabled(
                        has_non_parent_sel,
                        egui::Button::new(format!("{} (Ctrl+C)", tr(lang, "copy_files"))),
                    )
                    .clicked()
                {
                    self.action_copy_or_cut(ClipboardEffect::Copy);
                    ui.close();
                }
                if ui
                    .add_enabled(
                        has_non_parent_sel,
                        egui::Button::new(format!("{} (Ctrl+X)", tr(lang, "cut_files"))),
                    )
                    .clicked()
                {
                    self.action_copy_or_cut(ClipboardEffect::Move);
                    ui.close();
                }
                if ui
                    .button(format!("{} (Ctrl+V)", tr(lang, "paste_files")))
                    .clicked()
                {
                    self.action_paste();
                    ui.close();
                }
                if ui
                    .button(format!("{} (Alt+C)", tr(lang, "copy_full_names")))
                    .clicked()
                {
                    self.action_copy_full_names();
                    ui.close();
                }
                ui.separator();
                if ui.button(format!("{} (Ctrl+A)", tr(lang, "select_all"))).clicked() {
                    for (i, r) in self.rows.iter().enumerate() {
                        if !r.is_parent {
                            self.selected.insert(i);
                        }
                    }
                    ui.close();
                }
                if ui.button(format!("{} (+)", tr(lang, "select_group"))).clicked() {
                    self.managers.group_select_mode = true;
                    self.managers.group_select_open = true;
                    ui.close();
                }
                if ui.button(format!("{} (-)", tr(lang, "deselect_group"))).clicked() {
                    self.managers.group_select_mode = false;
                    self.managers.group_select_open = true;
                    ui.close();
                }
                if ui.button(tr(lang, "invert_selection")).clicked() {
                    let mut next = HashSet::new();
                    for (i, r) in self.rows.iter().enumerate() {
                        if !r.is_parent && !self.selected.contains(&i) {
                            next.insert(i);
                        }
                    }
                    self.selected = next;
                    ui.close();
                }
                ui.separator();
                if ui.button(tr(lang, "exit")).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close();
                }
            });

            ui.menu_button(tr(lang, "menu_commands"), |ui| {
                for (key, sc, tb) in [
                    ("add_to_archive", "Alt+A", "Add"),
                    ("extract_to_folder", "Alt+E", "ExtractTo"),
                    ("test_archived_files", "Alt+T", "Test"),
                    ("view_file", "Alt+V", "View"),
                    ("delete_file", "Del", "Delete"),
                ] {
                    if ui.button(format!("{} ({sc})", tr(lang, key))).clicked() {
                        self.execute_toolbar_action(ctx, tb);
                        ui.close();
                    }
                }
                if ui.button(format!("{} (F2)", tr(lang, "rename_file"))).clicked() {
                    if let Some(&idx) = self.selected.iter().next() {
                        if let Some(r) = self.rows.get(idx) {
                            if !r.is_parent {
                                self.managers.rename_old = if in_arc { r.full_path_or_member.clone() } else { r.name.clone() };
                                self.managers.rename_new = self.managers.rename_old.clone();
                                self.managers.rename_open = true;
                            }
                        }
                    }
                    ui.close();
                }
                if ui.button(tr(lang, "print_file")).clicked() {
                    self.execute_toolbar_action(ctx, "Print");
                    ui.close();
                }
                ui.separator();
                if ui.button(format!("{} (Alt+W)", tr(lang, "extract_no_confirm"))).clicked() {
                    self.execute_toolbar_action(ctx, "Extract");
                    ui.close();
                }
                if ui.button(format!("{} (Alt+M)", tr(lang, "add_archive_comment"))).clicked() {
                    self.execute_toolbar_action(ctx, "Comment");
                    ui.close();
                }
                if ui.button(format!("{} (Alt+P)", tr(lang, "protect_archive"))).clicked() {
                    self.execute_toolbar_action(ctx, "Protect");
                    ui.close();
                }
                if ui.button(format!("{} (Alt+L)", tr(lang, "lock_archive"))).clicked() {
                    self.execute_toolbar_action(ctx, "Lock");
                    ui.close();
                }
            });

            ui.menu_button(tr(lang, "menu_tools"), |ui| {
                for (key, sc, tb) in [
                    ("wizard", "", "Wizard"),
                    ("scan_viruses", "Alt+D", "VirusScan"),
                    ("convert_archives", "Alt+Q", "Convert"),
                    ("repair_archive", "Alt+R", "Repair"),
                    ("convert_to_sfx", "Alt+X", "SFX"),
                    ("find_files", "F3", "Find"),
                    ("show_info", "Alt+I", "Info"),
                    ("generate_report", "Alt+G", "Report"),
                    ("benchmark", "Alt+B", "Benchmark"),
                ] {
                    let lbl = if sc.is_empty() {
                        tr(lang, key).to_string()
                    } else {
                        format!("{} ({sc})", tr(lang, key))
                    };
                    if ui.button(lbl).clicked() {
                        self.execute_toolbar_action(ctx, tb);
                        ui.close();
                    }
                }
            });

            ui.menu_button(tr(lang, "menu_favorites"), |ui| {
                if ui.button(format!("{} (Ctrl+F)", tr(lang, "add_to_favorites"))).clicked() {
                    self.managers.fav_draft = FavoriteItem {
                        folder_or_archive: self.address_input.clone(),
                        archive_subfolder: self.archive_inner_dir.clone(),
                        description: self.current_dir.file_name().and_then(|s| s.to_str()).unwrap_or("Favorite").into(),
                    };
                    self.managers.fav_add_open = true;
                    ui.close();
                }
                if ui.button(tr(lang, "organize_favorites")).clicked() {
                    self.managers.favorites_open = true;
                    ui.close();
                }
                ui.separator();
                if self.config.favorites.is_empty() {
                    ui.weak(tr(lang, "no_favorites"));
                } else {
                    let favs = self.config.favorites.clone();
                    for (i, fav) in favs.iter().enumerate() {
                        if ui.button(format!("Ctrl+{} — {}", i + 1, fav.description)).clicked() {
                            let p = PathBuf::from(&fav.folder_or_archive);
                            if p.is_file() {
                                self.open_archive_path(&p, true);
                            } else {
                                self.navigate_disk(p, true);
                            }
                            ui.close();
                        }
                    }
                }
            });

            ui.menu_button(tr(lang, "menu_options"), |ui| {
                if ui.button(format!("{} (Ctrl+S)", tr(lang, "settings"))).clicked() {
                    self.settings_dlg.open_with(&self.config);
                    ui.close();
                }
                ui.menu_button(tr(lang, "import_export"), |ui| {
                    if ui.button(tr(lang, "import_from_file")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
                            if let Ok(loaded) = import_settings_from(&p) {
                                self.handle_gui_action(ctx, GuiAction::ApplyConfig(loaded));
                            }
                        }
                        ui.close();
                    }
                    if ui.button(tr(lang, "export_to_file")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_file_name("rarust_settings.json").save_file() {
                            let _ = export_settings_to(&self.config, &p);
                        }
                        ui.close();
                    }
                    if ui.button(tr(lang, "create_portable_ini")).clicked() {
                        let _ = create_portable_ini();
                        ui.close();
                    }
                });
                if ui.button(tr(lang, "clear_history")).clicked() {
                    self.config.recent_archives.clear();
                    self.config.path_history.clear();
                    self.config.extract_history.clear();
                    let _ = save_config(&self.config);
                    ui.close();
                }
                ui.separator();
                ui.menu_button(tr(lang, "file_list"), |ui| {
                    if ui.checkbox(&mut self.config.flat_view, format!("{} (Ctrl+H)", tr(lang, "flat_folders_view"))).changed() {
                        self.refresh_listing();
                        ui.close();
                    }
                    if ui.radio_value(&mut self.config.list_view_mode, ListViewMode::List, tr(lang, "list_mode")).changed() {
                        let _ = save_config(&self.config);
                        ui.close();
                    }
                    if ui.radio_value(&mut self.config.list_view_mode, ListViewMode::Details, tr(lang, "details_mode")).changed() {
                        let _ = save_config(&self.config);
                        ui.close();
                    }
                });
                ui.menu_button(tr(lang, "folder_tree"), |ui| {
                    if ui.checkbox(&mut self.config.show_disk_tree, tr(lang, "show_disk_folders")).changed() {
                        let _ = save_config(&self.config);
                    }
                    if ui.checkbox(&mut self.config.show_archive_tree, tr(lang, "show_archive_folders")).changed() {
                        let _ = save_config(&self.config);
                    }
                });
                if ui.button(tr(lang, "themes")).clicked() {
                    self.managers.themes_open = true;
                    ui.close();
                }
                ui.menu_button(format!("{} (Ctrl+E)", tr(lang, "name_encoding")), |ui| {
                    for enc in [
                        "UTF-8",
                        "Windows-1252",
                        "CP437",
                        "Windows-1250",
                        "Windows-1251",
                        "Windows-1254",
                        "Shift-JIS",
                        "GBK",
                        "EUC-KR",
                        "DOS-857",
                    ] {
                        if ui.radio_value(&mut self.config.name_encoding, enc.to_string(), enc).changed() {
                            let _ = save_config(&self.config);
                            ui.close();
                        }
                    }
                });
                if ui.button(tr(lang, "ui_organize_passwords")).clicked() {
                    self.org_passwords.reload();
                    self.org_passwords.open = true;
                    ui.close();
                }
                ui.separator();
                if ui.button(format!("{} (Ctrl+L)", tr(lang, "view_log"))).clicked() {
                    self.managers.log_text = read_log();
                    self.managers.log_open = true;
                    ui.close();
                }
                if ui.button(tr(lang, "clear_log")).clicked() {
                    let _ = clear_log();
                    ui.close();
                }
            });

            ui.menu_button(tr(lang, "menu_help"), |ui| {
                if ui.button(format!("{} (F1)", tr(lang, "help_topics"))).clicked() {
                    self.managers.help_open = true;
                    ui.close();
                }
                if ui.button(tr(lang, "about_rarust")).clicked() {
                    self.managers.about_open = true;
                    ui.close();
                }
            });
        });
    }

    fn render_toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.config.show_main_toolbar {
            return;
        }
        let lang = self.lang();
        let in_arc = self.open_archive.is_some();
        let names = if in_arc {
            self.config.toolbar_inside.clone()
        } else {
            self.config.toolbar_outside.clone()
        };
        let is_large = self.config.toolbar_size == ToolbarSize::Large;
        let icon_px = if is_large { 32.0 } else { 18.0 };
        let show_text = self.config.show_button_text;
        let text_col = ThemePalette::c(self.palette.text);
        let hover_bg = self.palette.hover_bg();
        let hover_stroke = if self.palette.dark {
            egui::Stroke::new(1.0, Color32::from_rgb(0x4A, 0x4A, 0x4A))
        } else {
            egui::Stroke::new(1.0, Color32::from_rgb(0xB0, 0xCB, 0xE8))
        };
        let sep_col = if self.palette.dark {
            Color32::from_rgb(0x4A, 0x4A, 0x4A)
        } else {
            Color32::from_rgb(0xC4, 0xC4, 0xC4)
        };

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            let mut rendered_any = false;
            for name in names {
                let Some(id) = IconId::from_toolbar_name(&name) else {
                    continue;
                };
                if name == "Repair" && rendered_any {
                    let (srect, _) = ui.allocate_exact_size(Vec2::new(6.0, 46.0), egui::Sense::hover());
                    ui.painter().vline(
                        srect.center().x,
                        (srect.top() + 3.0)..=(srect.bottom() - 3.0),
                        egui::Stroke::new(1.0, sep_col),
                    );
                }
                rendered_any = true;
                let label = tr(lang, id.i18n_label_key());
                let tex_id = self.icons.as_ref().and_then(|s| s.get(id)).map(|t| t.id());

                let clicked = if is_large && show_text {
                    let btn_w = ((label.chars().count() as f32 * 6.2) + 14.0).clamp(46.0, 88.0);
                    let desired = Vec2::new(btn_w, 52.0);
                    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().rect(
                                rect,
                                2.0,
                                hover_bg,
                                hover_stroke,
                                egui::StrokeKind::Inside,
                            );
                        }
                        if let Some(tid) = tex_id {
                            let img_rect = egui::Rect::from_center_size(
                                egui::pos2(rect.center().x, rect.top() + 19.0),
                                Vec2::splat(icon_px),
                            );
                            ui.painter().image(
                                tid,
                                img_rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        ui.painter().text(
                            egui::pos2(rect.center().x, rect.bottom() - 9.0),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(11.5),
                            text_col,
                        );
                    }
                    resp.on_hover_text(label).clicked()
                } else if let Some(tid) = tex_id {
                    let img = egui::Image::from_texture((tid, Vec2::splat(icon_px)));
                    if show_text {
                        ui.add(egui::Button::image_and_text(img, label)).clicked()
                    } else {
                        ui.add(egui::Button::image(img)).on_hover_text(label).clicked()
                    }
                } else {
                    ui.button(label).clicked()
                };

                if clicked {
                    self.execute_toolbar_action(ctx, &name);
                }
            }
        });
    }

    fn render_nav_bar(&mut self, ui: &mut egui::Ui) {
        if !self.config.show_address_bar {
            return;
        }
        let lang = self.lang();
        let hover_bg = self.palette.hover_bg();
        let addr_border = self.palette.addr_border();
        let input_bg = ThemePalette::c(self.palette.input_bg);
        let text_col = ThemePalette::c(self.palette.text);
        let muted_col = ThemePalette::c(self.palette.text_muted);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            if self.config.show_up_button {
                if let Some(tex) = self.icons.as_ref().and_then(|i| i.get(IconId::UpLevel)) {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 20.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        ui.painter().rect(
                            rect,
                            2.0,
                            hover_bg,
                            egui::Stroke::new(1.0, addr_border),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let img_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(16.0));
                    ui.painter().image(
                        tex.id(),
                        img_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    if resp.on_hover_text(tr(lang, "parent_folder")).clicked() {
                        self.go_up();
                    }
                }
            }

            let filter_chip_w = if self.filter_text.trim().is_empty() { 0.0 } else { 110.0 };
            let box_w = (ui.available_width() - filter_chip_w).max(120.0);
            let (box_rect, _) = ui.allocate_exact_size(Vec2::new(box_w, 20.0), egui::Sense::hover());
            ui.painter().rect(
                box_rect,
                0.0,
                input_bg,
                egui::Stroke::new(1.0, addr_border),
                egui::StrokeKind::Inside,
            );

            let edit_rect = egui::Rect::from_min_max(
                egui::pos2(box_rect.left() + 4.0, box_rect.top() + 1.0),
                egui::pos2((box_rect.right() - 20.0).max(box_rect.left() + 20.0), box_rect.bottom() - 1.0),
            );
            let mut edit_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(edit_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let resp = edit_ui.add(
                egui::TextEdit::singleline(&mut self.address_input)
                    .frame(egui::Frame::NONE)
                    .font(egui::FontId::proportional(12.0))
                    .text_color(text_col)
                    .desired_width(edit_rect.width()),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let target = PathBuf::from(self.address_input.trim());
                if target.is_file() {
                    self.open_archive_path(&target, true);
                } else if target.is_dir() {
                    self.navigate_disk(target, true);
                }
            }

            let drop_rect = egui::Rect::from_min_max(
                egui::pos2(box_rect.right() - 19.0, box_rect.top() + 1.0),
                egui::pos2(box_rect.right() - 1.0, box_rect.bottom() - 1.0),
            );
            let drop_resp = ui.interact(drop_rect, ui.scope_id().with("addr_dropdown_btn"), egui::Sense::click());
            if drop_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(drop_rect, 0.0, hover_bg);
            }
            ui.painter().text(
                drop_rect.center(),
                egui::Align2::CENTER_CENTER,
                "⌄",
                egui::FontId::proportional(13.0),
                muted_col,
            );
            egui::Popup::menu(&drop_resp).show(|ui| {
                ui.set_min_width(240.0);
                for p in list_root_drives() {
                    let root = p.to_string_lossy().to_string();
                    if ui.button(&root).clicked() {
                        self.navigate_disk(p, true);
                        ui.close();
                    }
                }
                if !self.config.path_history.is_empty() {
                    ui.separator();
                    let hist = self.config.path_history.clone();
                    for hp in hist.into_iter().take(10) {
                        if ui.button(&hp).clicked() {
                            let target = PathBuf::from(&hp);
                            if target.is_file() {
                                self.open_archive_path(&target, true);
                            } else if target.is_dir() {
                                self.navigate_disk(target, true);
                            }
                            ui.close();
                        }
                    }
                }
                if !self.config.recent_archives.is_empty() {
                    ui.separator();
                    let arcs = self.config.recent_archives.clone();
                    for ap in arcs.into_iter().take(6) {
                        if ui.button(&ap).clicked() {
                            let target = PathBuf::from(&ap);
                            if target.is_file() {
                                self.open_archive_path(&target, true);
                            }
                            ui.close();
                        }
                    }
                }
            });

            if !self.filter_text.trim().is_empty() {
                if ui.button(format!("{} ✕", self.filter_text.trim())).clicked() {
                    self.filter_text.clear();
                    self.refresh_listing();
                }
            }
        });
    }

    fn render_folder_tree(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(ref info) = self.open_archive.clone() {
                ui.strong(info.path.file_name().and_then(|s| s.to_str()).unwrap_or("Archive"));
                let mut dirs = HashSet::new();
                for e in &info.entries {
                    let norm = e.name.replace('\\', "/");
                    let parts: Vec<&str> = norm.split('/').collect();
                    if e.is_dir {
                        dirs.insert(norm.trim_matches('/').to_string());
                    } else if parts.len() > 1 {
                        let mut acc = String::new();
                        for seg in &parts[..parts.len() - 1] {
                            if !acc.is_empty() {
                                acc.push('/');
                            }
                            acc.push_str(seg);
                            dirs.insert(acc.clone());
                        }
                    }
                }
                let mut sorted: Vec<String> = dirs.into_iter().filter(|d| !d.is_empty()).collect();
                sorted.sort();
                if ui.selectable_label(self.archive_inner_dir.is_empty(), "/ (Root)").clicked() {
                    self.archive_inner_dir.clear();
                    self.refresh_listing();
                }
                for d in sorted {
                    let depth = d.matches('/').count();
                    ui.horizontal(|ui| {
                        ui.add_space((depth * 12) as f32);
                        let leaf = d.rsplit('/').next().unwrap_or(&d);
                        if ui.selectable_label(self.archive_inner_dir == d, format!("📁 {leaf}")).clicked() {
                            self.archive_inner_dir = d;
                            self.refresh_listing();
                        }
                    });
                }
            } else {
                ui.strong(tr(lang, "ui_folders"));
                for root in list_root_drives() {
                    let label = root.to_string_lossy().to_string();
                    let is_cur_drive = self.current_dir.starts_with(&root);
                    if ui.selectable_label(self.current_dir == root, &label).clicked() {
                        self.navigate_disk(root.clone(), true);
                    }
                    if is_cur_drive {
                        if let Ok(rd) = std::fs::read_dir(&self.current_dir) {
                            let mut subdirs: Vec<PathBuf> = rd
                                .filter_map(|r| r.ok())
                                .map(|e| e.path())
                                .filter(|p| p.is_dir())
                                .take(40)
                                .collect();
                            subdirs.sort();
                            for sd in subdirs {
                                let name = sd.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                                ui.horizontal(|ui| {
                                    ui.add_space(12.0);
                                    if ui.selectable_label(false, format!("📁 {name}")).clicked() {
                                        self.navigate_disk(sd.clone(), true);
                                    }
                                });
                            }
                        }
                    }
                }
            }
        });
    }

    fn render_file_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang();
        let in_arc = self.open_archive.is_some();
        let cols_cfg = if in_arc {
            self.config.columns_inside.clone()
        } else {
            self.config.columns_outside.clone()
        };

        let mut dbl_click_idx: Option<usize> = None;
        let mut click_idx: Option<(usize, bool, bool)> = None;
        let mut ctx_action: Option<&'static str> = None;
        let mut ctx_clip_op: Option<u8> = None;
        let mut visible_rows: Vec<(usize, egui::Rect)> = Vec::new();
        let body_rect;
        let body_interact_rect;

        if self.config.list_view_mode == ListViewMode::List {
            body_rect = ui.available_rect_before_wrap();
            body_interact_rect = egui::Rect::from_min_max(
                body_rect.min,
                egui::pos2(
                    (body_rect.right() - 14.0).max(body_rect.left() + 20.0),
                    body_rect.bottom(),
                ),
            );
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let count = self.rows.len();
                    for i in 0..count {
                        let r = self.rows[i].clone();
                        let is_sel = self.selected.contains(&i);
                        let tex_id = self.row_icon_texture(ctx, &r, in_arc);
                        let btn = if let Some(tid) = tex_id {
                            let img = egui::Image::from_texture((tid, Vec2::splat(16.0)));
                            egui::Button::image_and_text(img, &r.name).frame(false).selected(is_sel)
                        } else {
                            egui::Button::new(&r.name).frame(false).selected(is_sel)
                        };
                        let resp = ui.add(btn);
                        visible_rows.push((i, resp.rect));
                        if self.scroll_to_row_idx == Some(i) {
                            ui.scroll_to_rect(resp.rect, None);
                            self.scroll_to_row_idx = None;
                        }
                        if resp.double_clicked() {
                            dbl_click_idx = Some(i);
                        } else if resp.clicked() {
                            let (ctrl, shift) = ui.input(|inp| (inp.modifiers.ctrl, inp.modifiers.shift));
                            click_idx = Some((i, ctrl, shift));
                        }
                        resp.context_menu(|ui| {
                            if !self.selected.contains(&i) {
                                self.selected.clear();
                                self.selected.insert(i);
                                self.last_clicked_row = Some(i);
                                self.selection_anchor = Some(i);
                            }
                            if ui.button(tr(lang, "tb_view")).clicked() {
                                ctx_action = Some("View");
                                ui.close();
                            }
                            if ui.button(tr(lang, "extract_to_folder")).clicked() {
                                ctx_action = Some("ExtractTo");
                                ui.close();
                            }
                            if ui.button(tr(lang, "add_to_archive")).clicked() {
                                ctx_action = Some("Add");
                                ui.close();
                            }
                            if ui.button(tr(lang, "test_archived_files")).clicked() {
                                ctx_action = Some("Test");
                                ui.close();
                            }
                            if ui.button(tr(lang, "show_info")).clicked() {
                                ctx_action = Some("Info");
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(format!("{} (Ctrl+C)", tr(lang, "ctx_copy"))).clicked() {
                                ctx_clip_op = Some(1);
                                ui.close();
                            }
                            if ui.button(format!("{} (Ctrl+X)", tr(lang, "ctx_cut"))).clicked() {
                                ctx_clip_op = Some(2);
                                ui.close();
                            }
                            if ui.button(format!("{} (Ctrl+V)", tr(lang, "ctx_paste"))).clicked() {
                                ctx_clip_op = Some(3);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(tr(lang, "delete_file")).clicked() {
                                ctx_action = Some("Delete");
                                ui.close();
                            }
                        });
                    }
                });
            });
        } else {
            struct ColSpec {
                idx: usize,
                title: &'static str,
                sort: Option<SortCol>,
                right_align: bool,
            }
            let mut cols: Vec<ColSpec> = vec![ColSpec {
                idx: 0,
                title: tr(lang, "col_name"),
                sort: Some(SortCol::Name),
                right_align: false,
            }];
            if cols_cfg.size {
                cols.push(ColSpec {
                    idx: 1,
                    title: tr(lang, "col_size"),
                    sort: Some(SortCol::Size),
                    right_align: true,
                });
            }
            if in_arc && cols_cfg.packed {
                cols.push(ColSpec {
                    idx: 2,
                    title: tr(lang, "col_packed"),
                    sort: Some(SortCol::Packed),
                    right_align: true,
                });
            }
            if cols_cfg.kind {
                cols.push(ColSpec {
                    idx: 3,
                    title: tr(lang, "col_type"),
                    sort: Some(SortCol::Type),
                    right_align: false,
                });
            }
            if cols_cfg.modified {
                cols.push(ColSpec {
                    idx: 4,
                    title: tr(lang, "col_modified"),
                    sort: Some(SortCol::Modified),
                    right_align: false,
                });
            }
            if cols_cfg.attributes {
                cols.push(ColSpec {
                    idx: 5,
                    title: tr(lang, "col_attr"),
                    sort: None,
                    right_align: false,
                });
            }
            if in_arc && cols_cfg.checksum {
                cols.push(ColSpec {
                    idx: 6,
                    title: tr(lang, "col_crc"),
                    sort: None,
                    right_align: false,
                });
            }

            let panel_rect = ui.available_rect_before_wrap();
            let full_w = panel_rect.width().max(200.0);
            let sum_w: f32 = cols.iter().map(|c| self.col_widths[c.idx]).sum();
            let row_w = full_w.max(sum_w);

            let header_bg = self.palette.header_bg();
            let divider_col = self.palette.divider();
            let grid_col = self.palette.grid_line();
            let text_col = ThemePalette::c(self.palette.text);
            let muted_col = ThemePalette::c(self.palette.text_muted);
            let sel_fill = ThemePalette::c(self.palette.selection_bg);
            let sel_stroke_col = ThemePalette::c(self.palette.accent);
            let hover_fill = self.palette.hover_bg();
            let header_sep = if self.palette.dark {
                Color32::from_rgb(0x3E, 0x3E, 0x3E)
            } else {
                Color32::from_rgb(0xD0, 0xD0, 0xD0)
            };
            let header_hover = if self.palette.dark {
                Color32::from_rgb(0x33, 0x33, 0x33)
            } else {
                Color32::from_rgb(0xE6, 0xEE, 0xF8)
            };
            let font_sz = self.config.list_font_size.clamp(10.0, 18.0);
            let row_h = (font_sz + 6.0).max(18.0);

            ui.spacing_mut().item_spacing.y = 0.0;

            let (hdr_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, 22.0), egui::Sense::hover());
            ui.painter().rect_filled(hdr_rect, 0.0, header_bg);
            ui.painter().hline(
                hdr_rect.left()..=hdr_rect.right(),
                hdr_rect.bottom() - 0.5,
                egui::Stroke::new(1.0, divider_col),
            );

            let mut cur_x = hdr_rect.left();
            let mut col_ranges: Vec<(usize, f32, f32, bool)> = Vec::with_capacity(cols.len());
            for c in &cols {
                let w = self.col_widths[c.idx];
                let x0 = cur_x;
                let x1 = x0 + w;
                col_ranges.push((c.idx, x0, w, c.right_align));

                let col_hdr_rect = egui::Rect::from_min_max(
                    egui::pos2(x0, hdr_rect.top()),
                    egui::pos2((x1 - 3.0).max(x0 + 10.0), hdr_rect.bottom() - 1.0),
                );
                let hresp = ui.interact(col_hdr_rect, ui.scope_id().with(("col_hdr", c.idx)), egui::Sense::click());
                if hresp.hovered() && col_hdr_rect.left() < full_w + hdr_rect.left() {
                    if c.sort.is_some() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    ui.painter().rect_filled(col_hdr_rect, 0.0, header_hover);
                }
                if hresp.clicked() {
                    if let Some(sc) = c.sort {
                        self.toggle_sort(sc);
                    }
                }

                let mut title_txt = c.title.to_string();
                if let Some(sc) = c.sort {
                    if self.sort_col == sc {
                        title_txt.push_str(if self.sort_asc { " ▴" } else { " ▾" });
                    }
                }
                let text_inner = col_hdr_rect.shrink2(Vec2::new(6.0, 0.0));
                if text_inner.width() > 4.0 {
                    let align = if c.right_align {
                        egui::Align2::RIGHT_CENTER
                    } else {
                        egui::Align2::LEFT_CENTER
                    };
                    let pos = if c.right_align {
                        egui::pos2(text_inner.right(), text_inner.center().y)
                    } else {
                        egui::pos2(text_inner.left(), text_inner.center().y)
                    };
                    ui.painter().with_clip_rect(col_hdr_rect).text(
                        pos,
                        align,
                        title_txt,
                        egui::FontId::proportional(font_sz),
                        text_col,
                    );
                }

                ui.painter().vline(
                    x1 - 0.5,
                    (hdr_rect.top() + 2.0)..=(hdr_rect.bottom() - 2.0),
                    egui::Stroke::new(1.0, header_sep),
                );

                let grip_rect = egui::Rect::from_min_max(
                    egui::pos2(x1 - 3.0, hdr_rect.top()),
                    egui::pos2(x1 + 3.0, hdr_rect.bottom()),
                );
                let gresp = ui.interact(grip_rect, ui.scope_id().with(("col_grip", c.idx)), egui::Sense::drag());
                if gresp.hovered() || gresp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                if gresp.dragged() {
                    self.col_widths[c.idx] = (self.col_widths[c.idx] + gresp.drag_delta().x).clamp(48.0, 720.0);
                }

                cur_x = x1;
            }

            let body_top = hdr_rect.bottom();
            let body_bottom = panel_rect.bottom();
            if body_bottom > body_top {
                for &(_, x0, w, _) in &col_ranges {
                    let x_line = x0 + w - 0.5;
                    if x_line > hdr_rect.left() && x_line < hdr_rect.right() {
                        ui.painter().vline(
                            x_line,
                            body_top..=body_bottom,
                            egui::Stroke::new(1.0, grid_col),
                        );
                    }
                }
            }

            let row_count = self.rows.len();
            let show_sec = self.config.show_seconds;
            let exact = self.config.exact_sizes;
            let color_enc = self.config.color_encrypted_compressed;
            let enc_col = ThemePalette::c(self.palette.encrypted_fg);
            let show_chk = self.config.checkboxes;
            let show_grid = self.config.show_grid_lines;
            let cut_arc_members: Option<(PathBuf, Vec<String>)> = self
                .cut_archive_source
                .as_ref()
                .map(|(p, m, _)| (p.clone(), m.clone()));
            let open_arc_path = self.open_archive.as_ref().map(|a| a.path.clone());

            body_rect = ui.available_rect_before_wrap();
            body_interact_rect = egui::Rect::from_min_max(
                body_rect.min,
                egui::pos2(
                    (body_rect.right() - 14.0).max(body_rect.left() + 20.0),
                    body_rect.bottom(),
                ),
            );

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, row_h, row_count, |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if let Some(target_idx) = self.scroll_to_row_idx.take() {
                        let base_y = ui.cursor().top() - (range.start as f32) * row_h;
                        let target_rect = egui::Rect::from_min_size(
                            egui::pos2(ui.cursor().left(), base_y + (target_idx as f32) * row_h),
                            Vec2::new(row_w, row_h),
                        );
                        ui.scroll_to_rect(target_rect, None);
                    }
                    for i in range {
                        let r = self.rows[i].clone();
                        let mut is_sel = self.selected.contains(&i);
                        let is_cut_row = if let Some(ref arc_p) = open_arc_path {
                            cut_arc_members.as_ref().is_some_and(|(cp, members)| {
                                cp == arc_p && members.iter().any(|m| m == &r.full_path_or_member)
                            })
                        } else {
                            let rp = Path::new(&r.full_path_or_member);
                            self.cut_disk_paths.iter().any(|cp| cp == rp)
                        };
                        let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), egui::Sense::click());
                        visible_rows.push((i, row_rect));

                        if is_sel {
                            ui.painter().rect(
                                row_rect,
                                0.0,
                                sel_fill,
                                egui::Stroke::new(1.0, sel_stroke_col),
                                egui::StrokeKind::Inside,
                            );
                        } else if resp.hovered() {
                            ui.painter().rect_filled(row_rect, 0.0, hover_fill);
                        }
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if show_grid {
                            ui.painter().hline(
                                row_rect.left()..=row_rect.right(),
                                row_rect.bottom() - 0.5,
                                egui::Stroke::new(1.0, grid_col),
                            );
                        }

                        if resp.double_clicked() {
                            dbl_click_idx = Some(i);
                        } else if resp.clicked() {
                            let (ctrl, shift) = ui.input(|inp| (inp.modifiers.ctrl, inp.modifiers.shift));
                            click_idx = Some((i, ctrl, shift));
                        }
                        resp.context_menu(|ui| {
                            if !self.selected.contains(&i) {
                                self.selected.clear();
                                self.selected.insert(i);
                                self.last_clicked_row = Some(i);
                                self.selection_anchor = Some(i);
                            }
                            if ui.button(tr(lang, "tb_view")).clicked() {
                                ctx_action = Some("View");
                                ui.close();
                            }
                            if ui.button(tr(lang, "extract_to_folder")).clicked() {
                                ctx_action = Some("ExtractTo");
                                ui.close();
                            }
                            if ui.button(tr(lang, "add_to_archive")).clicked() {
                                ctx_action = Some("Add");
                                ui.close();
                            }
                            if ui.button(tr(lang, "test_archived_files")).clicked() {
                                ctx_action = Some("Test");
                                ui.close();
                            }
                            if ui.button(tr(lang, "show_info")).clicked() {
                                ctx_action = Some("Info");
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(format!("{} (Ctrl+C)", tr(lang, "ctx_copy"))).clicked() {
                                ctx_clip_op = Some(1);
                                ui.close();
                            }
                            if ui.button(format!("{} (Ctrl+X)", tr(lang, "ctx_cut"))).clicked() {
                                ctx_clip_op = Some(2);
                                ui.close();
                            }
                            if ui.button(format!("{} (Ctrl+V)", tr(lang, "ctx_paste"))).clicked() {
                                ctx_clip_op = Some(3);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(tr(lang, "delete_file")).clicked() {
                                ctx_action = Some("Delete");
                                ui.close();
                            }
                        });

                        let tex_id = self.row_icon_texture(ctx, &r, in_arc);

                        for &(c_idx, x0, w, right_align) in &col_ranges {
                            let cell_rect = egui::Rect::from_min_max(
                                egui::pos2(x0, row_rect.top()),
                                egui::pos2((x0 + w - 1.0).max(x0 + 4.0), row_rect.bottom()),
                            );
                            let inner = cell_rect.shrink2(Vec2::new(5.0, 0.0));
                            if inner.width() <= 4.0 {
                                continue;
                            }
                            let layout = if right_align {
                                egui::Layout::right_to_left(egui::Align::Center)
                            } else {
                                egui::Layout::left_to_right(egui::Align::Center)
                            };
                            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout));
                            match c_idx {
                                0 => {
                                    child.spacing_mut().item_spacing.x = 4.0;
                                    if show_chk && !r.is_parent && child.checkbox(&mut is_sel, "").changed() {
                                        if is_sel {
                                            self.selected.insert(i);
                                        } else {
                                            self.selected.remove(&i);
                                        }
                                    }
                                    if let Some(tid) = tex_id {
                                        child.add(egui::Image::from_texture((tid, Vec2::splat(16.0))));
                                    }
                                    let name_col = if is_cut_row {
                                        muted_col
                                    } else if r.is_encrypted && color_enc {
                                        enc_col
                                    } else {
                                        text_col
                                    };
                                    child.add(
                                        egui::Label::new(
                                            RichText::new(&r.name).size(font_sz).color(name_col),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                                1 => {
                                    if !r.is_dir && !r.is_parent {
                                        let txt = format_bytes(r.size, exact);
                                        child.add(
                                            egui::Label::new(
                                                RichText::new(txt).size(font_sz).color(text_col),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    }
                                }
                                2 => {
                                    if !r.is_dir && !r.is_parent {
                                        let txt = format_bytes(r.packed_size, exact);
                                        child.add(
                                            egui::Label::new(
                                                RichText::new(txt).size(font_sz).color(text_col),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    }
                                }
                                3 => {
                                    child.add(
                                        egui::Label::new(
                                            RichText::new(&r.kind).size(font_sz).color(text_col),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                                4 => {
                                    if !r.is_parent {
                                        let txt = format_system_time(r.modified, show_sec);
                                        child.add(
                                            egui::Label::new(
                                                RichText::new(txt).size(font_sz).color(text_col),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    }
                                }
                                5 => {
                                    let mut s = String::new();
                                    if !r.is_parent {
                                        if r.attributes & 0x10 != 0 || r.is_dir { s.push('D'); }
                                        if r.attributes & 0x20 != 0 { s.push('A'); }
                                        if r.attributes & 0x01 != 0 { s.push('R'); }
                                        if r.attributes & 0x02 != 0 { s.push('H'); }
                                        if r.attributes & 0x04 != 0 { s.push('S'); }
                                    }
                                    child.add(
                                        egui::Label::new(
                                            RichText::new(s).monospace().size(font_sz).color(muted_col),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                                6 => {
                                    child.add(
                                        egui::Label::new(
                                            RichText::new(&r.checksum).monospace().size(font_sz).color(muted_col),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                });
        }

        let modals_open = self.any_modal_open() || egui::Popup::is_any_open(ctx);
        let (p_pressed, p_down, p_released, p_pos, ctrl_held, shift_held) = ui.input(|inp| {
            (
                inp.pointer.primary_pressed(),
                inp.pointer.primary_down(),
                inp.pointer.primary_released(),
                inp.pointer.interact_pos(),
                inp.modifiers.ctrl || inp.modifiers.mac_cmd,
                inp.modifiers.shift,
            )
        });
        let mut suppress_click = self.marquee_active;
        if !modals_open {
            if p_pressed {
                if let Some(pos) = p_pos {
                    if body_interact_rect.contains(pos) {
                        let hit_selected_row = visible_rows.iter().find_map(|&(idx, r_rect)| {
                            if r_rect.contains(pos)
                                && self.selected.contains(&idx)
                                && self.rows.get(idx).is_some_and(|r| !r.is_parent)
                            {
                                Some(idx)
                            } else {
                                None
                            }
                        });
                        if let Some(drag_idx) = hit_selected_row.filter(|_| !ctrl_held && !shift_held) {
                            self.row_drag_origin = Some((drag_idx, pos));
                            self.marquee_start = None;
                            self.marquee_current = None;
                            self.marquee_active = false;
                            self.marquee_ctrl_base.clear();
                        } else {
                            self.row_drag_origin = None;
                            self.marquee_start = Some(pos);
                            self.marquee_current = Some(pos);
                            self.marquee_active = false;
                            self.marquee_ctrl_base = if ctrl_held {
                                self.selected.clone()
                            } else {
                                HashSet::new()
                            };
                        }
                    }
                }
            }
            if p_down {
                if let (Some((_drag_idx, origin)), Some(pos)) = (self.row_drag_origin, p_pos) {
                    if origin.distance(pos) > 5.0 {
                        self.row_drag_origin = None;
                        self.marquee_start = None;
                        self.marquee_current = None;
                        self.marquee_active = false;
                        self.marquee_ctrl_base.clear();
                        suppress_click = true;
                        self.trigger_outbound_drag(ctx);
                    }
                } else if let (Some(start), Some(pos)) = (self.marquee_start, p_pos) {
                    self.marquee_current = Some(pos);
                    if !self.marquee_active && start.distance(pos) > 4.0 {
                        self.marquee_active = true;
                        suppress_click = true;
                    }
                    if self.marquee_active {
                        let sel_rect =
                            egui::Rect::from_two_pos(start, pos).intersect(body_interact_rect);
                        let mut next = if ctrl_held {
                            self.marquee_ctrl_base.clone()
                        } else {
                            HashSet::new()
                        };
                        for &(idx, r_rect) in &visible_rows {
                            if self.rows.get(idx).is_some_and(|r| !r.is_parent)
                                && r_rect.intersects(sel_rect)
                            {
                                next.insert(idx);
                            }
                        }
                        self.selected = next;
                        let accent = ThemePalette::c(self.palette.accent);
                        let fill = Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            44,
                        );
                        ui.painter().with_clip_rect(body_interact_rect).rect(
                            sel_rect,
                            1.0,
                            fill,
                            egui::Stroke::new(1.0, accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
        }
        if p_released || !p_down || modals_open {
            self.row_drag_origin = None;
            self.marquee_start = None;
            self.marquee_current = None;
            self.marquee_active = false;
            self.marquee_ctrl_base.clear();
        }

        if !suppress_click {
            if let Some((idx, ctrl, shift)) = click_idx {
                if shift {
                    let anchor = self.selection_anchor.or(self.last_clicked_row).unwrap_or(idx);
                    self.selection_anchor = Some(anchor);
                    let lo = anchor.min(idx);
                    let hi = anchor.max(idx);
                    self.selected.clear();
                    for j in lo..=hi {
                        if self.rows.get(j).is_some_and(|r| !r.is_parent) {
                            self.selected.insert(j);
                        }
                    }
                    if self.selected.is_empty() {
                        self.selected.insert(idx);
                    }
                } else if ctrl {
                    if !self.selected.remove(&idx) {
                        self.selected.insert(idx);
                    }
                    self.selection_anchor = Some(idx);
                } else {
                    self.selected.clear();
                    self.selected.insert(idx);
                    self.selection_anchor = Some(idx);
                }
                self.last_clicked_row = Some(idx);
            }
        }

        if let Some(idx) = dbl_click_idx {
            self.action_activate_row(idx);
        }

        if let Some(op) = ctx_clip_op {
            match op {
                1 => self.action_copy_or_cut(ClipboardEffect::Copy),
                2 => self.action_copy_or_cut(ClipboardEffect::Move),
                3 => self.action_paste(),
                _ => {}
            }
        }

        if let Some(act) = ctx_action {
            self.execute_toolbar_action(ctx, act);
        }
    }

    fn toggle_sort(&mut self, col: SortCol) {
        if self.sort_col == col {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_col = col;
            self.sort_asc = true;
        }
        self.sort_rows();
        if !self.rows.is_empty() {
            let initial_idx = if self.rows.first().is_some_and(|r| r.is_parent) && self.rows.len() > 1 {
                1
            } else {
                0
            };
            self.selected.insert(initial_idx);
            self.last_clicked_row = Some(initial_idx);
            self.selection_anchor = Some(initial_idx);
        }
    }

    fn render_status_bar(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let mut sel_bytes = 0u64;
        let mut sel_files = 0usize;
        let mut tot_bytes = 0u64;
        let mut tot_files = 0usize;
        let mut tot_folders = 0usize;

        for (i, r) in self.rows.iter().enumerate() {
            if r.is_parent {
                continue;
            }
            if r.is_dir {
                tot_folders += 1;
            } else {
                tot_files += 1;
                tot_bytes += r.size;
            }
            if self.selected.contains(&i) {
                sel_files += 1;
                sel_bytes += r.size;
            }
        }

        let sep_col = if self.palette.dark {
            Color32::from_rgb(0x4A, 0x4A, 0x4A)
        } else {
            Color32::from_rgb(0xC8, 0xC8, 0xC8)
        };
        let text_col = ThemePalette::c(self.palette.text);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(tex) = self.icons.as_ref().and_then(|s| s.get(IconId::KeyIcon)) {
                let tint = if self.default_password.is_some() {
                    Color32::from_rgb(90, 220, 120)
                } else {
                    Color32::from_gray(205)
                };
                let (krect, kresp) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), egui::Sense::click());
                ui.painter().image(
                    tex.id(),
                    egui::Rect::from_center_size(krect.center(), Vec2::splat(15.0)),
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    tint,
                );
                if kresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if kresp.on_hover_text(tr(lang, "set_default_pwd")).clicked() {
                    self.pwd_prompt.is_default_pwd_mode = true;
                    self.pwd_prompt.open = true;
                }
            }
            let (srect, _) = ui.allocate_exact_size(Vec2::new(2.0, 14.0), egui::Sense::hover());
            ui.painter().vline(srect.center().x, srect.top()..=srect.bottom(), egui::Stroke::new(1.0, sep_col));

            if self.progress_dlg.active && self.progress_dlg.minimized {
                if ui.button(tr(lang, "ui_show_job")).clicked() {
                    self.progress_dlg.minimized = false;
                }
            }
            if let Some(ref msg) = self.status_message {
                ui.label(RichText::new(msg).size(11.5).color(text_col));
            }

            let tot_label = tr(lang, "status_total").trim_end_matches(':');
            let sel_label = tr(lang, "status_selected").trim_end_matches(':');
            let mut total_part = format!(
                "{} {} {}, {} {}",
                tot_label,
                format_bytes(tot_bytes, true),
                tr(lang, "status_bytes"),
                tot_files,
                tr(lang, "status_files"),
            );
            if tot_folders > 0 {
                total_part.push_str(&format!(", {} {}", tot_folders, tr(lang, "status_folders")));
            }
            let summary = if sel_files > 0 {
                format!(
                    "{} {} {}, {} {} | {}",
                    sel_label,
                    format_bytes(sel_bytes, true),
                    tr(lang, "status_bytes"),
                    sel_files,
                    tr(lang, "ui_items"),
                    total_part,
                )
            } else {
                total_part
            };

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(summary).size(11.5).color(text_col));
                let (drect, _) = ui.allocate_exact_size(Vec2::new(6.0, 14.0), egui::Sense::hover());
                ui.painter().vline(drect.center().x, drect.top()..=drect.bottom(), egui::Stroke::new(1.0, sep_col));
            });
        });
    }
    fn render_elevation_prompt(&mut self, ctx: &egui::Context) {
        if !self.elevation_prompt_open {
            return;
        }
        let lang = self.lang();
        let mut win_open = self.elevation_prompt_open;
        let tex_id = self.icons.as_ref().and_then(|s| s.get(IconId::Add)).map(|t| t.id());

        egui::Window::new(tr(lang, "elev_title"))
            .open(&mut win_open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(470.0)
            .max_width(490.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if let Some(tid) = tex_id {
                        ui.add(egui::Image::from_texture((tid, Vec2::splat(40.0))));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr(lang, "elev_heading")).size(15.0).strong());
                        ui.add_space(4.0);
                        ui.label(tr(lang, "elev_body"));
                    });
                });

                if let Some(ref err) = self.elevation_error {
                    ui.add_space(6.0);
                    ui.colored_label(Color32::from_rgb(235, 110, 95), err);
                }

                ui.add_space(8.0);
                ui.checkbox(&mut self.elevation_dont_ask, tr(lang, "elev_dont_ask_again"));
                ui.separator();

                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr(lang, "elev_btn_restart_admin")).clicked() {
                        let _ = save_config(&self.config);
                        let mut prefs = load_shell_prefs();
                        prefs.preferred_scope = InstallScope::AllUsers;
                        prefs.system_wide_requested = true;
                        let _ = save_shell_prefs(&prefs);
                        if let Ok(exe) = std::env::current_exe() {
                            let args = vec![
                                "--apply-shell-integration".to_string(),
                                "--scope".to_string(),
                                "machine".to_string(),
                            ];
                            match relaunch_elevated_for_integration(&exe, &args) {
                                Ok(()) => {
                                    self.status_message =
                                        Some(tr(lang, "ui_integration_relaunch_admin").into());
                                    self.elevation_prompt_open = false;
                                    self.elevation_error = None;
                                }
                                Err(_) => {
                                    self.elevation_error =
                                        Some(tr(lang, "elev_relaunch_failed").into());
                                }
                            }
                        }
                    }

                    if ui.button(tr(lang, "elev_btn_use_user_scope")).clicked() {
                        let mut prefs = load_shell_prefs();
                        prefs.preferred_scope = InstallScope::CurrentUser;
                        prefs.system_wide_requested = false;
                        prefs.elevation_prompt_dismissed = self.elevation_dont_ask;
                        let _ = save_shell_prefs(&prefs);
                        if let Ok(exe) = std::env::current_exe() {
                            let mut opts = IntegrationOptions::from_app_config(
                                &self.config,
                                InstallScope::CurrentUser,
                                exe,
                                context_menu_labels(lang),
                            );
                            opts.integrate_into_shell = true;
                            opts.set_as_default_mime = true;
                            match apply_integration(&opts) {
                                Ok(msgs) => {
                                    self.status_message = Some(msgs.join("; "));
                                }
                                Err(e) => {
                                    self.status_message = Some(format!("Integration error: {e}"));
                                }
                            }
                        }
                        self.elevation_prompt_open = false;
                        self.elevation_error = None;
                    }

                    if ui.button(tr(lang, "elev_btn_later")).clicked() {
                        if self.elevation_dont_ask {
                            let mut prefs = load_shell_prefs();
                            prefs.elevation_prompt_dismissed = true;
                            let _ = save_shell_prefs(&prefs);
                        }
                        self.elevation_prompt_open = false;
                        self.elevation_error = None;
                    }
                });
            });

        if !win_open {
            if self.elevation_dont_ask {
                let mut prefs = load_shell_prefs();
                prefs.elevation_prompt_dismissed = true;
                let _ = save_shell_prefs(&prefs);
            }
            self.elevation_prompt_open = false;
        }
    }
}

impl eframe::App for RaRustApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.fonts_loaded {
            ensure_fonts_for_language(&ctx, self.config.language);
            self.fonts_loaded = true;
        }
        self.apply_initial_dialog_once(&ctx);

        if let Some(a) = self.progress_dlg.poll() {
            self.handle_gui_action(&ctx, a);
        }

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let paths: Vec<PathBuf> = dropped.into_iter().map(|d| d.path().to_path_buf()).collect();
            if paths.len() == 1 && paths[0].is_file() && is_known_archive_extension(&paths[0]) && self.open_archive.is_none() {
                self.open_archive_path(&paths[0], true);
            } else if !paths.is_empty() {
                let dest = self.open_archive.as_ref().map(|a| a.path.clone()).unwrap_or_else(|| {
                    self.current_dir.join("archive.rar")
                });
                self.add_dlg.open_with(dest, paths, Some(self.current_dir.clone()), &self.config);
            }
        }

        self.sync_window_title(&ctx);
        self.handle_shortcuts(&ctx);

        let menu_line = if self.palette.dark {
            Color32::from_rgb(0x18, 0x18, 0x18)
        } else {
            Color32::from_rgb(0xDC, 0xDC, 0xDC)
        };
        let div_line = self.palette.divider();
        let addr_div_line = self.palette.addr_border();
        let status_top_line = if self.palette.dark {
            Color32::from_rgb(0x44, 0x44, 0x44)
        } else {
            Color32::from_rgb(0xD0, 0xD0, 0xD0)
        };

        let mr = egui::Panel::top("rarust_menu")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(self.palette.menu_bg()).inner_margin(egui::Margin::symmetric(4, 2)))
            .show(ui, |ui| {
                self.render_menu_bar(ui, &ctx);
            })
            .response
            .rect;
        ui.painter().hline(mr.left()..=mr.right(), mr.bottom() - 0.5, egui::Stroke::new(1.0, menu_line));

        if self.config.show_main_toolbar {
            let tr_rect = egui::Panel::top("rarust_toolbar")
                .show_separator_line(false)
                .frame(
                    egui::Frame::NONE
                        .fill(ThemePalette::c(self.palette.panel_bg))
                        .inner_margin(egui::Margin { left: 4, right: 4, top: 3, bottom: 4 }),
                )
                .show(ui, |ui| {
                    self.render_toolbar(ui, &ctx);
                })
                .response
                .rect;
            ui.painter().hline(
                tr_rect.left()..=tr_rect.right(),
                tr_rect.bottom() - 0.5,
                egui::Stroke::new(1.0, div_line),
            );
        }

        if self.config.show_address_bar {
            let nr = egui::Panel::top("rarust_nav")
                .show_separator_line(false)
                .frame(
                    egui::Frame::NONE
                        .fill(ThemePalette::c(self.palette.panel_bg))
                        .inner_margin(egui::Margin { left: 4, right: 4, top: 3, bottom: 4 }),
                )
                .show(ui, |ui| {
                    self.render_nav_bar(ui);
                })
                .response
                .rect;
            ui.painter().hline(
                nr.left()..=nr.right(),
                nr.bottom() - 0.5,
                egui::Stroke::new(1.0, addr_div_line),
            );
        }

        let sr = egui::Panel::bottom("rarust_status")
            .show_separator_line(false)
            .frame(
                egui::Frame::NONE
                    .fill(self.palette.status_bg())
                    .inner_margin(egui::Margin { left: 6, right: 8, top: 3, bottom: 3 }),
            )
            .show(ui, |ui| {
                self.render_status_bar(ui);
            })
            .response
            .rect;
        ui.painter().hline(sr.left()..=sr.right(), sr.top() + 0.5, egui::Stroke::new(1.0, status_top_line));

        let show_tree = if self.open_archive.is_some() {
            self.config.show_archive_tree
        } else {
            self.config.show_disk_tree
        };
        if show_tree {
            egui::Panel::left("rarust_tree")
                .resizable(true)
                .default_size(210.0)
                .show(ui, |ui| {
                    self.render_folder_tree(ui);
                });
        }

        if let Some(ref info) = self.open_archive {
            if self.config.show_archive_comment {
                if let Some(ref cmt) = info.comment {
                    if !cmt.trim().is_empty() {
                        let lang = self.lang();
                        egui::Panel::right("rarust_comment")
                            .resizable(true)
                            .default_size(240.0)
                            .show(ui, |ui| {
                                ui.strong(tr(lang, "comment_pane_title"));
                                ui.separator();
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    ui.label(cmt);
                                });
                            });
                    }
                }
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ThemePalette::c(self.palette.window_bg)).inner_margin(egui::Margin::ZERO))
            .show(ui, |ui| {
                self.render_file_list(ui, &ctx);
            });

        let mut actions = Vec::new();
        let lang = self.lang();
        if let Some(a) = self.add_dlg.show(&ctx, &self.config, lang) { actions.push(a); }
        if let Some(a) = self.extract_dlg.show(&ctx, &self.config, lang) { actions.push(a); }
        if let Some(a) = self.progress_dlg.show(&ctx, lang) { actions.push(a); }
        self.viewer_dlg.show(&ctx, lang);
        if let Some(a) = self.info_dlg.show(&ctx, lang) { actions.push(a); }
        let (sfx_act, sfx_cfg) = self.sfx_dlg.show(&ctx, lang);
        if let Some(a) = sfx_act { actions.push(a); }
        if let Some(c) = sfx_cfg {
            self.add_dlg.sfx_config = c;
        }
        if let Some(a) = self.settings_dlg.show(&ctx, lang) { actions.push(a); }
        if let Some(a) = self.wizard_dlg.show(&ctx, lang) { actions.push(a); }
        if let Some(a) = self.find_dlg.show(&ctx, lang) { actions.push(a); }
        if let Some(a) = self.convert_dlg.show(&ctx, lang) { actions.push(a); }
        if let Some(a) = self.repair_dlg.show(&ctx, lang) { actions.push(a); }
        self.report_dlg.show(&ctx, lang);
        self.bench_dlg.show(&ctx, lang);
        self.virus_dlg.show(&ctx, lang);
        if let Some(a) = self.pwd_prompt.show(&ctx, lang) { actions.push(a); }
        self.org_passwords.show(&ctx, lang);
        if let Some(a) = self.managers.show(&ctx, &mut self.config, self.icons.as_ref().expect("icons"), lang) {
            actions.push(a);
        }
        self.render_elevation_prompt(&ctx);

        if let Some((wd, started)) = self.pending_when_done {
            let rem = 10.0 - started.elapsed().as_secs_f32();
            if rem <= 0.0 {
                self.pending_when_done = None;
                let _ = execute_power_action(wd);
            } else {
                egui::Window::new(tr(lang, "ui_power_management"))
                    .collapsible(false)
                    .show(&ctx, |ui| {
                        ui.label(format!("{wd:?} in {rem:.0}s..."));
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.pending_when_done = None;
                        }
                    });
                ctx.request_repaint();
            }
        }

        for a in actions {
            self.handle_gui_action(&ctx, a);
        }

        if let Some(out_path) = self.screenshot_out.clone() {
            self.screenshot_frames += 1;
            let min_frames = if self.initial_dialog_name.as_deref() == Some("benchmark") {
                20
            } else {
                4
            };
            ctx.request_repaint();
            if self.screenshot_frames >= min_frames && !self.screenshot_requested {
                self.screenshot_requested = true;
                let ctx2 = ctx.clone();
                ctx.request_screenshot(move |color_img| {
                    let w = color_img.width() as u32;
                    let h = color_img.height() as u32;
                    let raw: Vec<u8> = color_img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    if let Some(parent) = out_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = image::save_buffer(&out_path, &raw, w, h, image::ColorType::Rgba8);
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
                ctx.request_repaint();
            }
        }

        let _ = Arc::<str>::from("");
        let _ = NoopProgress;
        let _ = PathMode::Relative;
    }
}

fn extension_type_label(name: &str, lang: Language) -> String {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    if ext.is_empty() {
        tr(lang, "type_file").to_string()
    } else {
        format!("{ext} {}", tr(lang, "type_file"))
    }
}
