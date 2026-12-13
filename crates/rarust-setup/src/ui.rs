use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, TextureHandle, Vec2};
use rarust_core::config::Language;
use rarust_core::shell::{
    InstallScope, is_elevated, open_default_apps_settings, relaunch_elevated_for_integration,
};

use crate::cli::{SetupAction, SetupArgs, ThemeChoice, build_relaunch_args};
use crate::i18n::{SETUP_LANGUAGES, ensure_fonts_for_language, tr};
use crate::icon::load_header_icon;
use crate::install::{
    INSTALLER_EXTENSIONS, InstallOutcome, InstallPlan, UninstallOutcome, default_install_dir,
    default_selected_extensions, detect_uninstall_target, launch_installed_app,
    needs_admin_for_install, needs_admin_for_uninstall, perform_install, perform_uninstall,
};
use crate::payload::{EmbeddedPayload, read_embedded_payload};
use crate::theme::{SetupPalette, apply_setup_theme};

enum WorkerMsg {
    Progress(f32, String),
    InstallDone(Result<InstallOutcome, String>),
    UninstallDone(Result<UninstallOutcome, String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardMode {
    Install,
    Uninstall,
}

pub struct SetupWizardApp {
    mode: WizardMode,
    step: usize,
    lang: Language,
    theme_choice: ThemeChoice,
    palette: SetupPalette,
    header_icon: TextureHandle,
    current_exe: PathBuf,
    payload: Option<EmbeddedPayload>,
    source_dir: Option<PathBuf>,

    scope: InstallScope,
    dest_dir_str: String,
    extensions: Vec<String>,
    integrate_shell: bool,
    cascaded_menus: bool,
    icons_in_menus: bool,
    ctx_extract_items: bool,
    ctx_compress_items: bool,
    start_menu_shortcut: bool,
    desktop_shortcut: bool,
    register_arp: bool,
    launch_after: bool,
    remove_user_data: bool,

    is_admin: bool,
    preview_elevation: bool,
    show_elevation_modal: bool,
    status_error: Option<String>,
    status_info: Option<String>,

    progress: f32,
    progress_text: String,
    worker_rx: Option<Receiver<WorkerMsg>>,
    install_outcome: Option<InstallOutcome>,
    uninstall_outcome: Option<UninstallOutcome>,
    auto_start_pending: bool,

    screenshot_out: Option<PathBuf>,
    screenshot_frames: u32,
    screenshot_requested: bool,
}

impl SetupWizardApp {
    pub fn new(ctx: &egui::Context, args: SetupArgs, current_exe: PathBuf) -> Self {
        let lang = args.lang.unwrap_or(Language::Auto);
        ensure_fonts_for_language(ctx, lang);
        let theme_choice = args.theme.unwrap_or(ThemeChoice::System);
        let palette = SetupPalette::resolve(theme_choice);
        apply_setup_theme(ctx, &palette);
        let header_icon = load_header_icon(ctx);
        let payload = read_embedded_payload(&current_exe).ok().flatten();
        let is_admin = is_elevated();

        let mode = match args.action {
            SetupAction::UninstallGui | SetupAction::UninstallSilent => WizardMode::Uninstall,
            _ => WizardMode::Install,
        };

        let (scope, dest_dir_str) = match mode {
            WizardMode::Install => {
                let sc = args.scope.unwrap_or(InstallScope::CurrentUser);
                let dir = args
                    .dest_dir
                    .unwrap_or_else(|| default_install_dir(sc));
                (sc, dir.to_string_lossy().to_string())
            }
            WizardMode::Uninstall => {
                let (detected_dir, detected_scope) =
                    detect_uninstall_target(args.dest_dir.as_deref(), &current_exe);
                let sc = args.scope.unwrap_or(detected_scope);
                (sc, detected_dir.to_string_lossy().to_string())
            }
        };

        let extensions = if args.isolated {
            args.extensions.unwrap_or_default()
        } else {
            args.extensions.unwrap_or_else(default_selected_extensions)
        };
        let integrate_shell = args.integrate_shell.unwrap_or(!args.isolated);
        let cascaded_menus = args.cascaded_menus.unwrap_or(true);
        let icons_in_menus = args.icons_in_menus.unwrap_or(true);
        let ctx_extract_items = args.ctx_extract_items.unwrap_or(true);
        let ctx_compress_items = args.ctx_compress_items.unwrap_or(true);
        let start_menu_shortcut = args.start_menu_shortcut.unwrap_or(!args.isolated);
        let desktop_shortcut = args.desktop_shortcut.unwrap_or(false);
        let register_arp = args.register_arp.unwrap_or(!args.isolated);
        let launch_after = args.launch_after.unwrap_or(true);
        let step = args.step.unwrap_or(0).min(3);

        let mut app = Self {
            mode,
            step,
            lang,
            theme_choice,
            palette,
            header_icon,
            current_exe,
            payload,
            source_dir: args.source_dir,
            scope,
            dest_dir_str,
            extensions,
            integrate_shell,
            cascaded_menus,
            icons_in_menus,
            ctx_extract_items,
            ctx_compress_items,
            start_menu_shortcut,
            desktop_shortcut,
            register_arp,
            launch_after,
            remove_user_data: args.remove_user_data,
            is_admin,
            preview_elevation: args.preview_elevation,
            show_elevation_modal: false,
            status_error: None,
            status_info: None,
            progress: 0.0,
            progress_text: String::new(),
            worker_rx: None,
            install_outcome: None,
            uninstall_outcome: None,
            auto_start_pending: args.auto_start,
            screenshot_out: args.screenshot_path,
            screenshot_frames: 0,
            screenshot_requested: false,
        };

        if app.mode == WizardMode::Install && app.step == 3 && app.install_outcome.is_none() {
            let dir = PathBuf::from(&app.dest_dir_str);
            app.install_outcome = Some(InstallOutcome {
                gui_exe: dir.join("RaRust.exe"),
                uninstaller_exe: dir.join("Uninstall.exe"),
                icon_path: dir.join("RaRust.ico"),
                install_dir: dir,
                files_installed: 4,
                notes: Vec::new(),
            });
        }
        app
    }

    fn current_needs_admin(&self) -> bool {
        let dir = Path::new(&self.dest_dir_str);
        match self.mode {
            WizardMode::Install => needs_admin_for_install(self.scope, dir),
            WizardMode::Uninstall => needs_admin_for_uninstall(self.scope, dir),
        }
    }

    fn show_elevation_banner(&self) -> bool {
        self.preview_elevation || self.current_needs_admin()
    }

    fn restart_elevated(&mut self, ctx: &egui::Context, auto_start: bool) {
        let args = build_relaunch_args(
            self.mode == WizardMode::Uninstall,
            self.scope,
            Path::new(&self.dest_dir_str),
            self.lang,
            self.theme_choice,
            self.step,
            &self.extensions,
            self.integrate_shell,
            self.cascaded_menus,
            self.icons_in_menus,
            self.ctx_extract_items,
            self.ctx_compress_items,
            self.start_menu_shortcut,
            self.desktop_shortcut,
            self.launch_after,
            self.remove_user_data,
            auto_start,
        );
        match relaunch_elevated_for_integration(&self.current_exe, &args) {
            Ok(()) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => {
                self.status_error = Some(e.to_string());
                self.show_elevation_modal = false;
            }
        }
    }

    fn switch_to_per_user(&mut self) {
        self.scope = InstallScope::CurrentUser;
        self.dest_dir_str = default_install_dir(InstallScope::CurrentUser)
            .to_string_lossy()
            .to_string();
        self.preview_elevation = false;
        self.show_elevation_modal = false;
        self.status_error = None;
    }

    fn begin_install(&mut self, ctx: &egui::Context) {
        if self.current_needs_admin() {
            self.show_elevation_modal = true;
            return;
        }
        self.status_error = None;
        self.step = 2;
        self.progress = 0.02;
        self.progress_text = tr(self.lang, "prog_extracting").into();

        let plan = InstallPlan {
            scope: self.scope,
            dest_dir: PathBuf::from(self.dest_dir_str.trim()),
            source_dir: self.source_dir.clone(),
            extensions: self.extensions.clone(),
            integrate_shell: self.integrate_shell,
            cascaded_menus: self.cascaded_menus,
            icons_in_menus: self.icons_in_menus,
            ctx_extract_items: self.ctx_extract_items,
            ctx_compress_items: self.ctx_compress_items,
            start_menu_shortcut: self.start_menu_shortcut,
            desktop_shortcut: self.desktop_shortcut,
            register_arp: self.register_arp,
            language: self.lang,
        };
        let exe = self.current_exe.clone();
        let (tx, rx) = mpsc::channel();
        let ctx_bg = ctx.clone();
        self.worker_rx = Some(rx);

        std::thread::spawn(move || {
            let res = perform_install(&plan, &exe, |p, msg| {
                let _ = tx.send(WorkerMsg::Progress(p, msg.to_string()));
                ctx_bg.request_repaint();
            });
            let _ = tx.send(WorkerMsg::InstallDone(res.map_err(|e| e.to_string())));
            ctx_bg.request_repaint();
        });
    }

    fn begin_uninstall(&mut self, ctx: &egui::Context) {
        if self.current_needs_admin() {
            self.show_elevation_modal = true;
            return;
        }
        self.status_error = None;
        self.step = 1;
        self.progress = 0.05;
        self.progress_text = tr(self.lang, "prog_removing_shell").into();

        let dir = PathBuf::from(self.dest_dir_str.trim());
        let scope = self.scope;
        let remove_user_data = self.remove_user_data;
        let lang = self.lang;
        let exe = self.current_exe.clone();
        let (tx, rx) = mpsc::channel();
        let ctx_bg = ctx.clone();
        self.worker_rx = Some(rx);

        std::thread::spawn(move || {
            let res = perform_uninstall(&dir, Some(scope), remove_user_data, lang, &exe, |p, msg| {
                let _ = tx.send(WorkerMsg::Progress(p, msg.to_string()));
                ctx_bg.request_repaint();
            });
            let _ = tx.send(WorkerMsg::UninstallDone(res.map_err(|e| e.to_string())));
            ctx_bg.request_repaint();
        });
    }

    fn poll_worker(&mut self) {
        let Some(ref rx) = self.worker_rx else {
            return;
        };
        let mut finished = false;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                WorkerMsg::Progress(p, txt) => {
                    self.progress = p;
                    self.progress_text = txt;
                }
                WorkerMsg::InstallDone(res) => {
                    finished = true;
                    match res {
                        Ok(out) => {
                            self.install_outcome = Some(out);
                            self.progress = 1.0;
                            self.step = 3;
                        }
                        Err(e) => {
                            self.status_error = Some(e);
                            self.step = 1;
                        }
                    }
                }
                WorkerMsg::UninstallDone(res) => {
                    finished = true;
                    match res {
                        Ok(out) => {
                            self.uninstall_outcome = Some(out);
                            self.progress = 1.0;
                            self.step = 2;
                        }
                        Err(e) => {
                            self.status_error = Some(e);
                            self.step = 0;
                        }
                    }
                }
            }
        }
        if finished {
            self.worker_rx = None;
        }
    }

