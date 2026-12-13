use std::collections::HashMap;
use std::sync::Arc;

use egui::{ColorImage, TextureHandle, TextureOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconId {
    Add,
    ExtractTo,
    Extract,
    Test,
    View,
    Delete,
    Find,
    Wizard,
    Info,
    Repair,
    Comment,
    Protect,
    Lock,
    Sfx,
    Convert,
    Benchmark,
    VirusScan,
    Report,
    Print,
    Exit,
    UpLevel,
    Folder,
    File,
    Archive,
    Encrypted,
    KeyIcon,
    AboutBanner,
}

impl IconId {
    pub fn from_toolbar_name(name: &str) -> Option<Self> {
        match name {
            "Add" => Some(Self::Add),
            "ExtractTo" => Some(Self::ExtractTo),
            "Extract" => Some(Self::Extract),
            "Test" => Some(Self::Test),
            "View" => Some(Self::View),
            "Delete" => Some(Self::Delete),
            "Find" => Some(Self::Find),
            "Wizard" => Some(Self::Wizard),
            "Info" => Some(Self::Info),
            "Repair" => Some(Self::Repair),
            "Comment" => Some(Self::Comment),
            "Protect" => Some(Self::Protect),
            "Lock" => Some(Self::Lock),
            "SFX" | "Sfx" => Some(Self::Sfx),
            "Convert" => Some(Self::Convert),
            "Benchmark" => Some(Self::Benchmark),
            "VirusScan" => Some(Self::VirusScan),
            "Report" => Some(Self::Report),
            "Print" => Some(Self::Print),
            "Exit" => Some(Self::Exit),
            _ => None,
        }
    }

    pub fn i18n_label_key(self) -> &'static str {
        match self {
            Self::Add => "tb_add",
            Self::ExtractTo => "tb_extract_to",
            Self::Extract => "tb_extract",
            Self::Test => "tb_test",
            Self::View => "tb_view",
            Self::Delete => "tb_delete",
            Self::Find => "tb_find",
            Self::Wizard => "tb_wizard",
            Self::Info => "tb_info",
            Self::Repair => "tb_repair",
            Self::Comment => "tb_comment",
            Self::Protect => "tb_protect",
            Self::Lock => "tb_lock",
            Self::Sfx => "tb_sfx",
            Self::Convert => "tb_convert",
            Self::Benchmark => "tb_bench",
            Self::VirusScan => "tb_virus",
            Self::Report => "tb_report",
            Self::Print => "tb_print",
            Self::Exit => "tb_exit",
            _ => "",
        }
    }

    pub const ALL_TOOLBAR_NAMES: &'static [&'static str] = &[
        "Add",
        "ExtractTo",
        "Extract",
        "Test",
        "View",
        "Delete",
        "Find",
        "Wizard",
        "Info",
        "Repair",
        "Comment",
        "Protect",
        "Lock",
        "SFX",
        "Convert",
        "Benchmark",
        "VirusScan",
        "Report",
        "Print",
        "Exit",
    ];
}

pub struct IconSet {
    pub textures: HashMap<IconId, TextureHandle>,
}

impl IconSet {
    pub fn load_all(ctx: &egui::Context) -> Self {
        let mut textures = HashMap::new();
        let icon_ids = [
            IconId::Add,
            IconId::ExtractTo,
            IconId::Extract,
            IconId::Test,
            IconId::View,
            IconId::Delete,
            IconId::Find,
            IconId::Wizard,
            IconId::Info,
            IconId::Repair,
            IconId::Comment,
            IconId::Protect,
            IconId::Lock,
            IconId::Sfx,
            IconId::Convert,
            IconId::Benchmark,
            IconId::VirusScan,
            IconId::Report,
            IconId::Print,
            IconId::Exit,
            IconId::UpLevel,
            IconId::Folder,
            IconId::File,
            IconId::Archive,
            IconId::Encrypted,
            IconId::KeyIcon,
        ];
        for id in icon_ids {
            let rgba = render_icon_rgba(id, 64);
            let img = ColorImage::from_rgba_unmultiplied([64, 64], &rgba);
            let tex = ctx.load_texture(format!("icon_{id:?}"), img, TextureOptions::LINEAR);
            textures.insert(id, tex);
        }
        let banner = render_about_banner(480, 120);
        let b_img = ColorImage::from_rgba_unmultiplied([480, 120], &banner);
        let b_tex = ctx.load_texture("about_banner", b_img, TextureOptions::LINEAR);
        textures.insert(IconId::AboutBanner, b_tex);
        Self { textures }
    }

