use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use rarust_core::archive::{
    CreateOptions, ExtractOptions, NoopProgress, OperationControl, OverwriteMode,
};
use rarust_core::config::{AppConfig, Language};
use rarust_core::format::ArchiveFormat;
use rarust_core::formats_io::repair_archive;
use rarust_core::tools::benchmark::{BenchmarkSnapshot, HardwareInfo, get_hardware_info, run_benchmark_loop};
use rarust_core::tools::convert::{ConvertOptions, convert_archives};
use rarust_core::tools::find::{FindHit, FindOptions, find_files};
use rarust_core::tools::report::{ReportFormat, ReportOptions, ReportSortBy, generate_report};
use rarust_core::tools::virus_scan::{DetectedScanner, detect_installed_scanners, scan_archive_for_viruses};

use crate::dialogs::{GuiAction, format_bytes};
use crate::i18n::tr;

pub struct WizardDialogState {
    pub open: bool,
    pub step: usize,
    pub mode: usize,
    pub archive_path: String,
    pub folder_path: String,
    pub source_files: Vec<PathBuf>,
    pub format: ArchiveFormat,
    pub password: String,
}

impl Default for WizardDialogState {
    fn default() -> Self {
        Self {
            open: false,
            step: 0,
            mode: 0,
            archive_path: String::new(),
            folder_path: String::new(),
            source_files: Vec::new(),
            format: ArchiveFormat::Rar5,
            password: String::new(),
        }
    }
}

impl WizardDialogState {
    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut win_open = self.open;
        egui::Window::new(format!("RaRust {}", tr(lang, "wizard")))
            .open(&mut win_open)
            .default_width(470.0)
            .default_pos([310.0, 150.0])
            .show(ctx, |ui| {
                if self.step == 0 {
                    ui.strong(tr(lang, "ui_what_would_you_like_to_do"));
                    ui.add_space(6.0);
                    ui.radio_value(&mut self.mode, 0, tr(lang, "ui_unpack_an_archive"));
                    ui.radio_value(&mut self.mode, 1, tr(lang, "ui_create_a_new_archive"));
                    ui.radio_value(&mut self.mode, 2, tr(lang, "ui_add_files_to_existing_archive"));
                } else {
                    ui.label(tr(lang, "ui_archive_path"));
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.archive_path);
                        if ui.button(tr(lang, "browse")).clicked() {
                            let picked = if self.mode == 1 {
                                rfd::FileDialog::new().set_file_name("archive.rar").save_file()
                            } else {
                                rfd::FileDialog::new().pick_file()
                            };
                            if let Some(p) = picked {
                                self.archive_path = p.to_string_lossy().to_string();
                            }
                        }
                    });
                    if self.mode == 0 {
                        ui.label(tr(lang, "dest_path"));
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut self.folder_path);
                            if ui.button(tr(lang, "browse")).clicked() {
                                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                    self.folder_path = d.to_string_lossy().to_string();
                                }
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            if ui.button(tr(lang, "ui_add_files")).clicked() {
                                if let Some(files) = rfd::FileDialog::new().pick_files() {
                                    self.source_files.extend(files);
                                }
                            }
                            ui.label(format!("{} selected", self.source_files.len()));
                        });
                        if self.mode == 1 {
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "archive_format"));
                                ui.radio_value(&mut self.format, ArchiveFormat::Rar5, "RAR5");
                                ui.radio_value(&mut self.format, ArchiveFormat::Zip, "ZIP");
                                ui.radio_value(&mut self.format, ArchiveFormat::SevenZ, "7Z");
                            });
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(tr(lang, "ui_password_optional"));
                        ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                    });
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if self.step > 0 && ui.button(tr(lang, "ui_back")).clicked() {
                        self.step = 0;
                    }
                    if self.step == 0 {
                        if ui.button(tr(lang, "ui_next")).clicked() {
                            self.step = 1;
                        }
                    } else if ui.button(tr(lang, "ui_finish")).clicked() {
                        let arc = PathBuf::from(self.archive_path.trim());
                        let pw = if self.password.is_empty() { None } else { Some(self.password.clone()) };
                        if self.mode == 0 {
                            action = Some(GuiAction::StartExtract {
                                archive: arc,
                                options: ExtractOptions {
                                    dest_dir: PathBuf::from(self.folder_path.trim()),
                                    overwrite_mode: OverwriteMode::Ask,
                                    password: pw,
                                    ..Default::default()
                                },
                            });
                        } else if !self.source_files.is_empty() {
                            action = Some(GuiAction::StartCreate {
                                dest: arc,
                                sources: self.source_files.clone(),
                                base_dir: None,
                                options: CreateOptions {
                                    format: self.format,
                                    password: pw,
                                    ..Default::default()
                                },
                            });
                        }
                        self.open = false;
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        self.open = false;
                    }
                });
            });
        if !win_open {
            self.open = false;
        }
        action
    }
}