    fn accent_button(&self, ui: &mut egui::Ui, label: &str) -> egui::Response {
        let btn = egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
            .fill(self.palette.accent)
            .stroke(Stroke::new(1.0, self.palette.accent_hover))
            .corner_radius(CornerRadius::same(5))
            .min_size(Vec2::new(98.0, 30.0));
        ui.add(btn)
    }

    fn render_header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let lang = self.lang;
        Frame::NONE
            .fill(p.header_bg)
            .inner_margin(Margin::symmetric(18, 11))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.header_icon.id(), Vec2::new(46.0, 46.0)));
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        let title = match self.mode {
                            WizardMode::Install => tr(lang, "header_title"),
                            WizardMode::Uninstall => tr(lang, "uninstall_header_title"),
                        };
                        let sub = match self.mode {
                            WizardMode::Install => tr(lang, "header_subtitle"),
                            WizardMode::Uninstall => tr(lang, "uninstall_header_subtitle"),
                        };
                        ui.label(RichText::new(title).size(18.0).strong().color(p.text));
                        ui.label(RichText::new(sub).size(12.0).color(p.text_muted));
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let prev_lang = self.lang;
                        let sel_text = if self.lang == Language::Auto {
                            format!("Auto ({})", Language::detect_system().display_name())
                        } else {
                            self.lang.display_name().to_string()
                        };
                        egui::ComboBox::from_id_salt("setup_lang_combo")
                            .width(155.0)
                            .selected_text(sel_text)
                            .show_ui(ui, |ui| {
                                for &l in SETUP_LANGUAGES {
                                    let lbl = if l == Language::Auto {
                                        format!("Auto ({})", Language::detect_system().display_name())
                                    } else {
                                        l.display_name().to_string()
                                    };
                                    ui.selectable_value(&mut self.lang, l, lbl);
                                }
                            });
                        if self.lang != prev_lang {
                            ensure_fonts_for_language(ctx, self.lang);
                        }

                        if self.is_admin {
                            ui.add_space(6.0);
                            Frame::NONE
                                .fill(p.card_selected_bg)
                                .stroke(Stroke::new(1.0, p.accent))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(tr(lang, "badge_admin"))
                                            .size(11.0)
                                            .color(p.accent),
                                    );
                                });
                        }
                    });
                });

                if self.mode == WizardMode::Install {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let steps = [
                            tr(lang, "step_location"),
                            tr(lang, "step_integration"),
                            tr(lang, "step_install"),
                            tr(lang, "step_done"),
                        ];
                        for (idx, lbl) in steps.iter().enumerate() {
                            let col = if idx == self.step {
                                p.accent
                            } else if idx < self.step {
                                p.success
                            } else {
                                p.text_muted
                            };
                            let mut rt = RichText::new(*lbl).size(11.5).color(col);
                            if idx == self.step {
                                rt = rt.strong();
                            }
                            ui.label(rt);
                            if idx + 1 < steps.len() {
                                ui.label(RichText::new("  /  ").size(11.0).color(p.border));
                            }
                        }
                    });
                }
            });
    }

    fn render_elevation_banner(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.show_elevation_banner() {
            return;
        }
        let p = self.palette;
        let lang = self.lang;
        Frame::NONE
            .fill(p.info_bg)
            .stroke(Stroke::new(1.2, p.info_border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(tr(lang, "admin_banner_title"))
                        .size(13.0)
                        .strong()
                        .color(p.info_title),
                );
                ui.add_space(3.0);
                let body = match self.mode {
                    WizardMode::Install => tr(lang, "admin_banner_body"),
                    WizardMode::Uninstall => tr(lang, "admin_uninstall_body"),
                };
                ui.label(RichText::new(body).size(12.0).color(p.text));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if self.accent_button(ui, tr(lang, "btn_restart_admin")).clicked() {
                        self.restart_elevated(ctx, false);
                    }
                    if self.mode == WizardMode::Install {
                        if ui
                            .add(
                                egui::Button::new(tr(lang, "btn_switch_user"))
                                    .min_size(Vec2::new(140.0, 30.0)),
                            )
                            .clicked()
                        {
                            self.switch_to_per_user();
                        }
                    }
                });
            });
    }

    fn render_scope_card(
        &mut self,
        ui: &mut egui::Ui,
        target_scope: InstallScope,
        title: &str,
        desc: &str,
    ) {
        let p = self.palette;
        let selected = self.scope == target_scope;
        let bg = if selected { p.card_selected_bg } else { p.card_bg };
        let stroke = if selected {
            Stroke::new(1.5, p.accent)
        } else {
            Stroke::new(1.0, p.border)
        };
        let resp = Frame::NONE
            .fill(bg)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let mut is_sel = selected;
                    if ui.radio(is_sel, "").clicked() {
                        is_sel = true;
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(title).size(13.5).strong().color(p.text));
                        ui.label(RichText::new(desc).size(11.8).color(p.text_muted));
                    });
                    is_sel
                })
                .inner
            });
        let clicked = resp.response.interact(egui::Sense::click()).clicked() || (resp.inner && !selected);
        if clicked && !selected {
            self.scope = target_scope;
            self.dest_dir_str = default_install_dir(target_scope)
                .to_string_lossy()
                .to_string();
            self.status_error = None;
        }
    }

    fn render_install_step_0(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang;
        let p = self.palette;
        ui.label(RichText::new(tr(lang, "scope_heading")).size(14.0).strong().color(p.text));
        ui.add_space(6.0);

        self.render_scope_card(
            ui,
            InstallScope::CurrentUser,
            tr(lang, "scope_user_title"),
            tr(lang, "scope_user_desc"),
        );
        ui.add_space(6.0);
        self.render_scope_card(
            ui,
            InstallScope::AllUsers,
            tr(lang, "scope_machine_title"),
            tr(lang, "scope_machine_desc"),
        );

        ui.add_space(8.0);
        ui.label(RichText::new(tr(lang, "dest_folder_label")).size(12.5).strong().color(p.text));
        ui.horizontal(|ui| {
            let te_w = (ui.available_width() - 96.0).max(200.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.dest_dir_str)
                    .desired_width(te_w)
                    .margin(Vec2::new(8.0, 6.0)),
            );
            if ui
                .add(egui::Button::new(tr(lang, "browse")).min_size(Vec2::new(84.0, 28.0)))
                .clicked()
            {
                let mut dlg = rfd::FileDialog::new();
                let cur = PathBuf::from(self.dest_dir_str.trim());
                if cur.is_dir() {
                    dlg = dlg.set_directory(&cur);
                }
                if let Some(picked) = dlg.pick_folder() {
                    self.dest_dir_str = picked.to_string_lossy().to_string();
                }
            }
        });

        ui.add_space(6.0);
        if let Some(ref pl) = self.payload {
            let mb = pl.total_uncompressed as f64 / (1024.0 * 1024.0);
            ui.label(
                RichText::new(format!(
                    "{} {} files ({mb:.1} MB)",
                    tr(lang, "payload_summary"),
                    pl.entries.len()
                ))
                .size(11.5)
                .color(p.text_muted),
            );
        } else {
            ui.label(
                RichText::new(tr(lang, "payload_missing_note"))
                    .size(11.5)
                    .color(p.text_muted),
            );
        }

        if self.show_elevation_banner() {
            ui.add_space(10.0);
            self.render_elevation_banner(ui, ctx);
        }
    }

    fn render_install_step_1(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang;
        let p = self.palette;

        Frame::NONE
            .fill(p.card_bg)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(lang, "assoc_heading")).strong().color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(tr(lang, "clear_all")).clicked() {
                            self.extensions.clear();
                        }
                        if ui.small_button(tr(lang, "select_all")).clicked() {
                            self.extensions = INSTALLER_EXTENSIONS.iter().map(|s| (*s).into()).collect();
                        }
                    });
                });
                ui.add_space(6.0);
                egui::Grid::new("setup_ext_grid")
                    .num_columns(4)
                    .spacing([28.0, 6.0])
                    .show(ui, |ui| {
                        for (idx, &ext) in INSTALLER_EXTENSIONS.iter().enumerate() {
                            let mut has = self.extensions.iter().any(|e| e == ext);
                            if ui.checkbox(&mut has, ext.to_ascii_uppercase()).changed() {
                                if has {
                                    if !self.extensions.iter().any(|e| e == ext) {
                                        self.extensions.push(ext.into());
                                    }
                                } else {
                                    self.extensions.retain(|e| e != ext);
                                }
                            }
                            if (idx + 1) % 4 == 0 {
                                ui.end_row();
                            }
                        }
                    });
            });

        ui.add_space(10.0);
        ui.columns(2, |cols| {
            Frame::NONE
                .fill(p.card_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(12, 10))
                .show(&mut cols[0], |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(206.0);
                    ui.label(RichText::new(tr(lang, "shell_heading")).strong().color(p.text));
                    ui.add_space(4.0);
                    ui.checkbox(&mut self.integrate_shell, tr(lang, "chk_explorer_menu"));
                    ui.add_enabled_ui(self.integrate_shell, |ui| {
                        ui.indent("shell_sub_opts", |ui| {
                            ui.checkbox(&mut self.cascaded_menus, tr(lang, "chk_cascaded"));
                            ui.checkbox(&mut self.icons_in_menus, tr(lang, "chk_menu_icons"));
                            ui.checkbox(&mut self.ctx_extract_items, tr(lang, "chk_ctx_extract"));
                            ui.checkbox(&mut self.ctx_compress_items, tr(lang, "chk_ctx_compress"));
                        });
                    });
                });

            Frame::NONE
                .fill(p.card_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(12, 10))
                .show(&mut cols[1], |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(206.0);
                    ui.label(RichText::new(tr(lang, "shortcuts_heading")).strong().color(p.text));
                    ui.add_space(4.0);
                    ui.checkbox(&mut self.start_menu_shortcut, tr(lang, "chk_start_menu"));
                    ui.checkbox(&mut self.desktop_shortcut, tr(lang, "chk_desktop"));
                });
        });

        if self.show_elevation_banner() {
            ui.add_space(10.0);
            self.render_elevation_banner(ui, ctx);
        }
    }

    fn render_progress_step(&self, ui: &mut egui::Ui, heading_key: &'static str) {
        let p = self.palette;
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(tr(self.lang, heading_key)).size(16.0).strong().color(p.text));
            ui.add_space(14.0);
            let bar = egui::ProgressBar::new(self.progress.clamp(0.0, 1.0))
                .desired_width(440.0)
                .show_percentage()
                .fill(p.accent);
            ui.add(bar);
            ui.add_space(8.0);
            ui.label(RichText::new(&self.progress_text).size(12.0).color(p.text_muted));
        });
    }

    fn render_install_done(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let p = self.palette;
        ui.add_space(6.0);
        ui.label(RichText::new(tr(lang, "done_title")).size(17.0).strong().color(p.success));
        ui.label(RichText::new(tr(lang, "done_subtitle")).size(13.0).color(p.text_muted));
        ui.add_space(10.0);

        if let Some(ref out) = self.install_outcome {
            Frame::NONE
                .fill(p.card_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tr(lang, "done_location")).size(11.5).color(p.text_muted));
                    ui.label(
                        RichText::new(out.install_dir.to_string_lossy().to_string())
                            .monospace()
                            .size(12.5)
                            .color(p.text),
                    );
                });
        }

        ui.add_space(10.0);
        Frame::NONE
            .fill(p.card_bg)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(tr(lang, "default_apps_note")).size(12.0).color(p.text));
                ui.add_space(8.0);
                if ui
                    .add(
                        egui::Button::new(tr(lang, "btn_open_default_apps"))
                            .min_size(Vec2::new(220.0, 30.0)),
                    )
                    .clicked()
                {
                    if let Err(e) = open_default_apps_settings() {
                        self.status_error = Some(e.to_string());
                    } else {
                        self.status_info = Some("Opened Windows Default Apps settings.".into());
                    }
                }
            });

        ui.add_space(12.0);
        ui.checkbox(&mut self.launch_after, tr(lang, "chk_launch_after"));
    }

    fn render_uninstall_step_0(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang;
        let p = self.palette;
        ui.label(
            RichText::new(tr(lang, "uninstall_confirm_heading"))
                .size(14.0)
                .strong()
                .color(p.text),
        );
        ui.add_space(8.0);
        Frame::NONE
            .fill(p.card_bg)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(&self.dest_dir_str)
                        .monospace()
                        .size(13.0)
                        .color(p.text),
                );
                ui.add_space(4.0);
                ui.label(RichText::new(tr(lang, "uninstall_will_remove")).size(12.0).color(p.text_muted));
            });

        ui.add_space(10.0);
        ui.checkbox(&mut self.remove_user_data, tr(lang, "chk_remove_user_data"));

        if self.show_elevation_banner() {
            ui.add_space(10.0);
            self.render_elevation_banner(ui, ctx);
        }
    }

    fn render_uninstall_done(&self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let p = self.palette;
        ui.add_space(28.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(tr(lang, "uninstall_done_title"))
                    .size(17.0)
                    .strong()
                    .color(p.success),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(tr(lang, "uninstall_done_subtitle"))
                    .size(13.0)
                    .color(p.text_muted),
            );
        });
    }

    fn render_footer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang;
        let p = self.palette;
        Frame::NONE
            .fill(p.footer_bg)
            .inner_margin(Margin::symmetric(18, 12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(ref info) = self.status_info {
                        ui.label(RichText::new(info).size(11.5).color(p.success));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match self.mode {
                        WizardMode::Install => match self.step {
                            0 => {
                                if self.accent_button(ui, tr(lang, "btn_next")).clicked() {
                                    self.status_error = None;
                                    self.step = 1;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(tr(lang, "btn_cancel"))
                                            .min_size(Vec2::new(86.0, 30.0)),
                                    )
                                    .clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            1 => {
                                if self.accent_button(ui, tr(lang, "btn_install")).clicked() {
                                    self.begin_install(ctx);
                                }
                                if ui
                                    .add(
                                        egui::Button::new(tr(lang, "btn_back"))
                                            .min_size(Vec2::new(86.0, 30.0)),
                                    )
                                    .clicked()
                                {
                                    self.step = 0;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(tr(lang, "btn_cancel"))
                                            .min_size(Vec2::new(86.0, 30.0)),
                                    )
                                    .clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            2 => {
                                ui.add_enabled(
                                    false,
                                    egui::Button::new(tr(lang, "btn_cancel"))
                                        .min_size(Vec2::new(86.0, 30.0)),
                                );
                            }
                            _ => {
                                if self.accent_button(ui, tr(lang, "btn_done")).clicked() {
                                    if self.launch_after {
                                        if let Some(ref out) = self.install_outcome {
                                            launch_installed_app(&out.gui_exe);
                                        }
                                    }
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        },
                        WizardMode::Uninstall => match self.step {
                            0 => {
                                if self.accent_button(ui, tr(lang, "btn_uninstall")).clicked() {
                                    self.begin_uninstall(ctx);
                                }
                                if ui
                                    .add(
                                        egui::Button::new(tr(lang, "btn_cancel"))
                                            .min_size(Vec2::new(86.0, 30.0)),
                                    )
                                    .clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            1 => {
                                ui.add_enabled(
                                    false,
                                    egui::Button::new(tr(lang, "btn_cancel"))
                                        .min_size(Vec2::new(86.0, 30.0)),
                                );
                            }
                            _ => {
                                if self.accent_button(ui, tr(lang, "btn_close")).clicked() {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        },
                    });
                });
            });
    }

    fn render_elevation_modal(&mut self, ctx: &egui::Context) {
        if !self.show_elevation_modal {
            return;
        }
        let lang = self.lang;
        let p = self.palette;
        let mut open = self.show_elevation_modal;
        egui::Window::new(tr(lang, "admin_modal_title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(430.0, 170.0))
            .show(ctx, |ui| {
                let body = match self.mode {
                    WizardMode::Install => tr(lang, "admin_banner_body"),
                    WizardMode::Uninstall => tr(lang, "admin_uninstall_body"),
                };
                ui.label(RichText::new(body).size(12.5).color(p.text));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if self.accent_button(ui, tr(lang, "btn_restart_admin")).clicked() {
                        self.restart_elevated(ctx, true);
                    }
                    if self.mode == WizardMode::Install {
                        if ui
                            .add(
                                egui::Button::new(tr(lang, "btn_switch_user"))
                                    .min_size(Vec2::new(140.0, 30.0)),
                            )
                            .clicked()
                        {
                            self.switch_to_per_user();
                        }
                    }
                });
            });
        if !open {
            self.show_elevation_modal = false;
        }
    }
}

impl eframe::App for SetupWizardApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_worker();

        if self.auto_start_pending {
            self.auto_start_pending = false;
            match self.mode {
                WizardMode::Install => {
                    if !self.current_needs_admin() {
                        self.begin_install(&ctx);
                    }
                }
                WizardMode::Uninstall => {
                    if !self.current_needs_admin() {
                        self.begin_uninstall(&ctx);
                    }
                }
            }
        }

        let p = self.palette;

        let hr = egui::Panel::top("setup_header")
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ui, |ui| {
                self.render_header(ui, &ctx);
            })
            .response
            .rect;
        ui.painter()
            .hline(hr.left()..=hr.right(), hr.bottom() - 0.5, Stroke::new(1.0, p.border));

        let fr = egui::Panel::bottom("setup_footer")
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ui, |ui| {
                self.render_footer(ui, &ctx);
            })
            .response
            .rect;
        ui.painter()
            .hline(fr.left()..=fr.right(), fr.top() + 0.5, Stroke::new(1.0, p.border));

        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(p.window_bg)
                    .inner_margin(Margin::symmetric(20, 16)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    match self.mode {
                        WizardMode::Install => match self.step {
                            0 => self.render_install_step_0(ui, &ctx),
                            1 => self.render_install_step_1(ui, &ctx),
                            2 => self.render_progress_step(ui, "installing_title"),
                            _ => self.render_install_done(ui),
                        },
                        WizardMode::Uninstall => match self.step {
                            0 => self.render_uninstall_step_0(ui, &ctx),
                            1 => self.render_progress_step(ui, "uninstalling_title"),
                            _ => self.render_uninstall_done(ui),
                        },
                    }

                    if let Some(ref err) = self.status_error {
                        ui.add_space(10.0);
                        Frame::NONE
                            .fill(p.card_bg)
                            .stroke(Stroke::new(1.0, p.error))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(tr(self.lang, "error_title"))
                                        .strong()
                                        .color(p.error),
                                );
                                ui.label(RichText::new(err).size(12.0).color(p.text));
                            });
                    }
                });
            });

        self.render_elevation_modal(&ctx);

        if let Some(out_path) = self.screenshot_out.clone() {
            self.screenshot_frames += 1;
            ctx.request_repaint();
            if self.screenshot_frames >= 6 && !self.screenshot_requested {
                self.screenshot_requested = true;
                let ctx2 = ctx.clone();
                ctx.request_screenshot(move |color_img| {
                    let w = color_img.width() as u32;
                    let h = color_img.height() as u32;
                    let raw: Vec<u8> = color_img
                        .pixels()
                        .iter()
                        .flat_map(|c| c.to_array())
                        .collect();
                    if let Some(parent) = out_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = image::save_buffer(&out_path, &raw, w, h, image::ColorType::Rgba8);
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
                ctx.request_repaint();
            }
        }
    }
}
