use egui::{ColorImage, TextureHandle, TextureOptions};
use rarust_core::config::Language;

use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerEncoding {
    Utf8,
    WindowsAnsi1254,
    DosOem857,
    Utf16Le,
    HexDump,
    Image,
}

pub struct ViewerDialogState {
    pub open: bool,
    pub title: String,
    pub raw_bytes: Vec<u8>,
    pub decoded_text: String,
    pub encoding: ViewerEncoding,
    pub word_wrap: bool,
    pub font_size: f32,
    pub find_query: String,
    pub find_open: bool,
    pub find_offset: usize,
    pub image_tex: Option<TextureHandle>,
    pub image_size: [usize; 2],
}

impl Default for ViewerDialogState {
    fn default() -> Self {
        Self {
            open: false,
            title: String::new(),
            raw_bytes: Vec::new(),
            decoded_text: String::new(),
            encoding: ViewerEncoding::Utf8,
            word_wrap: false,
            font_size: 13.5,
            find_query: String::new(),
            find_open: false,
            find_offset: 0,
            image_tex: None,
            image_size: [0, 0],
        }
    }
}

impl ViewerDialogState {
    pub fn open_bytes(&mut self, ctx: &egui::Context, title: String, bytes: Vec<u8>, word_wrap: bool, font_size: f32) {
        self.title = title.clone();
        self.word_wrap = word_wrap;
        self.font_size = font_size;
        self.find_offset = 0;
        self.image_tex = None;
        self.raw_bytes = bytes;

        let lower = title.to_ascii_lowercase();
        let looks_img = lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".bmp")
            || lower.ends_with(".gif")
            || lower.ends_with(".ico");
        if looks_img {
            if let Ok(dyn_img) = image::load_from_memory(&self.raw_bytes) {
                let rgba = dyn_img.to_rgba8();
                let w = rgba.width() as usize;
                let h = rgba.height() as usize;
                let cimg = ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
                self.image_tex = Some(ctx.load_texture("viewer_img", cimg, TextureOptions::LINEAR));
                self.image_size = [w, h];
                self.encoding = ViewerEncoding::Image;
                self.open = true;
                return;
            }
        }

