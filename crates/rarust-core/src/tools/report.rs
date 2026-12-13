use std::path::PathBuf;

use encoding_rs::WINDOWS_1252;

use crate::archive::{ArchiveEntry, format_system_time};
use crate::format::{detect_format, is_known_archive_extension};
use crate::formats_io::inspect_archive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    Html,
    Utf8,
    Utf16Le,
    Ansi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportSortBy {
    Name,
    Size,
    Packed,
    Date,
    Checksum,
}

#[derive(Debug, Clone)]
pub struct ReportOptions {
    pub output_file: Option<PathBuf>,
    pub send_to_printer: bool,
    pub copy_to_clipboard: bool,
    pub format: ReportFormat,
    pub include_bom: bool,
    pub sort_by: ReportSortBy,
    pub sort_archives_separately: bool,
    pub include_archives: bool,
    pub include_usual_files: bool,
    pub include_archive_name: bool,
    pub include_headers_totals: bool,
    pub include_size: bool,
    pub include_packed: bool,
    pub include_date: bool,
    pub include_checksum: bool,
    pub password: Option<String>,
}

impl Default for ReportOptions {
    fn default() -> Self {
        Self {
            output_file: None,
            send_to_printer: false,
            copy_to_clipboard: false,
            format: ReportFormat::Html,
            include_bom: true,
            sort_by: ReportSortBy::Name,
            sort_archives_separately: true,
            include_archives: true,
            include_usual_files: true,
            include_archive_name: true,
            include_headers_totals: true,
            include_size: true,
            include_packed: true,
            include_date: true,
            include_checksum: true,
            password: None,
        }
    }
}

#[derive(Clone)]
struct Row {
    name: String,
    size: u64,
    packed: u64,
    date: String,
    date_ts: u64,
    checksum: String,
    is_archive_member: bool,
    archive_source: String,
}

pub fn generate_report(targets: &[PathBuf], opts: &ReportOptions) -> anyhow::Result<String> {
    let mut rows = Vec::new();

    for p in targets {
        let is_arc = is_known_archive_extension(p) || detect_format(p).is_some();
        if is_arc && opts.include_archives {
            if let Ok(info) = inspect_archive(p, opts.password.as_deref()) {
                let arc_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                for e in &info.entries {
                    rows.push(row_from_archive_entry(e, &arc_name));
                }
            }
        } else if !is_arc && opts.include_usual_files {
            if let Ok(md) = std::fs::metadata(p) {
                let sz = if md.is_file() { md.len() } else { 0 };
                let mt = md.modified().ok();
                let ts = mt
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let crc = if md.is_file() && opts.include_checksum {
                    std::fs::read(p).ok().map(|b| format!("{:08X}", crc32fast::hash(&b))).unwrap_or_default()
                } else {
                    String::new()
                };
                rows.push(Row {
                    name: p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string(),
                    size: sz,
                    packed: sz,
                    date: format_system_time(mt, false),
                    date_ts: ts,
                    checksum: crc,
                    is_archive_member: false,
                    archive_source: String::new(),
                });
            }
        }
    }

    rows.sort_by(|a, b| {
        if opts.sort_archives_separately && a.is_archive_member != b.is_archive_member {
            return a.is_archive_member.cmp(&b.is_archive_member);
        }
        match opts.sort_by {
            ReportSortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            ReportSortBy::Size => a.size.cmp(&b.size),
            ReportSortBy::Packed => a.packed.cmp(&b.packed),
            ReportSortBy::Date => a.date_ts.cmp(&b.date_ts),
            ReportSortBy::Checksum => a.checksum.cmp(&b.checksum),
        }
    });

    let total_sz: u64 = rows.iter().map(|r| r.size).sum();
    let total_pk: u64 = rows.iter().map(|r| r.packed).sum();

    let rendered = match opts.format {
        ReportFormat::Html => render_html(&rows, opts, total_sz, total_pk),
        _ => render_text(&rows, opts, total_sz, total_pk),
    };

    if let Some(ref out_path) = opts.output_file {
        let bytes = encode_report(&rendered, opts.format, opts.include_bom);
        std::fs::write(out_path, bytes)?;
    }

    if opts.copy_to_clipboard {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(rendered.clone());
        }
    }

    if opts.send_to_printer {
        let tmp = std::env::temp_dir().join("rarust_report_print.txt");
        let _ = std::fs::write(&tmp, rendered.as_bytes());
        let _ = crate::shell::print_file_native(&tmp);
    }

    Ok(rendered)
}

