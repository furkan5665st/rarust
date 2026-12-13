use rarust_core::config::{
    AppConfig, ColorMode, Language, ListViewMode, ToolbarSize, UnderlineMode, ViewerType,
    WipeTempMode, save_config,
};
use rarust_core::shell::{
    DEFAULT_ARCHIVE_EXTENSIONS, InstallMode, InstallScope, IntegrationOptions, IntegrationStatus,
    ShellIntegrationPrefs, apply_integration, is_elevated, load_shell_prefs,
    needs_elevation_for_options, open_default_apps_settings, query_integration_status,
    relaunch_elevated_for_integration, remove_integration, save_shell_prefs,
};

use crate::dialogs::{GuiAction, tab_strip};
use crate::i18n::{context_menu_labels, tr};
use crate::icons::IconId;

const INTEGRATION_EXTS: &[&str] = &[
    "rar", "zip", "7z", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "cab",
    "lzh", "arj", "iso",
];

pub struct SettingsDialogState {
    pub open: bool,
    pub tab: usize,
    pub draft: AppConfig,
    pub status_msg: String,
    pub scope: InstallScope,
    pub integration_status: IntegrationStatus,
    pub shell_prefs: ShellIntegrationPrefs,
    pub show_vol_presets: bool,
    pub show_dict_presets: bool,
    pub show_columns: bool,
    pub show_toolbar_btns: bool,
    pub show_context_items: bool,
    pub new_vol_label: String,
    pub new_vol_mb: u64,
}

impl Default for SettingsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            draft: AppConfig::default(),
            status_msg: String::new(),
            scope: InstallScope::CurrentUser,
            integration_status: IntegrationStatus::default(),
            shell_prefs: ShellIntegrationPrefs::default(),
            show_vol_presets: false,
            show_dict_presets: false,
            show_columns: false,
            show_toolbar_btns: false,
            show_context_items: false,
            new_vol_label: "250 MB".into(),
            new_vol_mb: 250,
        }
    }
}

impl SettingsDialogState {
    pub fn open_with(&mut self, cfg: &AppConfig) {
        self.open_tab(cfg, 0);
    }

    pub fn open_tab(&mut self, cfg: &AppConfig, tab: usize) {
        self.draft = cfg.clone();
        self.status_msg.clear();
        self.shell_prefs = load_shell_prefs();
        self.scope = self.shell_prefs.preferred_scope;
        self.integration_status = query_integration_status(None);
        self.tab = tab.min(7);
        self.open = true;
    }