pub struct FindDialogState {
    pub open: bool,
    pub opts: FindOptions,
    pub area_str: String,
    pub hits: Vec<FindHit>,
    pub searched: bool,
    pub status_msg: String,
}

impl Default for FindDialogState {
    fn default() -> Self {
        Self {
            open: false,
            opts: FindOptions::default(),
            area_str: ".".into(),
            hits: Vec::new(),
            searched: false,
            status_msg: String::new(),
        }
    }
}

impl FindDialogState {
    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut win_open = self.open;
        egui::Window::new(tr(lang, "find_files"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "ui_file_names_to_find"));
                    ui.text_edit_singleline(&mut self.opts.file_masks);
                });
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "ui_string_to_find"));
                    ui.text_edit_singleline(&mut self.opts.search_text);
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.opts.match_case, tr(lang, "ui_match_case"));
                    ui.checkbox(&mut self.opts.hex_search, tr(lang, "ui_hex_search"));
                    ui.checkbox(&mut self.opts.in_subfolders, tr(lang, "ui_in_subfolders"));
                    ui.checkbox(&mut self.opts.in_archives, tr(lang, "ui_in_archives"));
                });
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "ui_start_folder"));
                    ui.text_edit_singleline(&mut self.area_str);
                    if ui.button(tr(lang, "browse")).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.area_str = d.to_string_lossy().to_string();
                        }
                    }
                    if ui.button(tr(lang, "tb_find")).clicked() {
                        self.opts.search_area = PathBuf::from(self.area_str.trim());
                        match find_files(&self.opts, &OperationControl::new(), |_| {}) {
                            Ok(h) => {
                                self.status_msg = format!("{} hit(s)", h.len());
                                self.hits = h;
                                self.searched = true;
                            }
                            Err(e) => self.status_msg = format!("Error: {e}"),
                        }
                    }
                });
                if !self.status_msg.is_empty() {
                    ui.strong(&self.status_msg);
                }
                if self.searched {
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for h in &self.hits {
                            let lbl = if let (Some(a), Some(e)) = (&h.archive_path, &h.entry_name) {
                                format!("{} :: {} ({})", a.display(), e, format_bytes(h.size, false))
                            } else {
                                format!("{} ({})", h.file_path, format_bytes(h.size, false))
                            };
                            if ui.selectable_label(false, lbl).double_clicked() {
                                action = Some(GuiAction::OpenFindHit(h.clone()));
                            }
                        }
                    });
                }
            });
        if !win_open {
            self.open = false;
        }
        action
    }
}

pub struct ConvertDialogState {
    pub open: bool,
    pub archives: Vec<PathBuf>,
    pub target_format: ArchiveFormat,
    pub dest_folder: String,
    pub delete_originals: bool,
    pub skip_encrypted: bool,
    pub solid: bool,
    pub method: u8,
    pub log_lines: Vec<String>,
}

impl Default for ConvertDialogState {
    fn default() -> Self {
        Self {
            open: false,
            archives: Vec::new(),
            target_format: ArchiveFormat::Rar5,
            dest_folder: String::new(),
            delete_originals: false,
            skip_encrypted: false,
            solid: false,
            method: 3,
            log_lines: Vec::new(),
        }
    }
}

