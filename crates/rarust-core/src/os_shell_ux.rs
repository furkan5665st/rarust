use std::path::{Path, PathBuf};

#[cfg(windows)]
pub fn load_file_icon_rgba(
    path: Option<&Path>,
    file_name: &str,
    is_dir: bool,
) -> Option<(u32, u32, Vec<u8>)> {
    win_impl::load_file_icon_rgba(path, file_name, is_dir)
}

#[cfg(not(windows))]
pub fn load_file_icon_rgba(
    _path: Option<&Path>,
    _file_name: &str,
    _is_dir: bool,
) -> Option<(u32, u32, Vec<u8>)> {
    None
}

#[cfg(windows)]
pub fn start_drag_drop_files(paths: &[PathBuf], allow_move: bool) -> anyhow::Result<bool> {
    win_impl::start_drag_drop_files(paths, allow_move)
}

#[cfg(not(windows))]
pub fn start_drag_drop_files(_paths: &[PathBuf], _allow_move: bool) -> anyhow::Result<bool> {
    Ok(false)
}

pub fn resolve_launch_working_dir(path: &Path) -> Option<PathBuf> {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

#[cfg(windows)]
pub fn open_with_os_default(path: &Path) -> anyhow::Result<()> {
    win_impl::open_with_os_default(path)
}

#[cfg(not(windows))]
pub fn open_with_os_default(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        anyhow::bail!("File does not exist: {}", path.display());
    }
    let mut is_exec = false;
    if let Ok(mut f) = std::fs::File::open(path) {
        use std::io::Read;
        let mut head = [0u8; 4];
        if let Ok(n) = f.read(&mut head) {
            if (n >= 4 && &head == b"\x7FELF") || (n >= 2 && &head[..2] == b"#!") {
                is_exec = true;
            }
        }
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "sh" | "appimage" | "bin" | "run") {
        is_exec = true;
    }
    let work_dir = resolve_launch_working_dir(path);
    if is_exec {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        }
        let mut cmd = std::process::Command::new(path);
        if let Some(ref wd) = work_dir {
            cmd.current_dir(wd);
        }
        if cmd.spawn().is_ok() {
            return Ok(());
        }
    }
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(path);
    if let Some(ref wd) = work_dir {
        cmd.current_dir(wd);
    }
    cmd.spawn()?;
    Ok(())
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
    rrect(
        buf,
        w,
        h,
        x0 - pad,
        y0 - pad,
        x1 + pad,
        y1 + pad,
        rad + pad,
        border,
        border,
    );
    rrect(buf, w, h, x0, y0, x1, y1, rad, c1, c2);
}

fn disc(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, r: f32, col: [u8; 3]) {
    let min_x = (cx - r - 1.0).floor() as i32;
    let max_x = (cx + r + 1.0).ceil() as i32;
    let min_y = (cy - r - 1.0).floor() as i32;
    let max_y = (cy + r + 1.0).ceil() as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let d = (((x as f32 + 0.5) - cx).powi(2) + ((y as f32 + 0.5) - cy).powi(2)).sqrt() - r;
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
    half_w: f32,
    col: [u8; 3],
) {
    let min_x = x0.min(x1).floor() as i32 - (half_w.ceil() as i32 + 1);
    let max_x = x0.max(x1).ceil() as i32 + (half_w.ceil() as i32 + 1);
    let min_y = y0.min(y1).floor() as i32 - (half_w.ceil() as i32 + 1);
    let max_y = y0.max(y1).ceil() as i32 + (half_w.ceil() as i32 + 1);
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = (dx * dx + dy * dy).max(1e-5);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px_x = x as f32 + 0.5;
            let px_y = y as f32 + 0.5;
            let t = (((px_x - x0) * dx + (px_y - y0) * dy) / len2).clamp(0.0, 1.0);
            let proj_x = x0 + dx * t;
            let proj_y = y0 + dy * t;
            let d = ((px_x - proj_x).powi(2) + (px_y - proj_y).powi(2)).sqrt() - half_w;
            if d < 0.7 {
                px(buf, w, h, x, y, col, (0.7 - d).clamp(0.0, 1.0));
            }
        }
    }
}

fn tri(
    buf: &mut [u8],
    w: u32,
    h: u32,
    a: [f32; 2],
    b: [f32; 2],
    c: [f32; 2],
    col: [u8; 3],
) {
    let min_x = a[0].min(b[0]).min(c[0]).floor().max(0.0) as i32;
    let max_x = a[0].max(b[0]).max(c[0]).ceil().min((w - 1) as f32) as i32;
    let min_y = a[1].min(b[1]).min(c[1]).floor().max(0.0) as i32;
    let max_y = a[1].max(b[1]).max(c[1]).ceil().min((h - 1) as f32) as i32;
    let edge = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| -> f32 {
        (r[0] - p[0]) * (q[1] - p[1]) - (r[1] - p[1]) * (q[0] - p[0])
    };
    let area = edge(a, b, c);
    if area.abs() < 1e-4 {
        return;
    }
    let sign = area.signum();
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let w0 = edge(b, c, p) * sign;
            let w1 = edge(c, a, p) * sign;
            let w2 = edge(a, b, p) * sign;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                px(buf, w, h, x, y, col, 1.0);
            }
        }
    }
}

fn draw_gear(
    buf: &mut [u8],
    s: u32,
    cx: f32,
    cy: f32,
    outer_r: f32,
    inner_r: f32,
    hole_r: f32,
    teeth: u32,
    col: [u8; 3],
    hole_col: [u8; 3],
) {
    let tooth_w = (outer_r * 0.22).max(1.0);
    for t in 0..teeth {
        let ang = (t as f32) * std::f32::consts::TAU / (teeth as f32);
        let x1 = cx + ang.cos() * outer_r;
        let y1 = cy + ang.sin() * outer_r;
        line_seg(buf, s, s, cx, cy, x1, y1, tooth_w, col);
    }
    disc(buf, s, s, cx, cy, inner_r, col);
    disc(buf, s, s, cx, cy, hole_r, hole_col);
}

