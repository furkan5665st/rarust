use std::path::{Path, PathBuf};

use rarust_core::config::Language;
use rarust_core::shell::InstallScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupAction {
    InstallGui,
    InstallSilent,
    UninstallGui,
    UninstallSilent,
    PackPayload {
        staging_dir: PathBuf,
        stub_exe: PathBuf,
        output_exe: PathBuf,
    },
    ListPayload,
}

#[derive(Debug, Clone)]
pub struct SetupArgs {
    pub action: SetupAction,
    pub scope: Option<InstallScope>,
    pub dest_dir: Option<PathBuf>,
    pub source_dir: Option<PathBuf>,
    pub lang: Option<Language>,
    pub theme: Option<ThemeChoice>,
    pub step: Option<usize>,
    pub preview_elevation: bool,
    pub screenshot_path: Option<PathBuf>,
    pub extensions: Option<Vec<String>>,
    pub integrate_shell: Option<bool>,
    pub cascaded_menus: Option<bool>,
    pub icons_in_menus: Option<bool>,
    pub ctx_extract_items: Option<bool>,
    pub ctx_compress_items: Option<bool>,
    pub start_menu_shortcut: Option<bool>,
    pub desktop_shortcut: Option<bool>,
    pub register_arp: Option<bool>,
    pub isolated: bool,
    pub launch_after: Option<bool>,
    pub remove_user_data: bool,
    pub auto_start: bool,
}

impl Default for SetupArgs {
    fn default() -> Self {
        Self {
            action: SetupAction::InstallGui,
            scope: None,
            dest_dir: None,
            source_dir: None,
            lang: None,
            theme: None,
            step: None,
            preview_elevation: false,
            screenshot_path: None,
            extensions: None,
            integrate_shell: None,
            cascaded_menus: None,
            icons_in_menus: None,
            ctx_extract_items: None,
            ctx_compress_items: None,
            start_menu_shortcut: None,
            desktop_shortcut: None,
            register_arp: None,
            isolated: false,
            launch_after: None,
            remove_user_data: false,
            auto_start: false,
        }
    }
}

impl SetupArgs {
    pub fn parse(args: &[String], exe_path: Option<&Path>) -> Self {
        let exe_is_uninstaller = exe_path
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase().contains("uninstall"))
            .unwrap_or(false);

        let mut parsed = Self::default();
        let mut silent = false;
        let mut uninstall = exe_is_uninstaller;
        let mut force_install = false;

