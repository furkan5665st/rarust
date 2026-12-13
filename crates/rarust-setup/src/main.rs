#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod i18n;
mod icon;
mod install;
mod payload;
mod theme;
mod ui;

use std::path::PathBuf;

use rarust_core::config::Language;
use rarust_core::shell::InstallScope;

use crate::cli::{SetupAction, SetupArgs};
use crate::i18n::tr;
use crate::icon::app_window_icon_data;
use crate::install::{
    InstallPlan, default_install_dir, default_selected_extensions, detect_uninstall_target,
    launch_installed_app, perform_install, perform_uninstall,
};
use crate::payload::{pack_payload, read_embedded_payload};
use crate::ui::SetupWizardApp;

#[cfg(windows)]
fn attach_parent_console() {
    unsafe {
        let _ = windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let current_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("RaRust-Setup.exe"));
    let args = SetupArgs::parse(&raw_args, Some(&current_exe));

    if !matches!(args.action, SetupAction::InstallGui | SetupAction::UninstallGui) {
        attach_parent_console();
    }

    match args.action.clone() {
        SetupAction::PackPayload {
            staging_dir,
            stub_exe,
            output_exe,
        } => match pack_payload(&staging_dir, &stub_exe, &output_exe) {
            Ok(summary) => {
                println!(
                    "Packed {} files ({} bytes uncompressed -> {} bytes compressed payload; total {} bytes) into {}",
                    summary.file_count,
                    summary.total_uncompressed,
                    summary.payload_len,
                    summary.output_len,
                    output_exe.display()
                );
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("Failed to pack setup payload: {e}");
                std::process::exit(1);
            }
        },
        SetupAction::ListPayload => match read_embedded_payload(&current_exe) {
            Ok(Some(pl)) => {
                println!(
                    "Embedded payload: {} files ({} bytes uncompressed, {} bytes compressed, stub {} bytes)",
                    pl.entries.len(),
                    pl.total_uncompressed,
                    pl.zip_bytes.len(),
                    pl.stub_len
                );
                for ent in &pl.entries {
                    println!(
                        "  {} ({} bytes -> {} bytes)",
                        ent.name, ent.uncompressed_size, ent.compressed_size
                    );
                }
                std::process::exit(0);
            }
            Ok(None) => {
                println!("No embedded payload present.");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("Failed to inspect embedded payload: {e}");
                std::process::exit(1);
            }
        },
        SetupAction::InstallSilent => {
            let scope = args.scope.unwrap_or(InstallScope::CurrentUser);
            let dest_dir = args
                .dest_dir
                .clone()
                .unwrap_or_else(|| default_install_dir(scope));
            let extensions = if args.isolated {
                args.extensions.clone().unwrap_or_default()
            } else {
                args.extensions
                    .clone()
                    .unwrap_or_else(default_selected_extensions)
            };
            let plan = InstallPlan {
                scope,
                dest_dir,
                source_dir: args.source_dir.clone(),
                extensions,
                integrate_shell: args.integrate_shell.unwrap_or(!args.isolated),
                cascaded_menus: args.cascaded_menus.unwrap_or(true),
                icons_in_menus: args.icons_in_menus.unwrap_or(true),
                ctx_extract_items: args.ctx_extract_items.unwrap_or(true),
                ctx_compress_items: args.ctx_compress_items.unwrap_or(true),
                start_menu_shortcut: args.start_menu_shortcut.unwrap_or(!args.isolated),
                desktop_shortcut: args.desktop_shortcut.unwrap_or(false),
                register_arp: args.register_arp.unwrap_or(!args.isolated),
                language: args.lang.unwrap_or(Language::Auto),
            };
            match perform_install(&plan, &current_exe, |_, _| {}) {
                Ok(out) => {
                    println!("Installed RaRust to {}", out.install_dir.display());
                    for n in &out.notes {
                        println!("  {n}");
                    }
                    if args.launch_after.unwrap_or(false) {
                        launch_installed_app(&out.gui_exe);
                    }
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("Silent install failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        SetupAction::UninstallSilent => {
            let (target_dir, detected_scope) =
                detect_uninstall_target(args.dest_dir.as_deref(), &current_exe);
            let scope = args.scope.unwrap_or(detected_scope);
            let lang = args.lang.unwrap_or(Language::Auto);
            match perform_uninstall(
                &target_dir,
                Some(scope),
                args.remove_user_data,
                lang,
                &current_exe,
                |_, _| {},
            ) {
                Ok(out) => {
                    println!(
                        "Uninstalled RaRust from {} ({} files removed)",
                        out.install_dir.display(),
                        out.removed_files
                    );
                    for n in &out.notes {
                        println!("  {n}");
                    }
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("Silent uninstall failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        SetupAction::InstallGui | SetupAction::UninstallGui => {
            let lang = args.lang.unwrap_or(Language::Auto);
            let title = if args.action == SetupAction::UninstallGui {
                tr(lang, "uninstall_window_title")
            } else {
                tr(lang, "window_title")
            };
            let viewport = egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([670.0, 650.0])
                .with_min_inner_size([600.0, 580.0])
                .with_icon(app_window_icon_data());

            let native_options = eframe::NativeOptions {
                viewport,
                ..Default::default()
            };

            if let Err(e) = eframe::run_native(
                title,
                native_options,
                Box::new(move |cc| Ok(Box::new(SetupWizardApp::new(&cc.egui_ctx, args, current_exe)))),
            ) {
                eprintln!("Failed to start RaRust Setup GUI: {e}");
                std::process::exit(1);
            }
        }
    }
}