fn row_from_archive_entry(e: &ArchiveEntry, arc_name: &str) -> Row {
    let ts = e
        .mtime
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Row {
        name: e.name.clone(),
        size: e.size,
        packed: e.packed_size,
        date: format_system_time(e.mtime, false),
        date_ts: ts,
        checksum: e.crc32.map(|c| format!("{c:08X}")).unwrap_or_default(),
        is_archive_member: true,
        archive_source: arc_name.to_string(),
    }
}

fn render_html(rows: &[Row], opts: &ReportOptions, total_sz: u64, total_pk: u64) -> String {
    let mut s = String::from(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>RaRust Report</title>\
         <style>body{font-family:Segoe UI,sans-serif;background:#1e1e1e;color:#eee;padding:16px}\
         table{border-collapse:collapse;width:100%}th,td{border:1px solid #444;padding:6px 10px;text-align:left}\
         th{background:#2d2d30}</style></head><body>",
    );
    if opts.include_headers_totals {
        s.push_str(&format!("<h2>RaRust Archive Report ({} items)</h2>", rows.len()));
    }
    s.push_str("<table><thead><tr><th>Name</th>");
    if opts.include_archive_name { s.push_str("<th>Archive</th>"); }
    if opts.include_size { s.push_str("<th>Size</th>"); }
    if opts.include_packed { s.push_str("<th>Packed</th>"); }
    if opts.include_date { s.push_str("<th>Date</th>"); }
    if opts.include_checksum { s.push_str("<th>CRC32</th>"); }
    s.push_str("</tr></thead><tbody>");

    for r in rows {
        s.push_str("<tr>");
        s.push_str(&format!("<td>{}</td>", html_escape(&r.name)));
        if opts.include_archive_name { s.push_str(&format!("<td>{}</td>", html_escape(&r.archive_source))); }
        if opts.include_size { s.push_str(&format!("<td>{}</td>", r.size)); }
        if opts.include_packed { s.push_str(&format!("<td>{}</td>", r.packed)); }
        if opts.include_date { s.push_str(&format!("<td>{}</td>", html_escape(&r.date))); }
        if opts.include_checksum { s.push_str(&format!("<td>{}</td>", html_escape(&r.checksum))); }
        s.push_str("</tr>");
    }
    s.push_str("</tbody></table>");
    if opts.include_headers_totals {
        s.push_str(&format!("<p><b>Total Size:</b> {total_sz} bytes | <b>Packed:</b> {total_pk} bytes</p>"));
    }
    s.push_str("</body></html>");
    s
}

fn render_text(rows: &[Row], opts: &ReportOptions, total_sz: u64, total_pk: u64) -> String {
    let mut s = String::new();
    if opts.include_headers_totals {
        s.push_str(&format!("RaRust Report ({} items)\r\n", rows.len()));
        s.push_str("----------------------------------------------------------------\r\n");
    }
    for r in rows {
        let mut cols = vec![r.name.clone()];
        if opts.include_archive_name && !r.archive_source.is_empty() {
            cols.push(format!("[{}]", r.archive_source));
        }
        if opts.include_size { cols.push(format!("{}", r.size)); }
        if opts.include_packed { cols.push(format!("{}", r.packed)); }
        if opts.include_date && !r.date.is_empty() { cols.push(r.date.clone()); }
        if opts.include_checksum && !r.checksum.is_empty() { cols.push(r.checksum.clone()); }
        s.push_str(&cols.join("\t"));
        s.push_str("\r\n");
    }
    if opts.include_headers_totals {
        s.push_str("----------------------------------------------------------------\r\n");
        s.push_str(&format!("Total: {} files | Size: {} bytes | Packed: {} bytes\r\n", rows.len(), total_sz, total_pk));
    }
    s
}

fn encode_report(text: &str, fmt: ReportFormat, bom: bool) -> Vec<u8> {
    match fmt {
        ReportFormat::Html | ReportFormat::Utf8 => {
            let mut out = Vec::new();
            if bom {
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            }
            out.extend_from_slice(text.as_bytes());
            out
        }
        ReportFormat::Utf16Le => {
            let mut out = Vec::new();
            if bom {
                out.extend_from_slice(&[0xFF, 0xFE]);
            }
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        ReportFormat::Ansi => {
            let (bytes, _, _) = WINDOWS_1252.encode(text);
            bytes.into_owned()
        }
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