        if self.raw_bytes.starts_with(&[0xFF, 0xFE]) {
            self.encoding = ViewerEncoding::Utf16Le;
        } else if std::str::from_utf8(&self.raw_bytes).is_ok() {
            self.encoding = ViewerEncoding::Utf8;
        } else if self.raw_bytes.iter().take(512).filter(|&&b| b == 0).count() > 8 {
            self.encoding = ViewerEncoding::HexDump;
        } else {
            self.encoding = ViewerEncoding::WindowsAnsi1254;
        }
        self.redecode();
        self.open = true;
    }

    pub fn redecode(&mut self) {
        self.decoded_text = match self.encoding {
            ViewerEncoding::Utf8 => String::from_utf8_lossy(&self.raw_bytes).to_string(),
            ViewerEncoding::WindowsAnsi1254 => decode_cp1254(&self.raw_bytes),
            ViewerEncoding::DosOem857 => decode_cp857(&self.raw_bytes),
            ViewerEncoding::Utf16Le => {
                let slice = if self.raw_bytes.starts_with(&[0xFF, 0xFE]) {
                    &self.raw_bytes[2..]
                } else {
                    &self.raw_bytes
                };
                let units: Vec<u16> = slice
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            ViewerEncoding::HexDump => format_hexdump(&self.raw_bytes),
            ViewerEncoding::Image => format!("Image: {}x{} ({} bytes)", self.image_size[0], self.image_size[1], self.raw_bytes.len()),
        };
    }

    pub fn show(&mut self, ctx: &egui::Context, lang: Language) {
        if !self.open {
            return;
        }
        let mut win_open = self.open;
        let title = format!("RaRust Viewer — {}", self.title);
        egui::Window::new(title)
            .open(&mut win_open)
            .resizable(true)
            .default_width(680.0)
            .default_height(480.0)
            .default_pos([210.0, 105.0])
            .show(ctx, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button(tr(lang, "menu_file"), |ui| {
                        if ui.button(format!("{} (Esc)", tr(lang, "exit"))).clicked() {
                            self.open = false;
                            ui.close();
                        }
                    });
                    ui.menu_button(tr(lang, "ui_edit"), |ui| {
                        if ui.button(format!("{} (Ctrl+C)", tr(lang, "copy"))).clicked() {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(self.decoded_text.clone());
                            }
                            ui.close();
                        }
                        if ui.button(format!("{} (Ctrl+F)", tr(lang, "tb_find"))).clicked() {
                            self.find_open = !self.find_open;
                            ui.close();
                        }
                        if ui.button(tr(lang, "ui_find_next_f3")).clicked() {
                            self.find_next();
                            ui.close();
                        }
                    });
                    ui.menu_button(tr(lang, "ui_view"), |ui| {
                        for (enc, lbl) in [
                            (ViewerEncoding::Utf8, "UTF-8"),
                            (ViewerEncoding::WindowsAnsi1254, "Windows (ANSI / TR)"),
                            (ViewerEncoding::DosOem857, "DOS (OEM 857)"),
                            (ViewerEncoding::Utf16Le, "Unicode UTF-16LE"),
                            (ViewerEncoding::HexDump, "Hexadecimal"),
                        ] {
                            if ui.selectable_label(self.encoding == enc, lbl).clicked() {
                                self.encoding = enc;
                                self.redecode();
                                ui.close();
                            }
                        }
                        if self.image_tex.is_some()
                            && ui.selectable_label(self.encoding == ViewerEncoding::Image, tr(lang, "ui_image")).clicked()
                        {
                            self.encoding = ViewerEncoding::Image;
                            ui.close();
                        }
                        ui.separator();
                        ui.checkbox(&mut self.word_wrap, tr(lang, "ui_word_wrap_ctrl_s"));
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "ui_font_size"));
                            ui.add(egui::DragValue::new(&mut self.font_size).range(9.0..=28.0).speed(0.5));
                        });
                    });
                });

                if self.find_open {
                    ui.horizontal(|ui| {
                        ui.label(tr(lang, "tb_find"));
                        let resp = ui.text_edit_singleline(&mut self.find_query);
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            self.find_next();
                        }
                        if ui.button(tr(lang, "ui_next_2")).clicked() {
                            self.find_next();
                        }
                    });
                }
                ui.separator();

                if self.encoding == ViewerEncoding::Image {
                    if let Some(ref tex) = self.image_tex {
                        egui::ScrollArea::both().show(ui, |ui| {
                            ui.image(egui::load::SizedTexture::new(tex.id(), tex.resolution_vec2()));
                        });
                    }
                } else {
                    let font = egui::FontId::monospace(self.font_size);
                    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        let mut text_ref = self.decoded_text.as_str();
                        let edit = egui::TextEdit::multiline(&mut text_ref)
                            .font(font)
                            .desired_width(if self.word_wrap { f32::INFINITY } else { 2000.0 })
                            .lock_focus(true);
                        ui.add_sized(ui.available_size(), edit);
                    });
                }
            });

        if !win_open {
            self.open = false;
        }
    }

    fn find_next(&mut self) {
        if self.find_query.is_empty() || self.decoded_text.is_empty() {
            return;
        }
        let hay = self.decoded_text.to_lowercase();
        let needle = self.find_query.to_lowercase();
        let start = self.find_offset.min(hay.len());
        if let Some(pos) = hay[start..].find(&needle) {
            self.find_offset = start + pos + needle.len();
        } else if let Some(pos) = hay.find(&needle) {
            self.find_offset = pos + needle.len();
        }
    }
}

fn decode_cp1254(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0xD0 => 'Ğ',
            0xDD => 'İ',
            0xDE => 'Ş',
            0xF0 => 'ğ',
            0xFD => 'ı',
            0xFE => 'ş',
            0xC7 => 'Ç',
            0xE7 => 'ç',
            0xD6 => 'Ö',
            0xF6 => 'ö',
            0xDC => 'Ü',
            0xFC => 'ü',
            _ => b as char,
        })
        .collect()
}

fn decode_cp857(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80 => 'Ç',
            0x87 => 'ç',
            0x81 => 'ü',
            0x9A => 'Ü',
            0x94 => 'ö',
            0x99 => 'Ö',
            0xA6 => 'Ğ',
            0xA7 => 'ğ',
            0x9E => 'Ş',
            0x9F => 'ş',
            0x8D => 'ı',
            0x98 => 'İ',
            _ => b as char,
        })
        .collect()
}

fn format_hexdump(bytes: &[u8]) -> String {
    let cap = bytes.len().min(512 * 1024);
    let mut out = String::new();
    for (row_idx, chunk) in bytes[..cap].chunks(16).enumerate() {
        out.push_str(&format!("{:08X}  ", row_idx * 16));
        for i in 0..16 {
            if let Some(&b) = chunk.get(i) {
                out.push_str(&format!("{b:02X} "));
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for &b in chunk {
            let c = if (0x20..=0x7E).contains(&b) { b as char } else { '.' };
            out.push(c);
        }
        out.push_str("|\n");
    }
    if bytes.len() > cap {
        out.push_str(&format!("\n... ({} bytes truncated in hex preview)\n", bytes.len() - cap));
    }
    out
}
