use std::path::PathBuf;

use rarust_core::archive::{
    DeleteArchiveAfter, ExtractOptions, ExtractUpdateMode, OverwriteMode, PathMode,
};
use rarust_core::config::{AppConfig, Language};
use rarust_core::power::WhenDoneAction;
use rarust_core::security::MotwMode;

use crate::dialogs::{GuiAction, tab_strip};
use crate::i18n::tr;

pub struct ExtractDialogState {
    pub open: bool,
    pub tab: usize,
    pub archive_path: PathBuf,
    pub selected_only: Vec<String>,
    pub dest_dir_str: String,
    pub update_mode: ExtractUpdateMode,
    pub overwrite_mode: OverwriteMode,
    pub path_mode: PathMode,
    pub remove_redundant_folders: bool,
    pub keep_broken: bool,
    pub clear_archive_attr: bool,
    pub allow_incompatible_names: bool,
    pub open_in_explorer: bool,
    pub delete_archive_after: DeleteArchiveAfter,
    pub password: String,
    pub when_done: WhenDoneAction,
    pub save_settings_as_default: bool,
}

impl Default for ExtractDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            archive_path: PathBuf::new(),
            selected_only: Vec::new(),
            dest_dir_str: String::new(),
            update_mode: ExtractUpdateMode::ExtractAndReplace,
            overwrite_mode: OverwriteMode::Ask,
            path_mode: PathMode::Relative,
            remove_redundant_folders: true,
            keep_broken: false,
            clear_archive_attr: false,
            allow_incompatible_names: false,
            open_in_explorer: true,
            delete_archive_after: DeleteArchiveAfter::Never,
            password: String::new(),
            when_done: WhenDoneAction::DoNothing,
            save_settings_as_default: false,
        }
    }
}

