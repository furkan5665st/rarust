use std::path::PathBuf;

use rarust_core::config::{AppConfig, CompressionProfile, FavoriteItem, Language};
use rarust_core::logger::{clear_log, read_log};
use rarust_core::passwords::{PasswordRecord, PasswordVault, load_vault, reset_vault, save_vault, vault_requires_master_password};
use rarust_core::power::WhenDoneAction;

use crate::dialogs::{GuiAction};
use crate::i18n::tr;
use crate::icons::{IconId, IconSet};
use crate::theme::ThemePalette;

pub struct PasswordPromptState {
    pub open: bool,
    pub is_default_pwd_mode: bool,
    pub pwd: String,
    pub show_pwd: bool,
    pub retry_label: String,
}

impl Default for PasswordPromptState {
    fn default() -> Self {
        Self {
            open: false,
            is_default_pwd_mode: true,
            pwd: String::new(),
            show_pwd: false,
            retry_label: String::new(),
        }
    }
}

impl PasswordPromptState {
    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut win_open = self.open;
        let title = if self.is_default_pwd_mode {
            tr(lang, "set_default_pwd")
        } else {
            tr(lang, "ui_enter_archive_password")
        };
        egui::Window::new(title)
            .open(&mut win_open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                if !self.retry_label.is_empty() {
                    ui.weak(&self.retry_label);
                }
                ui.add(egui::TextEdit::singleline(&mut self.pwd).password(!self.show_pwd).desired_width(280.0));
                ui.checkbox(&mut self.show_pwd, tr(lang, "ui_show_password"));
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "ok")).clicked() {
                        let p = if self.pwd.is_empty() { None } else { Some(self.pwd.clone()) };
                        action = if self.is_default_pwd_mode {
                            Some(GuiAction::SetDefaultPassword(p))
                        } else {
                            Some(GuiAction::RetryWithPassword(self.pwd.clone()))
                        };
                        self.open = false;
                    }
                    if self.is_default_pwd_mode && ui.button(tr(lang, "clear")).clicked() {
                        self.pwd.clear();
                        action = Some(GuiAction::SetDefaultPassword(None));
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

pub struct OrganizePasswordsState {
    pub open: bool,
    pub vault: PasswordVault,
    pub master_input: String,
    pub new_label: String,
    pub new_pwd: String,
    pub new_masks: String,
    pub status: String,
}

impl Default for OrganizePasswordsState {
    fn default() -> Self {
        Self {
            open: false,
            vault: PasswordVault::default(),
            master_input: String::new(),
            new_label: String::new(),
            new_pwd: String::new(),
            new_masks: "*.*".into(),
            status: String::new(),
        }
    }
}

impl OrganizePasswordsState {
    pub fn reload(&mut self) {
        if !vault_requires_master_password() {
            if let Ok(v) = load_vault(None) {
                self.vault = v;
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) {
        if !self.open {
            return;
        }
        let mut win_open = self.open;
        egui::Window::new(tr(lang, "ui_organize_passwords_2"))
            .open(&mut win_open)
            .default_width(480.0)
            .show(ctx, |ui| {
                if vault_requires_master_password() && self.vault.records.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(tr(lang, "ui_master_password"));
                        ui.add(egui::TextEdit::singleline(&mut self.master_input).password(true));
                        if ui.button(tr(lang, "ui_unlock")).clicked() {
                            match load_vault(Some(&self.master_input)) {
                                Ok(v) => {
                                    self.vault = v;
                                    self.status.clear();
                                }
                                Err(e) => self.status = format!("{e}"),
                            }
                        }
                    });
                }
                let mut del_idx = None;
                for (i, rec) in self.vault.records.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} [{}]", rec.label, rec.archive_masks));
                        if ui.button(tr(lang, "delete")).clicked() {
                            del_idx = Some(i);
                        }
                    });
                }
                if let Some(di) = del_idx {
                    self.vault.records.remove(di);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_label).hint_text(tr(lang, "ui_label")).desired_width(110.0));
                    ui.add(egui::TextEdit::singleline(&mut self.new_pwd).password(true).hint_text(tr(lang, "ui_password")).desired_width(130.0));
                    ui.add(egui::TextEdit::singleline(&mut self.new_masks).hint_text("*.rar;*.zip").desired_width(110.0));
                    if ui.button(tr(lang, "add")).clicked() && !self.new_pwd.is_empty() {
                        self.vault.records.push(PasswordRecord {
                            label: if self.new_label.is_empty() { "Entry".into() } else { self.new_label.clone() },
                            password: self.new_pwd.clone(),
                            archive_masks: self.new_masks.clone(),
                            accept_without_confirmation: false,
                        });
                        self.new_label.clear();
                        self.new_pwd.clear();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "ui_master_password_optional"));
                    ui.add(egui::TextEdit::singleline(&mut self.master_input).password(true));
                });
                if !self.status.is_empty() {
                    ui.weak(&self.status);
                }
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "save")).clicked() {
                        let mp = if self.master_input.is_empty() { None } else { Some(self.master_input.as_str()) };
                        match save_vault(&self.vault, mp) {
                            Ok(()) => self.status = tr(lang, "ui_saved").into(),
                            Err(e) => self.status = format!("{e}"),
                        }
                    }
                    if ui.button(tr(lang, "ui_reset_vault")).clicked() {
                        let _ = reset_vault();
                        self.vault = PasswordVault::default();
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

pub struct SimpleManagersState {
    pub profiles_open: bool,
    pub favorites_open: bool,
    pub fav_add_open: bool,
    pub fav_draft: FavoriteItem,
    pub themes_open: bool,
    pub group_select_open: bool,
    pub group_select_mode: bool,
    pub group_mask: String,
    pub rename_open: bool,
    pub rename_old: String,
    pub rename_new: String,
    pub comment_open: bool,
    pub comment_archive: PathBuf,
    pub comment_text: String,
    pub log_open: bool,
    pub log_text: String,
    pub about_open: bool,
    pub help_open: bool,
}

impl Default for SimpleManagersState {
    fn default() -> Self {
        Self {
            profiles_open: false,
            favorites_open: false,
            fav_add_open: false,
            fav_draft: FavoriteItem {
                folder_or_archive: String::new(),
                archive_subfolder: String::new(),
                description: String::new(),
            },
            themes_open: false,
            group_select_open: false,
            group_select_mode: true,
            group_mask: "*.*".into(),
            rename_open: false,
            rename_old: String::new(),
            rename_new: String::new(),
            comment_open: false,
            comment_archive: PathBuf::new(),
            comment_text: String::new(),
            log_open: false,
            log_text: String::new(),
            about_open: false,
            help_open: false,
        }
    }
}

impl SimpleManagersState {
    pub fn show(&mut self, ctx: &egui::Context, cfg: &mut AppConfig, icons: &IconSet, lang: Language) -> Option<GuiAction> {
        let mut action = None;

        if self.profiles_open {
            let mut open = self.profiles_open;
            egui::Window::new(tr(lang, "ui_organize_profiles"))
                .open(&mut open)
                .default_width(420.0)
                .show(ctx, |ui| {
                    let mut del_idx = None;
                    for (i, pr) in cfg.profiles.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{} ({} -M{})", pr.name, pr.format, pr.method));
                            if cfg.profiles.len() > 1 && ui.button(tr(lang, "delete")).clicked() {
                                del_idx = Some(i);
                            }
                        });
                    }
                    if let Some(di) = del_idx {
                        cfg.profiles.remove(di);
                        action = Some(GuiAction::ApplyConfig(cfg.clone()));
                    }
                    if ui.button(tr(lang, "ui_add_best_rar5_profile")).clicked() {
                        cfg.profiles.push(CompressionProfile {
                            name: "RAR5 Best Solid".into(),
                            format: "RAR5".into(),
                            method: 5,
                            dict_size_mb: 64,
                            solid: true,
                            recovery_percent: Some(3),
                            ..Default::default()
                        });
                        action = Some(GuiAction::ApplyConfig(cfg.clone()));
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.profiles_open = false;
                    }
                });
            if !open {
                self.profiles_open = false;
            }
        }

        if self.fav_add_open {
            let mut open = self.fav_add_open;
            egui::Window::new(tr(lang, "add_to_favorites"))
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(tr(lang, "ui_folder_or_archive"));
                    ui.text_edit_singleline(&mut self.fav_draft.folder_or_archive);
                    ui.label(tr(lang, "ui_description"));
                    ui.text_edit_singleline(&mut self.fav_draft.description);
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "ok")).clicked() {
                            action = Some(GuiAction::AddFavorite(self.fav_draft.clone()));
                            self.fav_add_open = false;
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.fav_add_open = false;
                        }
                    });
                });
            if !open {
                self.fav_add_open = false;
            }
        }

        if self.favorites_open {
            let mut open = self.favorites_open;
            egui::Window::new(tr(lang, "organize_favorites"))
                .open(&mut open)
                .default_width(430.0)
                .show(ctx, |ui| {
                    let mut del_idx = None;
                    for (i, fav) in cfg.favorites.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.selectable_label(false, format!("{} — {}", fav.description, fav.folder_or_archive)).clicked() {
                                action = Some(GuiAction::NavigateTo(PathBuf::from(&fav.folder_or_archive)));
                            }
                            if ui.button(tr(lang, "delete")).clicked() {
                                del_idx = Some(i);
                            }
                        });
                    }
                    if let Some(di) = del_idx {
                        cfg.favorites.remove(di);
                        action = Some(GuiAction::ApplyConfig(cfg.clone()));
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.favorites_open = false;
                    }
                });
            if !open {
                self.favorites_open = false;
            }
        }

        if self.themes_open {
            let mut open = self.themes_open;
            egui::Window::new(tr(lang, "organize_themes"))
                .open(&mut open)
                .default_width(400.0)
                .show(ctx, |ui| {
                    for th in ThemePalette::builtin_themes() {
                        ui.horizontal(|ui| {
                            let active = cfg.active_theme.eq_ignore_ascii_case(&th.name);
                            if ui.selectable_label(active, &th.name).clicked() {
                                cfg.active_theme = th.name.clone();
                                action = Some(GuiAction::ApplyConfig(cfg.clone()));
                            }
                        });
                    }
                    if ui.button(tr(lang, "close")).clicked() {
                        self.themes_open = false;
                    }
                });
            if !open {
                self.themes_open = false;
            }
        }

        if self.group_select_open {
            let title = if self.group_select_mode {
                tr(lang, "select_group")
            } else {
                tr(lang, "deselect_group")
            };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(tr(lang, "ui_file_mask_e_g_rar_txt"));
                    ui.text_edit_singleline(&mut self.group_mask);
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "ok")).clicked() {
                            action = Some(GuiAction::SelectByMask {
                                mask: self.group_mask.clone(),
                                select: self.group_select_mode,
                            });
                            self.group_select_open = false;
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.group_select_open = false;
                        }
                    });
                });
        }

        if self.rename_open {
            egui::Window::new(tr(lang, "rename_file"))
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(format!("{}: {}", tr(lang, "ui_old_name"), self.rename_old));
                    ui.text_edit_singleline(&mut self.rename_new);
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "ok")).clicked() {
                            action = Some(GuiAction::RenameItem {
                                old_name: self.rename_old.clone(),
                                new_name: self.rename_new.clone(),
                            });
                            self.rename_open = false;
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.rename_open = false;
                        }
                    });
                });
        }

        if self.comment_open {
            let mut open = self.comment_open;
            egui::Window::new(tr(lang, "add_archive_comment"))
                .open(&mut open)
                .default_width(440.0)
                .show(ctx, |ui| {
                    ui.add(egui::TextEdit::multiline(&mut self.comment_text).desired_rows(8).desired_width(f32::INFINITY));
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "ok")).clicked() {
                            let cmt = if self.comment_text.trim().is_empty() { None } else { Some(self.comment_text.clone()) };
                            action = Some(GuiAction::SaveArchiveComment {
                                archive: self.comment_archive.clone(),
                                comment: cmt,
                            });
                            self.comment_open = false;
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            self.comment_open = false;
                        }
                    });
                });
            if !open {
                self.comment_open = false;
            }
        }

        if self.log_open {
            let mut open = self.log_open;
            egui::Window::new(tr(lang, "view_log"))
                .open(&mut open)
                .default_width(540.0)
                .default_height(320.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        ui.monospace(&self.log_text);
                    });
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "refresh")).clicked() {
                            self.log_text = read_log();
                        }
                        if ui.button(tr(lang, "clear")).clicked() {
                            let _ = clear_log();
                            self.log_text.clear();
                        }
                        if ui.button(tr(lang, "close")).clicked() {
                            self.log_open = false;
                        }
                    });
                });
            if !open {
                self.log_open = false;
            }
        }

        if self.help_open {
            let mut open = self.help_open;
            egui::Window::new(tr(lang, "help_topics"))
                .open(&mut open)
                .default_width(500.0)
                .show(ctx, |ui| {
                    ui.heading("RaRust 7.23");
                    ui.separator();
                    ui.label(tr(lang, "ui_help_body"));
                    if ui.button(tr(lang, "close")).clicked() {
                        self.help_open = false;
                    }
                });
            if !open {
                self.help_open = false;
            }
        }

        if self.about_open {
            let mut open = self.about_open;
            egui::Window::new(tr(lang, "about_rarust"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_pos([320.0, 155.0])
                .show(ctx, |ui| {
                    if let Some(banner) = icons.get(IconId::AboutBanner) {
                        ui.image(egui::load::SizedTexture::new(banner.id(), egui::vec2(440.0, 110.0)));
                    }
                    ui.add_space(6.0);
                    ui.heading("RaRust 7.23 (64-bit Rust Edition)");
                    ui.label("RAR5 / ZIP / 7Z / TAR / CAB / LZH / ARJ / ISO / UUE");
                    ui.weak(tr(lang, "ui_about_desc"));
                    ui.separator();
                    if ui.button(tr(lang, "ok")).clicked() {
                        self.about_open = false;
                    }
                });
            if !open {
                self.about_open = false;
            }
        }

        let _ = WhenDoneAction::DoNothing;
        action
    }
}
