use std::path::{Path, PathBuf};

use rarust_core::archive::{CreateOptions, DeleteSourceMode, PathMode, UpdateMode};
use rarust_core::config::{AppConfig, CompressionProfile, Language};
use rarust_core::format::ArchiveFormat;
use rarust_core::power::WhenDoneAction;
use rarust_core::sfx::SfxConfig;

use crate::dialogs::{GuiAction, tab_strip};
use crate::i18n::tr;

pub struct AddDialogState {
    pub open: bool,
    pub tab: usize,
    pub archive_path_str: String,
    pub sources: Vec<PathBuf>,
    pub base_dir: Option<PathBuf>,
    pub format: ArchiveFormat,
    pub method: u8,
    pub dict_size_mb: usize,
    pub volume_str: String,
    pub solid: bool,
    pub update_mode: UpdateMode,
    pub path_mode: PathMode,
    pub delete_sources: DeleteSourceMode,
    pub create_sfx: bool,
    pub sfx_config: SfxConfig,
    pub test_after: bool,
    pub lock_archive: bool,
    pub recovery_enabled: bool,
    pub recovery_percent: u16,
    pub recovery_volumes: usize,
    pub password: String,
    pub password_confirm: String,
    pub show_password: bool,
    pub encrypt_headers: bool,
    pub use_blake2: bool,
    pub show_pwd_modal: bool,
    pub exclude_masks: String,
    pub include_masks: String,
    pub store_masks: String,
    pub separate_archives: bool,
    pub double_extensions: bool,
    pub name_mask_enabled: bool,
    pub name_mask: String,
    pub set_time_newest: bool,
    pub high_precision_time: bool,
    pub archive_attr_only: bool,
    pub clear_archive_attr: bool,
    pub comment_text: String,
    pub when_done: WhenDoneAction,
    pub selected_profile: usize,
    pub show_save_profile: bool,
    pub save_profile_name: String,
}

impl Default for AddDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            archive_path_str: String::new(),
            sources: Vec::new(),
            base_dir: None,
            format: ArchiveFormat::Rar5,
            method: 3,
            dict_size_mb: 32,
            volume_str: String::new(),
            solid: false,
            update_mode: UpdateMode::AddAndReplace,
            path_mode: PathMode::Relative,
            delete_sources: DeleteSourceMode::Keep,
            create_sfx: false,
            sfx_config: SfxConfig::default(),
            test_after: false,
            lock_archive: false,
            recovery_enabled: false,
            recovery_percent: 3,
            recovery_volumes: 0,
            password: String::new(),
            password_confirm: String::new(),
            show_password: false,
            encrypt_headers: false,
            use_blake2: false,
            show_pwd_modal: false,
            exclude_masks: String::new(),
            include_masks: String::new(),
            store_masks: "*.zip;*.rar;*.7z;*.jpg;*.png;*.mp3;*.mp4".into(),
            separate_archives: false,
            double_extensions: false,
            name_mask_enabled: false,
            name_mask: "YYYYMMDDHHmmss".into(),
            set_time_newest: false,
            high_precision_time: true,
            archive_attr_only: false,
            clear_archive_attr: false,
            comment_text: String::new(),
            when_done: WhenDoneAction::DoNothing,
            selected_profile: 0,
            show_save_profile: false,
            save_profile_name: "New Profile".into(),
        }
    }
}

impl AddDialogState {
    pub fn open_with(&mut self, dest_archive: PathBuf, sources: Vec<PathBuf>, base_dir: Option<PathBuf>, cfg: &AppConfig) {
        self.sources = sources;
        self.base_dir = base_dir;
        self.archive_path_str = dest_archive.to_string_lossy().to_string();
        self.tab = 0;
        self.show_pwd_modal = false;
        self.password.clear();
        self.password_confirm.clear();
        if let Some(prof) = cfg.profiles.get(self.selected_profile).or_else(|| cfg.profiles.first()) {
            self.apply_profile(prof);
        }
        self.open = true;
    }