    pub fn refresh_integration_status(&mut self) {
        self.integration_status = query_integration_status(None);
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut out_action = None;
        let mut win_open = self.open;

        egui::Window::new(tr(lang, "dlg_settings_title"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(610.0)
            .default_pos([245.0, 95.0])
            .show(ctx, |ui| {
                let tabs = [
                    tr(lang, "set_interface"),
                    tr(lang, "set_system"),
                    tr(lang, "set_compression"),
                    tr(lang, "set_paths"),
                    tr(lang, "set_filelist"),
                    tr(lang, "set_viewer"),
                    tr(lang, "set_security"),
                    tr(lang, "set_integration"),
                ];
                tab_strip(ui, &mut self.tab, &tabs);

                egui::ScrollArea::vertical()
                    .max_height(380.0)
                    .show(ui, |ui| match self.tab {
                        0 => {
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "language_label"));
                                let selected_lang_text = if self.draft.language == Language::Auto {
                                    format!(
                                        "System Default ({})",
                                        Language::detect_system().display_name()
                                    )
                                } else {
                                    self.draft.language.display_name().to_string()
                                };
                                egui::ComboBox::from_id_salt("set_lang")
                                    .width(210.0)
                                    .selected_text(selected_lang_text)
                                    .show_ui(ui, |ui| {
                                        for &l in Language::ALL {
                                            let lbl = if l == Language::Auto {
                                                format!(
                                                    "System Default ({})",
                                                    Language::detect_system().display_name()
                                                )
                                            } else {
                                                l.display_name().to_string()
                                            };
                                            ui.selectable_value(&mut self.draft.language, l, lbl);
                                        }
                                    });
                                ui.label(tr(lang, "color_mode_label"));
                                let cm_lbl = match self.draft.color_mode {
                                    ColorMode::SystemDefault => tr(lang, "ui_system_default"),
                                    ColorMode::Dark => tr(lang, "ui_dark"),
                                    ColorMode::Light => tr(lang, "ui_light"),
                                };
                                egui::ComboBox::from_id_salt("set_cmode")
                                    .selected_text(cm_lbl)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.draft.color_mode,
                                            ColorMode::SystemDefault,
                                            tr(lang, "ui_system_default"),
                                        );
                                        ui.selectable_value(
                                            &mut self.draft.color_mode,
                                            ColorMode::Dark,
                                            tr(lang, "ui_dark"),
                                        );
                                        ui.selectable_value(
                                            &mut self.draft.color_mode,
                                            ColorMode::Light,
                                            tr(lang, "ui_light"),
                                        );
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_toolbar_icon_size"));
                                ui.radio_value(
                                    &mut self.draft.toolbar_size,
                                    ToolbarSize::Large,
                                    tr(lang, "ui_large"),
                                );
                                ui.radio_value(
                                    &mut self.draft.toolbar_size,
                                    ToolbarSize::Small,
                                    tr(lang, "ui_small"),
                                );
                                if ui.button(tr(lang, "ui_select_buttons")).clicked() {
                                    self.show_toolbar_btns = true;
                                }
                            });
                            ui.checkbox(
                                &mut self.draft.show_button_text,
                                tr(lang, "ui_show_button_labels"),
                            );
                            ui.checkbox(
                                &mut self.draft.show_main_toolbar,
                                tr(lang, "ui_show_main_toolbar"),
                            );
                            ui.checkbox(
                                &mut self.draft.show_address_bar,
                                tr(lang, "ui_show_address_bar"),
                            );
                            ui.checkbox(
                                &mut self.draft.show_up_button,
                                tr(lang, "ui_show_up_button"),
                            );
                            ui.checkbox(
                                &mut self.draft.show_archive_comment,
                                tr(lang, "ui_show_archive_comment"),
                            );
                            ui.checkbox(
                                &mut self.draft.keep_archive_history,
                                tr(lang, "ui_keep_archive_history"),
                            );
                            ui.checkbox(
                                &mut self.draft.allow_dialog_history,
                                tr(lang, "ui_dialog_history"),
                            );
                            ui.checkbox(
                                &mut self.draft.activate_wizard_on_start,
                                tr(lang, "ui_activate_wizard_on_start"),
                            );
                            ui.checkbox(&mut self.draft.enable_sound, tr(lang, "ui_enable_sound"));
                        }
                        1 => {
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_threads"));
                                ui.add(egui::DragValue::new(&mut self.draft.threads).range(1..=64));
                            });
                            ui.checkbox(
                                &mut self.draft.low_priority,
                                tr(lang, "ui_multitasking_in_background_low_prior"),
                            );
                            ui.checkbox(
                                &mut self.draft.large_memory_pages,
                                tr(lang, "ui_use_large_memory_pages"),
                            );
                            ui.checkbox(
                                &mut self.draft.log_errors_to_file,
                                tr(lang, "ui_log_errors_to_file"),
                            );
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_max_log_size_kb"));
                                ui.add(
                                    egui::DragValue::new(&mut self.draft.max_log_kb)
                                        .range(64..=102400),
                                );
                            });
                        }
                        2 => {
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_max_extract_dict_gb"));
                                ui.add(
                                    egui::DragValue::new(&mut self.draft.max_extract_dict_gb)
                                        .range(1..=64),
                                );
                            });
                            ui.label(tr(lang, "ui_file_types_to_open_as_archives"));
                            ui.text_edit_singleline(&mut self.draft.open_as_archive_first);
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui.button(tr(lang, "ui_define_volume_sizes")).clicked() {
                                    self.show_vol_presets = true;
                                }
                                if ui.button(tr(lang, "ui_define_dict_sizes")).clicked() {
                                    self.show_dict_presets = true;
                                }
                            });
                        }
                        3 => {
                            ui.label(tr(lang, "ui_folder_for_temporary_files"));
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.draft.temp_folder)
                                        .desired_width(400.0),
                                );
                                if ui.button(tr(lang, "browse")).clicked() {
                                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                        self.draft.temp_folder = d.to_string_lossy().to_string();
                                    }
                                }
                            });
                            ui.checkbox(
                                &mut self.draft.temp_removable_only,
                                tr(lang, "ui_use_only_for_removable_disks"),
                            );
                            ui.label(tr(lang, "ui_startup_folder"));
                            ui.text_edit_singleline(&mut self.draft.startup_folder);
                            ui.checkbox(
                                &mut self.draft.restore_last_folder,
                                tr(lang, "ui_restore_last_working_folder"),
                            );
                            ui.label(tr(lang, "ui_default_folder_for_extracted_files"));
                            ui.text_edit_singleline(&mut self.draft.default_extract_folder);
                            ui.checkbox(
                                &mut self.draft.append_archive_name,
                                tr(lang, "ui_append_archive_name_to_path"),
                            );
                            ui.checkbox(
                                &mut self.draft.remove_redundant_folders,
                                tr(lang, "ui_remove_redundant_folders"),
                            );
                        }
                        4 => {
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_list_view"));
                                ui.radio_value(
                                    &mut self.draft.list_view_mode,
                                    ListViewMode::Details,
                                    tr(lang, "details_mode"),
                                );
                                ui.radio_value(
                                    &mut self.draft.list_view_mode,
                                    ListViewMode::List,
                                    tr(lang, "list_mode"),
                                );
                            });
                            ui.checkbox(
                                &mut self.draft.show_grid_lines,
                                tr(lang, "ui_grid_lines"),
                            );
                            ui.checkbox(
                                &mut self.draft.full_row_select,
                                tr(lang, "ui_full_row_select"),
                            );
                            ui.checkbox(&mut self.draft.checkboxes, tr(lang, "ui_checkboxes"));
                            ui.checkbox(
                                &mut self.draft.show_archives_first,
                                tr(lang, "ui_show_archives_first"),
                            );
                            ui.checkbox(
                                &mut self.draft.color_encrypted_compressed,
                                tr(lang, "ui_highlight_encrypted_items"),
                            );
                            ui.checkbox(
                                &mut self.draft.show_seconds,
                                tr(lang, "ui_show_seconds_in_time"),
                            );
                            ui.checkbox(&mut self.draft.exact_sizes, tr(lang, "ui_exact_sizes"));
                            ui.horizontal(|ui| {
                                ui.label(tr(lang, "ui_underline"));
                                ui.radio_value(
                                    &mut self.draft.underline_mode,
                                    UnderlineMode::None,
                                    tr(lang, "ui_none"),
                                );
                                ui.radio_value(
                                    &mut self.draft.underline_mode,
                                    UnderlineMode::Current,
                                    tr(lang, "ui_current"),
                                );
                                ui.radio_value(
                                    &mut self.draft.underline_mode,
                                    UnderlineMode::All,
                                    tr(lang, "all"),
                                );
                            });
                            if ui.button(tr(lang, "ui_select_columns")).clicked() {
                                self.show_columns = true;
                            }
                        }
                        5 => {
                            ui.label(tr(lang, "ui_viewer_type"));
                            ui.radio_value(
                                &mut self.draft.viewer_type,
                                ViewerType::Internal,
                                tr(lang, "ui_internal_viewer"),
                            );
                            ui.radio_value(
                                &mut self.draft.viewer_type,
                                ViewerType::External,
                                tr(lang, "ui_external_viewer"),
                            );
                            ui.radio_value(
                                &mut self.draft.viewer_type,
                                ViewerType::Associated,
                                tr(lang, "ui_associated_program"),
                            );
                            ui.label(tr(lang, "ui_external_viewer_path"));
                            ui.text_edit_singleline(&mut self.draft.external_viewer_path);
                            ui.checkbox(
                                &mut self.draft.viewer_autodetect_encoding,
                                tr(lang, "ui_autodetect_encoding"),
                            );
                            ui.checkbox(
                                &mut self.draft.viewer_word_wrap,
                                tr(lang, "ui_word_wrap"),
                            );
                        }
                        6 => {
                            ui.label(tr(lang, "ui_file_types_to_exclude_from_extractin"));
                            ui.text_edit_singleline(&mut self.draft.prohibited_extract_types);
                            ui.separator();
                            ui.label(tr(lang, "ui_propagate_mark_of_the_web"));
                            ui.radio_value(
                                &mut self.draft.motw_mode_idx,
                                0,
                                tr(lang, "ui_never"),
                            );
                            ui.radio_value(
                                &mut self.draft.motw_mode_idx,
                                1,
                                tr(lang, "ui_for_office_files_and_executables"),
                            );
                            ui.radio_value(
                                &mut self.draft.motw_mode_idx,
                                2,
                                tr(lang, "ui_for_all_files"),
                            );
                            ui.radio_value(
                                &mut self.draft.motw_mode_idx,
                                3,
                                tr(lang, "ui_user_defined"),
                            );
                            ui.text_edit_singleline(&mut self.draft.motw_custom_masks);
                            ui.checkbox(
                                &mut self.draft.motw_zone_only,
                                tr(lang, "ui_copy_zoneid_only"),
                            );
                            ui.separator();
                            ui.label(tr(lang, "ui_wipe_temporary_files"));
                            ui.radio_value(
                                &mut self.draft.wipe_temp_mode,
                                WipeTempMode::Never,
                                tr(lang, "ui_never"),
                            );
                            ui.radio_value(
                                &mut self.draft.wipe_temp_mode,
                                WipeTempMode::EncryptedOnly,
                                tr(lang, "ui_encrypted_only"),
                            );
                            ui.radio_value(
                                &mut self.draft.wipe_temp_mode,
                                WipeTempMode::Always,
                                tr(lang, "ui_always"),
                            );
                        }
                        _ => {
                            self.render_integration_tab(ui, lang);
                        }
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        self.shell_prefs.preferred_scope = self.scope;
                        self.shell_prefs.system_wide_requested =
                            self.scope == InstallScope::AllUsers;
                        let _ = save_shell_prefs(&self.shell_prefs);
                        out_action = Some(GuiAction::ApplyConfig(self.draft.clone()));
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

        if self.show_vol_presets {
            egui::Window::new(tr(lang, "ui_define_volume_sizes_2"))
                .collapsible(false)
                .show(ctx, |ui| {
                    for vp in &mut self.draft.volume_presets {
                        ui.checkbox(&mut vp.enabled, &vp.label);
                    }
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.new_vol_label);
                        ui.add(
                            egui::DragValue::new(&mut self.new_vol_mb)
                                .range(1..=100_000)
                                .suffix(" MB"),
                        );
                        if ui.button(tr(lang, "add")).clicked() {
                            self.draft
                                .volume_presets
                                .push(rarust_core::config::VolumeSizePreset {
                                    label: self.new_vol_label.clone(),
                                    bytes: self.new_vol_mb * 1024 * 1024,
                                    enabled: true,
                                });
                        }
                    });
                    if ui.button(tr(lang, "close")).clicked() {
                        self.show_vol_presets = false;
                    }
                });
        }

        if self.show_dict_presets {
            egui::Window::new(tr(lang, "ui_define_dictionary_sizes"))
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for dp in &mut self.draft.dict_presets {
                            ui.checkbox(&mut dp.enabled, format!("{} MB", dp.size_mb));
                        }
                    });
                    if ui.button(tr(lang, "close")).clicked() {
                        self.show_dict_presets = false;
                    }
                });
        }

        if self.show_columns {
            egui::Window::new(tr(lang, "ui_select_columns_2"))
                .collapsible(false)
                .show(ctx, |ui| {
                    let c = &mut self.draft.columns_inside;
                    ui.checkbox(&mut c.size, tr(lang, "col_size"));
                    ui.checkbox(&mut c.packed, tr(lang, "col_packed"));
                    ui.checkbox(&mut c.kind, tr(lang, "col_type"));
                    ui.checkbox(&mut c.modified, tr(lang, "col_modified"));
                    ui.checkbox(&mut c.created, tr(lang, "col_created"));
                    ui.checkbox(&mut c.accessed, tr(lang, "col_accessed"));
                    ui.checkbox(&mut c.attributes, tr(lang, "col_attr"));
                    ui.checkbox(&mut c.checksum, tr(lang, "col_crc"));
                    self.draft.columns_outside.size = c.size;
                    self.draft.columns_outside.kind = c.kind;
                    self.draft.columns_outside.modified = c.modified;
                    self.draft.columns_outside.created = c.created;
                    self.draft.columns_outside.accessed = c.accessed;
                    self.draft.columns_outside.attributes = c.attributes;
                    if ui.button(tr(lang, "close")).clicked() {
                        self.show_columns = false;
                    }
                });
        }

        if self.show_toolbar_btns {
            egui::Window::new(tr(lang, "ui_select_toolbar_buttons"))
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for &name in IconId::ALL_TOOLBAR_NAMES {
                            let mut inc = self.draft.toolbar_outside.iter().any(|s| s == name);
                            if ui.checkbox(&mut inc, name).changed() {
                                if inc {
                                    self.draft.toolbar_outside.push(name.to_string());
                                    self.draft.toolbar_inside.push(name.to_string());
                                } else {
                                    self.draft.toolbar_outside.retain(|s| s != name);
                                    self.draft.toolbar_inside.retain(|s| s != name);
                                }
                            }
                        }
                    });
                    if ui.button(tr(lang, "close")).clicked() {
                        self.show_toolbar_btns = false;
                    }
                });
        }

        if self.show_context_items {
            egui::Window::new(tr(lang, "ui_context_menu_items_2"))
                .collapsible(false)
                .show(ctx, |ui| {
                    let ci = &mut self.draft.context_items;
                    ui.checkbox(&mut ci.open_archive, tr(lang, "ctx_open_with_rarust"));
                    ui.checkbox(&mut ci.extract_files, tr(lang, "ctx_extract_files"));
                    ui.checkbox(&mut ci.extract_here, tr(lang, "ctx_extract_here"));
                    ui.checkbox(
                        &mut ci.extract_to_folder,
                        tr(lang, "ui_extract_to_subfolder_item"),
                    );
                    ui.checkbox(&mut ci.test_archive, tr(lang, "ctx_test_archive"));
                    ui.checkbox(&mut ci.convert_archive, tr(lang, "ctx_convert_archive"));
                    ui.separator();
                    ui.checkbox(&mut ci.add_to_archive, tr(lang, "ctx_add_to_archive"));
                    ui.checkbox(&mut ci.add_to_name, tr(lang, "ui_add_to_rar_item"));
                    if ui.button(tr(lang, "close")).clicked() {
                        self.show_context_items = false;
                    }
                });
        }

        out_action
    }

    fn render_integration_tab(&mut self, ui: &mut egui::Ui, lang: Language) {
        let mode_lbl = match self.integration_status.install_mode {
            InstallMode::Portable => tr(lang, "ui_mode_portable"),
            InstallMode::InstalledUser => tr(lang, "ui_mode_installed_user"),
            InstallMode::InstalledMachine => tr(lang, "ui_mode_installed_machine"),
        };
        let priv_lbl = if self.integration_status.is_elevated {
            tr(lang, "ui_status_elevated")
        } else {
            tr(lang, "ui_status_standard")
        };
        let reg_lbl = if self.integration_status.user_registered
            || self.integration_status.machine_registered
        {
            tr(lang, "ui_status_registered")
        } else {
            tr(lang, "ui_status_not_registered")
        };

        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(tr(lang, "ui_install_mode_label"));
                ui.label(mode_lbl);
                ui.separator();
                ui.strong(tr(lang, "ui_status_label"));
                ui.label(format!("{reg_lbl} ({priv_lbl})"));
            });
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.strong(tr(lang, "ui_associate_rarust_with"));
            if ui.small_button(tr(lang, "ui_select_all_exts")).clicked() {
                self.draft.associated_extensions = DEFAULT_ARCHIVE_EXTENSIONS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
            }
            if ui.small_button(tr(lang, "ui_select_none_exts")).clicked() {
                self.draft.associated_extensions.clear();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for &ext in INTEGRATION_EXTS {
                let mut has = self
                    .draft
                    .associated_extensions
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(ext));
                if ui.checkbox(&mut has, ext.to_uppercase()).changed() {
                    if has {
                        self.draft.associated_extensions.push(ext.to_string());
                    } else {
                        self.draft
                            .associated_extensions
                            .retain(|e| !e.eq_ignore_ascii_case(ext));
                    }
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.strong(tr(lang, "ui_integration_scope"));
            ui.radio_value(
                &mut self.scope,
                InstallScope::CurrentUser,
                tr(lang, "ui_scope_current_user"),
            );
            ui.radio_value(
                &mut self.scope,
                InstallScope::AllUsers,
                tr(lang, "ui_scope_all_users"),
            );
        });

        ui.checkbox(
            &mut self.draft.integrate_into_shell,
            tr(lang, "ui_integrate_rarust_into_shell"),
        );
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut self.draft.cascaded_context_menus,
                tr(lang, "ui_cascaded_context_menus"),
            );
            ui.checkbox(
                &mut self.draft.icons_in_context_menus,
                tr(lang, "ui_icons_in_context_menus"),
            );
            if ui.button(tr(lang, "ui_context_menu_items")).clicked() {
                self.show_context_items = true;
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr(lang, "ui_register_integration")).clicked() {
                self.apply_selected_integration(lang);
            }
            if ui.button(tr(lang, "ui_unregister_integration")).clicked() {
                self.remove_selected_integration(lang);
            }
            if ui.button(tr(lang, "ui_open_default_apps")).clicked() {
                if let Err(e) = open_default_apps_settings() {
                    self.status_msg = format!("Error: {e}");
                }
            }
        });

        ui.add_space(4.0);
        ui.weak(tr(lang, "ui_default_apps_hint"));

        if !self.status_msg.is_empty() {
            ui.add_space(4.0);
            ui.label(&self.status_msg);
        }
    }

    fn apply_selected_integration(&mut self, lang: Language) {
        self.draft.integrate_into_shell = true;
        self.shell_prefs.preferred_scope = self.scope;
        self.shell_prefs.system_wide_requested = self.scope == InstallScope::AllUsers;
        let _ = save_shell_prefs(&self.shell_prefs);
        let _ = save_config(&self.draft);

        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                self.status_msg = format!("Error: {e}");
                return;
            }
        };
        let mut opts = IntegrationOptions::from_app_config(
            &self.draft,
            self.scope,
            exe.clone(),
            context_menu_labels(lang),
        );
        opts.set_as_default_mime = true;

        if needs_elevation_for_options(&opts) {
            let args = vec![
                "--apply-shell-integration".to_string(),
                "--scope".to_string(),
                "machine".to_string(),
            ];
            match relaunch_elevated_for_integration(&exe, &args) {
                Ok(()) => {
                    self.status_msg = tr(lang, "ui_integration_relaunch_admin").into();
                }
                Err(_) => {
                    self.status_msg = tr(lang, "elev_relaunch_failed").into();
                }
            }
        } else {
            match apply_integration(&opts) {
                Ok(msgs) => {
                    self.status_msg = msgs.join("; ");
                    self.refresh_integration_status();
                }
                Err(e) => {
                    self.status_msg = format!("Error: {e}");
                }
            }
        }
    }

    fn remove_selected_integration(&mut self, lang: Language) {
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                self.status_msg = format!("Error: {e}");
                return;
            }
        };
        if self.scope == InstallScope::AllUsers && !is_elevated() {
            let args = vec![
                "--apply-shell-integration".to_string(),
                "--scope".to_string(),
                "machine".to_string(),
                "--remove".to_string(),
            ];
            match relaunch_elevated_for_integration(&exe, &args) {
                Ok(()) => {
                    self.status_msg = tr(lang, "ui_integration_relaunch_admin").into();
                }
                Err(_) => {
                    self.status_msg = tr(lang, "elev_relaunch_failed").into();
                }
            }
        } else {
            match remove_integration(self.scope, Some(&exe)) {
                Ok(msgs) => {
                    self.draft.integrate_into_shell = false;
                    let _ = save_config(&self.draft);
                    self.status_msg = msgs.join("; ");
                    self.refresh_integration_status();
                }
                Err(e) => {
                    self.status_msg = format!("Error: {e}");
                }
            }
        }
    }
}