        let mut i = 0usize;
        while i < args.len() {
            match args[i].as_str() {
                "--pack-payload" if i + 3 < args.len() => {
                    parsed.action = SetupAction::PackPayload {
                        staging_dir: PathBuf::from(&args[i + 1]),
                        stub_exe: PathBuf::from(&args[i + 2]),
                        output_exe: PathBuf::from(&args[i + 3]),
                    };
                    return parsed;
                }
                "--list-payload" => {
                    parsed.action = SetupAction::ListPayload;
                    return parsed;
                }
                "--silent" | "/S" | "-s" => {
                    silent = true;
                    i += 1;
                }
                "--uninstall" | "/uninstall" => {
                    uninstall = true;
                    i += 1;
                }
                "--install" => {
                    force_install = true;
                    uninstall = false;
                    i += 1;
                }
                "--dir" if i + 1 < args.len() => {
                    parsed.dest_dir = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--source-dir" if i + 1 < args.len() => {
                    parsed.source_dir = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--scope" if i + 1 < args.len() => {
                    parsed.scope = match args[i + 1].to_ascii_lowercase().as_str() {
                        "machine" | "all" | "system" | "allusers" => Some(InstallScope::AllUsers),
                        _ => Some(InstallScope::CurrentUser),
                    };
                    i += 2;
                }
                "--lang" if i + 1 < args.len() => {
                    parsed.lang = Language::from_cli_code(&args[i + 1]);
                    i += 2;
                }
                "--theme" if i + 1 < args.len() => {
                    parsed.theme = match args[i + 1].to_ascii_lowercase().as_str() {
                        "dark" => Some(ThemeChoice::Dark),
                        "light" => Some(ThemeChoice::Light),
                        "system" => Some(ThemeChoice::System),
                        _ => None,
                    };
                    i += 2;
                }
                "--step" if i + 1 < args.len() => {
                    parsed.step = args[i + 1].parse::<usize>().ok();
                    i += 2;
                }
                "--screenshot" if i + 1 < args.len() => {
                    parsed.screenshot_path = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--preview-elevation" => {
                    parsed.preview_elevation = true;
                    i += 1;
                }
                "--exts" if i + 1 < args.len() => {
                    let list = args[i + 1]
                        .split(|c| c == ',' || c == ';' || c == ' ')
                        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>();
                    parsed.extensions = Some(list);
                    i += 2;
                }
                "--no-shell" => {
                    parsed.integrate_shell = Some(false);
                    i += 1;
                }
                "--shell" => {
                    parsed.integrate_shell = Some(true);
                    i += 1;
                }
                "--cascaded" => {
                    parsed.cascaded_menus = Some(true);
                    i += 1;
                }
                "--no-cascaded" => {
                    parsed.cascaded_menus = Some(false);
                    i += 1;
                }
                "--icons" => {
                    parsed.icons_in_menus = Some(true);
                    i += 1;
                }
                "--no-icons" => {
                    parsed.icons_in_menus = Some(false);
                    i += 1;
                }
                "--ctx-extract" => {
                    parsed.ctx_extract_items = Some(true);
                    i += 1;
                }
                "--no-ctx-extract" => {
                    parsed.ctx_extract_items = Some(false);
                    i += 1;
                }
                "--ctx-compress" => {
                    parsed.ctx_compress_items = Some(true);
                    i += 1;
                }
                "--no-ctx-compress" => {
                    parsed.ctx_compress_items = Some(false);
                    i += 1;
                }
                "--start-menu" => {
                    parsed.start_menu_shortcut = Some(true);
                    i += 1;
                }
                "--no-start-menu" => {
                    parsed.start_menu_shortcut = Some(false);
                    i += 1;
                }
                "--desktop-shortcut" => {
                    parsed.desktop_shortcut = Some(true);
                    i += 1;
                }
                "--no-desktop-shortcut" => {
                    parsed.desktop_shortcut = Some(false);
                    i += 1;
                }
                "--no-shortcuts" => {
                    parsed.start_menu_shortcut = Some(false);
                    parsed.desktop_shortcut = Some(false);
                    i += 1;
                }
                "--no-arp" => {
                    parsed.register_arp = Some(false);
                    i += 1;
                }
                "--isolated" => {
                    parsed.isolated = true;
                    i += 1;
                }
                "--launch" => {
                    parsed.launch_after = Some(true);
                    i += 1;
                }
                "--no-launch" => {
                    parsed.launch_after = Some(false);
                    i += 1;
                }
                "--remove-user-data" => {
                    parsed.remove_user_data = true;
                    i += 1;
                }
                "--auto-start" => {
                    parsed.auto_start = true;
                    i += 1;
                }
                _ => i += 1,
            }
        }