impl ConvertDialogState {
    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut win_open = self.open;
        egui::Window::new(tr(lang, "convert_archives"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(510.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ui_add_archives")).clicked() {
                        if let Some(files) = rfd::FileDialog::new().pick_files() {
                            self.archives.extend(files);
                        }
                    }
                    if ui.button(tr(lang, "clear")).clicked() {
                        self.archives.clear();
                    }
                    ui.label(format!("{} archive(s)", self.archives.len()));
                });
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "ui_target_format"));
                    for f in [ArchiveFormat::Rar5, ArchiveFormat::Zip, ArchiveFormat::SevenZ, ArchiveFormat::TarZst] {
                        ui.radio_value(&mut self.target_format, f, f.display_name());
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "ui_destination_folder"));
                    ui.text_edit_singleline(&mut self.dest_folder);
                });
                ui.checkbox(&mut self.solid, tr(lang, "create_solid_archive"));
                ui.checkbox(&mut self.delete_originals, tr(lang, "ui_delete_original_archives"));
                ui.checkbox(&mut self.skip_encrypted, tr(lang, "ui_skip_encrypted_archives"));
                if !self.log_lines.is_empty() {
                    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        for l in &self.log_lines {
                            ui.monospace(l);
                        }
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        let opts = ConvertOptions {
                            archives: self.archives.clone(),
                            target_format: self.target_format,
                            create_options: CreateOptions {
                                format: self.target_format,
                                method: self.method,
                                solid: self.solid,
                                ..Default::default()
                            },
                            dest_folder: if self.dest_folder.trim().is_empty() { None } else { Some(PathBuf::from(self.dest_folder.trim())) },
                            delete_originals: self.delete_originals,
                            skip_encrypted: self.skip_encrypted,
                            lowest_allowed_ratio_pct: None,
                            password: None,
                        };
                        match convert_archives(&opts, &OperationControl::new(), &NoopProgress) {
                            Ok(st) => {
                                self.log_lines = st.log;
                                self.log_lines.push(format!("Done: {} converted, {} skipped, {} failed", st.converted, st.skipped, st.failed));
                                action = Some(GuiAction::RefreshCurrentView);
                            }
                            Err(e) => self.log_lines.push(format!("Error: {e}")),
                        }
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.open = false;
                    }
                });
            });
        if !win_open {
            self.open = false;
        }
        action
    }
}

pub struct RepairDialogState {
    pub open: bool,
    pub archive_path: String,
    pub out_dir: String,
    pub treat_as_zip: Option<bool>,
    pub log_lines: Vec<String>,
}

impl Default for RepairDialogState {
    fn default() -> Self {
        Self {
            open: false,
            archive_path: String::new(),
            out_dir: String::new(),
            treat_as_zip: None,
            log_lines: Vec::new(),
        }
    }
}

impl RepairDialogState {
    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut win_open = self.open;
        egui::Window::new(tr(lang, "repair_archive"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.label(tr(lang, "ui_archive_to_repair"));
                ui.text_edit_singleline(&mut self.archive_path);
                ui.label(tr(lang, "ui_folder_to_put_repaired_archive_in"));
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.out_dir);
                    if ui.button(tr(lang, "browse")).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.out_dir = d.to_string_lossy().to_string();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.treat_as_zip, None, tr(lang, "ui_auto_detect"));
                    ui.radio_value(&mut self.treat_as_zip, Some(false), "RAR5");
                    ui.radio_value(&mut self.treat_as_zip, Some(true), "ZIP");
                });
                if !self.log_lines.is_empty() {
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for l in &self.log_lines {
                            ui.monospace(l);
                        }
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        let p = PathBuf::from(self.archive_path.trim());
                        let out = if self.out_dir.trim().is_empty() {
                            p.parent().unwrap_or_else(|| std::path::Path::new(".")).to_path_buf()
                        } else {
                            PathBuf::from(self.out_dir.trim())
                        };
                        match repair_archive(&p, &out, self.treat_as_zip) {
                            Ok(rep) => {
                                self.log_lines = rep.log;
                                self.log_lines.push(format!("Saved: {}", rep.repaired_path.display()));
                                action = Some(GuiAction::RefreshCurrentView);
                            }
                            Err(e) => self.log_lines.push(format!("Error: {e}")),
                        }
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.open = false;
                    }
                });
            });
        if !win_open {
            self.open = false;
        }
        action
    }
}

pub struct ReportDialogState {
    pub open: bool,
    pub targets: Vec<PathBuf>,
    pub out_file: String,
    pub format: ReportFormat,
    pub sort_by: ReportSortBy,
    pub copy_to_clipboard: bool,
    pub preview: String,
}

impl Default for ReportDialogState {
    fn default() -> Self {
        Self {
            open: false,
            targets: Vec::new(),
            out_file: "rarust_report.html".into(),
            format: ReportFormat::Html,
            sort_by: ReportSortBy::Name,
            copy_to_clipboard: false,
            preview: String::new(),
        }
    }
}

