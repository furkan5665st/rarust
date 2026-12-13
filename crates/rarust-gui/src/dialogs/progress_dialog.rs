use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime};

use rarust_core::archive::{
    OperationControl, OperationProgress, OverwriteDecision, ProgressSink, format_system_time,
};
use rarust_core::config::Language;
use rarust_core::power::WhenDoneAction;

use crate::dialogs::{GuiAction, format_bytes};
use crate::i18n::tr;

pub enum JobMsg {
    Progress(OperationProgress),
    Warning(String),
    OverwriteAsk {
        dest_path: PathBuf,
        src_size: u64,
        src_time: Option<SystemTime>,
        reply: Sender<OverwriteDecision>,
    },
    Finished {
        ok: bool,
        message: String,
    },
}

pub struct GuiProgressSink {
    pub tx: Sender<JobMsg>,
    pub ctx: egui::Context,
}

impl ProgressSink for GuiProgressSink {
    fn on_progress(&self, p: &OperationProgress) {
        let _ = self.tx.send(JobMsg::Progress(p.clone()));
        self.ctx.request_repaint();
    }

    fn on_warning(&self, msg: &str) {
        let _ = self.tx.send(JobMsg::Warning(msg.to_string()));
        self.ctx.request_repaint();
    }

    fn on_overwrite(
        &self,
        dest_path: &Path,
        src_size: u64,
        src_time: Option<SystemTime>,
    ) -> OverwriteDecision {
        let (rtx, rrx) = mpsc::channel();
        if self
            .tx
            .send(JobMsg::OverwriteAsk {
                dest_path: dest_path.to_path_buf(),
                src_size,
                src_time,
                reply: rtx,
            })
            .is_err()
        {
            return OverwriteDecision::Cancel;
        }
        self.ctx.request_repaint();
        rrx.recv().unwrap_or(OverwriteDecision::Cancel)
    }
}

pub struct OverwritePrompt {
    pub dest_path: PathBuf,
    pub existing_size: u64,
    pub existing_time: Option<SystemTime>,
    pub src_size: u64,
    pub src_time: Option<SystemTime>,
    pub reply: Sender<OverwriteDecision>,
}

pub struct ProgressDialogState {
    pub active: bool,
    pub finished: bool,
    pub last_ok: bool,
    pub finished_message: String,
    pub minimized: bool,
    pub title: String,
    pub progress: OperationProgress,
    pub control: OperationControl,
    pub rx: Option<Receiver<JobMsg>>,
    pub diagnostics: Vec<String>,
    pub show_diagnostics: bool,
    pub when_done: WhenDoneAction,
    pub overwrite_prompt: Option<OverwritePrompt>,
}

impl Default for ProgressDialogState {
    fn default() -> Self {
        Self {
            active: false,
            finished: false,
            last_ok: true,
            finished_message: String::new(),
            minimized: false,
            title: String::new(),
            progress: OperationProgress {
                current_file: String::new(),
                phase: String::new(),
                file_done: 0,
                file_total: 0,
                total_done: 0,
                total_bytes: 0,
                packed_done: 0,
                elapsed: Duration::ZERO,
                errors: 0,
            },
            control: OperationControl::new(),
            rx: None,
            diagnostics: Vec::new(),
            show_diagnostics: false,
            when_done: WhenDoneAction::DoNothing,
            overwrite_prompt: None,
        }
    }
}

impl ProgressDialogState {
    pub fn start_job(&mut self, title: String, when_done: WhenDoneAction, rx: Receiver<JobMsg>, control: OperationControl) {
        self.active = true;
        self.finished = false;
        self.last_ok = true;
        self.finished_message.clear();
        self.minimized = false;
        self.title = title;
        self.when_done = when_done;
        self.control = control;
        self.rx = Some(rx);
        self.overwrite_prompt = None;
        self.progress = OperationProgress {
            current_file: String::new(),
            phase: "Starting...".into(),
            file_done: 0,
            file_total: 0,
            total_done: 0,
            total_bytes: 0,
            packed_done: 0,
            elapsed: Duration::ZERO,
            errors: 0,
        };
    }