    pub fn get(&self, id: IconId) -> Option<&TextureHandle> {
        self.textures.get(&id)
    }
}

const BRAND_LOGO_PNG: &[u8] = include_bytes!("../../../assets/icon-128.png");

fn brand_logo_rgba(size: u32) -> Vec<u8> {
    let s = size.max(1);
    let img = image::load_from_memory(BRAND_LOGO_PNG)
        .expect("valid embedded assets/icon-128.png")
        .to_rgba8();
    if img.width() == s && img.height() == s {
        return img.into_raw();
    }
    image::imageops::resize(&img, s, s, image::imageops::FilterType::Lanczos3).into_raw()
}

pub fn app_window_icon_data() -> Arc<egui::IconData> {
    let img = image::load_from_memory(BRAND_LOGO_PNG)
        .expect("valid embedded assets/icon-128.png")
        .to_rgba8();
    let width = img.width();
    let height = img.height();
    Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn px(buf: &mut [u8], w: u32, h: u32, x: i32, y: i32, col: [u8; 3], a: f32) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || a <= 0.0 {
        return;
    }
    let idx = ((y as u32 * w + x as u32) * 4) as usize;
    let a = a.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    buf[idx] = (col[0] as f32 * a + buf[idx] as f32 * inv).round() as u8;
    buf[idx + 1] = (col[1] as f32 * a + buf[idx + 1] as f32 * inv).round() as u8;
    buf[idx + 2] = (col[2] as f32 * a + buf[idx + 2] as f32 * inv).round() as u8;
    let oa = a + (buf[idx + 3] as f32 / 255.0) * inv;
    buf[idx + 3] = (oa * 255.0).round() as u8;
}

fn rrect(
    buf: &mut [u8],
    w: u32,
    h: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    rad: f32,
    c1: [u8; 3],
    c2: [u8; 3],
) {
    let min_x = x0.floor().max(0.0) as i32;
    let max_x = x1.ceil().min((w - 1) as f32) as i32;
    let min_y = y0.floor().max(0.0) as i32;
    let max_y = y1.ceil().min((h - 1) as f32) as i32;
    let ht = (y1 - y0).max(1.0);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let cx = x as f32 + 0.5;
            let cy = y as f32 + 0.5;
            let qx = if cx < x0 + rad {
                x0 + rad - cx
            } else if cx > x1 - rad {
                cx - (x1 - rad)
            } else {
                0.0
            };
            let qy = if cy < y0 + rad {
                y0 + rad - cy
            } else if cy > y1 - rad {
                cy - (y1 - rad)
            } else {
                0.0
            };
            let d = if qx > 0.0 && qy > 0.0 {
                (qx * qx + qy * qy).sqrt() - rad
            } else {
                (x0 - cx).max(cx - x1).max(y0 - cy).max(cy - y1)
            };
            if d < 0.7 {
                let cov = (0.7 - d).clamp(0.0, 1.0);
                let t = ((cy - y0) / ht).clamp(0.0, 1.0);
                let col = [
                    (c1[0] as f32 * (1.0 - t) + c2[0] as f32 * t) as u8,
                    (c1[1] as f32 * (1.0 - t) + c2[1] as f32 * t) as u8,
                    (c1[2] as f32 * (1.0 - t) + c2[2] as f32 * t) as u8,
                ];
                px(buf, w, h, x, y, col, cov);
            }
        }
    }
}

fn disc(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, r: f32, col: [u8; 3]) {
    let min_x = (cx - r - 1.0).floor() as i32;
    let max_x = (cx + r + 1.0).ceil() as i32;
    let min_y = (cy - r - 1.0).floor() as i32;
    let max_y = (cy + r + 1.0).ceil() as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let d = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy)) - r;
            if d < 0.7 {
                px(buf, w, h, x, y, col, (0.7 - d).clamp(0.0, 1.0));
            }
        }
    }
}

fn ring(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, r_out: f32, r_in: f32, col: [u8; 3]) {
    let min_x = (cx - r_out - 1.0).floor() as i32;
    let max_x = (cx + r_out + 1.0).ceil() as i32;
    let min_y = (cy - r_out - 1.0).floor() as i32;
    let max_y = (cy + r_out + 1.0).ceil() as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dist = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
            let d = (dist - r_out).max(r_in - dist);
            if d < 0.7 {
                px(buf, w, h, x, y, col, (0.7 - d).clamp(0.0, 1.0));
            }
        }
    }
}