impl ReportDialogState {
    pub fn show(&mut self, ctx: &egui::Context, lang: Language) {
        if !self.open {
            return;
        }
        let mut win_open = self.open;
        egui::Window::new(tr(lang, "generate_report"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(500.0)
            .show(ctx, |ui| {
                ui.label(tr(lang, "ui_save_report_to_file"));
                ui.text_edit_singleline(&mut self.out_file);
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.format, ReportFormat::Html, "HTML");
                    ui.radio_value(&mut self.format, ReportFormat::Utf8, "UTF-8");
                    ui.radio_value(&mut self.format, ReportFormat::Utf16Le, "UTF-16LE");
                    ui.radio_value(&mut self.format, ReportFormat::Ansi, "ANSI");
                });
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "ui_sort_by"));
                    ui.radio_value(&mut self.sort_by, ReportSortBy::Name, tr(lang, "col_name"));
                    ui.radio_value(&mut self.sort_by, ReportSortBy::Size, tr(lang, "col_size"));
                    ui.radio_value(&mut self.sort_by, ReportSortBy::Packed, tr(lang, "col_packed"));
                    ui.radio_value(&mut self.sort_by, ReportSortBy::Date, tr(lang, "col_modified"));
                });
                ui.checkbox(&mut self.copy_to_clipboard, tr(lang, "ui_copy_report_to_clipboard"));
                if !self.preview.is_empty() {
                    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        ui.monospace(&self.preview);
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        let opts = ReportOptions {
                            output_file: if self.out_file.trim().is_empty() { None } else { Some(PathBuf::from(self.out_file.trim())) },
                            copy_to_clipboard: self.copy_to_clipboard,
                            format: self.format,
                            sort_by: self.sort_by,
                            ..Default::default()
                        };
                        match generate_report(&self.targets, &opts) {
                            Ok(txt) => self.preview = txt.chars().take(1500).collect(),
                            Err(e) => self.preview = format!("Error: {e}"),
                        }
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.open = false;
                    }
                });
            });
        if !win_open {
            self.open = false;
        }
    }
}

pub struct BenchmarkDialogState {
    pub open: bool,
    pub multithreaded: bool,
    pub threads: usize,
    pub hw: HardwareInfo,
    pub snapshot: BenchmarkSnapshot,
    pub history_kbps: Vec<f32>,
    pub paused: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
    pub rx: Option<Receiver<BenchmarkSnapshot>>,
}

impl Default for BenchmarkDialogState {
    fn default() -> Self {
        let hw = get_hardware_info();
        Self {
            open: false,
            multithreaded: true,
            threads: hw.logical_cores,
            hw,
            snapshot: BenchmarkSnapshot::default(),
            history_kbps: Vec::new(),
            paused: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(true)),
            rx: None,
        }
    }
}

impl BenchmarkDialogState {
    pub fn start(&mut self, ctx: &egui::Context) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.paused = Arc::new(AtomicBool::new(false));
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.history_kbps.clear();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let mt = self.multithreaded;
        let thr = self.threads;
        let p = self.paused.clone();
        let c = self.cancelled.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            run_benchmark_loop(mt, thr, p, c, None, |snap| {
                let _ = tx.send(snap.clone());
                ctx2.request_repaint();
            });
        });
    }

    pub fn stop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.rx = None;
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) {
        if let Some(ref rx) = self.rx {
            while let Ok(s) = rx.try_recv() {
                self.snapshot = s;
                self.history_kbps.push(self.snapshot.current_kbps as f32);
                if self.history_kbps.len() > 60 {
                    self.history_kbps.remove(0);
                }
            }
        }
        if !self.open {
            if !self.cancelled.load(Ordering::Relaxed) {
                self.stop();
            }
            return;
        }
        let mut win_open = self.open;
        egui::Window::new(tr(lang, "benchmark"))
            .open(&mut win_open)
            .default_width(470.0)
            .default_pos([310.0, 140.0])
            .show(ctx, |ui| {
                ui.label(format!("CPU: {}", self.hw.cpu_brand));
                ui.label(format!(
                    "{}: {} | RAM: {} MB",
                    tr(lang, "ui_cores_physical_logical"),
                    format!("{}/{}", self.hw.physical_cores, self.hw.logical_cores),
                    self.hw.total_memory_mb
                ));
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut self.multithreaded, tr(lang, "ui_multithreading")).changed() {
                        self.start(ctx);
                    }
                    ui.add(egui::DragValue::new(&mut self.threads).range(1..=64));
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong(format!("{} KB/s", self.snapshot.resulting_kbps));
                    ui.label(format!(
                        "| {}: {} KB/s | {:.1} MB | {}: {}",
                        tr(lang, "ui_current"),
                        self.snapshot.current_kbps,
                        self.snapshot.processed_mb,
                        tr(lang, "ui_errors"),
                        self.snapshot.errors
                    ));
                });
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 82.0), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 22, 26));
                for frac in [0.25f32, 0.50, 0.75] {
                    let y = rect.bottom() - 4.0 - frac * (rect.height() - 8.0);
                    painter.line_segment(
                        [egui::pos2(rect.left() + 4.0, y), egui::pos2(rect.right() - 4.0, y)],
                        egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 52, 60)),
                    );
                }
                let max_v = self.history_kbps.iter().copied().fold(100.0f32, f32::max) * 1.18;
                if !self.history_kbps.is_empty() {
                    let inner_w = rect.width() - 8.0;
                    let bw = (inner_w / self.history_kbps.len().max(1) as f32).min(18.0);
                    for (i, &v) in self.history_kbps.iter().enumerate() {
                        let bh = (v / max_v) * (rect.height() - 10.0);
                        let x0 = rect.left() + 4.0 + i as f32 * bw;
                        let r = egui::Rect::from_min_max(
                            egui::pos2(x0, rect.bottom() - bh - 4.0),
                            egui::pos2((x0 + bw - 2.0).max(x0 + 2.0), rect.bottom() - 4.0),
                        );
                        painter.rect_filled(r, 1.5, egui::Color32::from_rgb(0, 128, 224));
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let is_paused = self.paused.load(Ordering::Relaxed);
                    if ui.button(if is_paused { tr(lang, "resume") } else { tr(lang, "pause") }).clicked() {
                        self.paused.store(!is_paused, Ordering::Relaxed);
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.stop();
                        self.open = false;
                    }
                });
            });
        if !win_open {
            self.stop();
            self.open = false;
        }
        let _ = Duration::from_millis(1);
    }
}

