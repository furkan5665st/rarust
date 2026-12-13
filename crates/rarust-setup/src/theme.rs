use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle, Vec2, Visuals};

use crate::cli::ThemeChoice;

#[derive(Debug, Clone, Copy)]
pub struct SetupPalette {
    pub dark: bool,
    pub window_bg: Color32,
    pub header_bg: Color32,
    pub card_bg: Color32,
    pub card_selected_bg: Color32,
    pub footer_bg: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub info_bg: Color32,
    pub info_border: Color32,
    pub info_title: Color32,
    pub success: Color32,
    pub error: Color32,
}

impl SetupPalette {
    pub fn dark_theme() -> Self {
        Self {
            dark: true,
            window_bg: Color32::from_rgb(0x1E, 0x1F, 0x22),
            header_bg: Color32::from_rgb(0x25, 0x27, 0x2C),
            card_bg: Color32::from_rgb(0x27, 0x29, 0x2E),
            card_selected_bg: Color32::from_rgb(0x1D, 0x35, 0x4E),
            footer_bg: Color32::from_rgb(0x24, 0x26, 0x2B),
            border: Color32::from_rgb(0x3B, 0x3E, 0x45),
            accent: Color32::from_rgb(0x3A, 0x8A, 0xD6),
            accent_hover: Color32::from_rgb(0x4E, 0x9C, 0xE6),
            text: Color32::from_rgb(0xEC, 0xEE, 0xF2),
            text_muted: Color32::from_rgb(0xA8, 0xAF, 0xBC),
            info_bg: Color32::from_rgb(0x2E, 0x28, 0x1E),
            info_border: Color32::from_rgb(0xC9, 0x91, 0x3B),
            info_title: Color32::from_rgb(0xF5, 0xC4, 0x69),
            success: Color32::from_rgb(0x46, 0xB8, 0x6E),
            error: Color32::from_rgb(0xE0, 0x64, 0x64),
        }
    }

    pub fn light_theme() -> Self {
        Self {
            dark: false,
            window_bg: Color32::from_rgb(0xF7, 0xF8, 0xFA),
            header_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            card_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            card_selected_bg: Color32::from_rgb(0xE8, 0xF3, 0xFC),
            footer_bg: Color32::from_rgb(0xEF, 0xF1, 0xF5),
            border: Color32::from_rgb(0xD2, 0xD7, 0xE0),
            accent: Color32::from_rgb(0x00, 0x67, 0xC0),
            accent_hover: Color32::from_rgb(0x0A, 0x76, 0xD4),
            text: Color32::from_rgb(0x1A, 0x1D, 0x24),
            text_muted: Color32::from_rgb(0x55, 0x5E, 0x6D),
            info_bg: Color32::from_rgb(0xFF, 0xF7, 0xE6),
            info_border: Color32::from_rgb(0xD4, 0x90, 0x2A),
            info_title: Color32::from_rgb(0x8C, 0x54, 0x08),
            success: Color32::from_rgb(0x1E, 0x8A, 0x44),
            error: Color32::from_rgb(0xC4, 0x34, 0x34),
        }
    }

    pub fn resolve(choice: ThemeChoice) -> Self {
        match choice {
            ThemeChoice::Dark => Self::dark_theme(),
            ThemeChoice::Light => Self::light_theme(),
            ThemeChoice::System => {
                if system_prefers_light() {
                    Self::light_theme()
                } else {
                    Self::dark_theme()
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn system_prefers_light() -> bool {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if let Ok(key) =
        hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
    {
        if let Ok(val) = key.get_value::<u32, _>("AppsUseLightTheme") {
            return val != 0;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn system_prefers_light() -> bool {
    false
}

pub fn apply_setup_theme(ctx: &egui::Context, p: &SetupPalette) {
    let mut visuals = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.window_fill = p.window_bg;
    visuals.panel_fill = p.window_bg;
    visuals.extreme_bg_color = p.card_bg;
    visuals.faint_bg_color = p.header_bg;
    visuals.override_text_color = Some(p.text);
    visuals.selection.bg_fill = p.card_selected_bg;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    let cr = CornerRadius::same(5);
    visuals.widgets.noninteractive.bg_fill = p.card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.corner_radius = cr;
    visuals.widgets.inactive.bg_fill = p.card_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.corner_radius = cr;
    visuals.widgets.hovered.bg_fill = p.card_selected_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.hovered.corner_radius = cr;
    visuals.widgets.active.bg_fill = p.card_selected_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, p.accent);
    visuals.widgets.active.corner_radius = cr;
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = false;
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(17.0));
    });
}
