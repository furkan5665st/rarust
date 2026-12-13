use egui::Color32;
use rarust_core::config::ColorMode;
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use winreg::RegKey;
#[cfg(windows)]
use winreg::enums::HKEY_CURRENT_USER;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemePalette {
    pub name: String,
    pub dark: bool,
    pub window_bg: [u8; 3],
    pub panel_bg: [u8; 3],
    pub input_bg: [u8; 3],
    pub border: [u8; 3],
    pub accent: [u8; 3],
    pub text: [u8; 3],
    pub text_muted: [u8; 3],
    pub stripe_bg: [u8; 3],
    pub selection_bg: [u8; 3],
    pub encrypted_fg: [u8; 3],
}

impl ThemePalette {
    pub fn c(rgb: [u8; 3]) -> Color32 {
        Color32::from_rgb(rgb[0], rgb[1], rgb[2])
    }

    pub fn menu_bg(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x27, 0x27, 0x27)
        } else {
            Color32::from_rgb(0xF3, 0xF3, 0xF3)
        }
    }

    pub fn header_bg(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x27, 0x27, 0x27)
        } else {
            Color32::from_rgb(0xF5, 0xF5, 0xF5)
        }
    }

    pub fn status_bg(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x33, 0x33, 0x33)
        } else {
            Color32::from_rgb(0xF0, 0xF0, 0xF0)
        }
    }

    pub fn grid_line(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x2C, 0x2D, 0x30)
        } else {
            Color32::from_rgb(0xE0, 0xE0, 0xE0)
        }
    }

    pub fn divider(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x3A, 0x3A, 0x3A)
        } else {
            Color32::from_rgb(0xD0, 0xD0, 0xD0)
        }
    }

    pub fn addr_border(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x52, 0x52, 0x52)
        } else {
            Color32::from_rgb(0xAB, 0xAB, 0xAB)
        }
    }

    pub fn hover_bg(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x2E, 0x2E, 0x2E)
        } else {
            Color32::from_rgb(0xE5, 0xF3, 0xFF)
        }
    }

    pub fn builtin_themes() -> Vec<ThemePalette> {
        vec![
            ThemePalette {
                name: "RaRust Dark".into(),
                dark: true,
                window_bg: [0x20, 0x20, 0x20],
                panel_bg: [0x20, 0x20, 0x20],
                input_bg: [0x20, 0x20, 0x20],
                border: [0x3A, 0x3A, 0x3A],
                accent: [0x4A, 0x8C, 0xC7],
                text: [0xE8, 0xE8, 0xE8],
                text_muted: [0xB8, 0xB8, 0xB8],
                stripe_bg: [0x20, 0x20, 0x20],
                selection_bg: [0x1C, 0x3E, 0x5A],
                encrypted_fg: [0x66, 0xB2, 0xFF],
            },
            ThemePalette {
                name: "RaRust Light".into(),
                dark: false,
                window_bg: [0xFF, 0xFF, 0xFF],
                panel_bg: [0xF3, 0xF3, 0xF3],
                input_bg: [0xFF, 0xFF, 0xFF],
                border: [0xD4, 0xD4, 0xD4],
                accent: [0x00, 0x67, 0xC0],
                text: [0x1A, 0x1A, 0x1A],
                text_muted: [0x5F, 0x5F, 0x5F],
                stripe_bg: [0xF8, 0xF8, 0xFA],
                selection_bg: [0xCC, 0xE4, 0xF7],
                encrypted_fg: [0x9C, 0x52, 0x00],
            },
            ThemePalette {
                name: "Classic Blue".into(),
                dark: false,
                window_bg: [0xF5, 0xF7, 0xFA],
                panel_bg: [0xE4, 0xEB, 0xF5],
                input_bg: [0xFF, 0xFF, 0xFF],
                border: [0xB4, 0xC4, 0xD8],
                accent: [0x1B, 0x5E, 0x9E],
                text: [0x14, 0x1E, 0x2A],
                text_muted: [0x52, 0x62, 0x75],
                stripe_bg: [0xEC, 0xF1, 0xF8],
                selection_bg: [0xB8, 0xD6, 0xF2],
                encrypted_fg: [0xB0, 0x4A, 0x08],
            },
            ThemePalette {
                name: "Midnight Slate".into(),
                dark: true,
                window_bg: [0x14, 0x18, 0x21],
                panel_bg: [0x1C, 0x22, 0x2E],
                input_bg: [0x18, 0x1D, 0x28],
                border: [0x2F, 0x39, 0x4A],
                accent: [0x3B, 0x82, 0xF6],
                text: [0xE6, 0xEC, 0xF5],
                text_muted: [0x94, 0xA3, 0xB8],
                stripe_bg: [0x18, 0x1D, 0x27],
                selection_bg: [0x1E, 0x40, 0xAF],
                encrypted_fg: [0xFB, 0xBF, 0x24],
            },
            ThemePalette {
                name: "Rust Copper".into(),
                dark: true,
                window_bg: [0x1E, 0x19, 0x17],
                panel_bg: [0x29, 0x22, 0x1E],
                input_bg: [0x24, 0x1D, 0x1A],
                border: [0x44, 0x37, 0x30],
                accent: [0xD9, 0x65, 0x2B],
                text: [0xF2, 0xEA, 0xE4],
                text_muted: [0xB2, 0x9E, 0x92],
                stripe_bg: [0x23, 0x1D, 0x1A],
                selection_bg: [0x7C, 0x34, 0x15],
                encrypted_fg: [0xFA, 0xCC, 0x15],
            },
            ThemePalette {
                name: "High Contrast Dark".into(),
                dark: true,
                window_bg: [0x0A, 0x0A, 0x0A],
                panel_bg: [0x14, 0x14, 0x14],
                input_bg: [0x0F, 0x0F, 0x0F],
                border: [0x70, 0x70, 0x70],
                accent: [0x00, 0xC8, 0xFF],
                text: [0xFF, 0xFF, 0xFF],
                text_muted: [0xC8, 0xC8, 0xC8],
                stripe_bg: [0x12, 0x12, 0x12],
                selection_bg: [0x00, 0x64, 0x99],
                encrypted_fg: [0xFF, 0xE6, 0x00],
            },
            ThemePalette {
                name: "Emerald".into(),
                dark: true,
                window_bg: [0x13, 0x1E, 0x1A],
                panel_bg: [0x1B, 0x2A, 0x24],
                input_bg: [0x17, 0x24, 0x1F],
                border: [0x2D, 0x45, 0x3C],
                accent: [0x10, 0xB9, 0x81],
                text: [0xE4, 0xF2, 0xEC],
                text_muted: [0x8E, 0xAF, 0xA0],
                stripe_bg: [0x17, 0x23, 0x1F],
                selection_bg: [0x06, 0x5F, 0x46],
                encrypted_fg: [0xFB, 0xD3, 0x4D],
            },
        ]
    }
}

