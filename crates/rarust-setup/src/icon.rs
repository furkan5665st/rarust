use std::sync::Arc;

use egui::{ColorImage, TextureHandle, TextureOptions};
use rarust_core::shell::render_rarust_icon_rgba;

pub fn app_window_icon_data() -> Arc<egui::IconData> {
    let rgba = render_rarust_icon_rgba(64);
    Arc::new(egui::IconData {
        rgba,
        width: 64,
        height: 64,
    })
}

pub fn load_header_icon(ctx: &egui::Context) -> TextureHandle {
    let rgba = render_rarust_icon_rgba(96);
    let img = ColorImage::from_rgba_unmultiplied([96, 96], &rgba);
    ctx.load_texture("rarust_setup_logo", img, TextureOptions::LINEAR)
}