fn draw_doc_sheet(
    buf: &mut [u8],
    s: u32,
    c1: [u8; 3],
    c2: [u8; 3],
    border: [u8; 3],
    band: Option<[u8; 3]>,
) {
    let f = s as f32;
    let pad = (f * 0.04).max(1.0);
    let rad = (f * 0.06).max(1.0);
    rrect_outline(
        buf,
        s,
        s,
        f * 0.16,
        f * 0.09,
        f * 0.84,
        f * 0.91,
        rad,
        c1,
        c2,
        border,
        pad,
    );
    if let Some(bcol) = band {
        rrect(
            buf,
            s,
            s,
            f * 0.16,
            f * 0.09,
            f * 0.84,
            f * 0.25,
            rad * 0.8,
            bcol,
            bcol,
        );
    } else {
        rrect(
            buf,
            s,
            s,
            f * 0.66,
            f * 0.09,
            f * 0.84,
            f * 0.27,
            rad * 0.4,
            border,
            c2,
        );
    }
}

pub fn render_extension_fallback_icon(file_name: &str, size: u32) -> Vec<u8> {
    let s = size.max(16);
    let mut buf = vec![0u8; (s * s * 4) as usize];
    let f = s as f32;
    let pad = (f * 0.04).max(1.0);
    let lw = (f * 0.045).max(1.0);
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "exe" | "msi" | "bat" | "cmd" | "sh" | "bin" | "appimage" => {
            rrect_outline(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.09,
                f * 0.14,
                f * 0.91,
                f * 0.86,
                (f * 0.07).max(1.0),
                [234, 242, 252],
                [204, 218, 240],
                [36, 74, 134],
                pad,
            );
            rrect(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.09,
                f * 0.14,
                f * 0.91,
                f * 0.34,
                (f * 0.06).max(1.0),
                [52, 128, 224],
                [30, 90, 178],
            );
            disc(buf.as_mut_slice(), s, s, f * 0.20, f * 0.24, (f * 0.035).max(1.0), [248, 252, 255]);
            disc(buf.as_mut_slice(), s, s, f * 0.31, f * 0.24, (f * 0.035).max(1.0), [248, 252, 255]);
            tri(
                buf.as_mut_slice(),
                s,
                s,
                [f * 0.40, f * 0.44],
                [f * 0.40, f * 0.74],
                [f * 0.68, f * 0.59],
                [32, 108, 206],
            );
        }
        "ini" | "cfg" | "conf" | "toml" | "yaml" | "yml" | "json" | "xml" | "lst" => {
            draw_doc_sheet(
                buf.as_mut_slice(),
                s,
                [252, 250, 244],
                [232, 226, 212],
                [122, 110, 92],
                Some([216, 144, 34]),
            );
            for row in [0.38f32, 0.52, 0.66] {
                line_seg(
                    buf.as_mut_slice(),
                    s,
                    s,
                    f * 0.26,
                    f * row,
                    f * 0.60,
                    f * row,
                    lw * 0.75,
                    [116, 124, 136],
                );
            }
            draw_gear(
                buf.as_mut_slice(),
                s,
                f * 0.69,
                f * 0.71,
                f * 0.22,
                f * 0.15,
                f * 0.065,
                6,
                [76, 98, 124],
                [244, 242, 234],
            );
        }
        "dll" | "so" | "sys" => {
            rrect_outline(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.11,
                f * 0.12,
                f * 0.89,
                f * 0.88,
                (f * 0.08).max(1.0),
                [236, 240, 250],
                [208, 214, 232],
                [82, 92, 128],
                pad,
            );
            draw_gear(
                buf.as_mut_slice(),
                s,
                f * 0.42,
                f * 0.58,
                f * 0.25,
                f * 0.17,
                f * 0.075,
                6,
                [66, 92, 148],
                [226, 230, 244],
            );
            draw_gear(
                buf.as_mut_slice(),
                s,
                f * 0.67,
                f * 0.36,
                f * 0.18,
                f * 0.12,
                f * 0.055,
                6,
                [214, 144, 34],
                [226, 230, 244],
            );
        }
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" => {
            rrect_outline(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.09,
                f * 0.14,
                f * 0.91,
                f * 0.86,
                (f * 0.06).max(1.0),
                [250, 252, 254],
                [230, 234, 242],
                [92, 108, 128],
                pad,
            );
            rrect(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.16,
                f * 0.21,
                f * 0.84,
                f * 0.79,
                (f * 0.02).max(0.5),
                [112, 186, 242],
                [178, 224, 252],
            );
            disc(buf.as_mut_slice(), s, s, f * 0.68, f * 0.34, f * 0.085, [252, 206, 56]);
            tri(
                buf.as_mut_slice(),
                s,
                s,
                [f * 0.16, f * 0.79],
                [f * 0.42, f * 0.44],
                [f * 0.66, f * 0.79],
                [42, 146, 96],
            );
            tri(
                buf.as_mut_slice(),
                s,
                s,
                [f * 0.46, f * 0.79],
                [f * 0.66, f * 0.52],
                [f * 0.84, f * 0.79],
                [30, 114, 76],
            );
        }
        "mp3" | "wav" | "flac" | "ogg" => {
            rrect_outline(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.12,
                f * 0.10,
                f * 0.88,
                f * 0.90,
                (f * 0.12).max(1.0),
                [248, 240, 254],
                [226, 208, 246],
                [128, 72, 174],
                pad,
            );
            let note_col = [164, 44, 176];
            line_seg(buf.as_mut_slice(), s, s, f * 0.41, f * 0.31, f * 0.72, f * 0.24, lw * 1.1, note_col);
            line_seg(buf.as_mut_slice(), s, s, f * 0.41, f * 0.31, f * 0.41, f * 0.68, lw * 0.85, note_col);
            line_seg(buf.as_mut_slice(), s, s, f * 0.72, f * 0.24, f * 0.72, f * 0.62, lw * 0.85, note_col);
            disc(buf.as_mut_slice(), s, s, f * 0.35, f * 0.69, f * 0.095, note_col);
            disc(buf.as_mut_slice(), s, s, f * 0.66, f * 0.63, f * 0.095, note_col);
        }
        "mp4" | "mkv" | "avi" | "mov" => {
            rrect_outline(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.10,
                f * 0.14,
                f * 0.90,
                f * 0.86,
                (f * 0.08).max(1.0),
                [46, 54, 72],
                [28, 34, 48],
                [20, 24, 34],
                pad,
            );
            rrect(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.10,
                f * 0.14,
                f * 0.90,
                f * 0.33,
                (f * 0.06).max(1.0),
                [66, 78, 102],
                [48, 58, 78],
            );
            for sx in [0.22f32, 0.46, 0.70] {
                line_seg(
                    buf.as_mut_slice(),
                    s,
                    s,
                    f * sx,
                    f * 0.31,
                    f * (sx + 0.10),
                    f * 0.16,
                    lw * 0.9,
                    [236, 242, 250],
                );
            }
            tri(
                buf.as_mut_slice(),
                s,
                s,
                [f * 0.40, f * 0.43],
                [f * 0.40, f * 0.75],
                [f * 0.69, f * 0.59],
                [72, 192, 246],
            );
        }
        "rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "html" | "css" => {
            rrect_outline(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.10,
                f * 0.12,
                f * 0.90,
                f * 0.88,
                (f * 0.08).max(1.0),
                [36, 46, 62],
                [22, 28, 40],
                [72, 92, 120],
                pad,
            );
            let brk = [82, 222, 152];
            line_seg(buf.as_mut_slice(), s, s, f * 0.36, f * 0.36, f * 0.21, f * 0.50, lw * 0.9, brk);
            line_seg(buf.as_mut_slice(), s, s, f * 0.21, f * 0.50, f * 0.36, f * 0.64, lw * 0.9, brk);
            line_seg(buf.as_mut_slice(), s, s, f * 0.64, f * 0.36, f * 0.79, f * 0.50, lw * 0.9, brk);
            line_seg(buf.as_mut_slice(), s, s, f * 0.79, f * 0.50, f * 0.64, f * 0.64, lw * 0.9, brk);
            line_seg(
                buf.as_mut_slice(),
                s,
                s,
                f * 0.56,
                f * 0.32,
                f * 0.44,
                f * 0.68,
                lw * 0.85,
                [248, 194, 72],
            );
        }
        "txt" | "md" | "log" | "pdf" | "doc" | "docx" => {
            let band_col = match ext.as_str() {
                "pdf" => [206, 54, 58],
                "doc" | "docx" => [44, 108, 206],
                _ => [64, 138, 166],
            };
            draw_doc_sheet(
                buf.as_mut_slice(),
                s,
                [252, 252, 254],
                [230, 234, 242],
                [112, 124, 142],
                Some(band_col),
            );
            for (row, end_x) in [(0.38f32, 0.74f32), (0.51, 0.74), (0.64, 0.74), (0.77, 0.56)] {
                line_seg(
                    buf.as_mut_slice(),
                    s,
                    s,
                    f * 0.26,
                    f * row,
                    f * end_x,
                    f * row,
                    lw * 0.75,
                    [116, 128, 144],
                );
            }
        }
        _ => {
            draw_doc_sheet(
                buf.as_mut_slice(),
                s,
                [250, 250, 252],
                [226, 230, 238],
                [118, 126, 138],
                None,
            );
        }
    }

    buf
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::{OsStr, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    use windows_sys::Win32::Foundation::{
        DATA_S_SAMEFORMATETC, DV_E_FORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP,
        DRAGDROP_S_USEDEFAULTCURSORS, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_OUTOFMEMORY,
        E_POINTER, GlobalFree, HGLOBAL, OLE_E_ADVISENOTSUPPORTED, POINT, RPC_E_CHANGED_MODE,
        S_FALSE, S_OK,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, HDC, HGDIOBJ, ReleaseDC,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows_sys::Win32::System::Com::{
        DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::Win32::System::Ole::{
        CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DoDragDrop, OleInitialize,
        OleUninitialize,
    };
    use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
    use windows_sys::Win32::UI::Shell::{
        DROPFILES, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
        SHGetFileInfoW, ShellExecuteW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, HICON, ICONINFO, SW_SHOWNORMAL,
    };
    use windows_sys::core::{BOOL, GUID, HRESULT};

    const DATADIR_GET: u32 = 1;

    const IID_IUNKNOWN: GUID = GUID {
        data1: 0x0000_0000,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IENUMFORMATETC: GUID = GUID {
        data1: 0x0000_0103,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDATAOBJECT: GUID = GUID {
        data1: 0x0000_010E,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDROPSOURCE: GUID = GUID {
        data1: 0x0000_0121,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    fn to_wide_os(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn normalize_win_path_str(p: &Path) -> String {
        let abs = if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(p)
        };
        let raw = abs.to_string_lossy().replace('/', "\\");
        raw.trim_start_matches("\\\\?\\").to_string()
    }

    struct HIconGuard(HICON);
    impl Drop for HIconGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DestroyIcon(self.0);
                }
            }
        }
    }

    struct HObjGuard(HGDIOBJ);
    impl Drop for HObjGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteObject(self.0);
                }
            }
        }
    }

    struct DcGuard(HDC);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    ReleaseDC(std::ptr::null_mut(), self.0);
                }
            }
        }
    }

    struct OleInitGuard {
        should_uninit: bool,
    }
    impl OleInitGuard {
        fn init() -> anyhow::Result<Self> {
            let hr = unsafe { OleInitialize(std::ptr::null()) };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                anyhow::bail!("OleInitialize failed with HRESULT 0x{:08X}", hr as u32)
            }
        }
    }
    impl Drop for OleInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    OleUninitialize();
                }
            }
        }
    }

    struct ComRefGuard(*mut c_void);
    impl Drop for ComRefGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtbl = *(self.0 as *const *const IUnknownVtbl);
                    ((*vtbl).release)(self.0);
                }
            }
        }
    }

    fn hicon_to_rgba(hicon: HICON) -> Option<(u32, u32, Vec<u8>)> {
        let mut ii: ICONINFO = unsafe { std::mem::zeroed() };
        if unsafe { GetIconInfo(hicon, &mut ii) } == 0 {
            return None;
        }
        let _color_guard = HObjGuard(ii.hbmColor as HGDIOBJ);
        let _mask_guard = HObjGuard(ii.hbmMask as HGDIOBJ);
        let hdc = DcGuard(unsafe { GetDC(std::ptr::null_mut()) });
        if hdc.0.is_null() {
            return None;
        }

        if !ii.hbmColor.is_null() {
            let mut bm: BITMAP = unsafe { std::mem::zeroed() };
            let got = unsafe {
                GetObjectW(
                    ii.hbmColor as HGDIOBJ,
                    std::mem::size_of::<BITMAP>() as i32,
                    (&mut bm as *mut BITMAP).cast(),
                )
            };
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 512 || bm.bmHeight > 512 {
                return None;
            }
            let w = bm.bmWidth as u32;
            let h = bm.bmHeight as u32;
            let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = bm.bmWidth;
            bmi.bmiHeader.biHeight = -bm.bmHeight;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let lines = unsafe {
                GetDIBits(
                    hdc.0,
                    ii.hbmColor,
                    0,
                    h,
                    pixels.as_mut_ptr().cast(),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            };
            if lines <= 0 {
                return None;
            }
            for chunk in pixels.chunks_exact_mut(4) {
                chunk.swap(0, 2);
            }
            let all_zero_alpha = pixels.chunks_exact(4).all(|chunk| chunk[3] == 0);
            if all_zero_alpha && !ii.hbmMask.is_null() {
                let mut mask_bm: BITMAP = unsafe { std::mem::zeroed() };
                let mgot = unsafe {
                    GetObjectW(
                        ii.hbmMask as HGDIOBJ,
                        std::mem::size_of::<BITMAP>() as i32,
                        (&mut mask_bm as *mut BITMAP).cast(),
                    )
                };
                if mgot != 0 && mask_bm.bmWidth == bm.bmWidth && mask_bm.bmHeight >= bm.bmHeight {
                    let mh = mask_bm.bmHeight as u32;
                    let mut mbmi: BITMAPINFO = unsafe { std::mem::zeroed() };
                    mbmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                    mbmi.bmiHeader.biWidth = mask_bm.bmWidth;
                    mbmi.bmiHeader.biHeight = -mask_bm.bmHeight;
                    mbmi.bmiHeader.biPlanes = 1;
                    mbmi.bmiHeader.biBitCount = 32;
                    mbmi.bmiHeader.biCompression = BI_RGB;
                    let mut mask_pixels = vec![0u8; (w * mh * 4) as usize];
                    let mlines = unsafe {
                        GetDIBits(
                            hdc.0,
                            ii.hbmMask,
                            0,
                            mh,
                            mask_pixels.as_mut_ptr().cast(),
                            &mut mbmi,
                            DIB_RGB_COLORS,
                        )
                    };
                    if mlines > 0 {
                        for idx in 0..(w * h) as usize {
                            let mask_bit = mask_pixels[idx * 4];
                            pixels[idx * 4 + 3] = if mask_bit == 0 { 255 } else { 0 };
                        }
                    }
                }
            }
            return Some((w, h, pixels));
        }

        if !ii.hbmMask.is_null() {
            let mut mask_bm: BITMAP = unsafe { std::mem::zeroed() };
            let mgot = unsafe {
                GetObjectW(
                    ii.hbmMask as HGDIOBJ,
                    std::mem::size_of::<BITMAP>() as i32,
                    (&mut mask_bm as *mut BITMAP).cast(),
                )
            };
            if mgot == 0 || mask_bm.bmWidth <= 0 || mask_bm.bmHeight <= 1 || mask_bm.bmWidth > 512 || mask_bm.bmHeight > 1024 {
                return None;
            }
            let w = mask_bm.bmWidth as u32;
            let h = (mask_bm.bmHeight / 2) as u32;
            let mh = mask_bm.bmHeight as u32;
            let mut mbmi: BITMAPINFO = unsafe { std::mem::zeroed() };
            mbmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            mbmi.bmiHeader.biWidth = mask_bm.bmWidth;
            mbmi.bmiHeader.biHeight = -mask_bm.bmHeight;
            mbmi.bmiHeader.biPlanes = 1;
            mbmi.bmiHeader.biBitCount = 32;
            mbmi.bmiHeader.biCompression = BI_RGB;
            let mut mask_pixels = vec![0u8; (w * mh * 4) as usize];
            let mlines = unsafe {
                GetDIBits(
                    hdc.0,
                    ii.hbmMask,
                    0,
                    mh,
                    mask_pixels.as_mut_ptr().cast(),
                    &mut mbmi,
                    DIB_RGB_COLORS,
                )
            };
            if mlines <= 0 {
                return None;
            }
            let plane_bytes = (w * h * 4) as usize;
            let mut pixels = vec![0u8; plane_bytes];
            for idx in 0..(w * h) as usize {
                let and_bit = mask_pixels[idx * 4];
                let xor_bit = mask_pixels[plane_bytes + idx * 4];
                if and_bit == 0 {
                    let v = if xor_bit == 0 { 0u8 } else { 255u8 };
                    pixels[idx * 4] = v;
                    pixels[idx * 4 + 1] = v;
                    pixels[idx * 4 + 2] = v;
                    pixels[idx * 4 + 3] = 255;
                } else if xor_bit != 0 {
                    pixels[idx * 4] = 255;
                    pixels[idx * 4 + 1] = 255;
                    pixels[idx * 4 + 2] = 255;
                    pixels[idx * 4 + 3] = 255;
                }
            }
            return Some((w, h, pixels));
        }

        None
    }

    pub fn load_file_icon_rgba(
        path: Option<&Path>,
        file_name: &str,
        is_dir: bool,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let mut shfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
        if let Some(p) = path {
            if p.exists() {
                let norm = normalize_win_path_str(p);
                let wide = to_wide_os(OsStr::new(&norm));
                let res = unsafe {
                    SHGetFileInfoW(
                        wide.as_ptr(),
                        0,
                        &mut shfi,
                        std::mem::size_of::<SHFILEINFOW>() as u32,
                        SHGFI_ICON | SHGFI_SMALLICON,
                    )
                };
                if res != 0 && !shfi.hIcon.is_null() {
                    let guard = HIconGuard(shfi.hIcon);
                    if let Some(rgba) = hicon_to_rgba(guard.0) {
                        return Some(rgba);
                    }
                }
            }
        }

        shfi = unsafe { std::mem::zeroed() };
        let leaf = file_name
            .rsplit(['/', '\\'])
            .find(|seg| !seg.is_empty())
            .unwrap_or(if is_dir { "folder" } else { "file" });
        let wide_name = to_wide_os(OsStr::new(leaf));
        let attrs = if is_dir {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        };
        let res = unsafe {
            SHGetFileInfoW(
                wide_name.as_ptr(),
                attrs,
                &mut shfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
            )
        };
        if res == 0 || shfi.hIcon.is_null() {
            return None;
        }
        let guard = HIconGuard(shfi.hIcon);
        hicon_to_rgba(guard.0)
    }

    fn build_hdrop_hglobal(paths: &[PathBuf]) -> Result<HGLOBAL, HRESULT> {
        let mut wides: Vec<u16> = Vec::new();
        for p in paths {
            let norm = normalize_win_path_str(p);
            wides.extend(OsStr::new(&norm).encode_wide());
            wides.push(0);
        }
        wides.push(0);

        let header_size = std::mem::size_of::<DROPFILES>();
        let total_bytes = header_size + wides.len() * std::mem::size_of::<u16>();
        let hglobal = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) };
        if hglobal.is_null() {
            return Err(E_OUTOFMEMORY);
        }
        unsafe {
            let ptr = GlobalLock(hglobal) as *mut u8;
            if ptr.is_null() {
                GlobalFree(hglobal);
                return Err(E_OUTOFMEMORY);
            }
            let header = DROPFILES {
                pFiles: header_size as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: 0,
                fWide: 1,
            };
            std::ptr::copy_nonoverlapping(
                (&header as *const DROPFILES).cast::<u8>(),
                ptr,
                header_size,
            );
            std::ptr::copy_nonoverlapping(
                wides.as_ptr().cast::<u8>(),
                ptr.add(header_size),
                wides.len() * std::mem::size_of::<u16>(),
            );
            GlobalUnlock(hglobal);
        }
        Ok(hglobal)
    }

    fn hdrop_formatetc() -> FORMATETC {
        FORMATETC {
            cfFormat: CF_HDROP as u16,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        }
    }

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    struct IEnumFormatEtcVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        next: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *mut FORMATETC,
            *mut u32,
        ) -> HRESULT,
        skip: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        clone: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct IDataObjectVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_data: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            *mut STGMEDIUM,
        ) -> HRESULT,
        get_data_here: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            *mut STGMEDIUM,
        ) -> HRESULT,
        query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
        get_canonical_format_etc: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            *mut FORMATETC,
        ) -> HRESULT,
        set_data: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            *mut STGMEDIUM,
            BOOL,
        ) -> HRESULT,
        enum_format_etc:
            unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
        d_advise: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            u32,
            *mut c_void,
            *mut u32,
        ) -> HRESULT,
        d_unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        enum_d_advise: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct IDropSourceVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        query_continue_drag: unsafe extern "system" fn(*mut c_void, BOOL, u32) -> HRESULT,
        give_feedback: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    }

    #[repr(C)]
    struct ComEnumFormatEtc {
        vtbl: &'static IEnumFormatEtcVtbl,
        ref_count: AtomicU32,
        index: AtomicUsize,
        formats: [FORMATETC; 1],
    }

    impl ComEnumFormatEtc {
        fn new_raw(start_index: usize) -> *mut c_void {
            let obj = Box::new(Self {
                vtbl: &ENUM_FORMAT_ETC_VTBL,
                ref_count: AtomicU32::new(1),
                index: AtomicUsize::new(start_index),
                formats: [hdrop_formatetc()],
            });
            Box::into_raw(obj).cast()
        }
    }

    unsafe extern "system" fn enum_query_interface(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
        }
        if riid.is_null() {
            return E_POINTER;
        }
        let iid = unsafe { &*riid };
        if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IENUMFORMATETC) {
            unsafe {
                *ppv = this;
                enum_add_ref(this);
            }
            S_OK
        } else {
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn enum_add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const ComEnumFormatEtc) };
        obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn enum_release(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const ComEnumFormatEtc) };
        let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            unsafe {
                drop(Box::from_raw(this as *mut ComEnumFormatEtc));
            }
        }
        prev.saturating_sub(1)
    }

    unsafe extern "system" fn enum_next(
        this: *mut c_void,
        celt: u32,
        rgelt: *mut FORMATETC,
        pcelt_fetched: *mut u32,
    ) -> HRESULT {
        if rgelt.is_null() {
            return E_POINTER;
        }
        if celt > 1 && pcelt_fetched.is_null() {
            return E_INVALIDARG;
        }
        let obj = unsafe { &*(this as *const ComEnumFormatEtc) };
        let mut idx = obj.index.load(Ordering::Relaxed);
        let mut copied = 0u32;
        while copied < celt && idx < obj.formats.len() {
            unsafe {
                std::ptr::write(rgelt.add(copied as usize), obj.formats[idx]);
            }
            idx += 1;
            copied += 1;
        }
        obj.index.store(idx, Ordering::Relaxed);
        if !pcelt_fetched.is_null() {
            unsafe {
                *pcelt_fetched = copied;
            }
        }
        if copied == celt { S_OK } else { S_FALSE }
    }

    unsafe extern "system" fn enum_skip(this: *mut c_void, celt: u32) -> HRESULT {
        let obj = unsafe { &*(this as *const ComEnumFormatEtc) };
        let cur = obj.index.load(Ordering::Relaxed);
        let next = cur.saturating_add(celt as usize);
        if next <= obj.formats.len() {
            obj.index.store(next, Ordering::Relaxed);
            S_OK
        } else {
            obj.index.store(obj.formats.len(), Ordering::Relaxed);
            S_FALSE
        }
    }

    unsafe extern "system" fn enum_reset(this: *mut c_void) -> HRESULT {
        let obj = unsafe { &*(this as *const ComEnumFormatEtc) };
        obj.index.store(0, Ordering::Relaxed);
        S_OK
    }

    unsafe extern "system" fn enum_clone(this: *mut c_void, ppenum: *mut *mut c_void) -> HRESULT {
        if ppenum.is_null() {
            return E_POINTER;
        }
        let obj = unsafe { &*(this as *const ComEnumFormatEtc) };
        let idx = obj.index.load(Ordering::Relaxed);
        unsafe {
            *ppenum = ComEnumFormatEtc::new_raw(idx);
        }
        S_OK
    }

    static ENUM_FORMAT_ETC_VTBL: IEnumFormatEtcVtbl = IEnumFormatEtcVtbl {
        query_interface: enum_query_interface,
        add_ref: enum_add_ref,
        release: enum_release,
        next: enum_next,
        skip: enum_skip,
        reset: enum_reset,
        clone: enum_clone,
    };

    #[repr(C)]
    struct ComDataObject {
        vtbl: &'static IDataObjectVtbl,
        ref_count: AtomicU32,
        paths: Vec<PathBuf>,
    }

    impl ComDataObject {
        fn new_raw(paths: Vec<PathBuf>) -> *mut c_void {
            let obj = Box::new(Self {
                vtbl: &DATA_OBJECT_VTBL,
                ref_count: AtomicU32::new(1),
                paths,
            });
            Box::into_raw(obj).cast()
        }
    }

    fn matches_hdrop_format(fmt: &FORMATETC) -> bool {
        fmt.cfFormat == CF_HDROP as u16
            && (fmt.dwAspect & DVASPECT_CONTENT) != 0
            && (fmt.tymed & (TYMED_HGLOBAL as u32)) != 0
            && (fmt.lindex == -1 || fmt.lindex == 0)
    }

    unsafe extern "system" fn data_query_interface(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
        }
        if riid.is_null() {
            return E_POINTER;
        }
        let iid = unsafe { &*riid };
        if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDATAOBJECT) {
            unsafe {
                *ppv = this;
                data_add_ref(this);
            }
            S_OK
        } else {
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn data_add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const ComDataObject) };
        obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn data_release(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const ComDataObject) };
        let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            unsafe {
                drop(Box::from_raw(this as *mut ComDataObject));
            }
        }
        prev.saturating_sub(1)
    }

    unsafe extern "system" fn data_get_data(
        this: *mut c_void,
        pformatetc_in: *const FORMATETC,
        pmedium: *mut STGMEDIUM,
    ) -> HRESULT {
        if pformatetc_in.is_null() || pmedium.is_null() {
            return E_POINTER;
        }
        unsafe {
            std::ptr::write_bytes(pmedium, 0, 1);
        }
        let fmt = unsafe { &*pformatetc_in };
        if !matches_hdrop_format(fmt) {
            return DV_E_FORMATETC;
        }
        let obj = unsafe { &*(this as *const ComDataObject) };
        match build_hdrop_hglobal(&obj.paths) {
            Ok(hglobal) => {
                unsafe {
                    (*pmedium).tymed = TYMED_HGLOBAL as u32;
                    (*pmedium).u = STGMEDIUM_0 { hGlobal: hglobal };
                    (*pmedium).pUnkForRelease = std::ptr::null_mut();
                }
                S_OK
            }
            Err(hr) => hr,
        }
    }

    unsafe extern "system" fn data_get_data_here(
        _this: *mut c_void,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn data_query_get_data(
        _this: *mut c_void,
        pformatetc: *const FORMATETC,
    ) -> HRESULT {
        if pformatetc.is_null() {
            return E_POINTER;
        }
        let fmt = unsafe { &*pformatetc };
        if matches_hdrop_format(fmt) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    unsafe extern "system" fn data_get_canonical_format_etc(
        _this: *mut c_void,
        pformatect_in: *const FORMATETC,
        pformatetc_out: *mut FORMATETC,
    ) -> HRESULT {
        if pformatetc_out.is_null() {
            return E_POINTER;
        }
        if pformatect_in.is_null() {
            return E_INVALIDARG;
        }
        unsafe {
            *pformatetc_out = *pformatect_in;
            (*pformatetc_out).ptd = std::ptr::null_mut();
        }
        DATA_S_SAMEFORMATETC
    }

    unsafe extern "system" fn data_set_data(
        _this: *mut c_void,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
        _f_release: BOOL,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn data_enum_format_etc(
        _this: *mut c_void,
        dw_direction: u32,
        ppenum_format_etc: *mut *mut c_void,
    ) -> HRESULT {
        if ppenum_format_etc.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppenum_format_etc = std::ptr::null_mut();
        }
        if dw_direction != DATADIR_GET {
            return E_NOTIMPL;
        }
        unsafe {
            *ppenum_format_etc = ComEnumFormatEtc::new_raw(0);
        }
        S_OK
    }

    unsafe extern "system" fn data_d_advise(
        _this: *mut c_void,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _p_adv_sink: *mut c_void,
        _pdw_connection: *mut u32,
    ) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn data_d_unadvise(_this: *mut c_void, _dw_connection: u32) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn data_enum_d_advise(
        _this: *mut c_void,
        ppenum_advise: *mut *mut c_void,
    ) -> HRESULT {
        if !ppenum_advise.is_null() {
            unsafe {
                *ppenum_advise = std::ptr::null_mut();
            }
        }
        OLE_E_ADVISENOTSUPPORTED
    }

    static DATA_OBJECT_VTBL: IDataObjectVtbl = IDataObjectVtbl {
        query_interface: data_query_interface,
        add_ref: data_add_ref,
        release: data_release,
        get_data: data_get_data,
        get_data_here: data_get_data_here,
        query_get_data: data_query_get_data,
        get_canonical_format_etc: data_get_canonical_format_etc,
        set_data: data_set_data,
        enum_format_etc: data_enum_format_etc,
        d_advise: data_d_advise,
        d_unadvise: data_d_unadvise,
        enum_d_advise: data_enum_d_advise,
    };

    #[repr(C)]
    struct ComDropSource {
        vtbl: &'static IDropSourceVtbl,
        ref_count: AtomicU32,
    }

    impl ComDropSource {
        fn new_raw() -> *mut c_void {
            let obj = Box::new(Self {
                vtbl: &DROP_SOURCE_VTBL,
                ref_count: AtomicU32::new(1),
            });
            Box::into_raw(obj).cast()
        }
    }

    unsafe extern "system" fn drop_query_interface(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
        }
        if riid.is_null() {
            return E_POINTER;
        }
        let iid = unsafe { &*riid };
        if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDROPSOURCE) {
            unsafe {
                *ppv = this;
                drop_add_ref(this);
            }
            S_OK
        } else {
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn drop_add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const ComDropSource) };
        obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn drop_release(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const ComDropSource) };
        let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            unsafe {
                drop(Box::from_raw(this as *mut ComDropSource));
            }
        }
        prev.saturating_sub(1)
    }

    unsafe extern "system" fn drop_query_continue_drag(
        _this: *mut c_void,
        f_escape_pressed: BOOL,
        grf_key_state: u32,
    ) -> HRESULT {
        if f_escape_pressed != 0 {
            DRAGDROP_S_CANCEL
        } else if (grf_key_state & MK_LBUTTON) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    unsafe extern "system" fn drop_give_feedback(
        _this: *mut c_void,
        _dw_effect: u32,
    ) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }

    static DROP_SOURCE_VTBL: IDropSourceVtbl = IDropSourceVtbl {
        query_interface: drop_query_interface,
        add_ref: drop_add_ref,
        release: drop_release,
        query_continue_drag: drop_query_continue_drag,
        give_feedback: drop_give_feedback,
    };

    pub fn open_with_os_default(path: &Path) -> anyhow::Result<()> {
        if !path.exists() {
            anyhow::bail!("File does not exist: {}", path.display());
        }
        let norm = normalize_win_path_str(path);
        let wide_path = to_wide_os(OsStr::new(&norm));
        let wide_open = to_wide_os(OsStr::new("open"));
        let wide_dir = super::resolve_launch_working_dir(Path::new(&norm))
            .map(|d| to_wide_os(d.as_os_str()));
        let dir_ptr = wide_dir.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
        let mut h = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                wide_open.as_ptr(),
                wide_path.as_ptr(),
                std::ptr::null(),
                dir_ptr,
                SW_SHOWNORMAL,
            )
        };
        let mut code = h as isize;
        if code == 31 {
            h = unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    wide_path.as_ptr(),
                    std::ptr::null(),
                    dir_ptr,
                    SW_SHOWNORMAL,
                )
            };
            code = h as isize;
        }
        if code <= 32 {
            anyhow::bail!("ShellExecuteW failed with code {code} for {}", path.display());
        }
        Ok(())
    }

    pub fn start_drag_drop_files(paths: &[PathBuf], allow_move: bool) -> anyhow::Result<bool> {
        if paths.is_empty() {
            return Ok(false);
        }
        let _ole = OleInitGuard::init()?;
        let data_obj = ComRefGuard(ComDataObject::new_raw(paths.to_vec()));
        let drop_src = ComRefGuard(ComDropSource::new_raw());
        let allowed_effects: DROPEFFECT = if allow_move {
            DROPEFFECT_COPY | DROPEFFECT_MOVE
        } else {
            DROPEFFECT_COPY
        };
        let mut out_effect: DROPEFFECT = 0;
        let hr = unsafe { DoDragDrop(data_obj.0, drop_src.0, allowed_effects, &mut out_effect) };
        if hr == DRAGDROP_S_DROP {
            Ok((out_effect & DROPEFFECT_MOVE) != 0)
        } else if hr == DRAGDROP_S_CANCEL || hr >= 0 {
            Ok(false)
        } else {
            anyhow::bail!("DoDragDrop failed with HRESULT 0x{:08X}", hr as u32)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Ole::ReleaseStgMedium;
        use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

        #[test]
        fn windows_shell_icons_have_visible_alpha_and_differ_by_extension() {
            let (ew, eh, exe_rgba) =
                load_file_icon_rgba(None, "app.exe", false).expect("app.exe icon");
            let (iw, ih, ini_rgba) =
                load_file_icon_rgba(None, "config.ini", false).expect("config.ini icon");
            let (lw, lh, lst_rgba) =
                load_file_icon_rgba(None, "files.lst", false).expect("files.lst icon");

            assert!(ew > 0 && eh > 0);
            assert_eq!(exe_rgba.len(), (ew * eh * 4) as usize);
            assert!(iw > 0 && ih > 0);
            assert_eq!(ini_rgba.len(), (iw * ih * 4) as usize);
            assert!(lw > 0 && lh > 0);
            assert_eq!(lst_rgba.len(), (lw * lh * 4) as usize);

            assert!(exe_rgba.chunks_exact(4).any(|p| p[3] > 0));
            assert!(ini_rgba.chunks_exact(4).any(|p| p[3] > 0));
            assert!(lst_rgba.chunks_exact(4).any(|p| p[3] > 0));
            assert_ne!(exe_rgba, ini_rgba);

            if let Ok(cur_exe) = std::env::current_exe() {
                let (dw, dh, disk_rgba) =
                    load_file_icon_rgba(Some(&cur_exe), "test.exe", false)
                        .expect("current exe icon");
                assert!(dw > 0 && dh > 0);
                assert_eq!(disk_rgba.len(), (dw * dh * 4) as usize);
                assert!(disk_rgba.chunks_exact(4).any(|p| p[3] > 0));
            }
        }

        #[test]
        fn com_data_object_and_drop_source_roundtrip() {
            let p1 = PathBuf::from("C:\\Temp\\alpha.txt");
            let p2 = PathBuf::from("C:\\Temp\\beta.ini");
            let data_ptr = ComDataObject::new_raw(vec![p1, p2]);
            let vtbl = unsafe { &**(data_ptr as *const *const IDataObjectVtbl) };

            let mut qi_ptr: *mut c_void = std::ptr::null_mut();
            let hr_qi = unsafe { (vtbl.query_interface)(data_ptr, &IID_IDATAOBJECT, &mut qi_ptr) };
            assert_eq!(hr_qi, S_OK);
            assert_eq!(qi_ptr, data_ptr);
            assert_eq!(unsafe { (vtbl.release)(qi_ptr) }, 1);

            let fmt = hdrop_formatetc();
            assert_eq!(unsafe { (vtbl.query_get_data)(data_ptr, &fmt) }, S_OK);

            let mut bad_fmt = fmt;
            bad_fmt.cfFormat = 1;
            assert_eq!(unsafe { (vtbl.query_get_data)(data_ptr, &bad_fmt) }, DV_E_FORMATETC);

            let mut medium: STGMEDIUM = unsafe { std::mem::zeroed() };
            assert_eq!(unsafe { (vtbl.get_data)(data_ptr, &fmt, &mut medium) }, S_OK);
            assert_eq!(medium.tymed, TYMED_HGLOBAL as u32);
            let hdrop = unsafe { medium.u.hGlobal } as HDROP;
            let count = unsafe { DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0) };
            assert_eq!(count, 2);
            let mut decoded = Vec::new();
            for idx in 0..count {
                let len = unsafe { DragQueryFileW(hdrop, idx, std::ptr::null_mut(), 0) };
                let mut buf = vec![0u16; (len + 1) as usize];
                let copied = unsafe { DragQueryFileW(hdrop, idx, buf.as_mut_ptr(), len + 1) };
                decoded.push(OsString::from_wide(&buf[..copied as usize]).to_string_lossy().to_string());
            }
            assert_eq!(decoded, vec!["C:\\Temp\\alpha.txt", "C:\\Temp\\beta.ini"]);
            unsafe { ReleaseStgMedium(&mut medium) };

            let mut enum_ptr: *mut c_void = std::ptr::null_mut();
            assert_eq!(unsafe { (vtbl.enum_format_etc)(data_ptr, DATADIR_GET, &mut enum_ptr) }, S_OK);
            assert!(!enum_ptr.is_null());
            let evtbl = unsafe { &**(enum_ptr as *const *const IEnumFormatEtcVtbl) };
            let mut out_fmt: FORMATETC = unsafe { std::mem::zeroed() };
            let mut fetched = 0u32;
            assert_eq!(unsafe { (evtbl.next)(enum_ptr, 1, &mut out_fmt, &mut fetched) }, S_OK);
            assert_eq!(fetched, 1);
            assert_eq!(out_fmt.cfFormat, CF_HDROP as u16);
            assert_eq!(unsafe { (evtbl.next)(enum_ptr, 1, &mut out_fmt, &mut fetched) }, S_FALSE);
            assert_eq!(fetched, 0);
            assert_eq!(unsafe { (evtbl.reset)(enum_ptr) }, S_OK);

            let mut cloned: *mut c_void = std::ptr::null_mut();
            assert_eq!(unsafe { (evtbl.clone)(enum_ptr, &mut cloned) }, S_OK);
            assert!(!cloned.is_null());
            let cvtbl = unsafe { &**(cloned as *const *const IEnumFormatEtcVtbl) };
            assert_eq!(unsafe { (cvtbl.release)(cloned) }, 0);
            assert_eq!(unsafe { (evtbl.release)(enum_ptr) }, 0);
            assert_eq!(unsafe { (vtbl.release)(data_ptr) }, 0);

            let drop_ptr = ComDropSource::new_raw();
            let dvtbl = unsafe { &**(drop_ptr as *const *const IDropSourceVtbl) };
            assert_eq!(unsafe { (dvtbl.query_continue_drag)(drop_ptr, 1, MK_LBUTTON) }, DRAGDROP_S_CANCEL);
            assert_eq!(unsafe { (dvtbl.query_continue_drag)(drop_ptr, 0, 0) }, DRAGDROP_S_DROP);
            assert_eq!(unsafe { (dvtbl.query_continue_drag)(drop_ptr, 0, MK_LBUTTON) }, S_OK);
            assert_eq!(unsafe { (dvtbl.give_feedback)(drop_ptr, DROPEFFECT_COPY) }, DRAGDROP_S_USEDEFAULTCURSORS);
            assert_eq!(unsafe { (dvtbl.release)(drop_ptr) }, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_icons_are_non_empty_and_categorized() {
        let exe = render_extension_fallback_icon("tool.exe", 32);
        let ini = render_extension_fallback_icon("settings.ini", 32);
        let dll = render_extension_fallback_icon("plugin.dll", 32);
        let png = render_extension_fallback_icon("photo.png", 32);
        let mp3 = render_extension_fallback_icon("track.mp3", 32);
        let mp4 = render_extension_fallback_icon("clip.mp4", 32);
        let rs = render_extension_fallback_icon("main.rs", 32);
        let txt = render_extension_fallback_icon("readme.txt", 32);

        for buf in [&exe, &ini, &dll, &png, &mp3, &mp4, &rs, &txt] {
            assert_eq!(buf.len(), 32 * 32 * 4);
            assert!(buf.chunks_exact(4).any(|p| p[3] > 0));
        }
        assert_ne!(exe, ini);
        assert_ne!(ini, dll);
        assert_ne!(png, mp3);
        assert_ne!(mp4, rs);
        assert_ne!(rs, txt);
        assert_eq!(
            render_extension_fallback_icon("a.ini", 32),
            render_extension_fallback_icon("b.lst", 32)
        );
    }

    #[test]
    fn launch_path_validation_and_working_dir_resolution() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("nope.exe");
        assert!(open_with_os_default(&missing).is_err());

        let nested = tmp.path().join("sub").join("tool.exe");
        let wd = resolve_launch_working_dir(&nested);
        assert_eq!(wd.as_deref(), Some(tmp.path().join("sub").as_path()));
        assert_eq!(resolve_launch_working_dir(Path::new("bare.txt")), None);

        let arc_path = tmp.path().join("bundle.zip");
        {
            let f = std::fs::File::create(&arc_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("bin/app.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zw, b"payload").unwrap();
            zw.finish().unwrap();
        }
        let staged = crate::shell::stage_archive_entries_for_clipboard(
            &arc_path,
            &["bin/app.txt".to_string()],
            None,
            "",
            false,
        )
        .unwrap();
        assert_eq!(staged.len(), 1);
        assert!(staged[0].exists());
        assert_eq!(
            resolve_launch_working_dir(&staged[0]).as_deref(),
            staged[0].parent()
        );
    }
}
