use std::path::PathBuf;

use rarust_core::archive::{ArchiveInfo, format_system_time};
use rarust_core::config::Language;
use rarust_core::tools::prognosis::{
    CompressionPrognosis, FolderStats, compute_folder_stats, estimate_compression_prognosis,
};

use crate::dialogs::{GuiAction, format_bytes, tab_strip};
use crate::i18n::tr;

pub struct InfoDialogState {
    pub open: bool,
    pub tab: usize,
    pub archive_info: Option<ArchiveInfo>,
    pub selected_paths: Vec<PathBuf>,
    pub folder_stats: Option<FolderStats>,
    pub prognosis: Option<CompressionPrognosis>,
    pub comment_draft: String,
    pub rr_percent: u16,
    pub rv_count: usize,
}

impl Default for InfoDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            archive_info: None,
            selected_paths: Vec::new(),
            folder_stats: None,
            prognosis: None,
            comment_draft: String::new(),
            rr_percent: 3,
            rv_count: 1,
        }
    }
}

impl InfoDialogState {
    pub fn open_archive_info(&mut self, info: ArchiveInfo) {
        self.comment_draft = info.comment.clone().unwrap_or_default();
        self.archive_info = Some(info);
        self.selected_paths.clear();
        self.folder_stats = None;
        self.prognosis = None;
        self.tab = 0;
        self.open = true;
    }

