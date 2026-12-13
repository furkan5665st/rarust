use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};

use crate::archive::{
    ExtractOptions, NoopProgress, OperationControl, OverwriteMode, PathMode,
};
use crate::config::{AppConfig, ContextMenuItemsConfig, app_data_dir};
use crate::formats_io::extract_archive;
use crate::security::sanitize_extract_path;

#[cfg(windows)]
#[path = "shell_win.rs"]
mod shell_win;

#[cfg(unix)]
#[path = "shell_linux.rs"]
mod shell_linux;

pub const DEFAULT_ARCHIVE_EXTENSIONS: &[&str] = &[
    "rar", "zip", "7z", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "cab",
    "lzh", "arj", "iso", "lz", "uue",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InstallScope {
    #[default]
    CurrentUser,
    AllUsers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InstallMode {
    #[default]
    Portable,
    InstalledUser,
    InstalledMachine,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ShellIntegrationPrefs {
    pub preferred_scope: InstallScope,
    pub elevation_prompt_dismissed: bool,
    pub system_wide_requested: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardEffect {
    Copy,
    Move,
}

#[derive(Debug, Clone)]
pub struct ContextMenuLabels {
    pub root_menu: String,
    pub open_with_rarust: String,
    pub extract_files: String,
    pub extract_here: String,
    pub extract_to_folder: String,
    pub extract_to_named_template: String,
    pub test_archive: String,
    pub convert_archive: String,
    pub add_to_archive: String,
    pub add_to_rar: String,
    pub add_to_zip: String,
    pub add_to_named_template: String,
}

impl Default for ContextMenuLabels {
    fn default() -> Self {
        Self {
            root_menu: "RaRust".into(),
            open_with_rarust: "Open with RaRust".into(),
            extract_files: "Extract files...".into(),
            extract_here: "Extract Here".into(),
            extract_to_folder: "Extract to subfolder\\".into(),
            extract_to_named_template: "Extract to \"{name}\\\"".into(),
            test_archive: "Test archive".into(),
            convert_archive: "Convert archive...".into(),
            add_to_archive: "Add to archive...".into(),
            add_to_rar: "Add to .rar".into(),
            add_to_zip: "Add to .zip".into(),
            add_to_named_template: "Add to \"{name}.rar\"".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct IntegrationOptions {
    pub scope: InstallScope,
    pub exe_path: PathBuf,
    pub icon_path: Option<PathBuf>,
    pub shell_ext_dll: Option<PathBuf>,
    pub extensions: Vec<String>,
    pub integrate_into_shell: bool,
    pub cascaded_context_menus: bool,
    pub icons_in_context_menus: bool,
    pub legacy_context_menus: bool,
    pub context_items: ContextMenuItemsConfig,
    pub labels: ContextMenuLabels,
    pub register_default_app: bool,
    pub set_as_default_mime: bool,
}

impl IntegrationOptions {
    pub fn from_app_config(
        cfg: &AppConfig,
        scope: InstallScope,
        exe_path: PathBuf,
        labels: ContextMenuLabels,
    ) -> Self {
        Self {
            scope,
            exe_path,
            icon_path: None,
            shell_ext_dll: None,
            extensions: normalized_extensions(cfg),
            integrate_into_shell: cfg.integrate_into_shell,
            cascaded_context_menus: cfg.cascaded_context_menus,
            icons_in_context_menus: cfg.icons_in_context_menus,
            legacy_context_menus: cfg.legacy_context_menus,
            context_items: cfg.context_items.clone(),
            labels,
            register_default_app: true,
            set_as_default_mime: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct IntegrationStatus {
    pub install_mode: InstallMode,
    pub is_elevated: bool,
    pub user_registered: bool,
    pub machine_registered: bool,
    pub context_menu_registered: bool,
    pub default_app_registered: bool,
    pub registered_exe: Option<PathBuf>,
    pub icon_path: Option<PathBuf>,
    pub shell_ext_registered: bool,
}

pub fn normalized_extensions(cfg: &AppConfig) -> Vec<String> {
    let mut out = Vec::new();
    for ext in &cfg.associated_extensions {
        let cleaned = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if !cleaned.is_empty() && !out.contains(&cleaned) {
            out.push(cleaned);
        }
    }
    for custom in cfg
        .user_defined_extensions
        .split(|c| c == ';' || c == ',' || c == ' ')
    {
        let cleaned = custom.trim().trim_start_matches('.').to_ascii_lowercase();
        if !cleaned.is_empty() && !out.contains(&cleaned) {
            out.push(cleaned);
        }
    }
    out
}

pub fn archive_extract_folder_name(archive_path: &Path) -> String {
    let raw = archive_path.to_string_lossy();
    let file_name = raw
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or("extracted");
    let lower = file_name.to_ascii_lowercase();
    for compound in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tar.lz"] {
        if lower.ends_with(compound) && file_name.len() > compound.len() {
            let trimmed = &file_name[..file_name.len() - compound.len()];
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    if lower.ends_with(".rar") {
        let without_rar = &file_name[..file_name.len() - 4];
        let low_no_rar = without_rar.to_ascii_lowercase();
        if let Some(pos) = low_no_rar.rfind(".part") {
            let suffix = &low_no_rar[pos + 5..];
            if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) && pos > 0 {
                return without_rar[..pos].to_string();
            }
        }
    }
    Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("extracted")
        .to_string()
}

fn paths_collide(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        let na = a
            .to_string_lossy()
            .replace('/', "\\")
            .trim_start_matches("\\\\?\\")
            .to_ascii_lowercase();
        let nb = b
            .to_string_lossy()
            .replace('/', "\\")
            .trim_start_matches("\\\\?\\")
            .to_ascii_lowercase();
        na == nb
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub fn quick_archive_output_path(targets: &[PathBuf], ext: &str) -> PathBuf {
    let clean_ext = ext.trim_start_matches('.');
    let Some(first) = targets.first() else {
        return PathBuf::from(format!("archive.{clean_ext}"));
    };
    let parent = first
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = if targets.len() == 1 {
        if first.is_dir() {
            first
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("archive")
                .to_string()
        } else {
            first
                .file_stem()
                .or_else(|| first.file_name())
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("archive")
                .to_string()
        }
    } else {
        parent
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                first
                    .file_stem()
                    .or_else(|| first.file_name())
                    .and_then(|s| s.to_str())
            })
            .unwrap_or("archive")
            .to_string()
    };
    let mut candidate = parent.join(format!("{stem}.{clean_ext}"));
    let mut suffix = 2u32;
    while targets.iter().any(|t| paths_collide(&candidate, t)) {
        candidate = parent.join(format!("{stem}_{suffix}.{clean_ext}"));
        suffix += 1;
    }
    candidate
}

pub fn quick_rar_output_path(targets: &[PathBuf]) -> PathBuf {
    quick_archive_output_path(targets, "rar")
}

pub fn quick_zip_output_path(targets: &[PathBuf]) -> PathBuf {
    quick_archive_output_path(targets, "zip")
}

pub fn shell_prefs_path() -> PathBuf {
    app_data_dir().join("shell_prefs.json")
}

pub fn load_shell_prefs() -> ShellIntegrationPrefs {
    let path = shell_prefs_path();
    if let Ok(txt) = std::fs::read_to_string(&path) {
        if let Ok(prefs) = serde_json::from_str::<ShellIntegrationPrefs>(&txt) {
            return prefs;
        }
    }
    ShellIntegrationPrefs::default()
}

pub fn save_shell_prefs(prefs: &ShellIntegrationPrefs) -> anyhow::Result<()> {
    let path = shell_prefs_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(prefs)?;
    std::fs::write(path, json)?;
    Ok(())
}

fn resolve_exe_path(exe_path: Option<&Path>) -> PathBuf {
    exe_path
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("RaRust"))
}

pub fn detect_install_mode(exe_path: Option<&Path>) -> InstallMode {
    let exe = resolve_exe_path(exe_path);
    #[cfg(windows)]
    {
        shell_win::detect_install_mode(&exe)
    }
    #[cfg(unix)]
    {
        shell_linux::detect_install_mode(&exe)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = exe;
        InstallMode::Portable
    }
}

pub fn is_portable(exe_path: Option<&Path>) -> bool {
    detect_install_mode(exe_path) == InstallMode::Portable
}

pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        shell_win::is_elevated()
    }
    #[cfg(unix)]
    {
        shell_linux::is_elevated()
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

pub fn path_requires_elevation(path: &Path) -> bool {
    #[cfg(windows)]
    {
        shell_win::path_requires_elevation(path)
    }
    #[cfg(unix)]
    {
        shell_linux::path_requires_elevation(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        false
    }
}

pub fn needs_elevation_for_options(opts: &IntegrationOptions) -> bool {
    #[cfg(windows)]
    {
        shell_win::needs_elevation_for_options(opts)
    }
    #[cfg(unix)]
    {
        shell_linux::needs_elevation_for_options(opts)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = opts;
        false
    }
}

pub fn needs_elevation_for_integration(scope: InstallScope, cfg: &AppConfig) -> bool {
    let exe = resolve_exe_path(None);
    let opts = IntegrationOptions::from_app_config(cfg, scope, exe, ContextMenuLabels::default());
    needs_elevation_for_options(&opts)
}

pub fn should_prompt_startup_elevation(cfg: &AppConfig, exe_path: Option<&Path>) -> bool {
    if is_elevated() {
        return false;
    }
    let prefs = load_shell_prefs();
    if prefs.elevation_prompt_dismissed {
        return false;
    }
    let wants_system = prefs.system_wide_requested || prefs.preferred_scope == InstallScope::AllUsers;
    if !wants_system || !cfg.integrate_into_shell {
        return false;
    }
    let exe = resolve_exe_path(exe_path);
    let status = query_integration_status(Some(&exe));
    if status.machine_registered {
        return false;
    }
    let opts = IntegrationOptions::from_app_config(
        cfg,
        InstallScope::AllUsers,
        exe,
        ContextMenuLabels::default(),
    );
    needs_elevation_for_options(&opts)
}

pub fn query_integration_status(exe_path: Option<&Path>) -> IntegrationStatus {
    let exe = resolve_exe_path(exe_path);
    #[cfg(windows)]
    {
        shell_win::query_integration_status(&exe)
    }
    #[cfg(unix)]
    {
        shell_linux::query_integration_status(&exe)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = exe;
        IntegrationStatus::default()
    }
}

pub fn apply_integration(opts: &IntegrationOptions) -> anyhow::Result<Vec<String>> {
    #[cfg(windows)]
    {
        shell_win::apply_integration(opts)
    }
    #[cfg(unix)]
    {
        shell_linux::apply_integration(opts)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = opts;
        Ok(Vec::new())
    }
}

pub fn remove_integration(
    scope: InstallScope,
    exe_path: Option<&Path>,
) -> anyhow::Result<Vec<String>> {
    #[cfg(windows)]
    {
        shell_win::remove_integration(scope, exe_path)
    }
    #[cfg(unix)]
    {
        shell_linux::remove_integration(scope, exe_path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (scope, exe_path);
        Ok(Vec::new())
    }
}

pub fn apply_windows_integration(cfg: &AppConfig) -> anyhow::Result<Vec<String>> {
    let exe = resolve_exe_path(None);
    let prefs = load_shell_prefs();
    let scope = if prefs.preferred_scope == InstallScope::AllUsers && is_elevated() {
        InstallScope::AllUsers
    } else {
        InstallScope::CurrentUser
    };
    let opts = IntegrationOptions::from_app_config(cfg, scope, exe, ContextMenuLabels::default());
    apply_integration(&opts)
}

pub fn open_default_apps_settings() -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        shell_win::open_default_apps_settings()
    }
    #[cfg(unix)]
    {
        shell_linux::open_default_apps_settings()
    }
    #[cfg(not(any(windows, unix)))]
    {
        Ok(())
    }
}

pub fn relaunch_elevated_for_integration(
    exe_path: &Path,
    args: &[String],
) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        shell_win::relaunch_elevated(exe_path, args)
    }
    #[cfg(unix)]
    {
        shell_linux::relaunch_elevated(exe_path, args)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (exe_path, args);
        anyhow::bail!("Elevation not supported on this platform")
    }
}

pub fn create_desktop_shortcut_for(
    exe_path: &Path,
    icon_path: Option<&Path>,
    scope: InstallScope,
) -> anyhow::Result<PathBuf> {
    #[cfg(windows)]
    {
        shell_win::create_desktop_shortcut_for(exe_path, icon_path, scope)
    }
    #[cfg(unix)]
    {
        shell_linux::create_desktop_shortcut_for(exe_path, icon_path, scope)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (exe_path, icon_path, scope);
        anyhow::bail!("Desktop shortcuts not supported on this platform")
    }
}

pub fn create_start_menu_shortcut_for(
    exe_path: &Path,
    icon_path: Option<&Path>,
    scope: InstallScope,
) -> anyhow::Result<PathBuf> {
    #[cfg(windows)]
    {
        shell_win::create_start_menu_shortcut_for(exe_path, icon_path, scope)
    }
    #[cfg(unix)]
    {
        shell_linux::create_start_menu_shortcut_for(exe_path, icon_path, scope)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (exe_path, icon_path, scope);
        anyhow::bail!("Start menu shortcuts not supported on this platform")
    }
}

pub fn remove_shortcuts(scope: InstallScope) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        shell_win::remove_shortcuts(scope)
    }
    #[cfg(unix)]
    {
        shell_linux::remove_shortcuts(scope)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = scope;
        Ok(())
    }
}

pub fn create_desktop_shortcut() -> anyhow::Result<PathBuf> {
    let exe = resolve_exe_path(None);
    create_desktop_shortcut_for(&exe, None, InstallScope::CurrentUser)
}

pub fn create_start_menu_shortcut() -> anyhow::Result<PathBuf> {
    let exe = resolve_exe_path(None);
    create_start_menu_shortcut_for(&exe, None, InstallScope::CurrentUser)
}

pub fn open_folder_in_file_manager(path: &Path) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        shell_win::open_folder_in_file_manager(path)
    }
    #[cfg(unix)]
    {
        shell_linux::open_folder_in_file_manager(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn print_file_native(path: &Path) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        shell_win::print_file_native(path)
    }
    #[cfg(unix)]
    {
        shell_linux::print_file_native(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn list_root_drives() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        shell_win::list_root_drives()
    }
    #[cfg(unix)]
    {
        shell_linux::list_root_drives()
    }
    #[cfg(not(any(windows, unix)))]
    {
        vec![PathBuf::from("/")]
    }
}

pub fn set_clipboard_files(paths: &[PathBuf], effect: ClipboardEffect) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        shell_win::set_clipboard_files(paths, effect)
    }
    #[cfg(unix)]
    {
        shell_linux::set_clipboard_files(paths, effect)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (paths, effect);
        anyhow::bail!("Clipboard file transfer is not supported on this platform")
    }
}

pub fn get_clipboard_files() -> anyhow::Result<Option<(Vec<PathBuf>, ClipboardEffect)>> {
    #[cfg(windows)]
    {
        shell_win::get_clipboard_files()
    }
    #[cfg(unix)]
    {
        shell_linux::get_clipboard_files()
    }
    #[cfg(not(any(windows, unix)))]
    {
        Ok(None)
    }
}

static CLIP_STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn allocate_clipboard_staging_dir() -> anyhow::Result<PathBuf> {
    let root = std::env::temp_dir().join("rarust_clip");
    std::fs::create_dir_all(&root)?;
    if let Ok(rd) = std::fs::read_dir(&root) {
        let cutoff = std::time::Duration::from_secs(12 * 3600);
        for ent in rd.filter_map(|r| r.ok()) {
            let p = ent.path();
            if let Ok(md) = ent.metadata() {
                if let Ok(mod_t) = md.modified() {
                    if mod_t.elapsed().is_ok_and(|el| el > cutoff) {
                        if p.is_dir() {
                            let _ = std::fs::remove_dir_all(&p);
                        } else {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
        }
    }
    let seq = CLIP_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = root.join(format!("{}_{}_{}", std::process::id(), ts, seq));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn stage_archive_entries_for_clipboard(
    archive_path: &Path,
    selected_members: &[String],
    password: Option<&str>,
    prohibited_masks: &str,
    allow_incompatible_names: bool,
) -> anyhow::Result<Vec<PathBuf>> {
    if selected_members.is_empty() {
        anyhow::bail!("No archive entries selected");
    }
    let staging_dir = allocate_clipboard_staging_dir()?;
    let opts = ExtractOptions {
        dest_dir: staging_dir.clone(),
        overwrite_mode: OverwriteMode::OverwriteAll,
        path_mode: PathMode::Relative,
        remove_redundant_folders: false,
        password: password.map(str::to_string),
        prohibited_masks: prohibited_masks.to_string(),
        allow_incompatible_names,
        selected_only: selected_members.to_vec(),
        ..Default::default()
    };
    let ctrl = OperationControl::new();
    let sink = NoopProgress;
    extract_archive(archive_path, &opts, &ctrl, &sink)?;

    let mut staged: Vec<PathBuf> = Vec::new();
    for member in selected_members {
        let norm = member.replace('\\', "/");
        let clean_member = norm.trim_matches('/');
        if clean_member.is_empty() {
            continue;
        }
        if let Some(rel) = sanitize_extract_path(clean_member, allow_incompatible_names) {
            let candidate = staging_dir.join(rel);
            if candidate.exists() && !staged.iter().any(|p| paths_collide(p, &candidate)) {
                staged.push(candidate);
            }
        }
    }
    if staged.is_empty() {
        if let Ok(rd) = std::fs::read_dir(&staging_dir) {
            for ent in rd.filter_map(|r| r.ok()) {
                staged.push(ent.path());
            }
        }
    }
    if staged.is_empty() {
        anyhow::bail!("No entries were extracted to clipboard staging");
    }
    Ok(staged)
}

fn non_colliding_dest_path(dest_dir: &Path, name: &std::ffi::OsStr, is_dir: bool) -> PathBuf {
    let initial = dest_dir.join(name);
    if !initial.exists() {
        return initial;
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("item");
    let ext = p.extension().and_then(|s| s.to_str());
    for i in 1..10_000u32 {
        let suffix = if i == 1 {
            " - Copy".to_string()
        } else {
            format!(" - Copy ({i})")
        };
        let fname = match ext {
            Some(ex) if !is_dir => format!("{stem}{suffix}.{ex}"),
            _ => format!("{}{suffix}", p.to_string_lossy()),
        };
        let candidate = dest_dir.join(fname);
        if !candidate.exists() {
            return candidate;
        }
    }
    initial
}

pub fn copy_dir_recursive(src: &Path, dst: &Path) -> anyhow::Result<usize> {
    std::fs::create_dir_all(dst)?;
    let mut count = 0usize;
    for ent in std::fs::read_dir(src)? {
        let ent = ent?;
        let p = ent.path();
        let target = dst.join(ent.file_name());
        if p.is_dir() {
            count += copy_dir_recursive(&p, &target)?;
        } else {
            std::fs::copy(&p, &target)?;
            count += 1;
        }
    }
    Ok(count.max(1))
}

pub fn copy_or_move_paths(
    sources: &[PathBuf],
    dest_dir: &Path,
    effect: ClipboardEffect,
) -> anyhow::Result<usize> {
    std::fs::create_dir_all(dest_dir)?;
    let norm_dest = std::fs::canonicalize(dest_dir).unwrap_or_else(|_| dest_dir.to_path_buf());
    let mut total = 0usize;
    for src in sources {
        if !src.exists() {
            continue;
        }
        let norm_src = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
        if src.is_dir() && (norm_dest == norm_src || norm_dest.starts_with(&norm_src)) {
            anyhow::bail!("Cannot paste folder {} into itself", src.display());
        }
        let Some(fname) = src.file_name() else {
            continue;
        };
        if effect == ClipboardEffect::Move {
            if let Some(src_par) = norm_src.parent() {
                if paths_collide(src_par, &norm_dest) {
                    continue;
                }
            }
        }
        let dst = non_colliding_dest_path(dest_dir, fname, src.is_dir());
        match effect {
            ClipboardEffect::Copy => {
                if src.is_dir() {
                    copy_dir_recursive(src, &dst)?;
                } else {
                    std::fs::copy(src, &dst)?;
                }
                total += 1;
            }
            ClipboardEffect::Move => {
                if std::fs::rename(src, &dst).is_err() {
                    if src.is_dir() {
                        copy_dir_recursive(src, &dst)?;
                        std::fs::remove_dir_all(src)?;
                    } else {
                        std::fs::copy(src, &dst)?;
                        std::fs::remove_file(src)?;
                    }
                }
                total += 1;
            }
        }
    }
    Ok(total)
}

const EMBEDDED_RARUST_ICO: &[u8] = include_bytes!("../../../assets/rarust.ico");
const EMBEDDED_RARUST_PNG_64: &[u8] = include_bytes!("../../../assets/icon-64.png");
const EMBEDDED_RARUST_PNG_128: &[u8] = include_bytes!("../../../assets/icon-128.png");
const EMBEDDED_RARUST_PNG_256: &[u8] = include_bytes!("../../../assets/icon-256.png");

fn extract_ico_png_frame(size: u32) -> Option<&'static [u8]> {
    if EMBEDDED_RARUST_ICO.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([EMBEDDED_RARUST_ICO[4], EMBEDDED_RARUST_ICO[5]]) as usize;
    for i in 0..count {
        let off = 6 + i * 16;
        if off + 16 > EMBEDDED_RARUST_ICO.len() {
            break;
        }
        let w = if EMBEDDED_RARUST_ICO[off] == 0 {
            256
        } else {
            EMBEDDED_RARUST_ICO[off] as u32
        };
        let h = if EMBEDDED_RARUST_ICO[off + 1] == 0 {
            256
        } else {
            EMBEDDED_RARUST_ICO[off + 1] as u32
        };
        let data_len = u32::from_le_bytes([
            EMBEDDED_RARUST_ICO[off + 8],
            EMBEDDED_RARUST_ICO[off + 9],
            EMBEDDED_RARUST_ICO[off + 10],
            EMBEDDED_RARUST_ICO[off + 11],
        ]) as usize;
        let data_off = u32::from_le_bytes([
            EMBEDDED_RARUST_ICO[off + 12],
            EMBEDDED_RARUST_ICO[off + 13],
            EMBEDDED_RARUST_ICO[off + 14],
            EMBEDDED_RARUST_ICO[off + 15],
        ]) as usize;
        if w == size && h == size && data_off + data_len <= EMBEDDED_RARUST_ICO.len() {
            let slice = &EMBEDDED_RARUST_ICO[data_off..data_off + data_len];
            if slice.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
                return Some(slice);
            }
        }
    }
    None
}

fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn decode_rgba_png(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if png.len() < 33 || &png[..8] != &[137, 80, 78, 71, 13, 10, 26, 10] {
        return None;
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut idat = Vec::new();
    while pos + 12 <= png.len() {
        let len = u32::from_be_bytes([png[pos], png[pos + 1], png[pos + 2], png[pos + 3]]) as usize;
        let tag = &png[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > png.len() {
            return None;
        }
        let chunk = &png[data_start..data_end];
        if tag == b"IHDR" && chunk.len() == 13 {
            width = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            height = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            if chunk[8] != 8 || chunk[9] != 6 || chunk[12] != 0 {
                return None;
            }
        } else if tag == b"IDAT" {
            idat.extend_from_slice(chunk);
        } else if tag == b"IEND" {
            break;
        }
        pos = data_end + 4;
    }
    if width == 0 || height == 0 || idat.is_empty() {
        return None;
    }
    let stride = (width as usize) * 4;
    let mut dec = ZlibDecoder::new(idat.as_slice());
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw).ok()?;
    if raw.len() != (stride + 1) * (height as usize) {
        return None;
    }
    let mut rgba = vec![0u8; stride * (height as usize)];
    for y in 0..height as usize {
        let row_in = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let filter = row_in[0];
        let scan = &row_in[1..];
        let cur_start = y * stride;
        for i in 0..stride {
            let x = scan[i];
            let a = if i >= 4 { rgba[cur_start + i - 4] } else { 0 };
            let b = if y > 0 { rgba[(y - 1) * stride + i] } else { 0 };
            let c = if y > 0 && i >= 4 {
                rgba[(y - 1) * stride + i - 4]
            } else {
                0
            };
            rgba[cur_start + i] = match filter {
                0 => x,
                1 => x.wrapping_add(a),
                2 => x.wrapping_add(b),
                3 => x.wrapping_add(((a as u16 + b as u16) >> 1) as u8),
                4 => x.wrapping_add(paeth_predictor(a, b, c)),
                _ => return None,
            };
        }
    }
    Some((width, height, rgba))
}

fn resize_rgba_premul(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for dy in 0..dh {
        let sy_f = ((dy as f32 + 0.5) * sh as f32 / dh as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy_f.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy_f - y0 as f32;
        for dx in 0..dw {
            let sx_f =
                ((dx as f32 + 0.5) * sw as f32 / dw as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx_f.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx_f - x0 as f32;

            let weights = [
                (x0, y0, (1.0 - fx) * (1.0 - fy)),
                (x1, y0, fx * (1.0 - fy)),
                (x0, y1, (1.0 - fx) * fy),
                (x1, y1, fx * fy),
            ];
            let mut pr = 0.0f32;
            let mut pg = 0.0f32;
            let mut pb = 0.0f32;
            let mut pa = 0.0f32;
            for (sx, sy, w) in weights {
                let idx = ((sy * sw + sx) * 4) as usize;
                let a = src[idx + 3] as f32 / 255.0;
                pr += (src[idx] as f32) * a * w;
                pg += (src[idx + 1] as f32) * a * w;
                pb += (src[idx + 2] as f32) * a * w;
                pa += a * w;
            }
            let out_idx = ((dy * dw + dx) * 4) as usize;
            if pa > 1e-4 {
                out[out_idx] = (pr / pa).clamp(0.0, 255.0).round() as u8;
                out[out_idx + 1] = (pg / pa).clamp(0.0, 255.0).round() as u8;
                out[out_idx + 2] = (pb / pa).clamp(0.0, 255.0).round() as u8;
                out[out_idx + 3] = (pa * 255.0).clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    out
}

pub fn render_rarust_icon_rgba(size: u32) -> Vec<u8> {
    let s = size.max(16);
    let exact_png = match s {
        64 => Some(EMBEDDED_RARUST_PNG_64),
        128 => Some(EMBEDDED_RARUST_PNG_128),
        256 => Some(EMBEDDED_RARUST_PNG_256),
        _ => extract_ico_png_frame(s),
    };
    if let Some(bytes) = exact_png {
        if let Some((w, h, rgba)) = decode_rgba_png(bytes) {
            if w == s && h == s {
                return rgba;
            }
        }
    }
    if let Some((w, h, rgba)) = decode_rgba_png(EMBEDDED_RARUST_PNG_256) {
        return resize_rgba_premul(&rgba, w, h, s, s);
    }
    vec![0u8; (s * s * 4) as usize]
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(tag);
    crc_input.extend_from_slice(data);
    let crc = crc32fast::hash(&crc_input);
    out.extend_from_slice(&crc.to_be_bytes());
}

pub fn encode_rarust_icon_png(size: u32) -> Vec<u8> {
    let s = size.max(16);
    match s {
        64 => return EMBEDDED_RARUST_PNG_64.to_vec(),
        128 => return EMBEDDED_RARUST_PNG_128.to_vec(),
        256 => return EMBEDDED_RARUST_PNG_256.to_vec(),
        _ => {
            if let Some(frame) = extract_ico_png_frame(s) {
                return frame.to_vec();
            }
        }
    }
    let rgba = render_rarust_icon_rgba(s);
    let mut raw_rows = Vec::with_capacity(((s * 4 + 1) * s) as usize);
    let stride = (s * 4) as usize;
    for y in 0..s as usize {
        raw_rows.push(0u8);
        raw_rows.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    let _ = enc.write_all(&raw_rows);
    let compressed = enc.finish().unwrap_or_default();

    let mut png = Vec::with_capacity(compressed.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&s.to_be_bytes());
    ihdr.extend_from_slice(&s.to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &compressed);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

pub fn encode_rarust_icon_ico() -> Vec<u8> {
    EMBEDDED_RARUST_ICO.to_vec()
}

pub fn write_rarust_ico(path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, encode_rarust_icon_ico())?;
    Ok(())
}

pub fn write_rarust_png(path: &Path, size: u32) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, encode_rarust_icon_png(size))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_folder_name_handles_compound_and_multipart() {
        assert_eq!(
            archive_extract_folder_name(Path::new("C:\\tmp\\report.tar.gz")),
            "report"
        );
        assert_eq!(
            archive_extract_folder_name(Path::new("/tmp/backup.tar.xz")),
            "backup"
        );
        assert_eq!(
            archive_extract_folder_name(Path::new("C:\\tmp\\movie.part01.rar")),
            "movie"
        );
        assert_eq!(
            archive_extract_folder_name(Path::new("C:\\tmp\\photos.zip")),
            "photos"
        );
    }

    #[test]
    fn quick_rar_and_zip_output_path_single_and_multi() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("notes.txt");
        std::fs::write(&file, b"hello").unwrap();
        assert_eq!(
            quick_rar_output_path(&[file.clone()]),
            tmp.path().join("notes.rar")
        );
        assert_eq!(
            quick_zip_output_path(&[file.clone()]),
            tmp.path().join("notes.zip")
        );

        let sub = tmp.path().join("project");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(
            quick_rar_output_path(&[sub.clone()]),
            tmp.path().join("project.rar")
        );
        assert_eq!(
            quick_zip_output_path(&[sub]),
            tmp.path().join("project.zip")
        );

        let file2 = tmp.path().join("other.txt");
        std::fs::write(&file2, b"world").unwrap();
        let multi = quick_rar_output_path(&[file, file2]);
        assert_eq!(multi.parent().unwrap(), tmp.path());
        assert_eq!(multi.extension().and_then(|s| s.to_str()), Some("rar"));

        let existing_rar = tmp.path().join("foo.rar");
        std::fs::write(&existing_rar, b"rar").unwrap();
        assert_eq!(
            quick_rar_output_path(&[existing_rar]),
            tmp.path().join("foo_2.rar")
        );

        let existing_zip = tmp.path().join("foo.zip");
        std::fs::write(&existing_zip, b"zip").unwrap();
        assert_eq!(
            quick_zip_output_path(&[existing_zip]),
            tmp.path().join("foo_2.zip")
        );
    }

    #[test]
    fn archive_copy_staging_and_disk_paste_helpers_work() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        let sub_dir = src_dir.join("docs").join("sub");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::write(src_dir.join("docs").join("readme.txt"), b"readme data").unwrap();
        std::fs::write(sub_dir.join("deep.txt"), b"deep data").unwrap();

        let zip_path = tmp.path().join("bundle.zip");
        let create_opts = crate::archive::CreateOptions {
            format: crate::format::ArchiveFormat::Zip,
            path_mode: PathMode::Relative,
            ..Default::default()
        };
        crate::formats_io::create_or_update_archive(
            &zip_path,
            &[src_dir.join("docs")],
            Some(&src_dir),
            &create_opts,
            &OperationControl::new(),
            &NoopProgress,
        )
        .unwrap();

        let staged = stage_archive_entries_for_clipboard(
            &zip_path,
            &["docs/sub".to_string(), "docs/readme.txt".to_string()],
            None,
            "",
            false,
        )
        .unwrap();
        assert_eq!(staged.len(), 2);
        assert!(staged.iter().any(|p| p.ends_with("sub") && p.is_dir()));
        assert!(staged.iter().any(|p| p.ends_with("readme.txt") && p.is_file()));

        let paste_dir = tmp.path().join("dest");
        let copied = copy_or_move_paths(&staged, &paste_dir, ClipboardEffect::Copy).unwrap();
        assert_eq!(copied, 2);
        assert_eq!(
            std::fs::read(paste_dir.join("readme.txt")).unwrap(),
            b"readme data"
        );
        assert_eq!(
            std::fs::read(paste_dir.join("sub").join("deep.txt")).unwrap(),
            b"deep data"
        );

        let same_dir_copy =
            copy_or_move_paths(&[paste_dir.join("readme.txt")], &paste_dir, ClipboardEffect::Copy)
                .unwrap();
        assert_eq!(same_dir_copy, 1);
        assert!(paste_dir.join("readme - Copy.txt").is_file());

        let move_dir = tmp.path().join("moved");
        let moved =
            copy_or_move_paths(&[paste_dir.join("sub")], &move_dir, ClipboardEffect::Move).unwrap();
        assert_eq!(moved, 1);
        assert!(!paste_dir.join("sub").exists());
        assert!(move_dir.join("sub").join("deep.txt").is_file());

        if let Some(staging_root) = staged.first().and_then(|p| p.parent()).and_then(|p| p.parent())
        {
            if staging_root.file_name().and_then(|s| s.to_str()) == Some("docs") {
                if let Some(alloc_dir) = staging_root.parent() {
                    let _ = std::fs::remove_dir_all(alloc_dir);
                }
            }
        }
    }

    #[test]
    fn icon_encoders_produce_valid_png_and_ico_headers() {
        for sz in [16u32, 24, 32, 48, 64, 96, 128, 256] {
            let png = encode_rarust_icon_png(sz);
            assert!(png.len() > 64);
            assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
            assert_eq!(&png[12..16], b"IHDR");
            let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
            let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
            assert_eq!((w, h), (sz, sz));
        }

        let rgba = render_rarust_icon_rgba(64);
        assert_eq!(rgba.len(), 64 * 64 * 4);
        assert!(rgba.chunks_exact(4).any(|p| p[3] == 255));

        let ico = encode_rarust_icon_ico();
        assert!(ico.len() > 100);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 7, 0]);
        for i in 0..7usize {
            let off = 6 + i * 16;
            let len = u32::from_le_bytes([ico[off + 8], ico[off + 9], ico[off + 10], ico[off + 11]]) as usize;
            let data_off = u32::from_le_bytes([ico[off + 12], ico[off + 13], ico[off + 14], ico[off + 15]]) as usize;
            assert!(len > 100);
            assert!(data_off + len <= ico.len());
            assert_eq!(&ico[data_off..data_off + 8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        }
    }
}
