pub mod add_dialog;
pub mod extract_dialog;
pub mod info_dialog;
pub mod managers_dialogs;
pub mod progress_dialog;
pub mod settings_dialog;
pub mod sfx_dialog;
pub mod tools_dialogs;
pub mod viewer_dialog;

use std::path::PathBuf;

use rarust_core::archive::{CreateOptions, ExtractOptions};
use rarust_core::config::{AppConfig, CompressionProfile, FavoriteItem};
use rarust_core::power::WhenDoneAction;
use rarust_core::sfx::SfxConfig;
use rarust_core::tools::find::FindHit;

pub use add_dialog::AddDialogState;
pub use extract_dialog::ExtractDialogState;
pub use info_dialog::InfoDialogState;
pub use managers_dialogs::*;
pub use progress_dialog::{GuiProgressSink, JobMsg, ProgressDialogState};
pub use settings_dialog::SettingsDialogState;
pub use sfx_dialog::SfxDialogState;
pub use tools_dialogs::*;
pub use viewer_dialog::ViewerDialogState;

#[derive(Debug, Clone)]
pub enum GuiAction {
    StartCreate {
        dest: PathBuf,
        sources: Vec<PathBuf>,
        base_dir: Option<PathBuf>,
        options: CreateOptions,
    },
    StartExtract {
        archive: PathBuf,
        options: ExtractOptions,
    },
    OpenSfxForAdd,
    OpenSfxForArchive(PathBuf),
    ApplySfxToArchive {
        archive: PathBuf,
        add_sfx: bool,
        cfg: SfxConfig,
    },
    RefreshCurrentView,
    NavigateTo(PathBuf),
    OpenFindHit(FindHit),
    SaveArchiveComment {
        archive: PathBuf,
        comment: Option<String>,
    },
    ProtectArchive {
        archive: PathBuf,
        percent: u16,
    },
    CreateRecoveryVolumes {
        archive: PathBuf,
        count: usize,
    },
    LockArchive(PathBuf),
    RenameItem {
        old_name: String,
        new_name: String,
    },
    SelectByMask {
        mask: String,
        select: bool,
    },
    ApplyConfig(AppConfig),
    SaveProfile(CompressionProfile),
    AddFavorite(FavoriteItem),
    SetDefaultPassword(Option<String>),
    RetryWithPassword(String),
    TriggerWhenDone(WhenDoneAction),
    OpenProfilesManager,
}

pub fn format_bytes(bytes: u64, exact: bool) -> String {
    if exact {
        return format_thousands(bytes);
    }
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn tab_strip(ui: &mut egui::Ui, active: &mut usize, labels: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        for (idx, lbl) in labels.iter().enumerate() {
            if ui.add(egui::Button::new(*lbl).selected(*active == idx)).clicked() {
                *active = idx;
            }
        }
    });
    ui.separator();
}