    pub fn open_folder_info(&mut self, paths: Vec<PathBuf>) {
        let stats = compute_folder_stats(&paths);
        self.selected_paths = paths;
        self.folder_stats = Some(stats);
        self.prognosis = None;
        self.archive_info = None;
        self.tab = 1;
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut win_open = self.open;

        egui::Window::new(tr(lang, "tb_info"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(510.0)
            .default_pos([295.0, 120.0])
            .show(ctx, |ui| {
                let tabs = [
                    tr(lang, "tb_info"),
                    tr(lang, "ui_files_prognosis"),
                    tr(lang, "tab_comment"),
                    tr(lang, "tab_options"),
                    "SFX",
                ];
                tab_strip(ui, &mut self.tab, &tabs);

                match self.tab {
                    0 => {
                        if let Some(ref info) = self.archive_info {
                            egui::Grid::new("arc_info_grid").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                                ui.strong(tr(lang, "ui_archive"));
                                ui.label(info.path.to_string_lossy().as_ref());
                                ui.end_row();

                                ui.strong(tr(lang, "ui_type"));
                                ui.label(info.format.display_name());
                                ui.end_row();

                                ui.strong(tr(lang, "ui_files_folders"));
                                ui.label(format!("{} / {}", info.file_count, info.folder_count));
                                ui.end_row();

                                ui.strong(tr(lang, "ui_total_size"));
                                ui.label(format!("{} ({} B)", format_bytes(info.total_size, false), info.total_size));
                                ui.end_row();

                                ui.strong(tr(lang, "ui_packed_size"));
                                let ratio = if info.total_size > 0 {
                                    (info.total_packed as f64 * 100.0 / info.total_size as f64).min(999.0)
                                } else {
                                    100.0
                                };
                                ui.label(format!("{} ({ratio:.1}%)", format_bytes(info.total_packed, false)));
                                ui.end_row();

                                ui.strong(tr(lang, "ui_dictionary"));
                                ui.label(format!("{} MB", (info.dict_size / (1024 * 1024)).max(1)));
                                ui.end_row();

                                ui.strong(tr(lang, "ui_solid_volume_locked"));
                                ui.label(format!("{} / {} / {}", info.is_solid, info.is_volume, info.is_locked));
                                ui.end_row();

                                ui.strong(tr(lang, "ui_recovery_record_2"));
                                ui.label(if info.has_recovery_record { tr(lang, "yes") } else { tr(lang, "no") });
                                ui.end_row();

                                ui.strong(tr(lang, "ui_encryption"));
                                ui.label(&info.encryption_desc);
                                ui.end_row();

                                if let Some(ref oname) = info.original_name {
                                    ui.strong(tr(lang, "ui_original_name"));
                                    ui.label(oname);
                                    ui.end_row();
                                }
                                if info.original_time.is_some() {
                                    ui.strong(tr(lang, "ui_original_time"));
                                    ui.label(format_system_time(info.original_time, true));
                                    ui.end_row();
                                }
                            });
                        } else {
                            ui.label(tr(lang, "ui_disk_items_selected_see_files_progno"));
                        }
                    }
                    1 => {
                        if self.folder_stats.is_none() && !self.selected_paths.is_empty() {
                            self.folder_stats = Some(compute_folder_stats(&self.selected_paths));
                        }
                        if let Some(ref st) = self.folder_stats {
                            egui::Grid::new("folder_stats_grid").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                                ui.strong(tr(lang, "ui_files_folders_archives"));
                                ui.label(format!("{} / {} / {}", st.files, st.folders, st.archives));
                                ui.end_row();
                                ui.strong(tr(lang, "ui_total_size"));
                                ui.label(format!("{} ({} B)", format_bytes(st.total_size, false), st.total_size));
                                ui.end_row();
                                ui.strong(tr(lang, "ui_real_size_on_disk"));
                                ui.label(format!("{} (küme {} B)", format_bytes(st.real_size_on_disk, false), st.cluster_size));
                                ui.end_row();
                                ui.strong(tr(lang, "ui_cluster_slack"));
                                ui.label(format_bytes(st.slack_bytes, false));
                                ui.end_row();
                            });
                            ui.separator();
                            if ui.button(tr(lang, "ui_estimate_compression_prognosis")).clicked() {
                                self.prognosis = Some(estimate_compression_prognosis(&self.selected_paths, st.total_size));
                            }
                            if let Some(ref pr) = self.prognosis {
                                ui.label(format!(
                                    "{}: {:.1}% | ~{} | ~{:.2} s",
                                    tr(lang, "ui_estimated_ratio_size"),
                                    pr.ratio_percent,
                                    format_bytes(pr.estimated_packed_size, false),
                                    pr.estimated_duration.as_secs_f64()
                                ));
                            }
                        } else if let Some(ref info) = self.archive_info {
                            ui.label(format!(
                                "{}: {} ({} -> {})",
                                tr(lang, "ui_archive_summary"),
                                info.file_count,
                                format_bytes(info.total_size, false),
                                format_bytes(info.total_packed, false)
                            ));
                        }
                    }
                    2 => {
                        if let Some(ref info) = self.archive_info {
                            ui.add(egui::TextEdit::multiline(&mut self.comment_draft).desired_rows(8).desired_width(f32::INFINITY));
                            ui.horizontal(|ui| {
                                if ui.button(tr(lang, "save")).clicked() {
                                    let cmt = if self.comment_draft.is_empty() { None } else { Some(self.comment_draft.clone()) };
                                    action = Some(GuiAction::SaveArchiveComment {
                                        archive: info.path.clone(),
                                        comment: cmt,
                                    });
                                }
                                if ui.button(tr(lang, "clear")).clicked() {
                                    self.comment_draft.clear();
                                    action = Some(GuiAction::SaveArchiveComment {
                                        archive: info.path.clone(),
                                        comment: None,
                                    });
                                }
                            });
                        } else {
                            ui.weak(tr(lang, "ui_available_for_archives_only"));
                        }
                    }
                    3 => {
                        if let Some(ref info) = self.archive_info {
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_recovery_record"));
                                ui.add(egui::DragValue::new(&mut self.rr_percent).range(1..=50));
                                if ui.button(tr(lang, "ui_protect_archive")).clicked() {
                                    action = Some(GuiAction::ProtectArchive {
                                        archive: info.path.clone(),
                                        percent: self.rr_percent,
                                    });
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_recovery_volumes_rev"));
                                ui.add(egui::DragValue::new(&mut self.rv_count).range(1..=50));
                                if ui.button(tr(lang, "ui_create_rv")).clicked() {
                                    action = Some(GuiAction::CreateRecoveryVolumes {
                                        archive: info.path.clone(),
                                        count: self.rv_count,
                                    });
                                }
                            });
                            ui.separator();
                            if ui.add_enabled(!info.is_locked, egui::Button::new(tr(lang, "lock_archive"))).clicked() {
                                action = Some(GuiAction::LockArchive(info.path.clone()));
                            }
                        } else {
                            ui.weak(tr(lang, "ui_available_for_archives_only"));
                        }
                    }
                    _ => {
                        if let Some(ref info) = self.archive_info {
                            ui.label(format!("SFX offset: {} bytes", info.sfx_offset));
                            ui.horizontal(|ui| {
                                if ui.button(tr(lang, "sfx_options_btn")).clicked() {
                                    action = Some(GuiAction::OpenSfxForArchive(info.path.clone()));
                                }
                            });
                        } else {
                            ui.weak(tr(lang, "ui_available_for_archives_only"));
                        }
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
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