pub fn system_prefers_light() -> bool {
    #[cfg(windows)]
    {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize") {
            if let Ok(val) = key.get_value::<u32, _>("AppsUseLightTheme") {
                return val != 0;
            }
        }
        false
    }
    #[cfg(not(windows))]
    {
        if let Some(v) = linux_portal_prefers_light() {
            return v;
        }
        if let Some(v) = linux_gsettings_prefers_light() {
            return v;
        }
        if let Ok(gtk_theme) = std::env::var("GTK_THEME") {
            let low = gtk_theme.trim().to_ascii_lowercase();
            if !low.is_empty() {
                return !low.contains("dark");
            }
        }
        if let Some(v) = linux_kde_prefers_light() {
            return v;
        }
        false
    }
}

#[allow(dead_code)]
pub fn windows_prefers_light() -> bool {
    system_prefers_light()
}

#[cfg(not(windows))]
fn linux_portal_prefers_light() -> Option<bool> {
    let out = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply=literal",
            "--dest=org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings.Read",
            "string:org.freedesktop.appearance",
            "string:color-scheme",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    if s.contains("uint32 1") {
        Some(false)
    } else if s.contains("uint32 2") {
        Some(true)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn linux_gsettings_prefers_light() -> Option<bool> {
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            if s.contains("prefer-dark") {
                return Some(false);
            }
            if s.contains("prefer-light") {
                return Some(true);
            }
        }
    }
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_ascii_lowercase();
            if !s.is_empty() {
                return Some(!s.contains("dark"));
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn linux_kde_prefers_light() -> Option<bool> {
    let home = std::env::var("HOME").ok()?;
    let kde = std::path::PathBuf::from(home).join(".config/kdeglobals");
    let txt = std::fs::read_to_string(kde).ok()?;
    for line in txt.lines() {
        let t = line.trim();
        if let Some(val) = t.strip_prefix("ColorScheme=") {
            let low = val.to_ascii_lowercase();
            if low.contains("dark") {
                return Some(false);
            }
            if low.contains("light") || low.contains("breeze") {
                return Some(true);
            }
        }
    }
    None
}

pub fn load_custom_themes() -> Vec<ThemePalette> {
    let dir = rarust_core::config::app_data_dir().join("themes");
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for ent in rd.filter_map(|r| r.ok()) {
            let p = ent.path();
            if p.extension().and_then(|s| s.to_str()) == Some("json") {
                if let Ok(txt) = std::fs::read_to_string(&p) {
                    if let Ok(t) = serde_json::from_str::<ThemePalette>(&txt) {
                        out.push(t);
                    }
                }
            }
        }
    }
    out
}

pub fn resolve_theme(color_mode: ColorMode, active_theme: &str) -> ThemePalette {
    let mut all = ThemePalette::builtin_themes();
    all.extend(load_custom_themes());
    let picked = all.iter().find(|t| t.name.eq_ignore_ascii_case(active_theme)).cloned();

    match color_mode {
        ColorMode::Dark => picked.filter(|t| t.dark).unwrap_or_else(|| all[0].clone()),
        ColorMode::Light => picked.filter(|t| !t.dark).unwrap_or_else(|| all[1].clone()),
        ColorMode::SystemDefault => {
            if system_prefers_light() {
                all[1].clone()
            } else {
                all[0].clone()
            }
        }
    }
}

pub fn apply_theme_to_ctx(ctx: &egui::Context, p: &ThemePalette) {
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let win_bg = ThemePalette::c(p.window_bg);
    let panel_bg = ThemePalette::c(p.panel_bg);
    let input_bg = ThemePalette::c(p.input_bg);
    let border = ThemePalette::c(p.border);
    let accent = ThemePalette::c(p.accent);
    let text = ThemePalette::c(p.text);
    let sel = ThemePalette::c(p.selection_bg);

    visuals.window_fill = win_bg;
    visuals.panel_fill = panel_bg;
    visuals.faint_bg_color = ThemePalette::c(p.stripe_bg);
    visuals.extreme_bg_color = input_bg;
    visuals.override_text_color = Some(text);
    visuals.selection.bg_fill = sel;
    visuals.selection.stroke = egui::Stroke::new(1.0, accent);
    visuals.window_stroke = egui::Stroke::new(1.0, border);
    visuals.window_corner_radius = egui::CornerRadius::same(2);
    let cr = egui::CornerRadius::same(2);
    visuals.widgets.noninteractive.bg_fill = panel_bg;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, border);
    visuals.widgets.noninteractive.corner_radius = cr;
    visuals.widgets.inactive.bg_fill = input_bg;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, border);
    visuals.widgets.inactive.corner_radius = cr;
    visuals.widgets.hovered.bg_fill = p.hover_bg();
    visuals.widgets.hovered.bg_stroke = if p.dark {
        egui::Stroke::new(1.0, Color32::from_rgb(0x4A, 0x4A, 0x4A))
    } else {
        egui::Stroke::new(1.0, accent)
    };
    visuals.widgets.hovered.corner_radius = cr;
    visuals.widgets.active.bg_fill = sel;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, accent);
    visuals.widgets.active.corner_radius = cr;
    visuals.widgets.open.bg_fill = p.hover_bg();
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, border);
    visuals.widgets.open.corner_radius = cr;
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = false;
        s.interaction.multi_widget_text_select = false;
        s.spacing.item_spacing = egui::Vec2::new(6.0, 3.0);
        s.spacing.button_padding = egui::Vec2::new(6.0, 2.0);
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.0));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(15.0));
    });
}
