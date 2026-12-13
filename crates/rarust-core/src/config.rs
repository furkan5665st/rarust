use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::security::MotwMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    Auto,
    English,
    Arabic,
    Armenian,
    Azerbaijani,
    Belarusian,
    Bulgarian,
    Catalan,
    ChineseSimplified,
    ChineseTraditional,
    Croatian,
    Czech,
    Danish,
    Dutch,
    Estonian,
    Euskera,
    Finnish,
    French,
    Galician,
    Georgian,
    German,
    Greek,
    Hebrew,
    Hungarian,
    Indonesian,
    Italian,
    Japanese,
    Korean,
    Lithuanian,
    Mongolian,
    Norwegian,
    Persian,
    Polish,
    Portuguese,
    PortugueseBrazilian,
    Romanian,
    Russian,
    SerbianCyrillic,
    SerbianLatin,
    Slovak,
    Slovenian,
    Spanish,
    SpanishLatAm,
    Swedish,
    Thai,
    Turkish,
    Ukrainian,
    Uzbek,
    Vietnamese,
}

impl Language {
    pub const ALL: &'static [Language] = &[
        Language::Auto,
        Language::English,
        Language::Arabic,
        Language::Armenian,
        Language::Azerbaijani,
        Language::Belarusian,
        Language::Bulgarian,
        Language::Catalan,
        Language::ChineseSimplified,
        Language::ChineseTraditional,
        Language::Croatian,
        Language::Czech,
        Language::Danish,
        Language::Dutch,
        Language::Estonian,
        Language::Euskera,
        Language::Finnish,
        Language::French,
        Language::Galician,
        Language::Georgian,
        Language::German,
        Language::Greek,
        Language::Hebrew,
        Language::Hungarian,
        Language::Indonesian,
        Language::Italian,
        Language::Japanese,
        Language::Korean,
        Language::Lithuanian,
        Language::Mongolian,
        Language::Norwegian,
        Language::Persian,
        Language::Polish,
        Language::Portuguese,
        Language::PortugueseBrazilian,
        Language::Romanian,
        Language::Russian,
        Language::SerbianCyrillic,
        Language::SerbianLatin,
        Language::Slovak,
        Language::Slovenian,
        Language::Spanish,
        Language::SpanishLatAm,
        Language::Swedish,
        Language::Thai,
        Language::Turkish,
        Language::Ukrainian,
        Language::Uzbek,
        Language::Vietnamese,
    ];

    pub fn from_locale_tag(tag: &str) -> Self {
        let lower_raw = tag.trim().to_ascii_lowercase();
        let has_latin_mod = lower_raw.contains("@latin") || lower_raw.contains("@latn");
        let no_mod = lower_raw.split('@').next().unwrap_or(&lower_raw);
        let norm = no_mod
            .split('.')
            .next()
            .unwrap_or(no_mod)
            .trim()
            .replace('_', "-");
        if norm.is_empty() || norm == "c" || norm == "posix" {
            return Self::English;
        }
        if norm == "zh-tw" || norm == "zh-hk" || norm == "zh-mo" || norm.starts_with("zh-hant") {
            return Self::ChineseTraditional;
        }
        if norm.starts_with("zh") {
            return Self::ChineseSimplified;
        }
        if norm == "pt-br" || norm.starts_with("pt-br-") {
            return Self::PortugueseBrazilian;
        }
        if norm.starts_with("pt") {
            return Self::Portuguese;
        }
        if norm == "es-es" || norm.starts_with("es-es-") || norm == "es" {
            return Self::Spanish;
        }
        if norm.starts_with("es-") {
            return Self::SpanishLatAm;
        }
        if norm.starts_with("sr-latn") || (norm.starts_with("sr") && has_latin_mod) {
            return Self::SerbianLatin;
        }
        if norm.starts_with("sr") {
            return Self::SerbianCyrillic;
        }
        let primary = norm.split('-').next().unwrap_or("");
        match primary {
            "en" => Self::English,
            "ar" => Self::Arabic,
            "hy" => Self::Armenian,
            "az" => Self::Azerbaijani,
            "be" => Self::Belarusian,
            "bg" => Self::Bulgarian,
            "ca" => Self::Catalan,
            "hr" => Self::Croatian,
            "cs" => Self::Czech,
            "da" => Self::Danish,
            "nl" => Self::Dutch,
            "et" => Self::Estonian,
            "eu" => Self::Euskera,
            "fi" => Self::Finnish,
            "fr" => Self::French,
            "gl" => Self::Galician,
            "ka" => Self::Georgian,
            "de" => Self::German,
            "el" => Self::Greek,
            "he" | "iw" => Self::Hebrew,
            "hu" => Self::Hungarian,
            "id" | "in" => Self::Indonesian,
            "it" => Self::Italian,
            "ja" => Self::Japanese,
            "ko" => Self::Korean,
            "lt" => Self::Lithuanian,
            "mn" => Self::Mongolian,
            "nb" | "nn" | "no" => Self::Norwegian,
            "fa" => Self::Persian,
            "pl" => Self::Polish,
            "ro" => Self::Romanian,
            "ru" => Self::Russian,
            "sk" => Self::Slovak,
            "sl" => Self::Slovenian,
            "sv" => Self::Swedish,
            "th" => Self::Thai,
            "tr" => Self::Turkish,
            "uk" => Self::Ukrainian,
            "uz" => Self::Uzbek,
            "vi" => Self::Vietnamese,
            _ => Self::English,
        }
    }

    pub fn detect_system() -> Self {
        #[cfg(windows)]
        {
            let mut buf = [0u16; 85];
            let len = unsafe {
                windows_sys::Win32::Globalization::GetUserDefaultLocaleName(
                    buf.as_mut_ptr(),
                    buf.len() as i32,
                )
            };
            if len > 1 {
                let tag = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
                return Self::from_locale_tag(&tag);
            }
        }
        for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
            if let Ok(val) = std::env::var(var) {
                let first = if var == "LANGUAGE" {
                    val.split(':').next().unwrap_or("")
                } else {
                    val.as_str()
                };
                if !first.trim().is_empty() {
                    return Self::from_locale_tag(first);
                }
            }
        }
        Self::English
    }

    pub fn resolve(self) -> Self {
        match self {
            Self::Auto => Self::detect_system(),
            other => other,
        }
    }

    pub fn from_cli_code(s: &str) -> Option<Self> {
        let low = s.trim().to_ascii_lowercase();
        match low.as_str() {
            "auto" | "system" => Some(Self::Auto),
            "en" | "english" => Some(Self::English),
            "ar" | "arabic" => Some(Self::Arabic),
            "am" | "hy" | "armenian" => Some(Self::Armenian),
            "az" | "azerbaijani" => Some(Self::Azerbaijani),
            "be" | "by" | "belarusian" => Some(Self::Belarusian),
            "bg" | "bulgarian" => Some(Self::Bulgarian),
            "ca" | "catalan" => Some(Self::Catalan),
            "sc" | "zh-cn" | "zh-hans" | "chinese-simplified" => Some(Self::ChineseSimplified),
            "tc" | "zh-tw" | "zh-hk" | "zh-hant" | "chinese-traditional" => Some(Self::ChineseTraditional),
            "cro" | "hr" | "croatian" => Some(Self::Croatian),
            "cz" | "cs" | "czech" => Some(Self::Czech),
            "dk" | "da" | "danish" => Some(Self::Danish),
            "nl" | "dutch" => Some(Self::Dutch),
            "et" | "estonian" => Some(Self::Estonian),
            "eu" | "euskera" | "basque" => Some(Self::Euskera),
            "fi" | "finnish" => Some(Self::Finnish),
            "fr" | "french" => Some(Self::French),
            "gl" | "galician" => Some(Self::Galician),
            "ka" | "georgian" => Some(Self::Georgian),
            "d" | "de" | "german" => Some(Self::German),
            "el" | "greek" => Some(Self::Greek),
            "he" | "heb" | "hebrew" => Some(Self::Hebrew),
            "hu" | "hungarian" => Some(Self::Hungarian),
            "id" | "indonesian" => Some(Self::Indonesian),
            "it" | "italian" => Some(Self::Italian),
            "jp" | "ja" | "japanese" => Some(Self::Japanese),
            "kr" | "ko" | "korean" => Some(Self::Korean),
            "lt" | "lithuanian" => Some(Self::Lithuanian),
            "mn" | "mongolian" => Some(Self::Mongolian),
            "no" | "nb" | "nn" | "norwegian" => Some(Self::Norwegian),
            "fa" | "persian" => Some(Self::Persian),
            "pl" | "polish" => Some(Self::Polish),
            "pt" | "portuguese" => Some(Self::Portuguese),
            "br" | "pt-br" | "portuguese-brazilian" => Some(Self::PortugueseBrazilian),
            "ro" | "romanian" => Some(Self::Romanian),
            "ru" | "russian" => Some(Self::Russian),
            "srbcyr" | "sr" | "sr-cyrl" | "serbian-cyrillic" => Some(Self::SerbianCyrillic),
            "srblat" | "sr-latn" | "serbian-latin" => Some(Self::SerbianLatin),
            "sk" | "slovak" => Some(Self::Slovak),
            "slv" | "sl" | "slovenian" => Some(Self::Slovenian),
            "es" | "spanish" => Some(Self::Spanish),
            "esla" | "es-la" | "es-mx" | "spanish-latam" => Some(Self::SpanishLatAm),
            "sw" | "sv" | "swedish" => Some(Self::Swedish),
            "th" | "thai" => Some(Self::Thai),
            "tr" | "turkish" => Some(Self::Turkish),
            "uk" | "ukrainian" => Some(Self::Ukrainian),
            "uz" | "uzbek" => Some(Self::Uzbek),
            "vn" | "vi" | "vietnamese" => Some(Self::Vietnamese),
            _ => {
                if low.contains('-') || low.contains('_') {
                    Some(Self::from_locale_tag(&low))
                } else {
                    None
                }
            }
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "System Default (Auto)",
            Self::English => "English",
            Self::Arabic => "العربية (Arabic)",
            Self::Armenian => "Հայերեն (Armenian)",
            Self::Azerbaijani => "Azərbaycan (Azerbaijani)",
            Self::Belarusian => "Беларуская (Belarusian)",
            Self::Bulgarian => "Български (Bulgarian)",
            Self::Catalan => "Català (Catalan)",
            Self::ChineseSimplified => "简体中文 (Chinese Simplified)",
            Self::ChineseTraditional => "繁體中文 (Chinese Traditional)",
            Self::Croatian => "Hrvatski (Croatian)",
            Self::Czech => "Čeština (Czech)",
            Self::Danish => "Dansk (Danish)",
            Self::Dutch => "Nederlands (Dutch)",
            Self::Estonian => "Eesti (Estonian)",
            Self::Euskera => "Euskara (Basque)",
            Self::Finnish => "Suomi (Finnish)",
            Self::French => "Français (French)",
            Self::Galician => "Galego (Galician)",
            Self::Georgian => "ქართული (Georgian)",
            Self::German => "Deutsch (German)",
            Self::Greek => "Ελληνικά (Greek)",
            Self::Hebrew => "עברית (Hebrew)",
            Self::Hungarian => "Magyar (Hungarian)",
            Self::Indonesian => "Bahasa Indonesia (Indonesian)",
            Self::Italian => "Italiano (Italian)",
            Self::Japanese => "日本語 (Japanese)",
            Self::Korean => "한국어 (Korean)",
            Self::Lithuanian => "Lietuvių (Lithuanian)",
            Self::Mongolian => "Монгол (Mongolian)",
            Self::Norwegian => "Norsk (Norwegian)",
            Self::Persian => "فارسی (Persian)",
            Self::Polish => "Polski (Polish)",
            Self::Portuguese => "Português (Portuguese)",
            Self::PortugueseBrazilian => "Português Brasileiro",
            Self::Romanian => "Română (Romanian)",
            Self::Russian => "Русский (Russian)",
            Self::SerbianCyrillic => "Српски ћирилица (Serbian Cyrillic)",
            Self::SerbianLatin => "Srpski latinica (Serbian Latin)",
            Self::Slovak => "Slovenčina (Slovak)",
            Self::Slovenian => "Slovenščina (Slovenian)",
            Self::Spanish => "Español (Spanish)",
            Self::SpanishLatAm => "Español (Latinoamérica)",
            Self::Swedish => "Svenska (Swedish)",
            Self::Thai => "ไทย (Thai)",
            Self::Turkish => "Türkçe (Turkish)",
            Self::Ukrainian => "Українська (Ukrainian)",
            Self::Uzbek => "O'zbekcha (Uzbek)",
            Self::Vietnamese => "Tiếng Việt (Vietnamese)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ColorMode {
    #[default]
    SystemDefault,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ToolbarSize {
    Small,
    #[default]
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ListViewMode {
    List,
    #[default]
    Details,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WipeTempMode {
    #[default]
    Never,
    Always,
    EncryptedOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ViewerType {
    #[default]
    Internal,
    External,
    Associated,
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UnderlineMode {
    #[default]
    None,
    Current,
    All,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnConfig {
    pub name: bool,
    pub size: bool,
    pub packed: bool,
    pub kind: bool,
    pub modified: bool,
    pub created: bool,
    pub accessed: bool,
    pub attributes: bool,
    pub checksum: bool,
    pub flat_path: bool,
}

impl Default for ColumnConfig {
    fn default() -> Self {
        Self {
            name: true,
            size: true,
            packed: true,
            kind: true,
            modified: true,
            created: false,
            accessed: false,
            attributes: false,
            checksum: false,
            flat_path: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoriteItem {
    pub folder_or_archive: String,
    pub archive_subfolder: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeSizePreset {
    pub label: String,
    pub bytes: u64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictSizePreset {
    pub size_mb: usize,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionProfile {
    pub name: String,
    pub format: String,
    pub method: u8,
    pub dict_size_mb: usize,
    pub solid: bool,
    pub recovery_percent: Option<u16>,
    pub delete_after: bool,
    pub create_sfx: bool,
    pub test_after: bool,
    pub lock_archive: bool,
    pub save_archive_name: Option<String>,
    pub set_default: bool,
    pub immediate_execution: bool,
    pub blake2: bool,
    pub encrypt_headers: bool,
    pub extra_switches: String,
}

impl Default for CompressionProfile {
    fn default() -> Self {
        Self {
            name: "Default".into(),
            format: "RAR5".into(),
            method: 3,
            dict_size_mb: 32,
            solid: false,
            recovery_percent: None,
            delete_after: false,
            create_sfx: false,
            test_after: false,
            lock_archive: false,
            save_archive_name: None,
            set_default: true,
            immediate_execution: false,
            blake2: false,
            encrypt_headers: false,
            extra_switches: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextMenuItemsConfig {
    pub extract_files: bool,
    pub extract_here: bool,
    pub extract_to_folder: bool,
    pub extract_separate: bool,
    pub open_sfx: bool,
    pub open_archive: bool,
    pub add_to_archive: bool,
    pub add_to_name: bool,
    pub compress_and_email: bool,
    pub test_archive: bool,
    pub convert_archive: bool,
    pub new_rar_archive: bool,
    pub new_zip_archive: bool,
}

impl Default for ContextMenuItemsConfig {
    fn default() -> Self {
        Self {
            extract_files: true,
            extract_here: true,
            extract_to_folder: true,
            extract_separate: true,
            open_sfx: true,
            open_archive: true,
            add_to_archive: true,
            add_to_name: true,
            compress_and_email: false,
            test_archive: true,
            convert_archive: true,
            new_rar_archive: true,
            new_zip_archive: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub language: Language,
    pub color_mode: ColorMode,
    pub active_theme: String,
    pub apply_theme_to_archive_icons: bool,
    pub keep_archive_history: bool,
    pub allow_dialog_history: bool,
    pub toolbar_size: ToolbarSize,
    pub show_button_text: bool,
    pub lock_toolbars: bool,
    pub show_main_toolbar: bool,
    pub show_up_button: bool,
    pub show_address_bar: bool,
    pub toolbar_outside: Vec<String>,
    pub toolbar_inside: Vec<String>,
    pub activate_wizard_on_start: bool,
    pub enable_sound: bool,
    pub show_archive_comment: bool,
    pub word_wrap_comment: bool,
    pub reuse_existing_window: bool,
    pub always_on_top: bool,
    pub full_paths_in_title: bool,
    pub windows_progress_bars: bool,
    pub taskbar_progress_bar: bool,
    pub show_disk_tree: bool,
    pub show_archive_tree: bool,

    pub low_priority: bool,
    pub threads: usize,
    pub large_memory_pages: bool,
    pub log_errors_to_file: bool,
    pub max_log_kb: usize,

    pub max_extract_dict_gb: usize,
    pub open_as_archive_first: String,
    pub volume_presets: Vec<VolumeSizePreset>,
    pub dict_presets: Vec<DictSizePreset>,
    pub autodetect_label: String,
    pub profiles: Vec<CompressionProfile>,

    pub temp_folder: String,
    pub temp_removable_only: bool,
    pub startup_folder: String,
    pub restore_last_folder: bool,
    pub last_working_folder: String,
    pub default_archive_folder: String,
    pub default_extract_folder: String,
    pub append_archive_name: bool,
    pub remove_redundant_folders: bool,

    pub list_view_mode: ListViewMode,
    pub flat_view: bool,
    pub show_grid_lines: bool,
    pub full_row_select: bool,
    pub checkboxes: bool,
    pub single_click_open: bool,
    pub underline_mode: UnderlineMode,
    pub show_archives_first: bool,
    pub color_encrypted_compressed: bool,
    pub merge_volumes_contents: bool,
    pub show_seconds: bool,
    pub exact_sizes: bool,
    pub columns_outside: ColumnConfig,
    pub columns_inside: ColumnConfig,
    pub list_font_size: f32,

    pub viewer_type: ViewerType,
    pub viewer_autodetect_encoding: bool,
    pub viewer_reuse_window: bool,
    pub viewer_word_wrap: bool,
    pub viewer_unpack_all_masks: String,
    pub viewer_ignore_mods_masks: String,
    pub external_viewer_path: String,
    pub viewer_font_size: f32,

    pub prohibited_extract_types: String,
    pub motw_mode_idx: usize,
    pub motw_custom_masks: String,
    pub motw_zone_only: bool,
    pub wipe_temp_mode: WipeTempMode,
    pub propose_virus_scanner: bool,

    pub associated_extensions: Vec<String>,
    pub user_defined_extensions: String,
    pub integrate_into_shell: bool,
    pub cascaded_context_menus: bool,
    pub icons_in_context_menus: bool,
    pub legacy_context_menus: bool,
    pub context_items: ContextMenuItemsConfig,

    pub favorites: Vec<FavoriteItem>,
    pub recent_archives: Vec<String>,
    pub path_history: Vec<String>,
    pub extract_history: Vec<String>,
    pub archive_name_history: Vec<String>,
    pub name_encoding: String,
    pub last_virus_scanner: String,
    pub last_virus_params: String,
}

impl AppConfig {
    pub fn motw_mode(&self) -> MotwMode {
        match self.motw_mode_idx {
            0 => MotwMode::Never,
            1 => MotwMode::OfficeAndExecutables,
            2 => MotwMode::AllFiles,
            _ => MotwMode::Custom,
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        Self {
            language: Language::Auto,
            color_mode: ColorMode::Dark,
            active_theme: "RaRust Dark".into(),
            apply_theme_to_archive_icons: true,
            keep_archive_history: true,
            allow_dialog_history: true,
            toolbar_size: ToolbarSize::Large,
            show_button_text: true,
            lock_toolbars: false,
            show_main_toolbar: true,
            show_up_button: true,
            show_address_bar: true,
            toolbar_outside: vec![
                "Add".into(),
                "ExtractTo".into(),
                "Test".into(),
                "View".into(),
                "Delete".into(),
                "Find".into(),
                "Wizard".into(),
                "Info".into(),
                "Repair".into(),
            ],
            toolbar_inside: vec![
                "Add".into(),
                "ExtractTo".into(),
                "Test".into(),
                "View".into(),
                "Delete".into(),
                "Comment".into(),
                "Protect".into(),
                "Lock".into(),
                "SFX".into(),
                "Info".into(),
                "Repair".into(),
            ],
            activate_wizard_on_start: false,
            enable_sound: true,
            show_archive_comment: true,
            word_wrap_comment: false,
            reuse_existing_window: false,
            always_on_top: false,
            full_paths_in_title: false,
            windows_progress_bars: true,
            taskbar_progress_bar: true,
            show_disk_tree: false,
            show_archive_tree: false,

            low_priority: false,
            threads,
            large_memory_pages: false,
            log_errors_to_file: true,
            max_log_kb: 1024,

            max_extract_dict_gb: 4,
            open_as_archive_first: String::new(),
            volume_presets: vec![
                VolumeSizePreset { label: "5 MB".into(), bytes: 5 * 1024 * 1024, enabled: true },
                VolumeSizePreset { label: "100 MB".into(), bytes: 100 * 1024 * 1024, enabled: true },
                VolumeSizePreset { label: "700 MB CD".into(), bytes: 700 * 1024 * 1024, enabled: true },
                VolumeSizePreset { label: "2 GB".into(), bytes: 2 * 1024 * 1024 * 1024, enabled: true },
                VolumeSizePreset { label: "4095 MB FAT32".into(), bytes: 4095 * 1024 * 1024, enabled: true },
                VolumeSizePreset { label: "4482 MB DVD+R".into(), bytes: 4482 * 1024 * 1024, enabled: true },
                VolumeSizePreset { label: "4488 MB DVD-R".into(), bytes: 4488 * 1024 * 1024, enabled: false },
                VolumeSizePreset { label: "8152 MB DVD+R DL".into(), bytes: 8152 * 1024 * 1024, enabled: false },
                VolumeSizePreset { label: "23866 MB Blu-ray".into(), bytes: 23866 * 1024 * 1024, enabled: false },
                VolumeSizePreset { label: "47732 MB Blu-ray DL".into(), bytes: 47732 * 1024 * 1024, enabled: false },
            ],
            dict_presets: [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024]
                .into_iter()
                .map(|mb| DictSizePreset { size_mb: mb, enabled: mb <= 256 })
                .collect(),
            autodetect_label: "Auto-detect".into(),
            profiles: vec![CompressionProfile::default()],

            temp_folder: std::env::temp_dir().to_string_lossy().to_string(),
            temp_removable_only: true,
            startup_folder: String::new(),
            restore_last_folder: true,
            last_working_folder: user_home_dir().to_string_lossy().to_string(),
            default_archive_folder: String::new(),
            default_extract_folder: String::new(),
            append_archive_name: false,
            remove_redundant_folders: true,

            list_view_mode: ListViewMode::Details,
            flat_view: false,
            show_grid_lines: false,
            full_row_select: true,
            checkboxes: false,
            single_click_open: false,
            underline_mode: UnderlineMode::None,
            show_archives_first: false,
            color_encrypted_compressed: true,
            merge_volumes_contents: true,
            show_seconds: false,
            exact_sizes: true,
            columns_outside: ColumnConfig::default(),
            columns_inside: ColumnConfig::default(),
            list_font_size: 12.0,

            viewer_type: ViewerType::Internal,
            viewer_autodetect_encoding: true,
            viewer_reuse_window: false,
            viewer_word_wrap: false,
            viewer_unpack_all_masks: "*.htm;*.html".into(),
            viewer_ignore_mods_masks: String::new(),
            external_viewer_path: String::new(),
            viewer_font_size: 13.5,

            prohibited_extract_types: String::new(),
            motw_mode_idx: 1,
            motw_custom_masks: String::new(),
            motw_zone_only: false,
            wipe_temp_mode: WipeTempMode::EncryptedOnly,
            propose_virus_scanner: true,

            associated_extensions: vec![
                "rar".into(), "zip".into(), "7z".into(), "tar".into(), "gz".into(),
                "bz2".into(), "xz".into(), "zst".into(), "cab".into(), "iso".into(),
            ],
            user_defined_extensions: String::new(),
            integrate_into_shell: false,
            cascaded_context_menus: true,
            icons_in_context_menus: true,
            legacy_context_menus: false,
            context_items: ContextMenuItemsConfig::default(),

            favorites: Vec::new(),
            recent_archives: Vec::new(),
            path_history: Vec::new(),
            extract_history: Vec::new(),
            archive_name_history: Vec::new(),
            name_encoding: "UTF-8".into(),
            last_virus_scanner: String::new(),
            last_virus_params: String::new(),
        }
    }
}

pub fn user_home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("C:\\"))
    }
    #[cfg(not(windows))]
    {
        std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/"))
    }
}

pub fn is_portable_mode() -> bool {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("RaRust.ini").exists() || dir.join("rarust.ini").exists();
        }
    }
    false
}

pub fn open_in_file_manager(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

pub fn open_with_system_default(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

pub fn print_text_file(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("notepad.exe")
            .arg("/p")
            .arg(path)
            .spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if std::process::Command::new("lp").arg(path).spawn().is_ok() {
            return Ok(());
        }
        std::process::Command::new("lpr").arg(path).spawn()?;
        Ok(())
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("RaRust.ini").exists() || dir.join("rarust.ini").exists() {
                return dir.to_path_buf();
            }
        }
    }
    #[cfg(windows)]
    {
        if let Ok(ad) = std::env::var("APPDATA") {
            let p = PathBuf::from(ad).join("RaRust");
            let _ = std::fs::create_dir_all(&p);
            return p;
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                let p = PathBuf::from(xdg).join("rarust");
                let _ = std::fs::create_dir_all(&p);
                return p;
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                let p = PathBuf::from(home).join(".config").join("rarust");
                let _ = std::fs::create_dir_all(&p);
                return p;
            }
        }
    }
    PathBuf::from(".")
}

pub fn config_file_path() -> PathBuf {
    let dir = app_data_dir();
    if dir.join("RaRust.ini").exists() {
        dir.join("RaRust.ini")
    } else if dir.join("rarust.ini").exists() {
        dir.join("rarust.ini")
    } else {
        dir.join("config.json")
    }
}

pub fn load_config() -> AppConfig {
    let path = config_file_path();
    if let Ok(txt) = std::fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&txt) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn save_config(cfg: &AppConfig) -> anyhow::Result<()> {
    let path = config_file_path();
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let json = serde_json::to_string_pretty(cfg)?;
    std::fs::write(path, json)?;
    Ok(())
}

pub fn create_portable_ini() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let ini = dir.join("RaRust.ini");
    let cfg = load_config();
    let json = serde_json::to_string_pretty(&cfg)?;
    std::fs::write(&ini, json)?;
    Ok(ini)
}

pub fn export_settings_to(cfg: &AppConfig, dest: &Path) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(cfg)?;
    std::fs::write(dest, json)?;
    Ok(())
}

pub fn import_settings_from(src: &Path) -> anyhow::Result<AppConfig> {
    let txt = std::fs::read_to_string(src)?;
    let cfg: AppConfig = serde_json::from_str(&txt)?;
    save_config(&cfg)?;
    Ok(cfg)
}