    pub fn apply_profile(&mut self, prof: &CompressionProfile) {
        self.format = match prof.format.to_ascii_uppercase().as_str() {
            "ZIP" => ArchiveFormat::Zip,
            "7Z" => ArchiveFormat::SevenZ,
            "TAR" => ArchiveFormat::Tar,
            "TAR.GZ" => ArchiveFormat::TarGz,
            "TAR.BZ2" => ArchiveFormat::TarBz2,
            "TAR.XZ" => ArchiveFormat::TarXz,
            "TAR.ZST" => ArchiveFormat::TarZst,
            _ => ArchiveFormat::Rar5,
        };
        self.method = prof.method;
        self.dict_size_mb = prof.dict_size_mb;
        self.solid = prof.solid;
        self.recovery_enabled = prof.recovery_percent.is_some();
        self.recovery_percent = prof.recovery_percent.unwrap_or(3);
        self.delete_sources = if prof.delete_after {
            DeleteSourceMode::Delete
        } else {
            DeleteSourceMode::Keep
        };
        self.create_sfx = prof.create_sfx;
        self.test_after = prof.test_after;
        self.lock_archive = prof.lock_archive;
        self.use_blake2 = prof.blake2;
        self.encrypt_headers = prof.encrypt_headers;
        self.sync_archive_extension();
    }

    fn sync_archive_extension(&mut self) {
        let p = Path::new(&self.archive_path_str);
        if self.archive_path_str.is_empty() {
            return;
        }
        let target_ext = if self.create_sfx {
            "exe"
        } else {
            self.format.extension()
        };
        let parent = p.parent().unwrap_or_else(|| Path::new(""));
        let stem = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("archive")
            .trim_end_matches(".tar.gz")
            .trim_end_matches(".tar.bz2")
            .trim_end_matches(".tar.xz")
            .trim_end_matches(".tar.zst");
        let stem = Path::new(stem).file_stem().and_then(|s| s.to_str()).unwrap_or(stem);
        let next = if parent.as_os_str().is_empty() {
            PathBuf::from(format!("{stem}.{target_ext}"))
        } else {
            parent.join(format!("{stem}.{target_ext}"))
        };
        self.archive_path_str = next.to_string_lossy().to_string();
    }

    fn parse_volume_size(&self) -> Option<u64> {
        let s = self.volume_str.trim().to_ascii_lowercase();
        if s.is_empty() {
            return None;
        }
        let num_end = s
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(s.len());
        let val: f64 = s[..num_end].trim().parse().ok()?;
        let rest = s[num_end..].trim();
        let mult = if rest.starts_with("gb") || rest.starts_with('g') {
            1024.0 * 1024.0 * 1024.0
        } else if rest.starts_with("mb") || rest.starts_with('m') {
            1024.0 * 1024.0
        } else if rest.starts_with("kb") || rest.starts_with('k') {
            1024.0
        } else {
            1.0
        };
        Some((val * mult) as u64)
    }