fn line_seg(
    buf: &mut [u8],
    w: u32,
    h: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    thick: f32,
    col: [u8; 3],
) {
    let min_x = x0.min(x1).floor() as i32 - 3;
    let max_x = x0.max(x1).ceil() as i32 + 3;
    let min_y = y0.min(y1).floor() as i32 - 3;
    let max_y = y0.max(y1).ceil() as i32 + 3;
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = (dx * dx + dy * dy).max(1e-4);
    let r = thick * 0.5;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px_f = x as f32 + 0.5 - x0;
            let py_f = y as f32 + 0.5 - y0;
            let t = ((px_f * dx + py_f * dy) / len2).clamp(0.0, 1.0);
            let d = (px_f - dx * t).hypot(py_f - dy * t) - r;
            if d < 0.7 {
                px(buf, w, h, x, y, col, (0.7 - d).clamp(0.0, 1.0));
            }
        }
    }
}


fn rrect_outline(
    buf: &mut [u8],
    w: u32,
    h: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    rad: f32,
    c1: [u8; 3],
    c2: [u8; 3],
    border: [u8; 3],
    pad: f32,
) {
    rrect(buf, w, h, x0 - pad, y0 - pad, x1 + pad, y1 + pad, rad + pad, border, border);
    rrect(buf, w, h, x0, y0, x1, y1, rad, c1, c2);
}

fn sparkle(buf: &mut [u8], s: u32, cx: f32, cy: f32, arm: f32, thick: f32, col: [u8; 3]) {
    line_seg(buf, s, s, cx - arm, cy, cx + arm, cy, thick, col);
    line_seg(buf, s, s, cx, cy - arm, cx, cy + arm, thick, col);
    let d = arm * 0.55;
    line_seg(buf, s, s, cx - d, cy - d, cx + d, cy + d, thick * 0.7, col);
    line_seg(buf, s, s, cx - d, cy + d, cx + d, cy - d, thick * 0.7, col);
    disc(buf, s, s, cx, cy, thick * 0.85, [255, 255, 255]);
}

fn draw_book_stack(buf: &mut [u8], s: u32, belted: bool) {
    let f = s as f32;
    let pad = (f * 0.024).max(1.0);
    rrect_outline(buf, s, s, f * 0.14, f * 0.63, f * 0.88, f * 0.88, f * 0.05, [62, 186, 86], [28, 128, 48], [24, 64, 34], pad);
    rrect(buf, s, s, f * 0.25, f * 0.68, f * 0.83, f * 0.83, f * 0.025, [250, 248, 238], [220, 214, 198]);
    rrect_outline(buf, s, s, f * 0.15, f * 0.37, f * 0.89, f * 0.62, f * 0.05, [54, 142, 232], [24, 86, 176], [20, 48, 92], pad);
    rrect(buf, s, s, f * 0.26, f * 0.42, f * 0.84, f * 0.57, f * 0.025, [252, 250, 242], [224, 220, 206]);
    rrect_outline(buf, s, s, f * 0.11, f * 0.11, f * 0.85, f * 0.36, f * 0.05, [218, 62, 108], [156, 26, 62], [86, 18, 38], pad);
    rrect(buf, s, s, f * 0.22, f * 0.16, f * 0.80, f * 0.31, f * 0.025, [252, 248, 240], [228, 222, 208]);
    if belted {
        rrect_outline(buf, s, s, f * 0.43, f * 0.08, f * 0.57, f * 0.90, f * 0.03, [158, 96, 44], [98, 52, 20], [56, 30, 12], pad * 0.8);
        rrect_outline(buf, s, s, f * 0.38, f * 0.39, f * 0.62, f * 0.60, f * 0.04, [255, 218, 86], [216, 148, 22], [116, 76, 14], pad * 0.8);
        rrect(buf, s, s, f * 0.44, f * 0.45, f * 0.56, f * 0.54, f * 0.02, [118, 68, 28], [86, 46, 16]);
    }
}

