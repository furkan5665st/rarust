#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dialogs;
mod i18n;
mod i18n_langs;
mod icons;
mod theme;

use std::path::{Path, PathBuf};

use app::{RaRustApp, StartupOptions};
use i18n::context_menu_labels;
use icons::app_window_icon_data;
use rarust_core::archive::{
    CreateOptions, ExtractOptions, NoopProgress, OperationControl, OverwriteMode, PathMode,
};
use rarust_core::config::{AppConfig, ColorMode, Language, load_config};
use rarust_core::format::ArchiveFormat;
use rarust_core::formats_io::{create_or_update_archive, extract_archive};
use rarust_core::passwords::{candidate_passwords_for_archive, load_vault};
use rarust_core::shell::{
    InstallScope, IntegrationOptions, apply_integration, archive_extract_folder_name,
    quick_rar_output_path, quick_zip_output_path, remove_integration,
};

const CLI_COMMANDS: &[&str] = &[
    "a", "c", "ch", "cw", "d", "e", "f", "k", "l", "lt", "lb", "v", "vt", "vb", "m", "mf", "p",
    "r", "rc", "rn", "rr", "rv", "s", "s-", "t", "u", "x", "bench", "benchmark", "convert",
    "find", "info", "report", "-?", "-h", "--help", "/?", "-iver",
];

fn is_cli_command(first: &str) -> bool {
    let low = first.to_ascii_lowercase();
    CLI_COMMANDS.contains(&low.as_str())
        || low.starts_with("rr")
        || low.starts_with("rv")
        || (low.starts_with('s') && low != "sync" && !Path::new(first).exists())
}

fn collect_following_paths(args: &[String], start_idx: usize) -> (Vec<PathBuf>, usize) {
    let mut paths = Vec::new();
    let mut j = start_idx;
    while j < args.len() && !args[j].starts_with("--") {
        paths.push(PathBuf::from(&args[j]));
        j += 1;
    }
    (paths, j)
}

fn run_apply_shell_integration(args: &[String]) -> i32 {
    let mut scope = InstallScope::CurrentUser;
    let mut remove = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--scope" if i + 1 < args.len() => {
                scope = match args[i + 1].to_ascii_lowercase().as_str() {
                    "machine" | "all" | "allusers" | "system" => InstallScope::AllUsers,
                    _ => InstallScope::CurrentUser,
                };
                i += 2;
            }
            "--remove" | "--unregister" => {
                remove = true;
                i += 1;
            }
            _ => i += 1,
        }
    }
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to determine executable path: {e}");
            return 1;
        }
    };
    if remove {
        match remove_integration(scope, Some(&exe)) {
            Ok(_) => 0,
            Err(e) => {
                eprintln!("Failed to remove integration: {e:#}");
                1
            }
        }
    } else {
        let cfg = load_config();
        let mut opts = IntegrationOptions::from_app_config(
            &cfg,
            scope,
            exe,
            context_menu_labels(cfg.language),
        );
        opts.integrate_into_shell = true;
        opts.register_default_app = true;
        opts.set_as_default_mime = true;
        match apply_integration(&opts) {
            Ok(_) => 0,
            Err(e) => {
                eprintln!("Failed to apply integration: {e:#}");
                1
            }
        }
    }
}

enum HeadlessExtractOutcome {
    Done(i32),
    NeedsPasswordGui,
}

