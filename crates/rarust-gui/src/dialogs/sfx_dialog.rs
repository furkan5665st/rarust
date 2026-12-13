use std::path::PathBuf;

use rarust_core::config::Language;
use rarust_core::sfx::{SfxConfig, SfxOverwriteMode, SfxShortcut, SfxSilentMode, SfxUpdateMode, available_sfx_modules};

use crate::dialogs::{GuiAction, tab_strip};
use crate::i18n::tr;

pub struct SfxDialogState {
    pub open: bool,
    pub tab: usize,
    pub target_archive: Option<PathBuf>,
    pub cfg: SfxConfig,
    pub show_shortcut_modal: bool,
    pub shortcut_draft: SfxShortcut,
    pub editing_shortcut_idx: Option<usize>,
}

impl Default for SfxDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            target_archive: None,
            cfg: SfxConfig::default(),
            show_shortcut_modal: false,
            shortcut_draft: SfxShortcut {
                desktop: true,
                start_menu: false,
                startup: false,
                source_file: String::new(),
                dest_folder: String::new(),
                description: String::new(),
                name: String::new(),
                icon: String::new(),
            },
            editing_shortcut_idx: None,
        }
    }
}

impl SfxDialogState {
    pub fn open_for_add(&mut self, cfg: SfxConfig) {
        self.cfg = cfg;
        self.target_archive = None;
        self.tab = 0;
        self.open = true;
    }