pub struct VirusScanDialogState {
    pub open: bool,
    pub archive_path: PathBuf,
    pub scanners: Vec<DetectedScanner>,
    pub selected_idx: usize,
    pub custom_exe: String,
    pub custom_params: String,
    pub output_log: String,
}

impl Default for VirusScanDialogState {
    fn default() -> Self {
        Self {
            open: false,
            archive_path: PathBuf::new(),
            scanners: Vec::new(),
            selected_idx: 0,
            custom_exe: String::new(),
            custom_params: "\"%f\"".into(),
            output_log: String::new(),
        }
    }
}

impl VirusScanDialogState {
    pub fn open_for(&mut self, archive: PathBuf, cfg: &AppConfig) {
        self.archive_path = archive;
        self.scanners = detect_installed_scanners();
        if let Some(first) = self.scanners.first() {
            self.custom_exe = first.exe_path.to_string_lossy().to_string();
            self.custom_params = first.default_params.clone();
        } else {
            self.custom_exe = cfg.last_virus_scanner.clone();
            if !cfg.last_virus_params.is_empty() {
                self.custom_params = cfg.last_virus_params.clone();
            }
        }
        self.output_log.clear();
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) {
        if !self.open {
            return;
        }
        let mut win_open = self.open;
        egui::Window::new(tr(lang, "scan_viruses"))
            .open(&mut win_open)
            .default_width(500.0)
            .show(ctx, |ui| {
                if !self.scanners.is_empty() {
                    ui.label(tr(lang, "ui_detected_scanners"));
                    for (i, sc) in self.scanners.iter().enumerate() {
                        if ui.selectable_label(self.selected_idx == i, &sc.name).clicked() {
                            self.selected_idx = i;
                            self.custom_exe = sc.exe_path.to_string_lossy().to_string();
                            self.custom_params = sc.default_params.clone();
                        }
                    }
                }
                ui.label(tr(lang, "ui_virus_scanner_executable"));
                ui.text_edit_singleline(&mut self.custom_exe);
                ui.label(tr(lang, "ui_parameters"));
                ui.text_edit_singleline(&mut self.custom_params);
                if !self.output_log.is_empty() {
                    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        ui.monospace(&self.output_log);
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ui_scan")).clicked() {
                        match scan_archive_for_viruses(
                            &self.archive_path,
                            &PathBuf::from(self.custom_exe.trim()),
                            &self.custom_params,
                            None,
                        ) {
                            Ok(res) => {
                                self.output_log = format!("Exit: {} | Clean: {}\n{}", res.exit_code, res.clean, res.output);
                            }
                            Err(e) => self.output_log = format!("Error: {e}"),
                        }
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.open = false;
                    }
                });
            });
        if !win_open {
            self.open = false;
        }
    }
}