impl ExtractDialogState {
    pub fn open_with(&mut self, archive: PathBuf, default_dest: PathBuf, selected_only: Vec<String>, cfg: &AppConfig) {
        self.archive_path = archive;
        self.selected_only = selected_only;
        self.dest_dir_str = default_dest.to_string_lossy().to_string();
        self.remove_redundant_folders = cfg.remove_redundant_folders;
        self.tab = 0;
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, cfg: &AppConfig, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut out_action = None;
        let mut win_open = self.open;

        egui::Window::new(tr(lang, "dlg_extract_title"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(540.0)
            .default_pos([280.0, 115.0])
            .show(ctx, |ui| {
                let tabs = [
                    tr(lang, "tab_general"),
                    tr(lang, "tab_advanced"),
                    tr(lang, "tab_options"),
                ];
                tab_strip(ui, &mut self.tab, &tabs);

                match self.tab {
                    0 => {
                        ui.label(tr(lang, "dest_path"));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.dest_dir_str).desired_width(400.0));
                            if ui.button(tr(lang, "browse")).clicked() {
                                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                    self.dest_dir_str = dir.to_string_lossy().to_string();
                                }
                            }
                        });
                        ui.columns(2, |cols| {
                            cols[0].strong(tr(lang, "update_mode"));
                            cols[0].radio_value(&mut self.update_mode, ExtractUpdateMode::ExtractAndReplace, tr(lang, "ui_extract_and_replace_files"));
                            cols[0].radio_value(&mut self.update_mode, ExtractUpdateMode::ExtractAndUpdate, tr(lang, "ui_extract_and_update_files"));
                            cols[0].radio_value(&mut self.update_mode, ExtractUpdateMode::FreshenOnly, tr(lang, "ui_freshen_existing_files_only"));

                            cols[0].add_space(6.0);
                            cols[0].strong(tr(lang, "overwrite_mode"));
                            cols[0].radio_value(&mut self.overwrite_mode, OverwriteMode::Ask, tr(lang, "ov_ask"));
                            cols[0].radio_value(&mut self.overwrite_mode, OverwriteMode::OverwriteAll, tr(lang, "ov_all"));
                            cols[0].radio_value(&mut self.overwrite_mode, OverwriteMode::SkipExisting, tr(lang, "ov_skip"));
                            cols[0].radio_value(&mut self.overwrite_mode, OverwriteMode::AutoRename, tr(lang, "ov_rename"));

                            cols[1].strong(tr(lang, "ui_quick_folders"));
                            let user_prof = rarust_core::config::user_home_dir();
                            let quick = [
                                (tr(lang, "ui_desktop"), user_prof.join("Desktop")),
                                (tr(lang, "ui_documents"), user_prof.join("Documents")),
                                (tr(lang, "ui_downloads"), user_prof.join("Downloads")),
                            ];
                            for (lbl, p) in quick {
                                if cols[1].selectable_label(false, lbl).clicked() {
                                    self.dest_dir_str = p.to_string_lossy().to_string();
                                }
                            }
                            if !cfg.extract_history.is_empty() {
                                cols[1].separator();
                                cols[1].weak(tr(lang, "ui_recent_paths"));
                                for hp in cfg.extract_history.iter().take(5) {
                                    if cols[1].selectable_label(false, hp).clicked() {
                                        self.dest_dir_str = hp.clone();
                                    }
                                }
                            }
                        });
                        ui.separator();
                        ui.checkbox(&mut self.open_in_explorer, tr(lang, "open_explorer_after"));
                        ui.checkbox(&mut self.keep_broken, tr(lang, "keep_broken"));
                    }
                    1 => {
                        ui.label(tr(lang, "ui_file_paths"));
                        ui.radio_value(&mut self.path_mode, PathMode::Relative, tr(lang, "ui_extract_full_paths"));
                        ui.radio_value(&mut self.path_mode, PathMode::None, tr(lang, "ui_do_not_extract_paths"));
                        ui.separator();
                        ui.checkbox(&mut self.remove_redundant_folders, tr(lang, "ui_remove_redundant_folders_from_extrac"));
                        ui.checkbox(&mut self.clear_archive_attr, tr(lang, "ui_clear_archive_attribute"));
                        ui.checkbox(&mut self.allow_incompatible_names, tr(lang, "ui_allow_incompatible_names"));
                        ui.separator();
                        ui.label(tr(lang, "ui_delete_archive"));
                        ui.radio_value(&mut self.delete_archive_after, DeleteArchiveAfter::Never, tr(lang, "ui_never"));
                        ui.radio_value(&mut self.delete_archive_after, DeleteArchiveAfter::Always, tr(lang, "ui_always_if_no_errors"));
                        ui.radio_value(&mut self.delete_archive_after, DeleteArchiveAfter::RecycleBin, tr(lang, "ui_move_to_recycle_bin"));
                    }
                    _ => {
                        ui.label(tr(lang, "ui_optional_password"));
                        ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                        ui.checkbox(&mut self.save_settings_as_default, tr(lang, "ui_save_settings"));
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_when_done"));
                            egui::ComboBox::from_id_salt("ext_when_done")
                                .selected_text(format!("{:?}", self.when_done))
                                .show_ui(ui, |ui| {
                                    for a in [
                                        WhenDoneAction::DoNothing,
                                        WhenDoneAction::ExitRaRust,
                                        WhenDoneAction::Sleep,
                                        WhenDoneAction::Hibernate,
                                        WhenDoneAction::RestartPc,
                                        WhenDoneAction::TurnOffPc,
                                    ] {
                                        ui.selectable_value(&mut self.when_done, a, format!("{a:?}"));
                                    }
                                });
                        });
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        let opts = ExtractOptions {
                            dest_dir: PathBuf::from(self.dest_dir_str.trim()),
                            update_mode: self.update_mode,
                            overwrite_mode: self.overwrite_mode,
                            path_mode: self.path_mode,
                            remove_redundant_folders: self.remove_redundant_folders,
                            keep_broken: self.keep_broken,
                            password: if self.password.is_empty() { None } else { Some(self.password.clone()) },
                            prohibited_masks: cfg.prohibited_extract_types.clone(),
                            motw_mode: cfg.motw_mode(),
                            motw_custom_masks: cfg.motw_custom_masks.clone(),
                            motw_zone_only: cfg.motw_zone_only,
                            wipe_temp_mode: cfg.wipe_temp_mode,
                            allow_incompatible_names: self.allow_incompatible_names,
                            clear_archive_attr: self.clear_archive_attr,
                            delete_archive_after: self.delete_archive_after,
                            open_in_explorer: self.open_in_explorer,
                            selected_only: self.selected_only.clone(),
                            when_done: self.when_done,
                        };
                        let _ = MotwMode::Never;
                        out_action = Some(GuiAction::StartExtract {
                            archive: self.archive_path.clone(),
                            options: opts,
                        });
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
        out_action
    }
}