    pub fn show(&mut self, ctx: &egui::Context, cfg: &AppConfig, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut out_action = None;
        let mut win_open = self.open;

        egui::Window::new(tr(lang, "dlg_add_title"))
            .open(&mut win_open)
            .resizable(true)
            .default_width(570.0)
            .default_pos([265.0, 105.0])
            .show(ctx, |ui| {
                ui.label(tr(lang, "archive_name"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.archive_path_str).desired_width(430.0));
                    if ui.button(tr(lang, "browse")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_file_name(&self.archive_path_str).save_file() {
                            self.archive_path_str = p.to_string_lossy().to_string();
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(tr(lang, "profiles"));
                    let cur_name = cfg
                        .profiles
                        .get(self.selected_profile)
                        .map(|p| p.name.as_str())
                        .unwrap_or("Default");
                    egui::ComboBox::from_id_salt("add_profile_combo")
                        .selected_text(cur_name)
                        .show_ui(ui, |ui| {
                            for (i, pr) in cfg.profiles.iter().enumerate() {
                                if ui.selectable_label(self.selected_profile == i, &pr.name).clicked() {
                                    self.selected_profile = i;
                                    self.apply_profile(pr);
                                }
                            }
                        });
                    if ui.button(tr(lang, "ui_save_profile")).clicked() {
                        self.show_save_profile = true;
                    }
                    if ui.button(tr(lang, "ui_organize")).clicked() {
                        out_action = Some(GuiAction::OpenProfilesManager);
                    }
                });
                ui.separator();

                let tabs = [
                    tr(lang, "tab_general"),
                    tr(lang, "tab_advanced"),
                    tr(lang, "tab_options"),
                    tr(lang, "tab_files"),
                    tr(lang, "tab_backup"),
                    tr(lang, "tab_time"),
                    tr(lang, "tab_comment"),
                ];
                tab_strip(ui, &mut self.tab, &tabs);

                match self.tab {
                    0 => {
                        ui.columns(2, |cols| {
                            cols[0].strong(tr(lang, "archive_format"));
                            for fmt in ArchiveFormat::creatable_formats() {
                                if cols[0]
                                    .radio_value(&mut self.format, *fmt, fmt.display_name())
                                    .changed()
                                {
                                    self.sync_archive_extension();
                                }
                            }
                            cols[0].add_space(6.0);
                            cols[0].strong(tr(lang, "compression_method"));
                            let methods = [
                                (0u8, tr(lang, "m_store")),
                                (1, tr(lang, "m_fastest")),
                                (2, tr(lang, "m_fast")),
                                (3, tr(lang, "m_normal")),
                                (4, tr(lang, "m_good")),
                                (5, tr(lang, "m_best")),
                            ];
                            let cur_m = methods.iter().find(|(m, _)| *m == self.method).map(|x| x.1).unwrap_or("Normal");
                            egui::ComboBox::from_id_salt("add_method")
                                .selected_text(cur_m)
                                .show_ui(&mut cols[0], |ui| {
                                    for (m, lbl) in methods {
                                        ui.selectable_value(&mut self.method, m, lbl);
                                    }
                                });

                            cols[0].add_space(4.0);
                            cols[0].label(tr(lang, "dict_size"));
                            egui::ComboBox::from_id_salt("add_dict")
                                .selected_text(format!("{} MB", self.dict_size_mb))
                                .show_ui(&mut cols[0], |ui| {
                                    for d in &cfg.dict_presets {
                                        if d.enabled {
                                            ui.selectable_value(&mut self.dict_size_mb, d.size_mb, format!("{} MB", d.size_mb));
                                        }
                                    }
                                });

                            cols[1].strong(tr(lang, "update_mode"));
                            cols[1].radio_value(&mut self.update_mode, UpdateMode::AddAndReplace, tr(lang, "ui_add_and_replace_files"));
                            cols[1].radio_value(&mut self.update_mode, UpdateMode::AddAndUpdate, tr(lang, "ui_add_and_update_files"));
                            cols[1].radio_value(&mut self.update_mode, UpdateMode::FreshenOnly, tr(lang, "ui_freshen_existing_files_only"));
                            cols[1].radio_value(&mut self.update_mode, UpdateMode::Synchronize, tr(lang, "ui_synchronize_archive_contents"));

                            cols[1].add_space(6.0);
                            cols[1].strong(tr(lang, "archiving_options"));
                            let mut del_chk = self.delete_sources != DeleteSourceMode::Keep;
                            if cols[1].checkbox(&mut del_chk, tr(lang, "delete_after_archiving")).changed() {
                                self.delete_sources = if del_chk { DeleteSourceMode::Delete } else { DeleteSourceMode::Keep };
                            }
                            if cols[1].checkbox(&mut self.create_sfx, tr(lang, "create_sfx_archive")).changed() {
                                self.sync_archive_extension();
                            }
                            cols[1].checkbox(&mut self.solid, tr(lang, "create_solid_archive"));
                            cols[1].checkbox(&mut self.recovery_enabled, tr(lang, "add_recovery_record"));
                            cols[1].checkbox(&mut self.test_after, tr(lang, "test_archived_after"));
                            cols[1].checkbox(&mut self.lock_archive, tr(lang, "lock_archive_opt"));

                            cols[1].add_space(6.0);
                            cols[1].label(tr(lang, "split_volumes"));
                            cols[1].horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.volume_str).desired_width(110.0));
                                egui::ComboBox::from_id_salt("vol_preset")
                                    .selected_text("...")
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(self.volume_str.is_empty(), tr(lang, "ui_single")).clicked() {
                                            self.volume_str.clear();
                                        }
                                        for vp in &cfg.volume_presets {
                                            if vp.enabled && ui.selectable_label(false, &vp.label).clicked() {
                                                self.volume_str = vp.label.clone();
                                            }
                                        }
                                    });
                            });
                        });
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button(tr(lang, "set_password_btn")).clicked() {
                                self.show_pwd_modal = true;
                            }
                            if !self.password.is_empty() {
                                ui.colored_label(egui::Color32::from_rgb(90, 200, 110), tr(lang, "ui_password_set"));
                            }
                        });
                    }
                    1 => {
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_recovery_record"));
                            ui.add(egui::DragValue::new(&mut self.recovery_percent).range(1..=50));
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_recovery_volumes_count"));
                            ui.add(egui::DragValue::new(&mut self.recovery_volumes).range(0..=50));
                        });
                        ui.separator();
                        ui.checkbox(&mut self.use_blake2, tr(lang, "ui_use_blake2sp_checksums_htb"));
                        ui.checkbox(&mut self.encrypt_headers, tr(lang, "ui_encrypt_file_names_hp"));
                        ui.separator();
                        if ui.button(tr(lang, "sfx_options_btn")).clicked() {
                            out_action = Some(GuiAction::OpenSfxForAdd);
                        }
                    }
                    2 => {
                        ui.label(tr(lang, "delete_after_archiving"));
                        ui.radio_value(&mut self.delete_sources, DeleteSourceMode::Keep, tr(lang, "ui_do_not_delete"));
                        ui.radio_value(&mut self.delete_sources, DeleteSourceMode::Delete, tr(lang, "ui_delete_permanently"));
                        ui.radio_value(&mut self.delete_sources, DeleteSourceMode::RecycleBin, tr(lang, "ui_move_to_recycle_bin"));
                        ui.radio_value(&mut self.delete_sources, DeleteSourceMode::Wipe, tr(lang, "ui_wipe_securely"));
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_when_done"));
                            egui::ComboBox::from_id_salt("add_when_done")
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
                    3 => {
                        ui.label(tr(lang, "ui_files_to_store_without_compression"));
                        ui.text_edit_singleline(&mut self.store_masks);
                        ui.label(tr(lang, "ui_files_to_exclude"));
                        ui.text_edit_singleline(&mut self.exclude_masks);
                        ui.label(tr(lang, "ui_files_to_include"));
                        ui.text_edit_singleline(&mut self.include_masks);
                        ui.separator();
                        ui.label(tr(lang, "ui_file_paths"));
                        ui.radio_value(&mut self.path_mode, PathMode::Relative, tr(lang, "ui_relative_paths"));
                        ui.radio_value(&mut self.path_mode, PathMode::Full, tr(lang, "ui_full_paths"));
                        ui.radio_value(&mut self.path_mode, PathMode::FullWithDrive, tr(lang, "ui_full_paths_with_drive"));
                        ui.radio_value(&mut self.path_mode, PathMode::None, tr(lang, "ui_do_not_store_paths"));
                        ui.separator();
                        ui.checkbox(&mut self.separate_archives, tr(lang, "ui_put_each_file_to_separate_archive"));
                        ui.checkbox(&mut self.double_extensions, tr(lang, "ui_archive_names_with_double_extensions"));
                    }
                    4 => {
                        ui.checkbox(&mut self.archive_attr_only, tr(lang, "ui_archive_attribute_set_files_only"));
                        ui.checkbox(&mut self.clear_archive_attr, tr(lang, "ui_clear_archive_attribute_after_compre"));
                        ui.separator();
                        ui.checkbox(&mut self.name_mask_enabled, tr(lang, "ui_generate_archive_name_by_mask"));
                        ui.text_edit_singleline(&mut self.name_mask);
                    }
                    5 => {
                        ui.checkbox(&mut self.set_time_newest, tr(lang, "ui_set_archive_time_to_latest_file"));
                        ui.checkbox(&mut self.high_precision_time, tr(lang, "ui_high_precision_modification_time"));
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_archive_comment"));
                            if ui.button(tr(lang, "ui_load_from_file")).clicked() {
                                if let Some(p) = rfd::FileDialog::new().pick_file() {
                                    if let Ok(txt) = std::fs::read_to_string(p) {
                                        self.comment_text = txt;
                                    }
                                }
                            }
                        });
                        ui.add(egui::TextEdit::multiline(&mut self.comment_text).desired_rows(8).desired_width(f32::INFINITY));
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        if self.sources.is_empty() {
                        } else {
                            let dest = PathBuf::from(self.archive_path_str.trim());
                            let opts = CreateOptions {
                                format: self.format,
                                method: self.method,
                                dict_size_bytes: self.dict_size_mb * 1024 * 1024,
                                solid: self.solid,
                                update_mode: self.update_mode,
                                path_mode: self.path_mode,
                                password: if self.password.is_empty() { None } else { Some(self.password.clone()) },
                                encrypt_headers: self.encrypt_headers,
                                use_blake2: self.use_blake2,
                                recovery_percent: if self.recovery_enabled { Some(self.recovery_percent) } else { None },
                                recovery_volumes: self.recovery_volumes,
                                volume_size: self.parse_volume_size(),
                                lock_archive: self.lock_archive,
                                test_after: self.test_after,
                                create_sfx: self.create_sfx,
                                sfx_config: if self.create_sfx { Some(self.sfx_config.clone()) } else { None },
                                comment: if self.comment_text.trim().is_empty() { None } else { Some(self.comment_text.clone()) },
                                delete_sources: self.delete_sources,
                                store_without_compression_masks: self.store_masks.clone(),
                                exclude_masks: self.exclude_masks.clone(),
                                include_masks: self.include_masks.clone(),
                                separate_archives: self.separate_archives,
                                double_extensions: self.double_extensions,
                                archive_name_mask: if self.name_mask_enabled { Some(self.name_mask.clone()) } else { None },
                                set_archive_time_newest: self.set_time_newest,
                                archive_attr_only: self.archive_attr_only,
                                clear_archive_attr: self.clear_archive_attr,
                                high_precision_time: self.high_precision_time,
                                when_done: self.when_done,
                                ..Default::default()
                            };
                            out_action = Some(GuiAction::StartCreate {
                                dest,
                                sources: self.sources.clone(),
                                base_dir: self.base_dir.clone(),
                                options: opts,
                            });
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

        if self.show_pwd_modal {
            egui::Window::new(tr(lang, "ui_enter_password"))
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(tr(lang, "ui_enter_password_2"));
                    ui.add(egui::TextEdit::singleline(&mut self.password).password(!self.show_password));
                    if !self.show_password {
                        ui.label(tr(lang, "ui_reenter_password"));
                        ui.add(egui::TextEdit::singleline(&mut self.password_confirm).password(true));
                    }
                    ui.checkbox(&mut self.show_password, tr(lang, "ui_show_password"));
                    ui.checkbox(&mut self.encrypt_headers, tr(lang, "ui_encrypt_file_names"));
                    let mismatch = !self.show_password && self.password != self.password_confirm;
                    if mismatch {
                        ui.colored_label(egui::Color32::RED, tr(lang, "ui_passwords_do_not_match"));
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!mismatch, egui::Button::new(tr(lang, "ok"))).clicked() {
                            self.show_pwd_modal = false;
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.password.clear();
                            self.password_confirm.clear();
                            self.show_pwd_modal = false;
                        }
                    });
                });
        }

        if self.show_save_profile {
            egui::Window::new(tr(lang, "ui_save_compression_profile"))
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(tr(lang, "ui_profile_name"));
                    ui.text_edit_singleline(&mut self.save_profile_name);
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "save")).clicked() {
                            let prof = CompressionProfile {
                                name: self.save_profile_name.clone(),
                                format: self.format.display_name().to_string(),
                                method: self.method,
                                dict_size_mb: self.dict_size_mb,
                                solid: self.solid,
                                recovery_percent: if self.recovery_enabled { Some(self.recovery_percent) } else { None },
                                delete_after: self.delete_sources != DeleteSourceMode::Keep,
                                create_sfx: self.create_sfx,
                                test_after: self.test_after,
                                lock_archive: self.lock_archive,
                                save_archive_name: None,
                                set_default: false,
                                immediate_execution: false,
                                blake2: self.use_blake2,
                                encrypt_headers: self.encrypt_headers,
                                extra_switches: String::new(),
                            };
                            out_action = Some(GuiAction::SaveProfile(prof));
                            self.show_save_profile = false;
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.show_save_profile = false;
                        }
                    });
                });
        }

        out_action
    }
}