fn try_headless_extract(
    archive: &Path,
    dest_dir: PathBuf,
    remove_redundant: bool,
    cfg: &AppConfig,
) -> HeadlessExtractOutcome {
    if !archive.is_file() {
        eprintln!("Archive not found: {}", archive.display());
        return HeadlessExtractOutcome::Done(1);
    }
    if let Err(e) = std::fs::create_dir_all(&dest_dir) {
        eprintln!("Failed to create destination folder {}: {e}", dest_dir.display());
        return HeadlessExtractOutcome::Done(1);
    }
    let vault_pwds = load_vault(None)
        .map(|v| candidate_passwords_for_archive(&v, archive))
        .unwrap_or_default();
    let mut passwords: Vec<Option<String>> = vec![None];
    for p in vault_pwds {
        passwords.push(Some(p));
    }

    let ctrl = OperationControl::new();
    let sink = NoopProgress;
    let mut last_err = String::new();
    for pwd in passwords {
        let opts = ExtractOptions {
            dest_dir: dest_dir.clone(),
            overwrite_mode: OverwriteMode::OverwriteAll,
            path_mode: PathMode::Relative,
            remove_redundant_folders: remove_redundant,
            password: pwd,
            prohibited_masks: cfg.prohibited_extract_types.clone(),
            motw_mode: cfg.motw_mode(),
            motw_custom_masks: cfg.motw_custom_masks.clone(),
            motw_zone_only: cfg.motw_zone_only,
            wipe_temp_mode: cfg.wipe_temp_mode,
            ..Default::default()
        };
        match extract_archive(archive, &opts, &ctrl, &sink) {
            Ok(_) => return HeadlessExtractOutcome::Done(0),
            Err(e) => {
                last_err = format!("{e:#}");
            }
        }
    }
    let low = last_err.to_ascii_lowercase();
    if low.contains("password") || low.contains("encrypt") {
        HeadlessExtractOutcome::NeedsPasswordGui
    } else {
        eprintln!("Extraction failed: {last_err}");
        HeadlessExtractOutcome::Done(1)
    }
}