    pub fn poll(&mut self) -> Option<GuiAction> {
        let mut completed_action = None;
        let mut should_clear_rx = false;
        if let Some(ref rx) = self.rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    JobMsg::Progress(p) => {
                        self.progress = p;
                    }
                    JobMsg::Warning(w) => {
                        self.diagnostics.push(w);
                    }
                    JobMsg::OverwriteAsk {
                        dest_path,
                        src_size,
                        src_time,
                        reply,
                    } => {
                        let meta = std::fs::metadata(&dest_path).ok();
                        let existing_size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                        let existing_time = meta.and_then(|m| m.modified().ok());
                        self.overwrite_prompt = Some(OverwritePrompt {
                            dest_path,
                            existing_size,
                            existing_time,
                            src_size,
                            src_time,
                            reply,
                        });
                    }
                    JobMsg::Finished { ok, message } => {
                        self.finished = true;
                        self.last_ok = ok;
                        self.finished_message = message.clone();
                        self.diagnostics.push(message);
                        should_clear_rx = true;
                        if ok {
                            if self.when_done != WhenDoneAction::DoNothing {
                                completed_action = Some(GuiAction::TriggerWhenDone(self.when_done));
                            } else {
                                completed_action = Some(GuiAction::RefreshCurrentView);
                            }
                            if self.diagnostics.len() <= 1 && !self.show_diagnostics {
                                self.active = false;
                            }
                        }
                    }
                }
            }
        }
        if should_clear_rx {
            self.rx = None;
        }
        completed_action
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) -> Option<GuiAction> {
        let mut out_action = None;

        if let Some(prompt) = self.overwrite_prompt.take() {
            let mut decided: Option<OverwriteDecision> = None;
            egui::Window::new(tr(lang, "ui_confirm_file_replace"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(tr(lang, "ui_overwrite_exists_msg"));
                    ui.strong(prompt.dest_path.to_string_lossy().as_ref());
                    ui.separator();
                    ui.columns(2, |cols| {
                        cols[0].strong(tr(lang, "ui_existing_file"));
                        cols[0].label(format!(
                            "{} | {}",
                            format_bytes(prompt.existing_size, false),
                            format_system_time(prompt.existing_time, true)
                        ));
                        cols[1].strong(tr(lang, "ui_new_file"));
                        cols[1].label(format!(
                            "{} | {}",
                            format_bytes(prompt.src_size, false),
                            format_system_time(prompt.src_time, true)
                        ));
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "yes")).clicked() {
                            decided = Some(OverwriteDecision::Yes);
                        }
                        if ui.button(tr(lang, "ui_yes_to_all")).clicked() {
                            decided = Some(OverwriteDecision::YesToAll);
                        }
                        if ui.button(tr(lang, "ui_rename")).clicked() {
                            decided = Some(OverwriteDecision::Rename);
                        }
                        if ui.button(tr(lang, "ui_rename_all")).clicked() {
                            decided = Some(OverwriteDecision::RenameAll);
                        }
                        if ui.button(tr(lang, "no")).clicked() {
                            decided = Some(OverwriteDecision::No);
                        }
                        if ui.button(tr(lang, "ui_no_to_all")).clicked() {
                            decided = Some(OverwriteDecision::NoToAll);
                        }
                        if ui.button(tr(lang, "cancel")).clicked() {
                            decided = Some(OverwriteDecision::Cancel);
                        }
                    });
                });
            if let Some(d) = decided {
                let _ = prompt.reply.send(d);
            } else {
                self.overwrite_prompt = Some(prompt);
            }
        }

        if self.active && !self.minimized {
            let title = if self.title.is_empty() {
                tr(lang, "ui_operation_in_progress").to_string()
            } else {
                self.title.clone()
            };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(true)
                .default_width(470.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!("{}: {}", self.progress.phase, self.progress.current_file));
                    let file_frac = if self.progress.file_total > 0 {
                        (self.progress.file_done as f32 / self.progress.file_total as f32).clamp(0.0, 1.0)
                    } else if self.finished {
                        1.0
                    } else {
                        0.0
                    };
                    let total_frac = if self.progress.total_bytes > 0 {
                        (self.progress.total_done as f32 / self.progress.total_bytes as f32).clamp(0.0, 1.0)
                    } else if self.finished {
                        1.0
                    } else {
                        0.0
                    };
                    ui.add(egui::ProgressBar::new(file_frac).show_percentage());
                    ui.add(egui::ProgressBar::new(total_frac).show_percentage());

                    let secs = self.progress.elapsed.as_secs_f64().max(0.001);
                    let kbps = (self.progress.total_done as f64 / 1024.0) / secs;
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{}: {:.1}s | {:.0} KB/s | {}: {} / {}",
                            tr(lang, "ui_elapsed"),
                            secs,
                            kbps,
                            tr(lang, "ui_processed"),
                            format_bytes(self.progress.total_done, false),
                            format_bytes(self.progress.total_bytes, false)
                        ));
                    });

                    if self.finished {
                        ui.separator();
                        if self.last_ok {
                            ui.colored_label(egui::Color32::from_rgb(80, 200, 110), &self.finished_message);
                        } else {
                            ui.colored_label(egui::Color32::from_rgb(235, 95, 95), &self.finished_message);
                        }
                    }

                    ui.separator();
                    ui.horizontal(|ui| {
                        if !self.finished {
                            let paused = self.control.paused.load(std::sync::atomic::Ordering::Relaxed);
                            let p_lbl = if paused { tr(lang, "resume") } else { tr(lang, "pause") };
                            if ui.button(p_lbl).clicked() {
                                self.control.paused.store(!paused, std::sync::atomic::Ordering::Relaxed);
                            }
                            if ui.button(tr(lang, "background")).clicked() {
                                self.minimized = true;
                            }
                            if ui.button(tr(lang, "cancel")).clicked() {
                                self.control.cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        } else {
                            if ui.button(tr(lang, "ok")).clicked() {
                                self.active = false;
                                out_action = Some(GuiAction::RefreshCurrentView);
                            }
                            if ui.button(tr(lang, "ui_diagnostic_messages")).clicked() {
                                self.show_diagnostics = true;
                            }
                        }
                    });
                });
        }

        if self.show_diagnostics {
            let mut open = self.show_diagnostics;
            egui::Window::new(tr(lang, "ui_diagnostic_messages"))
                .open(&mut open)
                .default_width(520.0)
                .default_height(300.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for line in &self.diagnostics {
                            ui.monospace(line);
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "clear")).clicked() {
                            self.diagnostics.clear();
                        }
                        if ui.button(tr(lang, "close")).clicked() {
                            self.show_diagnostics = false;
                        }
                    });
                });
            if !open {
                self.show_diagnostics = false;
            }
        }

        out_action
    }
}