    pub fn open_for_archive(&mut self, archive: PathBuf) {
        self.target_archive = Some(archive);
        self.tab = 0;
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> (Option<GuiAction>, Option<SfxConfig>) {
        if !self.open {
            return (None, None);
        }
        let mut action = None;
        let mut updated_cfg = None;
        let mut win_open = self.open;

        egui::Window::new(tr(lang, "ui_advanced_sfx_options"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(540.0)
            .show(ctx, |ui| {
                let tabs = [
                    tr(lang, "tab_general"),
                    tr(lang, "ui_setup"),
                    tr(lang, "ui_modes"),
                    tr(lang, "tab_advanced"),
                    tr(lang, "ui_update"),
                    tr(lang, "ui_text"),
                    tr(lang, "ui_license"),
                    tr(lang, "ui_text_icon"),
                ];
                tab_strip(ui, &mut self.tab, &tabs);

                match self.tab {
                    0 => {
                        ui.label(tr(lang, "ui_path_to_extract"));
                        ui.text_edit_singleline(&mut self.cfg.path);
                        ui.checkbox(&mut self.cfg.create_in_program_files, tr(lang, "ui_create_in_program_files"));
                        ui.checkbox(&mut self.cfg.create_in_current, tr(lang, "ui_create_in_current_folder"));
                        ui.checkbox(&mut self.cfg.absolute_path, tr(lang, "ui_absolute_path"));
                        ui.checkbox(&mut self.cfg.save_and_restore_paths, tr(lang, "ui_save_and_restore_paths"));
                        ui.separator();
                        ui.checkbox(&mut self.cfg.is_console, tr(lang, "ui_console_sfx_module"));
                        for m in available_sfx_modules() {
                            ui.weak(format!("{} — {}", m.name, m.description));
                        }
                    }
                    1 => {
                        ui.label(tr(lang, "ui_run_after_extraction"));
                        ui.text_edit_singleline(&mut self.cfg.setup_after);
                        ui.label(tr(lang, "ui_run_before_extraction"));
                        ui.text_edit_singleline(&mut self.cfg.setup_before);
                        ui.checkbox(&mut self.cfg.wait_and_return_exit_code, tr(lang, "ui_wait_and_return_exit_code"));
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_exit_code_adjustment"));
                            ui.add(egui::DragValue::new(&mut self.cfg.exit_code_adjustment));
                        });
                    }
                    2 => {
                        ui.checkbox(&mut self.cfg.temp_mode, tr(lang, "ui_unpack_to_temporary_folder"));
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_title"));
                            ui.text_edit_singleline(&mut self.cfg.temp_question_title);
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_question"));
                            ui.text_edit_singleline(&mut self.cfg.temp_question);
                        });
                        ui.checkbox(&mut self.cfg.restrict_folder_access, tr(lang, "ui_restrict_folder_access"));
                        ui.separator();
                        ui.label(tr(lang, "ui_silent_mode"));
                        ui.radio_value(&mut self.cfg.silent_mode, SfxSilentMode::DisplayAll, tr(lang, "ui_display_all"));
                        ui.radio_value(&mut self.cfg.silent_mode, SfxSilentMode::HideStartDialog, tr(lang, "ui_hide_start_dialog"));
                        ui.radio_value(&mut self.cfg.silent_mode, SfxSilentMode::HideAll, tr(lang, "ui_hide_all"));
                    }
                    3 => {
                        ui.checkbox(&mut self.cfg.request_admin, tr(lang, "ui_request_administrative_access"));
                        ui.label(tr(lang, "ui_files_to_delete_in_destination_folde"));
                        ui.text_edit_singleline(&mut self.cfg.delete_files);
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.strong(tr(lang, "ui_shortcuts"));
                            if ui.button(tr(lang, "ui_add_shortcut")).clicked() {
                                self.editing_shortcut_idx = None;
                                self.shortcut_draft = SfxShortcut {
                                    desktop: true,
                                    start_menu: false,
                                    startup: false,
                                    source_file: String::new(),
                                    dest_folder: String::new(),
                                    description: String::new(),
                                    name: String::new(),
                                    icon: String::new(),
                                };
                                self.show_shortcut_modal = true;
                            }
                        });
                        let mut remove_idx = None;
                        for (i, sc) in self.cfg.shortcuts.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} -> {} ({})", sc.name, sc.source_file, if sc.desktop { "Desktop" } else { "Start" }));
                                if ui.button(tr(lang, "delete")).clicked() {
                                    remove_idx = Some(i);
                                }
                            });
                        }
                        if let Some(ri) = remove_idx {
                            self.cfg.shortcuts.remove(ri);
                        }
                    }
                    4 => {
                        ui.label(tr(lang, "update_mode"));
                        ui.radio_value(&mut self.cfg.update_mode, SfxUpdateMode::ExtractAndReplace, tr(lang, "ui_extract_and_replace_files"));
                        ui.radio_value(&mut self.cfg.update_mode, SfxUpdateMode::ExtractAndUpdate, tr(lang, "ui_extract_and_update_files"));
                        ui.radio_value(&mut self.cfg.update_mode, SfxUpdateMode::FreshenOnly, tr(lang, "ui_freshen_existing_files_only"));
                        ui.separator();
                        ui.label(tr(lang, "overwrite_mode"));
                        ui.radio_value(&mut self.cfg.overwrite_mode, SfxOverwriteMode::Ask, tr(lang, "ov_ask"));
                        ui.radio_value(&mut self.cfg.overwrite_mode, SfxOverwriteMode::OverwriteAll, tr(lang, "ov_all"));
                        ui.radio_value(&mut self.cfg.overwrite_mode, SfxOverwriteMode::SkipExisting, tr(lang, "ov_skip"));
                    }
                    5 => {
                        ui.label(tr(lang, "ui_title_of_sfx_window"));
                        ui.text_edit_singleline(&mut self.cfg.title);
                        ui.label(tr(lang, "ui_text_to_display_in_sfx_window"));
                        ui.text_edit_multiline(&mut self.cfg.text);
                        ui.label(tr(lang, "ui_completion_title_text"));
                        ui.text_edit_singleline(&mut self.cfg.completion_title);
                        ui.text_edit_multiline(&mut self.cfg.completion_text);
                    }
                    6 => {
                        ui.label(tr(lang, "ui_license_title"));
                        ui.text_edit_singleline(&mut self.cfg.license_title);
                        ui.label(tr(lang, "ui_license_text"));
                        ui.text_edit_multiline(&mut self.cfg.license_text);
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_custom_logo_bmp_png"));
                            ui.text_edit_singleline(&mut self.cfg.logo_path);
                            if ui.button(tr(lang, "browse")).clicked() {
                                if let Some(p) = rfd::FileDialog::new().pick_file() {
                                    self.cfg.logo_path = p.to_string_lossy().to_string();
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_sfx_icon_ico"));
                            ui.text_edit_singleline(&mut self.cfg.icon_path);
                            if ui.button(tr(lang, "browse")).clicked() {
                                if let Some(p) = rfd::FileDialog::new().add_filter("Icon", &["ico"]).pick_file() {
                                    self.cfg.icon_path = p.to_string_lossy().to_string();
                                }
                            }
                        });
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        if let Some(ref arc) = self.target_archive {
                            action = Some(GuiAction::ApplySfxToArchive {
                                archive: arc.clone(),
                                add_sfx: true,
                                cfg: self.cfg.clone(),
                            });
                        } else {
                            updated_cfg = Some(self.cfg.clone());
                        }
                        self.open = false;
                    }
                    if self.target_archive.is_some() {
                        if ui.button(tr(lang, "ui_remove_sfx")).clicked() {
                            if let Some(ref arc) = self.target_archive {
                                action = Some(GuiAction::ApplySfxToArchive {
                                    archive: arc.clone(),
                                    add_sfx: false,
                                    cfg: self.cfg.clone(),
                                });
                            }
                            self.open = false;
                        }
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        self.open = false;
                    }
                });
            });

        if !win_open {
            self.open = false;
        }

        if self.show_shortcut_modal {
            egui::Window::new(tr(lang, "ui_add_sfx_shortcut"))
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.checkbox(&mut self.shortcut_draft.desktop, tr(lang, "ui_desktop"));
                    ui.checkbox(&mut self.shortcut_draft.start_menu, tr(lang, "ui_start_menu"));
                    ui.checkbox(&mut self.shortcut_draft.startup, tr(lang, "ui_startup"));
                    ui.label(tr(lang, "ui_source_file_name"));
                    ui.text_edit_singleline(&mut self.shortcut_draft.source_file);
                    ui.label(tr(lang, "ui_shortcut_name"));
                    ui.text_edit_singleline(&mut self.shortcut_draft.name);
                    ui.label(tr(lang, "ui_description"));
                    ui.text_edit_singleline(&mut self.shortcut_draft.description);
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "ok")).clicked() {
                            self.cfg.shortcuts.push(self.shortcut_draft.clone());
                            self.show_shortcut_modal = false;
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.show_shortcut_modal = false;
                        }
                    });
                });
        }

        (action, updated_cfg)
    }
}