fn run_headless_add_quick(targets: &[PathBuf], format: ArchiveFormat) -> i32 {
    if targets.is_empty() {
        eprintln!("No input files or folders supplied for quick archive creation");
        return 1;
    }
    let dest = match format {
        ArchiveFormat::Zip => quick_zip_output_path(targets),
        _ => quick_rar_output_path(targets),
    };
    let base_dir = targets[0]
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let opts = CreateOptions {
        format,
        method: 3,
        path_mode: PathMode::Relative,
        ..Default::default()
    };
    let ctrl = OperationControl::new();
    let sink = NoopProgress;
    match create_or_update_archive(&dest, targets, base_dir.as_deref(), &opts, &ctrl, &sink) {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("Quick archive creation failed: {e:#}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args.first() {
        let single_existing_path = args.len() == 1 && !first.starts_with("--") && Path::new(first).exists();
        if !single_existing_path && !first.starts_with("--") && is_cli_command(first) {
            let code = rarust_cli::run_cli(&args);
            std::process::exit(code);
        }
    }

    if args.iter().any(|a| a == "--apply-shell-integration") {
        std::process::exit(run_apply_shell_integration(&args));
    }

    let mut startup = StartupOptions {
        open_path: None,
        ctx_targets: Vec::new(),
        lang_override: None,
        theme_override: None,
        initial_dialog: None,
        show_tree_override: false,
        screenshot_path: None,
        force_elevation_prompt: false,
    };

    let cfg = load_config();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--ctx-open" if i + 1 < args.len() => {
                startup.open_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--ctx-extract" if i + 1 < args.len() => {
                let p = PathBuf::from(&args[i + 1]);
                startup.open_path = Some(p.clone());
                startup.ctx_targets = vec![p];
                startup.initial_dialog = Some("extract".into());
                i += 2;
            }
            "--ctx-extract-here" if i + 1 < args.len() => {
                let archive = PathBuf::from(&args[i + 1]);
                let dest = archive
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from("."));
                match try_headless_extract(&archive, dest, false, &cfg) {
                    HeadlessExtractOutcome::Done(code) => std::process::exit(code),
                    HeadlessExtractOutcome::NeedsPasswordGui => {
                        startup.open_path = Some(archive.clone());
                        startup.ctx_targets = vec![archive];
                        startup.initial_dialog = Some("extract".into());
                    }
                }
                i += 2;
            }
            "--ctx-extract-to-folder" if i + 1 < args.len() => {
                let archive = PathBuf::from(&args[i + 1]);
                let folder = archive_extract_folder_name(&archive);
                let dest = archive
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."))
                    .join(folder);
                match try_headless_extract(&archive, dest, cfg.remove_redundant_folders, &cfg) {
                    HeadlessExtractOutcome::Done(code) => std::process::exit(code),
                    HeadlessExtractOutcome::NeedsPasswordGui => {
                        startup.open_path = Some(archive.clone());
                        startup.ctx_targets = vec![archive];
                        startup.initial_dialog = Some("extract".into());
                    }
                }
                i += 2;
            }
            "--ctx-test" if i + 1 < args.len() => {
                let p = PathBuf::from(&args[i + 1]);
                startup.open_path = Some(p.clone());
                startup.ctx_targets = vec![p];
                startup.initial_dialog = Some("test".into());
                i += 2;
            }
            "--ctx-convert" => {
                let (paths, next_i) = collect_following_paths(&args, i + 1);
                if let Some(first) = paths.first() {
                    if let Some(par) = first.parent() {
                        startup.open_path = Some(par.to_path_buf());
                    }
                }
                startup.ctx_targets = paths;
                startup.initial_dialog = Some("convert".into());
                i = next_i;
            }
            "--ctx-add" => {
                let (paths, next_i) = collect_following_paths(&args, i + 1);
                if let Some(first) = paths.first() {
                    if let Some(par) = first.parent() {
                        startup.open_path = Some(par.to_path_buf());
                    }
                }
                startup.ctx_targets = paths;
                startup.initial_dialog = Some("add".into());
                i = next_i;
            }
            "--ctx-add-quick" => {
                let (paths, _next_i) = collect_following_paths(&args, i + 1);
                std::process::exit(run_headless_add_quick(&paths, ArchiveFormat::Rar5));
            }
            "--ctx-add-quick-zip" => {
                let (paths, _next_i) = collect_following_paths(&args, i + 1);
                std::process::exit(run_headless_add_quick(&paths, ArchiveFormat::Zip));
            }
            "--test-elevation-prompt" => {
                startup.force_elevation_prompt = true;
                i += 1;
            }
            "--open" if i + 1 < args.len() => {
                startup.open_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--screenshot" if i + 1 < args.len() => {
                startup.screenshot_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--tree" => {
                startup.show_tree_override = true;
                i += 1;
            }
            "--lang" if i + 1 < args.len() => {
                startup.lang_override = Language::from_cli_code(&args[i + 1]);
                i += 2;
            }
            "--theme" if i + 1 < args.len() => {
                startup.theme_override = match args[i + 1].to_ascii_lowercase().as_str() {
                    "light" => Some(ColorMode::Light),
                    "dark" => Some(ColorMode::Dark),
                    "system" => Some(ColorMode::SystemDefault),
                    _ => None,
                };
                i += 2;
            }
            "--dialog" if i + 1 < args.len() => {
                startup.initial_dialog = Some(args[i + 1].clone());
                i += 2;
            }
            arg if !arg.starts_with("--") && startup.open_path.is_none() => {
                startup.open_path = Some(PathBuf::from(arg));
                i += 1;
            }
            _ => i += 1,
        }
    }

    let viewport = egui::ViewportBuilder::default()
        .with_title("RaRust 7.23")
        .with_inner_size([1120.0, 720.0])
        .with_min_inner_size([640.0, 420.0])
        .with_icon(app_window_icon_data());

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    if let Err(e) = eframe::run_native(
        "RaRust",
        native_options,
        Box::new(move |cc| Ok(Box::new(RaRustApp::new(&cc.egui_ctx, startup)))),
    ) {
        eprintln!("Failed to start RaRust GUI: {e}");
        std::process::exit(1);
    }
}