pub fn render_icon_rgba(id: IconId, size: u32) -> Vec<u8> {
    let mut b = vec![0u8; (size * size * 4) as usize];
    let f = size as f32;
    let pad = (f * 0.022).max(1.0);
    match id {
        IconId::Add | IconId::Archive => return brand_logo_rgba(size),
        IconId::Extract => draw_book_stack(&mut b, size, false),
        IconId::ExtractTo => {
            rrect_outline(&mut b, size, size, f * 0.12, f * 0.22, f * 0.48, f * 0.40, f * 0.05, [186, 224, 255], [134, 188, 242], [44, 90, 148], pad);
            rrect_outline(&mut b, size, size, f * 0.12, f * 0.30, f * 0.88, f * 0.82, f * 0.05, [164, 212, 255], [104, 168, 232], [44, 90, 148], pad);
            rrect_outline(&mut b, size, size, f * 0.24, f * 0.14, f * 0.76, f * 0.42, f * 0.03, [252, 254, 255], [228, 238, 248], [130, 162, 198], pad * 0.7);
            rrect_outline(&mut b, size, size, f * 0.10, f * 0.40, f * 0.90, f * 0.84, f * 0.06, [132, 196, 252], [58, 128, 206], [36, 82, 142], pad);
            rrect(&mut b, size, size, f * 0.13, f * 0.43, f * 0.87, f * 0.48, f * 0.02, [210, 236, 255], [156, 208, 252]);
        }
        IconId::Folder => {
            rrect_outline(&mut b, size, size, f * 0.09, f * 0.20, f * 0.45, f * 0.38, f * 0.05, [250, 216, 98], [224, 174, 48], [156, 114, 24], pad);
            rrect_outline(&mut b, size, size, f * 0.09, f * 0.28, f * 0.91, f * 0.82, f * 0.06, [252, 218, 96], [226, 168, 38], [156, 114, 24], pad);
            rrect(&mut b, size, size, f * 0.12, f * 0.31, f * 0.88, f * 0.37, f * 0.02, [255, 238, 164], [250, 218, 98]);
        }
        IconId::Test => {
            rrect_outline(&mut b, size, size, f * 0.18, f * 0.12, f * 0.82, f * 0.88, f * 0.05, [252, 252, 254], [228, 232, 240], [116, 126, 142], pad);
            rrect(&mut b, size, size, f * 0.64, f * 0.12, f * 0.82, f * 0.28, f * 0.02, [206, 214, 226], [182, 192, 206]);
            for y in [0.26, 0.38, 0.50] {
                line_seg(&mut b, size, size, f * 0.28, f * y, f * 0.60, f * y, f * 0.045, [130, 140, 156]);
            }
            line_seg(&mut b, size, size, f * 0.32, f * 0.66, f * 0.45, f * 0.78, f * 0.095, [206, 48, 52]);
            line_seg(&mut b, size, size, f * 0.45, f * 0.78, f * 0.70, f * 0.46, f * 0.095, [36, 168, 74]);
        }
        IconId::View => {
            rrect_outline(&mut b, size, size, f * 0.08, f * 0.20, f * 0.92, f * 0.82, f * 0.06, [54, 158, 78], [28, 108, 48], [20, 66, 34], pad);
            rrect(&mut b, size, size, f * 0.13, f * 0.24, f * 0.49, f * 0.76, f * 0.03, [252, 252, 248], [228, 230, 224]);
            rrect(&mut b, size, size, f * 0.51, f * 0.24, f * 0.87, f * 0.76, f * 0.03, [246, 248, 242], [220, 222, 216]);
            line_seg(&mut b, size, size, f * 0.50, f * 0.24, f * 0.50, f * 0.76, f * 0.03, [140, 150, 144]);
            for y in [0.36, 0.48, 0.60] {
                line_seg(&mut b, size, size, f * 0.19, f * y, f * 0.43, f * y, f * 0.035, [164, 172, 178]);
                line_seg(&mut b, size, size, f * 0.57, f * y, f * 0.81, f * y, f * 0.035, [164, 172, 178]);
            }
            rrect(&mut b, size, size, f * 0.61, f * 0.20, f * 0.71, f * 0.62, f * 0.015, [224, 46, 54], [176, 26, 34]);
        }
        IconId::Delete => {
            rrect_outline(&mut b, size, size, f * 0.24, f * 0.27, f * 0.76, f * 0.88, f * 0.06, [222, 228, 236], [136, 146, 160], [82, 90, 102], pad);
            rrect_outline(&mut b, size, size, f * 0.19, f * 0.18, f * 0.81, f * 0.28, f * 0.04, [238, 242, 248], [168, 176, 188], [82, 90, 102], pad * 0.8);
            rrect_outline(&mut b, size, size, f * 0.39, f * 0.10, f * 0.61, f * 0.19, f * 0.03, [202, 208, 218], [136, 144, 156], [82, 90, 102], pad * 0.7);
            for x in [0.34, 0.45, 0.55, 0.66] {
                line_seg(&mut b, size, size, f * x, f * 0.36, f * x, f * 0.79, f * 0.05, [92, 100, 112]);
            }
        }
        IconId::Find => {
            line_seg(&mut b, size, size, f * 0.58, f * 0.58, f * 0.88, f * 0.88, f * 0.14, [36, 52, 86]);
            line_seg(&mut b, size, size, f * 0.60, f * 0.58, f * 0.87, f * 0.85, f * 0.07, [68, 96, 146]);
            disc(&mut b, size, size, f * 0.42, f * 0.42, f * 0.31, [118, 128, 144]);
            disc(&mut b, size, size, f * 0.42, f * 0.42, f * 0.29, [234, 240, 248]);
            disc(&mut b, size, size, f * 0.42, f * 0.42, f * 0.22, [132, 202, 250]);
            disc(&mut b, size, size, f * 0.36, f * 0.36, f * 0.09, [218, 244, 255]);
        }
        IconId::Wizard => {
            line_seg(&mut b, size, size, f * 0.16, f * 0.84, f * 0.64, f * 0.36, f * 0.11, [26, 28, 34]);
            line_seg(&mut b, size, size, f * 0.58, f * 0.42, f * 0.70, f * 0.30, f * 0.11, [246, 248, 252]);
            sparkle(&mut b, size, f * 0.76, f * 0.24, f * 0.14, f * 0.04, [240, 244, 255]);
            sparkle(&mut b, size, f * 0.44, f * 0.20, f * 0.11, f * 0.035, [255, 240, 178]);
            sparkle(&mut b, size, f * 0.82, f * 0.52, f * 0.10, f * 0.032, [240, 246, 255]);
        }
        IconId::Info => {
            disc(&mut b, size, size, f * 0.50, f * 0.50, f * 0.40, [96, 108, 134]);
            disc(&mut b, size, size, f * 0.50, f * 0.50, f * 0.38, [238, 242, 250]);
            disc(&mut b, size, size, f * 0.50, f * 0.50, f * 0.29, [42, 84, 178]);
            disc(&mut b, size, size, f * 0.46, f * 0.42, f * 0.18, [66, 118, 214]);
            disc(&mut b, size, size, f * 0.50, f * 0.33, f * 0.055, [255, 255, 255]);
            line_seg(&mut b, size, size, f * 0.50, f * 0.46, f * 0.50, f * 0.68, f * 0.095, [255, 255, 255]);
            line_seg(&mut b, size, size, f * 0.43, f * 0.68, f * 0.57, f * 0.68, f * 0.055, [255, 255, 255]);
        }
        IconId::Repair => {
            rrect_outline(&mut b, size, size, f * 0.18, f * 0.14, f * 0.82, f * 0.86, f * 0.07, [60, 192, 86], [26, 122, 48], [18, 72, 32], pad);
            rrect(&mut b, size, size, f * 0.24, f * 0.20, f * 0.32, f * 0.80, f * 0.02, [134, 224, 152], [92, 188, 112]);
            rrect(&mut b, size, size, f * 0.35, f * 0.30, f * 0.74, f * 0.70, f * 0.04, [246, 248, 242], [220, 228, 216]);
            line_seg(&mut b, size, size, f * 0.41, f * 0.50, f * 0.68, f * 0.50, f * 0.10, [218, 52, 56]);
            line_seg(&mut b, size, size, f * 0.545, f * 0.365, f * 0.545, f * 0.635, f * 0.10, [218, 52, 56]);
        }
        IconId::Comment => {
            rrect(&mut b, size, size, f * 0.14, f * 0.20, f * 0.86, f * 0.68, f * 0.10, [252, 228, 128], [234, 188, 62]);
            line_seg(&mut b, size, size, f * 0.28, f * 0.36, f * 0.72, f * 0.36, f * 0.06, [98, 72, 24]);
            line_seg(&mut b, size, size, f * 0.28, f * 0.50, f * 0.62, f * 0.50, f * 0.06, [98, 72, 24]);
            line_seg(&mut b, size, size, f * 0.34, f * 0.68, f * 0.24, f * 0.82, f * 0.10, [234, 188, 62]);
        }
        IconId::Protect => {
            rrect(&mut b, size, size, f * 0.20, f * 0.16, f * 0.80, f * 0.64, f * 0.14, [66, 152, 236], [28, 92, 178]);
            disc(&mut b, size, size, f * 0.50, f * 0.66, f * 0.22, [34, 102, 188]);
            line_seg(&mut b, size, size, f * 0.36, f * 0.48, f * 0.47, f * 0.60, f * 0.08, [255, 255, 255]);
            line_seg(&mut b, size, size, f * 0.47, f * 0.60, f * 0.66, f * 0.36, f * 0.08, [255, 255, 255]);
        }
        IconId::Lock | IconId::Encrypted => {
            ring(&mut b, size, size, f * 0.50, f * 0.34, f * 0.22, f * 0.14, [212, 174, 62]);
            rrect(&mut b, size, size, f * 0.22, f * 0.38, f * 0.78, f * 0.84, f * 0.07, [242, 198, 68], [192, 138, 28]);
            disc(&mut b, size, size, f * 0.50, f * 0.56, f * 0.06, [74, 48, 12]);
            line_seg(&mut b, size, size, f * 0.50, f * 0.58, f * 0.50, f * 0.70, f * 0.06, [74, 48, 12]);
        }
        IconId::Sfx => {
            rrect(&mut b, size, size, f * 0.14, f * 0.36, f * 0.86, f * 0.84, f * 0.06, [206, 154, 88], [156, 108, 48]);
            rrect(&mut b, size, size, f * 0.22, f * 0.16, f * 0.78, f * 0.44, f * 0.05, [214, 72, 92], [62, 146, 224]);
        }
        IconId::Convert => {
            line_seg(&mut b, size, size, f * 0.18, f * 0.34, f * 0.78, f * 0.34, f * 0.10, [214, 76, 82]);
            line_seg(&mut b, size, size, f * 0.66, f * 0.22, f * 0.82, f * 0.34, f * 0.09, [214, 76, 82]);
            line_seg(&mut b, size, size, f * 0.66, f * 0.46, f * 0.82, f * 0.34, f * 0.09, [214, 76, 82]);
            line_seg(&mut b, size, size, f * 0.22, f * 0.66, f * 0.82, f * 0.66, f * 0.10, [56, 148, 228]);
            line_seg(&mut b, size, size, f * 0.34, f * 0.54, f * 0.18, f * 0.66, f * 0.09, [56, 148, 228]);
            line_seg(&mut b, size, size, f * 0.34, f * 0.78, f * 0.18, f * 0.66, f * 0.09, [56, 148, 228]);
        }
        IconId::Benchmark => {
            disc(&mut b, size, size, f * 0.50, f * 0.52, f * 0.36, [238, 242, 248]);
            ring(&mut b, size, size, f * 0.50, f * 0.52, f * 0.38, f * 0.31, [74, 128, 198]);
            line_seg(&mut b, size, size, f * 0.50, f * 0.52, f * 0.72, f * 0.30, f * 0.07, [214, 54, 54]);
            disc(&mut b, size, size, f * 0.50, f * 0.52, f * 0.06, [44, 54, 68]);
        }
        IconId::VirusScan => {
            disc(&mut b, size, size, f * 0.50, f * 0.50, f * 0.36, [48, 174, 88]);
            disc(&mut b, size, size, f * 0.50, f * 0.52, f * 0.14, [214, 54, 54]);
            line_seg(&mut b, size, size, f * 0.28, f * 0.28, f * 0.72, f * 0.72, f * 0.08, [255, 255, 255]);
        }
        IconId::Report | IconId::File => {
            rrect(&mut b, size, size, f * 0.20, f * 0.12, f * 0.80, f * 0.88, f * 0.05, [242, 244, 248], [210, 216, 226]);
            for y in [0.32, 0.48, 0.64] {
                line_seg(&mut b, size, size, f * 0.32, f * y, f * 0.68, f * y, f * 0.05, [92, 118, 154]);
            }
        }
        IconId::Print => {
            rrect(&mut b, size, size, f * 0.28, f * 0.14, f * 0.72, f * 0.36, f * 0.03, [238, 240, 244], [210, 214, 220]);
            rrect(&mut b, size, size, f * 0.14, f * 0.34, f * 0.86, f * 0.68, f * 0.06, [120, 128, 140], [82, 90, 102]);
            rrect(&mut b, size, size, f * 0.28, f * 0.56, f * 0.72, f * 0.86, f * 0.03, [248, 248, 250], [224, 226, 232]);
        }
        IconId::Exit => {
            disc(&mut b, size, size, f * 0.50, f * 0.50, f * 0.36, [218, 56, 66]);
            line_seg(&mut b, size, size, f * 0.34, f * 0.34, f * 0.66, f * 0.66, f * 0.10, [255, 255, 255]);
            line_seg(&mut b, size, size, f * 0.66, f * 0.34, f * 0.34, f * 0.66, f * 0.10, [255, 255, 255]);
        }
        IconId::UpLevel => {
            rrect_outline(&mut b, size, size, f * 0.10, f * 0.22, f * 0.44, f * 0.36, f * 0.04, [250, 216, 98], [224, 174, 48], [156, 114, 24], pad);
            rrect_outline(&mut b, size, size, f * 0.10, f * 0.30, f * 0.90, f * 0.84, f * 0.05, [252, 218, 96], [226, 168, 38], [156, 114, 24], pad);
            line_seg(&mut b, size, size, f * 0.48, f * 0.72, f * 0.48, f * 0.40, f * 0.10, [48, 128, 218]);
            line_seg(&mut b, size, size, f * 0.33, f * 0.52, f * 0.48, f * 0.37, f * 0.09, [48, 128, 218]);
            line_seg(&mut b, size, size, f * 0.63, f * 0.52, f * 0.48, f * 0.37, f * 0.09, [48, 128, 218]);
        }
        IconId::KeyIcon => {
            ring(&mut b, size, size, f * 0.28, f * 0.50, f * 0.19, f * 0.09, [206, 212, 222]);
            line_seg(&mut b, size, size, f * 0.44, f * 0.50, f * 0.86, f * 0.50, f * 0.09, [206, 212, 222]);
            line_seg(&mut b, size, size, f * 0.68, f * 0.50, f * 0.68, f * 0.67, f * 0.075, [206, 212, 222]);
            line_seg(&mut b, size, size, f * 0.81, f * 0.50, f * 0.81, f * 0.65, f * 0.075, [206, 212, 222]);
        }
        IconId::AboutBanner => return render_about_banner(size, size / 4),
    }
    b
}

