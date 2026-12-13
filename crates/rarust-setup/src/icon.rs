use std::sync::Arc;

use egui::{ColorImage, TextureHandle, TextureOptions};

const SETUP_LOGO_PNG: &[u8] = include_bytes!("../../../assets/icon-128.png");

fn decode_setup_logo(size: Option<u32>) -> (u32, u32, Vec<u8>) {
    let img = image::load_from_memory(SETUP_LOGO_PNG)
        .expect("valid embedded assets/icon-128.png")
        .to_rgba8();
    let img = match size {
        Some(s) if img.width() != s || img.height() != s => {
            image::imageops::resize(&img, s, s, image::imageops::FilterType::Lanczos3)
        }
        _ => img,
    };
    let w = img.width();
    let h = img.height();
    (w, h, img.into_raw())
}

pub fn app_window_icon_data() -> Arc<egui::IconData> {
    let (width, height, rgba) = decode_setup_logo(Some(64));
    Arc::new(egui::IconData {
        rgba,
        width,
        height,
    })
}

pub fn load_header_icon(ctx: &egui::Context) -> TextureHandle {
    let (w, h, rgba) = decode_setup_logo(None);
    let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    ctx.load_texture("rarust_setup_logo", img, TextureOptions::LINEAR)
}