        if force_install {
            uninstall = false;
        }
        parsed.action = match (uninstall, silent) {
            (false, false) => SetupAction::InstallGui,
            (false, true) => SetupAction::InstallSilent,
            (true, false) => SetupAction::UninstallGui,
            (true, true) => SetupAction::UninstallSilent,
        };
        parsed
    }

    pub fn language_to_cli_code(lang: Language) -> &'static str {
        match lang {
            Language::Auto => "auto",
            Language::English => "en",
            Language::Turkish => "tr",
            Language::German => "de",
            Language::French => "fr",
            Language::Spanish => "es",
            Language::SpanishLatAm => "es-la",
            Language::Russian => "ru",
            Language::Japanese => "ja",
            Language::ChineseSimplified => "zh-cn",
            Language::ChineseTraditional => "zh-tw",
            Language::Portuguese => "pt",
            Language::PortugueseBrazilian => "pt-br",
            Language::Italian => "it",
            Language::Korean => "ko",
            Language::Polish => "pl",
            Language::Dutch => "nl",
            Language::Ukrainian => "uk",
            Language::Arabic => "ar",
            _ => "en",
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_relaunch_args(
    uninstall: bool,
    scope: InstallScope,
    dest_dir: &Path,
    lang: Language,
    theme: ThemeChoice,
    step: usize,
    extensions: &[String],
    integrate_shell: bool,
    cascaded_menus: bool,
    icons_in_menus: bool,
    ctx_extract_items: bool,
    ctx_compress_items: bool,
    start_menu_shortcut: bool,
    desktop_shortcut: bool,
    launch_after: bool,
    remove_user_data: bool,
    auto_start: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    if uninstall {
        out.push("--uninstall".into());
    } else {
        out.push("--install".into());
    }
    out.push("--scope".into());
    out.push(match scope {
        InstallScope::CurrentUser => "user".into(),
        InstallScope::AllUsers => "machine".into(),
    });
    out.push("--dir".into());
    out.push(dest_dir.to_string_lossy().to_string());
    out.push("--lang".into());
    out.push(SetupArgs::language_to_cli_code(lang).into());
    out.push("--theme".into());
    out.push(match theme {
        ThemeChoice::System => "system".into(),
        ThemeChoice::Dark => "dark".into(),
        ThemeChoice::Light => "light".into(),
    });
    out.push("--step".into());
    out.push(step.to_string());
    if !uninstall {
        out.push("--exts".into());
        out.push(extensions.join(","));
        out.push(if integrate_shell { "--shell" } else { "--no-shell" }.into());
        out.push(if cascaded_menus { "--cascaded" } else { "--no-cascaded" }.into());
        out.push(if icons_in_menus { "--icons" } else { "--no-icons" }.into());
        out.push(if ctx_extract_items { "--ctx-extract" } else { "--no-ctx-extract" }.into());
        out.push(if ctx_compress_items { "--ctx-compress" } else { "--no-ctx-compress" }.into());
        out.push(if start_menu_shortcut { "--start-menu" } else { "--no-start-menu" }.into());
        out.push(if desktop_shortcut { "--desktop-shortcut" } else { "--no-desktop-shortcut" }.into());
        out.push(if launch_after { "--launch" } else { "--no-launch" }.into());
    } else if remove_user_data {
        out.push("--remove-user-data".into());
    }
    if auto_start {
        out.push("--auto-start".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_parse_silent_install() {
        let raw: Vec<String> = [
            "--silent",
            "--scope",
            "user",
            "--dir",
            r"C:\Temp\RaRustTest",
            "--no-shortcuts",
            "--lang",
            "de",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let parsed = SetupArgs::parse(&raw, Some(Path::new("RaRust-Setup-x64.exe")));
        assert_eq!(parsed.action, SetupAction::InstallSilent);
        assert_eq!(parsed.scope, Some(InstallScope::CurrentUser));
        assert_eq!(parsed.dest_dir, Some(PathBuf::from(r"C:\Temp\RaRustTest")));
        assert_eq!(parsed.start_menu_shortcut, Some(false));
        assert_eq!(parsed.desktop_shortcut, Some(false));
        assert_eq!(parsed.lang, Some(Language::German));
    }

    #[test]
    fn test_cli_uninstaller_default_action() {
        let parsed = SetupArgs::parse(&[], Some(Path::new(r"C:\Programs\RaRust\Uninstall.exe")));
        assert_eq!(parsed.action, SetupAction::UninstallGui);
        let parsed_silent = SetupArgs::parse(
            &["--silent".into()],
            Some(Path::new(r"C:\Programs\RaRust\Uninstall.exe")),
        );
        assert_eq!(parsed_silent.action, SetupAction::UninstallSilent);
    }

    #[test]
    fn test_relaunch_args_roundtrip() {
        let args = build_relaunch_args(
            false,
            InstallScope::AllUsers,
            Path::new(r"C:\Program Files\RaRust"),
            Language::French,
            ThemeChoice::Dark,
            1,
            &["rar".into(), "zip".into(), "7z".into()],
            true,
            true,
            true,
            true,
            false,
            true,
            false,
            true,
            true,
            true,
        );
        let parsed = SetupArgs::parse(&args, Some(Path::new("RaRust-Setup.exe")));
        assert_eq!(parsed.action, SetupAction::InstallGui);
        assert_eq!(parsed.scope, Some(InstallScope::AllUsers));
        assert_eq!(parsed.dest_dir, Some(PathBuf::from(r"C:\Program Files\RaRust")));
        assert_eq!(parsed.lang, Some(Language::French));
        assert_eq!(parsed.theme, Some(ThemeChoice::Dark));
        assert_eq!(parsed.step, Some(1));
        assert_eq!(parsed.extensions, Some(vec!["rar".into(), "zip".into(), "7z".into()]));
        assert_eq!(parsed.integrate_shell, Some(true));
        assert_eq!(parsed.desktop_shortcut, Some(false));
        assert!(parsed.auto_start);
    }
}