pub fn render_about_banner(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let t = y as f32 / (h.max(1) - 1) as f32;
        let (r, g, bl) = if t < 0.65 {
            let k = t / 0.65;
            (
                (28.0 * (1.0 - k) + 218.0 * k) as u8,
                (54.0 * (1.0 - k) + 108.0 * k) as u8,
                (118.0 * (1.0 - k) + 52.0 * k) as u8,
            )
        } else {
            let k = (t - 0.65) / 0.35;
            (
                (22.0 * (1.0 - k) + 14.0 * k) as u8,
                (44.0 * (1.0 - k) + 32.0 * k) as u8,
                (82.0 * (1.0 - k) + 64.0 * k) as u8,
            )
        };
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            b[idx] = r;
            b[idx + 1] = g;
            b[idx + 2] = bl;
            b[idx + 3] = 255;
        }
    }
    disc(&mut b, w, h, w as f32 * 0.72, h as f32 * 0.58, h as f32 * 0.24, [252, 206, 88]);
    for row in 0..5 {
        let ry = h as f32 * (0.68 + row as f32 * 0.06);
        let half = (h as f32 * 0.22) * (1.0 - row as f32 * 0.14);
        line_seg(&mut b, w, h, w as f32 * 0.72 - half, ry, w as f32 * 0.72 + half, ry, 2.0, [250, 198, 92]);
    }
    let book_sz = h.saturating_sub(16);
    let books = brand_logo_rgba(book_sz);
    for by in 0..book_sz {
        for bx in 0..book_sz {
            let si = ((by * book_sz + bx) * 4) as usize;
            let a = books[si + 3] as f32 / 255.0;
            if a > 0.0 {
                px(&mut b, w, h, (bx + 18) as i32, (by + 8) as i32, [books[si], books[si + 1], books[si + 2]], a);
            }
        }
    }
    b
}
