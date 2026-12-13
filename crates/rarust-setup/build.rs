use std::env;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

fn blend_pixel(buf: &mut [u8], w: u32, h: u32, x: i32, y: i32, r: u8, g: u8, b: u8, a: f32) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || a <= 0.0 {
        return;
    }
    let idx = ((y as u32 * w + x as u32) * 4) as usize;
    let a = a.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    buf[idx] = (r as f32 * a + buf[idx] as f32 * inv).round() as u8;
    buf[idx + 1] = (g as f32 * a + buf[idx + 1] as f32 * inv).round() as u8;
    buf[idx + 2] = (b as f32 * a + buf[idx + 2] as f32 * inv).round() as u8;
    let out_a = a + (buf[idx + 3] as f32 / 255.0) * inv;
    buf[idx + 3] = (out_a * 255.0).round() as u8;
}

fn fill_round_rect(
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
    let height = (y1 - y0).max(1.0);

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let cx = px as f32 + 0.5;
            let cy = py as f32 + 0.5;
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
            let dist = if qx > 0.0 && qy > 0.0 {
                (qx * qx + qy * qy).sqrt() - rad
            } else {
                (x0 - cx).max(cx - x1).max(y0 - cy).max(cy - y1)
            };
            if dist < 0.7 {
                let cov = (0.7 - dist).clamp(0.0, 1.0);
                let t = ((cy - y0) / height).clamp(0.0, 1.0);
                let r = (c1[0] as f32 * (1.0 - t) + c2[0] as f32 * t) as u8;
                let g = (c1[1] as f32 * (1.0 - t) + c2[1] as f32 * t) as u8;
                let b = (c1[2] as f32 * (1.0 - t) + c2[2] as f32 * t) as u8;
                blend_pixel(buf, w, h, px, py, r, g, b, cov);
            }
        }
    }
}

fn render_rarust_books(size: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.14,
        s * 0.78,
        s * 0.88,
        s * 0.90,
        s * 0.06,
        [20, 20, 20],
        [0, 0, 0],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.10,
        s * 0.62,
        s * 0.86,
        s * 0.86,
        s * 0.05,
        [68, 178, 92],
        [36, 124, 58],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.22,
        s * 0.67,
        s * 0.82,
        s * 0.81,
        s * 0.03,
        [244, 240, 224],
        [220, 212, 192],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.14,
        s * 0.38,
        s * 0.88,
        s * 0.61,
        s * 0.05,
        [56, 146, 228],
        [26, 94, 176],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.26,
        s * 0.43,
        s * 0.84,
        s * 0.56,
        s * 0.03,
        [246, 244, 232],
        [224, 218, 200],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.12,
        s * 0.13,
        s * 0.84,
        s * 0.37,
        s * 0.05,
        [214, 72, 92],
        [156, 36, 56],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.24,
        s * 0.18,
        s * 0.80,
        s * 0.32,
        s * 0.03,
        [248, 244, 234],
        [228, 220, 204],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.42,
        s * 0.08,
        s * 0.58,
        s * 0.90,
        s * 0.03,
        [154, 96, 46],
        [102, 58, 24],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.38,
        s * 0.40,
        s * 0.62,
        s * 0.59,
        s * 0.04,
        [252, 208, 66],
        [212, 148, 24],
    );
    fill_round_rect(
        &mut buf,
        size,
        size,
        s * 0.44,
        s * 0.45,
        s * 0.56,
        s * 0.54,
        s * 0.02,
        [124, 74, 34],
        [96, 54, 22],
    );
    buf
}

fn write_ico(path: &Path) -> std::io::Result<()> {
    let sizes = [16u32, 32, 48, 256];
    let mut pngs = Vec::new();
    for &sz in &sizes {
        let rgba = render_rarust_books(sz);
        let mut out = Vec::new();
        {
            let img = image::RgbaImage::from_raw(sz, sz, rgba).expect("rgba");
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .expect("encode png");
        }
        pngs.push((sz, out));
    }

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(pngs.len() as u16).to_le_bytes());

    let mut offset = 6 + pngs.len() * 16;
    for (sz, data) in &pngs {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.push(dim);
        ico.push(dim);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in pngs {
        ico.extend_from_slice(&data);
    }
    let mut f = File::create(path)?;
    f.write_all(&ico)
}

fn find_windres() -> Option<PathBuf> {
    let candidates = [
        r"C:\Users\tadam\.local\share\mingw64\bin\windres.exe",
        "windres.exe",
        "windres",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() || Command::new(c).arg("--version").output().is_ok() {
            return Some(p);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let ico_path = out_dir.join("rarust_setup.ico");
    write_ico(&ico_path).expect("write rarust_setup.ico");

    let rc_path = out_dir.join("rarust_setup.rc");
    let rc_content = format!(
        "1 ICON \"{}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION 7,23,0,0\n\
         PRODUCTVERSION 7,23,0,0\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904E4\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"RaRust\"\n\
               VALUE \"FileDescription\", \"RaRust 7.23 Setup & Uninstaller\"\n\
               VALUE \"FileVersion\", \"7.23\"\n\
               VALUE \"ProductName\", \"RaRust\"\n\
               VALUE \"ProductVersion\", \"7.23\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x0409, 1252\n\
           END\n\
         END\n",
        ico_path.to_string_lossy().replace('\\', "\\\\"),
    );
    std::fs::write(&rc_path, rc_content).expect("write rarust_setup.rc");

    if let Some(windres) = find_windres() {
        let obj_path = out_dir.join("rarust_setup_res.o");
        let status = Command::new(&windres)
            .arg(&rc_path)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&obj_path)
            .status();
        if let Ok(st) = status {
            if st.success() && obj_path.exists() {
                println!("cargo:rustc-link-arg={}", obj_path.display());
            }
        }
    }
}
