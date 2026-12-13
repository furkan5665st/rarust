use std::collections::BTreeSet;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use super::{
    ClipboardEffect, InstallMode, InstallScope, IntegrationOptions, IntegrationStatus,
    write_rarust_png,
};

const ARCHIVE_MIME_MAP: &[(&str, &[&str])] = &[
    ("rar", &["application/vnd.rar", "application/x-rar", "application/x-rar-compressed"]),
    ("zip", &["application/zip", "application/x-zip-compressed"]),
    ("7z", &["application/x-7z-compressed"]),
    ("tar", &["application/x-tar"]),
    ("gz", &["application/gzip", "application/x-compressed-tar"]),
    ("tgz", &["application/x-compressed-tar", "application/gzip"]),
    ("bz2", &["application/x-bzip2", "application/x-bzip-compressed-tar", "application/x-bzip2-compressed-tar"]),
    ("tbz2", &["application/x-bzip-compressed-tar", "application/x-bzip2-compressed-tar"]),
    ("xz", &["application/x-xz", "application/x-xz-compressed-tar"]),
    ("txz", &["application/x-xz-compressed-tar"]),
    ("zst", &["application/zstd", "application/x-zstd-compressed-tar"]),
    ("tzst", &["application/x-zstd-compressed-tar"]),
    ("cab", &["application/vnd.ms-cab-compressed"]),
    ("lzh", &["application/x-lha"]),
    ("lha", &["application/x-lha"]),
    ("arj", &["application/x-arj"]),
    ("iso", &["application/x-iso9660-image", "application/vnd.efi.iso"]),
    ("lz", &["application/x-lzip", "application/x-lzip-compressed-tar"]),
    ("uue", &["text/x-uuencode"]),
    ("uu", &["text/x-uuencode"]),
    ("z", &["application/x-compress"]),
];

const NEMO_ACTION_FILES: &[&str] = &[
    "rarust_open.nemo_action",
    "rarust_extract_files.nemo_action",
    "rarust_extract_here.nemo_action",
    "rarust_extract_folder.nemo_action",
    "rarust_test.nemo_action",
    "rarust_convert.nemo_action",
    "rarust_add_archive.nemo_action",
    "rarust_add_rar.nemo_action",
    "rarust_add_zip.nemo_action",
];

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/root"))
}

fn xdg_data_home() -> PathBuf {
    if let Ok(v) = std::env::var("XDG_DATA_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".local").join("share")
}

fn xdg_config_home() -> PathBuf {
    if let Ok(v) = std::env::var("XDG_CONFIG_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".config")
}

fn xdg_desktop_dir() -> PathBuf {
    let user_dirs = xdg_config_home().join("user-dirs.dirs");
    if let Ok(txt) = std::fs::read_to_string(user_dirs) {
        for line in txt.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("XDG_DESKTOP_DIR=") {
                let unq = rest.trim().trim_matches('"');
                if let Some(rel) = unq.strip_prefix("$HOME/") {
                    return home_dir().join(rel);
                }
                if !unq.is_empty() {
                    return PathBuf::from(unq);
                }
            }
        }
    }
    home_dir().join("Desktop")
}

fn data_root_for_scope(scope: InstallScope) -> PathBuf {
    match scope {
        InstallScope::CurrentUser => xdg_data_home(),
        InstallScope::AllUsers => PathBuf::from("/usr/share"),
    }
}

fn set_exec_perms(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn desktop_exec_escape(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::with_capacity(raw.len() + 4);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '"' | '\\' | '`' | '$' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn mime_types_for_extensions(exts: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for ext in exts {
        let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        for (k, mimes) in ARCHIVE_MIME_MAP {
            if *k == clean {
                for m in *mimes {
                    if seen.insert((*m).to_string()) {
                        out.push((*m).to_string());
                    }
                }
            }
        }
    }
    if out.is_empty() {
        for (_, mimes) in ARCHIVE_MIME_MAP {
            for m in *mimes {
                if seen.insert((*m).to_string()) {
                    out.push((*m).to_string());
                }
            }
        }
    }
    out
}

fn render_desktop_entry(exe_path: &Path, icon_value: &str, mimes: &[String]) -> String {
    let exec_cmd = desktop_exec_escape(exe_path);
    let mime_line = if mimes.is_empty() {
        String::new()
    } else {
        format!("MimeType={};\n", mimes.join(";"))
    };
    format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name=RaRust\n\
         GenericName=Archive Manager\n\
         Comment=Create, extract, test and manage RAR5, ZIP, 7Z and TAR archives\n\
         Exec={exec_cmd} %F\n\
         Icon={icon_value}\n\
         Terminal=false\n\
         Categories=Utility;Archiving;Compression;\n\
         {mime_line}\
         StartupNotify=true\n\
         StartupWMClass=RaRust\n\
         Keywords=archive;rar;zip;7z;tar;extract;compress;\n"
    )
}

fn parse_exec_from_desktop(desktop_file: &Path) -> Option<PathBuf> {
    let txt = std::fs::read_to_string(desktop_file).ok()?;
    for line in txt.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Exec=") {
            let trimmed = rest.trim();
            if let Some(after_q) = trimmed.strip_prefix('"') {
                if let Some(end_q) = after_q.find('"') {
                    return Some(PathBuf::from(&after_q[..end_q]));
                }
            }
            if let Some(first) = trimmed.split_whitespace().next() {
                return Some(PathBuf::from(first));
            }
        }
    }
    None
}

fn sanitize_script_filename(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "RaRust Action".to_string()
    } else {
        trimmed.to_string()
    }
}

fn render_dolphin_archive_servicemenu(
    exe_path: &Path,
    icon_name: &str,
    mimes: &[String],
    opts: &IntegrationOptions,
) -> Option<String> {
    let ci = &opts.context_items;
    let labels = &opts.labels;
    let exec_cmd = desktop_exec_escape(exe_path);
    let icon_line = if opts.icons_in_context_menus {
        format!("Icon={icon_name}\n")
    } else {
        String::new()
    };

    let mut actions = Vec::new();
    let mut blocks = String::new();

    if ci.open_archive {
        actions.push("rarust_open");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_open]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-open %f\n",
            labels.open_with_rarust
        ));
    }
    if ci.extract_files {
        actions.push("rarust_extract");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_extract]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-extract %f\n",
            labels.extract_files
        ));
    }
    if ci.extract_here {
        actions.push("rarust_extract_here");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_extract_here]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-extract-here %f\n",
            labels.extract_here
        ));
    }
    if ci.extract_to_folder {
        actions.push("rarust_extract_folder");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_extract_folder]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-extract-to-folder %f\n",
            labels.extract_to_folder
        ));
    }
    if ci.test_archive {
        actions.push("rarust_test");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_test]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-test %f\n",
            labels.test_archive
        ));
    }
    if ci.convert_archive {
        actions.push("rarust_convert");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_convert]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-convert %F\n",
            labels.convert_archive
        ));
    }

    if actions.is_empty() {
        return None;
    }

    let submenu_line = if opts.cascaded_context_menus {
        format!("X-KDE-Submenu={}\n", labels.root_menu)
    } else {
        String::new()
    };

    Some(format!(
        "[Desktop Entry]\n\
         Type=Service\n\
         MimeType={};\n\
         Actions={};\n\
         {submenu_line}\
         {icon_line}\
         X-KDE-Priority=TopLevel\n\
         {blocks}",
        mimes.join(";"),
        actions.join(";")
    ))
}

fn render_dolphin_general_servicemenu(
    exe_path: &Path,
    icon_name: &str,
    opts: &IntegrationOptions,
) -> Option<String> {
    let ci = &opts.context_items;
    let labels = &opts.labels;
    let exec_cmd = desktop_exec_escape(exe_path);
    let icon_line = if opts.icons_in_context_menus {
        format!("Icon={icon_name}\n")
    } else {
        String::new()
    };

    let mut actions = Vec::new();
    let mut blocks = String::new();

    if ci.add_to_archive {
        actions.push("rarust_add");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_add]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-add %F\n",
            labels.add_to_archive
        ));
    }
    if ci.add_to_name {
        actions.push("rarust_add_quick");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_add_quick]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-add-quick %F\n",
            labels.add_to_rar
        ));
        actions.push("rarust_add_zip");
        blocks.push_str(&format!(
            "\n[Desktop Action rarust_add_zip]\nName={}\n{icon_line}Exec={exec_cmd} --ctx-add-quick-zip %F\n",
            labels.add_to_zip
        ));
    }

    if actions.is_empty() {
        return None;
    }

    let submenu_line = if opts.cascaded_context_menus {
        format!("X-KDE-Submenu={}\n", labels.root_menu)
    } else {
        String::new()
    };

    Some(format!(
        "[Desktop Entry]\n\
         Type=Service\n\
         MimeType=all/all;inode/directory;\n\
         Actions={};\n\
         {submenu_line}\
         {icon_line}\
         X-KDE-Priority=TopLevel\n\
         {blocks}",
        actions.join(";")
    ))
}

fn install_dolphin_menus(
    data_root: &Path,
    icon_name: &str,
    mimes: &[String],
    opts: &IntegrationOptions,
) -> anyhow::Result<()> {
    let sm_dir = data_root.join("kio").join("servicemenus");
    std::fs::create_dir_all(&sm_dir)?;

    let arch_path = sm_dir.join("rarust_archive.desktop");
    if let Some(content) = render_dolphin_archive_servicemenu(&opts.exe_path, icon_name, mimes, opts) {
        std::fs::write(&arch_path, content)?;
        set_exec_perms(&arch_path);
    } else {
        let _ = std::fs::remove_file(&arch_path);
    }

    let gen_path = sm_dir.join("rarust.desktop");
    if let Some(content) = render_dolphin_general_servicemenu(&opts.exe_path, icon_name, opts) {
        std::fs::write(&gen_path, content)?;
        set_exec_perms(&gen_path);
    } else {
        let _ = std::fs::remove_file(&gen_path);
    }
    Ok(())
}

fn remove_dolphin_menus(data_root: &Path) {
    let sm_dir = data_root.join("kio").join("servicemenus");
    let _ = std::fs::remove_file(sm_dir.join("rarust.desktop"));
    let _ = std::fs::remove_file(sm_dir.join("rarust_archive.desktop"));
    let legacy_dir = data_root.join("kservices5").join("ServiceMenus");
    let _ = std::fs::remove_file(legacy_dir.join("rarust.desktop"));
    let _ = std::fs::remove_file(legacy_dir.join("rarust_archive.desktop"));
}

fn render_nemo_action(
    name: &str,
    comment: &str,
    exec_line: &str,
    icon_name: Option<&str>,
    selection: &str,
    extensions: &str,
) -> String {
    let icon_entry = match icon_name {
        Some(ic) => format!("Icon-Name={ic}\n"),
        None => String::new(),
    };
    format!(
        "[Nemo Action]\n\
         Active=true\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec={exec_line}\n\
         {icon_entry}\
         Selection={selection}\n\
         Extensions={extensions}\n\
         Quote=double\n"
    )
}

fn install_nemo_actions(
    data_root: &Path,
    icon_name: &str,
    opts: &IntegrationOptions,
) -> anyhow::Result<()> {
    let nemo_dir = data_root.join("nemo").join("actions");
    std::fs::create_dir_all(&nemo_dir)?;
    remove_nemo_actions(data_root);

    let ci = &opts.context_items;
    let labels = &opts.labels;
    let exec_cmd = desktop_exec_escape(&opts.exe_path);
    let icon_opt = if opts.icons_in_context_menus {
        Some(icon_name)
    } else {
        None
    };

    let archive_exts = if opts.extensions.is_empty() {
        "rar;zip;7z;tar;gz;tgz;bz2;tbz2;xz;txz;zst;tzst;cab;lzh;arj;iso;lz;uue;".to_string()
    } else {
        format!(
            "{};",
            opts.extensions
                .iter()
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join(";")
        )
    };

    let prefix_name = |lbl: &str| {
        if opts.cascaded_context_menus {
            format!("{}: {lbl}", labels.root_menu)
        } else {
            lbl.to_string()
        }
    };

    let defs: &[(&str, bool, String, &str, String, &str, &str)] = &[
        (
            "rarust_open.nemo_action",
            ci.open_archive,
            prefix_name(&labels.open_with_rarust),
            "Open archive in RaRust",
            format!("{exec_cmd} --ctx-open %F"),
            "s",
            &archive_exts,
        ),
        (
            "rarust_extract_files.nemo_action",
            ci.extract_files,
            prefix_name(&labels.extract_files),
            "Extract archive files with RaRust",
            format!("{exec_cmd} --ctx-extract %F"),
            "s",
            &archive_exts,
        ),
        (
            "rarust_extract_here.nemo_action",
            ci.extract_here,
            prefix_name(&labels.extract_here),
            "Extract archive directly into current folder",
            format!("{exec_cmd} --ctx-extract-here %F"),
            "s",
            &archive_exts,
        ),
        (
            "rarust_extract_folder.nemo_action",
            ci.extract_to_folder,
            prefix_name(&labels.extract_to_folder),
            "Extract archive into its own named folder",
            format!("{exec_cmd} --ctx-extract-to-folder %F"),
            "s",
            &archive_exts,
        ),
        (
            "rarust_test.nemo_action",
            ci.test_archive,
            prefix_name(&labels.test_archive),
            "Verify archive integrity",
            format!("{exec_cmd} --ctx-test %F"),
            "s",
            &archive_exts,
        ),
        (
            "rarust_convert.nemo_action",
            ci.convert_archive,
            prefix_name(&labels.convert_archive),
            "Convert archives with RaRust",
            format!("{exec_cmd} --ctx-convert %F"),
            "notnone",
            &archive_exts,
        ),
        (
            "rarust_add_archive.nemo_action",
            ci.add_to_archive,
            prefix_name(&labels.add_to_archive),
            "Create archive with RaRust",
            format!("{exec_cmd} --ctx-add %F"),
            "notnone",
            "any;",
        ),
        (
            "rarust_add_rar.nemo_action",
            ci.add_to_name,
            prefix_name(&labels.add_to_rar),
            "Quick compress to RAR5 archive",
            format!("{exec_cmd} --ctx-add-quick %F"),
            "notnone",
            "any;",
        ),
        (
            "rarust_add_zip.nemo_action",
            ci.add_to_name,
            prefix_name(&labels.add_to_zip),
            "Quick compress to ZIP archive",
            format!("{exec_cmd} --ctx-add-quick-zip %F"),
            "notnone",
            "any;",
        ),
    ];

    for (fname, enabled, title, comment, cmd, sel, exts) in defs {
        if *enabled {
            let content = render_nemo_action(title, comment, cmd, icon_opt, sel, exts);
            std::fs::write(nemo_dir.join(fname), content)?;
        }
    }
    Ok(())
}

fn remove_nemo_actions(data_root: &Path) {
    let nemo_dir = data_root.join("nemo").join("actions");
    for fname in NEMO_ACTION_FILES {
        let _ = std::fs::remove_file(nemo_dir.join(fname));
    }
}

fn render_fm_script(exe_path: &Path, verb: &str, env_var: &str, single_arg: bool) -> String {
    let exe_q = sh_single_quote(&exe_path.to_string_lossy());
    if single_arg {
        format!(
            "#!/bin/sh\n\
             set -eu\n\
             if [ -n \"${{{env_var}:-}}\" ]; then\n\
               printf '%s\\n' \"${env_var}\" | while IFS= read -r f; do\n\
                 [ -n \"$f\" ] && {exe_q} {verb} \"$f\"\n\
               done\n\
             elif [ $# -gt 0 ]; then\n\
               for f in \"$@\"; do\n\
                 {exe_q} {verb} \"$f\"\n\
               done\n\
             fi\n"
        )
    } else {
        format!(
            "#!/bin/sh\n\
             set -eu\n\
             if [ -n \"${{{env_var}:-}}\" ]; then\n\
               OLD_IFS=\"$IFS\"\n\
               IFS='\n'\n\
               set -f\n\
               set -- ${env_var}\n\
               set +f\n\
               IFS=\"$OLD_IFS\"\n\
             fi\n\
             if [ $# -gt 0 ]; then\n\
               exec {exe_q} {verb} \"$@\"\n\
             fi\n"
        )
    }
}

fn install_script_dir_menus(
    scripts_root: &Path,
    env_var: &str,
    opts: &IntegrationOptions,
) -> anyhow::Result<()> {
    let target_dir = scripts_root.join("RaRust");
    if target_dir.exists() {
        let _ = std::fs::remove_dir_all(&target_dir);
    }
    std::fs::create_dir_all(&target_dir)?;

    let ci = &opts.context_items;
    let labels = &opts.labels;
    let entries: &[(&str, bool, &str, bool)] = &[
        (&labels.open_with_rarust, ci.open_archive, "--ctx-open", true),
        (&labels.extract_files, ci.extract_files, "--ctx-extract", true),
        (&labels.extract_here, ci.extract_here, "--ctx-extract-here", true),
        (&labels.extract_to_folder, ci.extract_to_folder, "--ctx-extract-to-folder", true),
        (&labels.test_archive, ci.test_archive, "--ctx-test", true),
        (&labels.convert_archive, ci.convert_archive, "--ctx-convert", false),
        (&labels.add_to_archive, ci.add_to_archive, "--ctx-add", false),
        (&labels.add_to_rar, ci.add_to_name, "--ctx-add-quick", false),
        (&labels.add_to_zip, ci.add_to_name, "--ctx-add-quick-zip", false),
    ];

    for (label, enabled, verb, single) in entries {
        if *enabled {
            let fname = sanitize_script_filename(label);
            let p = target_dir.join(fname);
            let body = render_fm_script(&opts.exe_path, verb, env_var, *single);
            std::fs::write(&p, body)?;
            set_exec_perms(&p);
        }
    }
    Ok(())
}

fn remove_script_dir_menus(scripts_root: &Path) {
    let target_dir = scripts_root.join("RaRust");
    if target_dir.exists() {
        let _ = std::fs::remove_dir_all(&target_dir);
    }
}

fn build_thunar_action_xml(
    unique_id: &str,
    name: &str,
    submenu: Option<&str>,
    icon: &str,
    command: &str,
    description: &str,
    patterns: &str,
    flags_xml: &str,
) -> String {
    let sub_line = match submenu {
        Some(s) => format!("\t<submenu>{}</submenu>\n", xml_escape(s)),
        None => String::new(),
    };
    format!(
        "<action>\n\
         \t<icon>{}</icon>\n\
         \t<name>{}</name>\n\
         {sub_line}\
         \t<unique-id>{}</unique-id>\n\
         \t<command>{}</command>\n\
         \t<description>{}</description>\n\
         \t<patterns>{}</patterns>\n\
         {flags_xml}\
         </action>\n",
        xml_escape(icon),
        xml_escape(name),
        xml_escape(unique_id),
        xml_escape(command),
        xml_escape(description),
        xml_escape(patterns),
    )
}

pub fn strip_rarust_thunar_actions(existing_xml: &str) -> String {
    let mut out = String::with_capacity(existing_xml.len());
    let mut rest = existing_xml;
    while let Some(start) = rest.find("<action>") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start..];
        if let Some(end_rel) = after_start.find("</action>") {
            let end_idx = end_rel + "</action>".len();
            let block = &after_start[..end_idx];
            let is_rarust = block.contains("<unique-id>rarust-ctx-");
            if !is_rarust {
                out.push_str(block);
            }
            let mut next = &after_start[end_idx..];
            if is_rarust {
                if let Some(stripped) = next.strip_prefix("\r\n") {
                    next = stripped;
                } else if let Some(stripped) = next.strip_prefix('\n') {
                    next = stripped;
                }
            }
            rest = next;
        } else {
            out.push_str(after_start);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

pub fn merge_thunar_uca_xml(
    existing_xml: Option<&str>,
    exe_path: &Path,
    icon_name: &str,
    opts: &IntegrationOptions,
) -> String {
    let base = match existing_xml {
        Some(txt) if txt.contains("</actions>") => strip_rarust_thunar_actions(txt),
        _ => "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<actions>\n</actions>\n".to_string(),
    };

    let ci = &opts.context_items;
    let labels = &opts.labels;
    let exec_cmd = desktop_exec_escape(exe_path);
    let icon = if opts.icons_in_context_menus { icon_name } else { "" };
    let submenu = if opts.cascaded_context_menus {
        Some(labels.root_menu.as_str())
    } else {
        None
    };

    let arc_patterns = if opts.extensions.is_empty() {
        "*.rar;*.zip;*.7z;*.tar;*.gz;*.tgz;*.bz2;*.tbz2;*.xz;*.txz;*.zst;*.tzst;*.cab;*.lzh;*.arj;*.iso;*.lz;*.uue".to_string()
    } else {
        opts.extensions
            .iter()
            .map(|e| format!("*.{}", e.trim().trim_start_matches('.').to_ascii_lowercase()))
            .collect::<Vec<_>>()
            .join(";")
    };

    let arc_flags = "\t<other-files/>\n";
    let all_flags = "\t<directories/>\n\t<audio-files/>\n\t<image-files/>\n\t<other-files/>\n\t<text-files/>\n\t<video-files/>\n";

    let mut additions = String::new();
    if ci.open_archive {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-open",
            &labels.open_with_rarust,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-open %f"),
            "Open archive in RaRust",
            &arc_patterns,
            arc_flags,
        ));
    }
    if ci.extract_files {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-extract",
            &labels.extract_files,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-extract %f"),
            "Extract archive files with RaRust",
            &arc_patterns,
            arc_flags,
        ));
    }
    if ci.extract_here {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-extract-here",
            &labels.extract_here,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-extract-here %f"),
            "Extract archive into current folder",
            &arc_patterns,
            arc_flags,
        ));
    }
    if ci.extract_to_folder {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-extract-folder",
            &labels.extract_to_folder,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-extract-to-folder %f"),
            "Extract archive into its own folder",
            &arc_patterns,
            arc_flags,
        ));
    }
    if ci.test_archive {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-test",
            &labels.test_archive,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-test %f"),
            "Test archive integrity",
            &arc_patterns,
            arc_flags,
        ));
    }
    if ci.convert_archive {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-convert",
            &labels.convert_archive,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-convert %F"),
            "Convert archives with RaRust",
            &arc_patterns,
            arc_flags,
        ));
    }
    if ci.add_to_archive {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-add",
            &labels.add_to_archive,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-add %F"),
            "Add selected items to archive",
            "*",
            all_flags,
        ));
    }
    if ci.add_to_name {
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-add-quick",
            &labels.add_to_rar,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-add-quick %F"),
            "Quick compress selected items to RAR5",
            "*",
            all_flags,
        ));
        additions.push_str(&build_thunar_action_xml(
            "rarust-ctx-add-quick-zip",
            &labels.add_to_zip,
            submenu,
            icon,
            &format!("{exec_cmd} --ctx-add-quick-zip %F"),
            "Quick compress selected items to ZIP",
            "*",
            all_flags,
        ));
    }

    if let Some(pos) = base.rfind("</actions>") {
        let mut merged = String::with_capacity(base.len() + additions.len());
        merged.push_str(&base[..pos]);
        merged.push_str(&additions);
        merged.push_str(&base[pos..]);
        merged
    } else {
        base
    }
}

fn install_thunar_uca(
    config_root: &Path,
    icon_name: &str,
    opts: &IntegrationOptions,
) -> anyhow::Result<()> {
    let thunar_dir = config_root.join("Thunar");
    std::fs::create_dir_all(&thunar_dir)?;
    let uca_path = thunar_dir.join("uca.xml");
    let existing = std::fs::read_to_string(&uca_path).ok();
    let merged = merge_thunar_uca_xml(existing.as_deref(), &opts.exe_path, icon_name, opts);
    std::fs::write(&uca_path, merged)?;
    Ok(())
}

fn remove_thunar_uca(config_root: &Path) {
    let uca_path = config_root.join("Thunar").join("uca.xml");
    if let Ok(existing) = std::fs::read_to_string(&uca_path) {
        let cleaned = strip_rarust_thunar_actions(&existing);
        let _ = std::fs::write(&uca_path, cleaned);
    }
}

pub fn update_mimeapps_content(
    existing: &str,
    mimes: &[String],
    set_default: bool,
    remove_only: bool,
) -> String {
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut cur_sec = String::new();
    for line in existing.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            cur_sec = t[1..t.len() - 1].to_string();
            if !sections.iter().any(|(s, _)| s == &cur_sec) {
                sections.push((cur_sec.clone(), Vec::new()));
            }
        } else if let Some((k, v)) = t.split_once('=') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if cur_sec.is_empty() {
                cur_sec = "Added Associations".to_string();
                sections.push((cur_sec.clone(), Vec::new()));
            }
            if let Some((_, entries)) = sections.iter_mut().find(|(s, _)| s == &cur_sec) {
                if let Some(e) = entries.iter_mut().find(|(ek, _)| ek == &key) {
                    e.1 = val;
                } else {
                    entries.push((key, val));
                }
            }
        }
    }

    let get_or_create_section = |secs: &mut Vec<(String, Vec<(String, String)>)>, name: &str| {
        if let Some(idx) = secs.iter().position(|(s, _)| s == name) {
            idx
        } else {
            secs.push((name.to_string(), Vec::new()));
            secs.len() - 1
        }
    };

    if remove_only {
        for (_, entries) in &mut sections {
            for (_, val) in entries.iter_mut() {
                let kept: Vec<&str> = val
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "rarust.desktop")
                    .collect();
                *val = if kept.is_empty() {
                    String::new()
                } else {
                    format!("{};", kept.join(";"))
                };
            }
            entries.retain(|(_, v)| !v.is_empty());
        }
    } else {
        let added_idx = get_or_create_section(&mut sections, "Added Associations");
        for m in mimes {
            let entries = &mut sections[added_idx].1;
            if let Some((_, val)) = entries.iter_mut().find(|(k, _)| k == m) {
                let mut items: Vec<String> = val
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
                if !items.iter().any(|i| i == "rarust.desktop") {
                    items.push("rarust.desktop".to_string());
                }
                *val = format!("{};", items.join(";"));
            } else {
                entries.push((m.clone(), "rarust.desktop;".to_string()));
            }
        }

        if set_default {
            let def_idx = get_or_create_section(&mut sections, "Default Applications");
            for m in mimes {
                let entries = &mut sections[def_idx].1;
                if let Some((_, val)) = entries.iter_mut().find(|(k, _)| k == m) {
                    *val = "rarust.desktop".to_string();
                } else {
                    entries.push((m.clone(), "rarust.desktop".to_string()));
                }
            }
        }
    }

    let mut out = String::new();
    for (sec, entries) in sections {
        if entries.is_empty() {
            continue;
        }
        out.push_str(&format!("[{sec}]\n"));
        for (k, v) in entries {
            out.push_str(&format!("{k}={v}\n"));
        }
        out.push('\n');
    }
    out
}

fn refresh_desktop_caches(data_root: &Path) {
    let apps_dir = data_root.join("applications");
    let _ = Command::new("update-desktop-database").arg(&apps_dir).status();
    let icon_dir = data_root.join("icons").join("hicolor");
    let _ = Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(&icon_dir)
        .status();
}

pub(super) fn is_elevated() -> bool {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                let mut parts = rest.split_whitespace();
                let _real = parts.next();
                if let Some(eff) = parts.next() {
                    return eff == "0";
                }
            }
        }
    }
    if let Ok(out) = Command::new("id").arg("-u").output() {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).trim() == "0";
        }
    }
    false
}

pub(super) fn detect_install_mode(exe_path: &Path) -> InstallMode {
    if let Some(dir) = exe_path.parent() {
        if dir.join("RaRust.ini").exists()
            || dir.join("rarust.ini").exists()
        {
            return InstallMode::Portable;
        }
    }
    let s = exe_path.to_string_lossy();
    if s.starts_with("/usr/") || s.starts_with("/opt/") || s.starts_with("/bin/") {
        return InstallMode::InstalledMachine;
    }
    let local_prefix = home_dir().join(".local");
    if exe_path.starts_with(&local_prefix) {
        return InstallMode::InstalledUser;
    }
    InstallMode::Portable
}

pub(super) fn path_requires_elevation(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.starts_with("/usr")
        || s.starts_with("/opt")
        || s.starts_with("/etc")
        || s.starts_with("/var")
        || s.starts_with("/bin")
        || s.starts_with("/sbin")
        || s.starts_with("/lib")
}

pub(super) fn needs_elevation_for_options(opts: &IntegrationOptions) -> bool {
    opts.scope == InstallScope::AllUsers && !is_elevated()
}

pub(super) fn query_integration_status(exe_path: &Path) -> IntegrationStatus {
    let user_data = xdg_data_home();
    let user_cfg = xdg_config_home();
    let user_desktop = user_data.join("applications").join("rarust.desktop");
    let sys_desktop_usr = PathBuf::from("/usr/share/applications/rarust.desktop");
    let sys_desktop_local = PathBuf::from("/usr/local/share/applications/rarust.desktop");

    let user_registered = user_desktop.is_file();
    let machine_registered = sys_desktop_usr.is_file() || sys_desktop_local.is_file();

    let registered_exe = if user_registered {
        parse_exec_from_desktop(&user_desktop)
    } else if sys_desktop_usr.is_file() {
        parse_exec_from_desktop(&sys_desktop_usr)
    } else if sys_desktop_local.is_file() {
        parse_exec_from_desktop(&sys_desktop_local)
    } else {
        None
    };

    let icon_candidates = [
        user_data.join("icons/hicolor/128x128/apps/rarust.png"),
        PathBuf::from("/usr/share/icons/hicolor/128x128/apps/rarust.png"),
        PathBuf::from("/usr/local/share/icons/hicolor/128x128/apps/rarust.png"),
    ];
    let icon_path = icon_candidates.into_iter().find(|p| p.is_file());

    let thunar_has = std::fs::read_to_string(user_cfg.join("Thunar/uca.xml"))
        .map(|t| t.contains("rarust-ctx-"))
        .unwrap_or(false);
    let context_menu_registered = user_data.join("kio/servicemenus/rarust.desktop").is_file()
        || PathBuf::from("/usr/share/kio/servicemenus/rarust.desktop").is_file()
        || user_data.join("nemo/actions/rarust_extract_here.nemo_action").is_file()
        || PathBuf::from("/usr/share/nemo/actions/rarust_extract_here.nemo_action").is_file()
        || user_data.join("nautilus/scripts/RaRust").is_dir()
        || user_cfg.join("caja/scripts/RaRust").is_dir()
        || thunar_has;

    IntegrationStatus {
        install_mode: detect_install_mode(exe_path),
        is_elevated: is_elevated(),
        user_registered,
        machine_registered,
        context_menu_registered,
        default_app_registered: user_registered || machine_registered,
        registered_exe,
        icon_path,
        shell_ext_registered: context_menu_registered,
    }
}

pub(super) fn apply_integration(opts: &IntegrationOptions) -> anyhow::Result<Vec<String>> {
    if needs_elevation_for_options(opts) {
        anyhow::bail!("Root privileges are required for system-wide Linux integration");
    }

    let data_root = data_root_for_scope(opts.scope);
    let config_root = xdg_config_home();
    let mut notes = Vec::new();

    for sz in [64u32, 128, 256] {
        let icon_file = data_root
            .join("icons")
            .join("hicolor")
            .join(format!("{sz}x{sz}"))
            .join("apps")
            .join("rarust.png");
        write_rarust_png(&icon_file, sz)?;
    }
    if let Some(ref custom_icon) = opts.icon_path {
        if !custom_icon.exists() {
            let _ = write_rarust_png(custom_icon, 128);
        }
    }
    notes.push(format!(
        "Installed RaRust hicolor PNG icons under {}",
        data_root.join("icons/hicolor").display()
    ));

    let mimes = mime_types_for_extensions(&opts.extensions);
    let icon_val = "rarust";

    if opts.register_default_app || opts.set_as_default_mime || !mimes.is_empty() {
        let apps_dir = data_root.join("applications");
        std::fs::create_dir_all(&apps_dir)?;
        let desktop_path = apps_dir.join("rarust.desktop");
        let content = render_desktop_entry(&opts.exe_path, icon_val, &mimes);
        std::fs::write(&desktop_path, content)?;
        notes.push(format!(
            "Installed desktop entry {} ({} MIME types)",
            desktop_path.display(),
            mimes.len()
        ));
    }

    if opts.scope == InstallScope::CurrentUser {
        let mimeapps_path = config_root.join("mimeapps.list");
        let existing = std::fs::read_to_string(&mimeapps_path).unwrap_or_default();
        let updated = update_mimeapps_content(&existing, &mimes, opts.set_as_default_mime, false);
        if let Some(par) = mimeapps_path.parent() {
            let _ = std::fs::create_dir_all(par);
        }
        let _ = std::fs::write(&mimeapps_path, updated);

        if opts.set_as_default_mime {
            for m in &mimes {
                let _ = Command::new("xdg-mime")
                    .args(["default", "rarust.desktop", m])
                    .status();
            }
            notes.push(format!("Set RaRust as default MIME handler for {} types", mimes.len()));
        }
    }

    if opts.integrate_into_shell {
        install_dolphin_menus(&data_root, icon_val, &mimes, opts)?;
        install_nemo_actions(&data_root, icon_val, opts)?;
        if opts.scope == InstallScope::CurrentUser {
            install_script_dir_menus(
                &data_root.join("nautilus/scripts"),
                "NAUTILUS_SCRIPT_SELECTED_FILE_PATHS",
                opts,
            )?;
            install_script_dir_menus(
                &config_root.join("caja/scripts"),
                "CAJA_SCRIPT_SELECTED_FILE_PATHS",
                opts,
            )?;
            install_thunar_uca(&config_root, icon_val, opts)?;
            notes.push(
                "Installed file-manager context menus (Dolphin, Nemo, Nautilus, Thunar, Caja)"
                    .to_string(),
            );
        } else {
            notes.push("Installed system-wide file-manager context menus (Dolphin, Nemo)".to_string());
        }
    } else {
        remove_dolphin_menus(&data_root);
        remove_nemo_actions(&data_root);
        if opts.scope == InstallScope::CurrentUser {
            remove_script_dir_menus(&data_root.join("nautilus/scripts"));
            remove_script_dir_menus(&config_root.join("caja/scripts"));
            remove_thunar_uca(&config_root);
        }
        notes.push("Removed Linux file-manager context menus".to_string());
    }

    refresh_desktop_caches(&data_root);
    Ok(notes)
}

pub(super) fn remove_integration(
    scope: InstallScope,
    _exe_path: Option<&Path>,
) -> anyhow::Result<Vec<String>> {
    if scope == InstallScope::AllUsers && !is_elevated() {
        anyhow::bail!("Root privileges are required to remove system-wide Linux integration");
    }

    let data_root = data_root_for_scope(scope);
    let config_root = xdg_config_home();
    let mut notes = Vec::new();

    let desktop_path = data_root.join("applications").join("rarust.desktop");
    if desktop_path.exists() {
        let _ = std::fs::remove_file(&desktop_path);
        notes.push(format!("Removed {}", desktop_path.display()));
    }

    for sz in [64u32, 128, 256] {
        let icon_file = data_root
            .join("icons")
            .join("hicolor")
            .join(format!("{sz}x{sz}"))
            .join("apps")
            .join("rarust.png");
        let _ = std::fs::remove_file(&icon_file);
    }

    remove_dolphin_menus(&data_root);
    remove_nemo_actions(&data_root);

    if scope == InstallScope::CurrentUser {
        remove_script_dir_menus(&data_root.join("nautilus/scripts"));
        remove_script_dir_menus(&config_root.join("caja/scripts"));
        remove_thunar_uca(&config_root);

        let mimeapps_path = config_root.join("mimeapps.list");
        if let Ok(existing) = std::fs::read_to_string(&mimeapps_path) {
            let cleaned = update_mimeapps_content(&existing, &[], false, true);
            let _ = std::fs::write(&mimeapps_path, cleaned);
        }
    }

    refresh_desktop_caches(&data_root);
    notes.push("Removed RaRust desktop and file-manager integration".to_string());
    Ok(notes)
}

pub(super) fn open_default_apps_settings() -> anyhow::Result<()> {
    let candidates: &[(&str, &[&str])] = &[
        ("gnome-control-center", &["default-apps"]),
        ("kcmshell6", &["kcm_componentchooser"]),
        ("kcmshell5", &["componentchooser"]),
        ("xfce4-mime-settings", &[]),
        ("cinnamon-settings", &["default"]),
        ("mate-default-applications-properties", &[]),
    ];
    for (prog, args) in candidates {
        if Command::new(prog).args(*args).spawn().is_ok() {
            return Ok(());
        }
    }
    let mimeapps = xdg_config_home().join("mimeapps.list");
    if mimeapps.exists() {
        if Command::new("xdg-open").arg(&mimeapps).spawn().is_ok() {
            return Ok(());
        }
    }
    anyhow::bail!("Could not launch system Default Applications settings")
}

pub(super) fn relaunch_elevated(exe_path: &Path, args: &[String]) -> anyhow::Result<()> {
    let mut cmd = Command::new("pkexec");
    cmd.arg(exe_path).args(args);
    if cmd.spawn().is_ok() {
        return Ok(());
    }
    for helper in ["kdesudo", "gksudo"] {
        let mut alt = Command::new(helper);
        alt.arg(exe_path).args(args);
        if alt.spawn().is_ok() {
            return Ok(());
        }
    }
    anyhow::bail!("No graphical elevation helper (pkexec) found")
}

pub(super) fn create_desktop_shortcut_for(
    exe_path: &Path,
    icon_path: Option<&Path>,
    _scope: InstallScope,
) -> anyhow::Result<PathBuf> {
    let desktop_dir = xdg_desktop_dir();
    std::fs::create_dir_all(&desktop_dir)?;
    let icon_val = icon_path
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "rarust".to_string());
    let shortcut = desktop_dir.join("RaRust.desktop");
    let mimes = mime_types_for_extensions(&[]);
    let content = render_desktop_entry(exe_path, &icon_val, &mimes);
    std::fs::write(&shortcut, content)?;
    set_exec_perms(&shortcut);
    let _ = Command::new("gio")
        .args(["set", &shortcut.to_string_lossy(), "metadata::trusted", "true"])
        .status();
    Ok(shortcut)
}

pub(super) fn create_start_menu_shortcut_for(
    exe_path: &Path,
    icon_path: Option<&Path>,
    scope: InstallScope,
) -> anyhow::Result<PathBuf> {
    let data_root = data_root_for_scope(scope);
    let apps_dir = data_root.join("applications");
    std::fs::create_dir_all(&apps_dir)?;
    let icon_file = data_root.join("icons/hicolor/128x128/apps/rarust.png");
    let _ = write_rarust_png(&icon_file, 128);
    let icon_val = icon_path
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "rarust".to_string());
    let desktop = apps_dir.join("rarust.desktop");
    let mimes = mime_types_for_extensions(&[]);
    let content = render_desktop_entry(exe_path, &icon_val, &mimes);
    std::fs::write(&desktop, content)?;
    refresh_desktop_caches(&data_root);
    Ok(desktop)
}

pub(super) fn remove_shortcuts(scope: InstallScope) -> anyhow::Result<()> {
    let desktop = xdg_desktop_dir().join("RaRust.desktop");
    if desktop.exists() {
        let _ = std::fs::remove_file(desktop);
    }
    let data_root = data_root_for_scope(scope);
    let app_entry = data_root.join("applications").join("rarust.desktop");
    if app_entry.exists() {
        let _ = std::fs::remove_file(app_entry);
    }
    refresh_desktop_caches(&data_root);
    Ok(())
}

pub(super) fn open_folder_in_file_manager(path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn()?;
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    {
        Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

pub(super) fn print_file_native(path: &Path) -> anyhow::Result<()> {
    if Command::new("lp").arg(path).spawn().is_ok() {
        return Ok(());
    }
    Command::new("lpr").arg(path).spawn()?;
    Ok(())
}

pub(super) fn list_root_drives() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/")];
    let home = home_dir();
    if home.is_dir() && !roots.contains(&home) {
        roots.push(home);
    }
    let user = std::env::var("USER").unwrap_or_default();
    let mut mount_parents = vec![PathBuf::from("/mnt"), PathBuf::from("/media")];
    if !user.is_empty() {
        mount_parents.push(PathBuf::from("/media").join(&user));
        mount_parents.push(PathBuf::from("/run/media").join(&user));
    }
    for parent in mount_parents {
        if let Ok(rd) = std::fs::read_dir(&parent) {
            let mut entries: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|x| x.path()))
                .filter(|p| p.is_dir())
                .collect();
            entries.sort();
            for p in entries {
                if !roots.contains(&p) {
                    roots.push(p);
                }
            }
        }
    }
    roots
}

static LINUX_CLIPBOARD_FALLBACK: Mutex<Option<(Vec<PathBuf>, ClipboardEffect)>> = Mutex::new(None);

fn path_to_raw_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().as_bytes().to_vec()
    }
}

fn raw_bytes_to_path(bytes: Vec<u8>) -> Option<PathBuf> {
    if bytes.is_empty() {
        return None;
    }
    #[cfg(unix)]
    {
        Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(bytes).ok().map(PathBuf::from)
    }
}

pub fn encode_file_uri(path: &Path) -> String {
    let raw = path_to_raw_bytes(path);
    let mut out = String::with_capacity(raw.len() + 16);
    out.push_str("file://");
    for b in raw {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    let body = if let Some(rest) = trimmed.strip_prefix("file://localhost/") {
        format!("/{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("file:///") {
        format!("/{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        if rest.starts_with('/') {
            rest.to_string()
        } else {
            return None;
        }
    } else if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        return None;
    };

    let bytes = body.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    decoded.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    raw_bytes_to_path(decoded)
}

pub fn format_gnome_copied_files(paths: &[PathBuf], effect: ClipboardEffect) -> String {
    let verb = match effect {
        ClipboardEffect::Copy => "copy",
        ClipboardEffect::Move => "cut",
    };
    let mut out = String::from(verb);
    for p in paths {
        out.push('\n');
        out.push_str(&encode_file_uri(p));
    }
    out
}

pub fn parse_clipboard_payload(
    raw: &str,
    default_effect: Option<ClipboardEffect>,
) -> Option<(Vec<PathBuf>, ClipboardEffect)> {
    let cleaned = raw.trim_start_matches('\u{feff}');
    let mut lines = cleaned
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return None;
    }

    let mut effect = default_effect.unwrap_or(ClipboardEffect::Copy);
    if lines[0].eq_ignore_ascii_case("copy") {
        effect = ClipboardEffect::Copy;
        lines.remove(0);
    } else if lines[0].eq_ignore_ascii_case("cut") {
        effect = ClipboardEffect::Move;
        lines.remove(0);
    }

    let mut paths = Vec::new();
    for line in lines {
        if let Some(p) = decode_file_uri(line) {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    if paths.is_empty() {
        None
    } else {
        Some((paths, effect))
    }
}

fn pipe_bytes_to_cmd(prog: &str, args: &[&str], data: &[u8]) -> bool {
    let Ok(mut child) = Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(data).is_err() {
            let _ = child.wait();
            return false;
        }
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

fn read_cmd_stdout(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

fn abs_clipboard_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let mut out = Vec::new();
    for p in paths {
        if p.as_os_str().is_empty() {
            continue;
        }
        let abs = if p.is_absolute() {
            p.clone()
        } else {
            cwd.join(p)
        };
        let resolved = std::fs::canonicalize(&abs).unwrap_or(abs);
        if !out.contains(&resolved) {
            out.push(resolved);
        }
    }
    out
}

pub(super) fn set_clipboard_files(paths: &[PathBuf], effect: ClipboardEffect) -> anyhow::Result<()> {
    let abs = abs_clipboard_paths(paths);
    if abs.is_empty() {
        if let Ok(mut guard) = LINUX_CLIPBOARD_FALLBACK.lock() {
            *guard = None;
        }
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let _ = Command::new("wl-copy")
                .arg("--clear")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        return Ok(());
    }

    if let Ok(mut guard) = LINUX_CLIPBOARD_FALLBACK.lock() {
        *guard = Some((abs.clone(), effect));
    }

    let payload = format_gnome_copied_files(&abs, effect);
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && pipe_bytes_to_cmd(
            "wl-copy",
            &["--type", "x-special/gnome-copied-files"],
            payload.as_bytes(),
        )
    {
        return Ok(());
    }
    if std::env::var_os("DISPLAY").is_some() {
        let _ = pipe_bytes_to_cmd(
            "xclip",
            &["-selection", "clipboard", "-i", "-t", "x-special/gnome-copied-files"],
            payload.as_bytes(),
        );
    }
    Ok(())
}

pub(super) fn get_clipboard_files() -> anyhow::Result<Option<(Vec<PathBuf>, ClipboardEffect)>> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(types) = read_cmd_stdout("wl-paste", &["--list-types"]) {
            let has_gnome = types.lines().any(|l| l.trim() == "x-special/gnome-copied-files");
            let has_uri = types.lines().any(|l| l.trim() == "text/uri-list");
            if has_gnome {
                if let Some(raw) = read_cmd_stdout(
                    "wl-paste",
                    &["--no-newline", "--type", "x-special/gnome-copied-files"],
                ) {
                    return Ok(parse_clipboard_payload(&raw, None));
                }
            } else if has_uri {
                if let Some(raw) =
                    read_cmd_stdout("wl-paste", &["--no-newline", "--type", "text/uri-list"])
                {
                    return Ok(parse_clipboard_payload(&raw, Some(ClipboardEffect::Copy)));
                }
            } else {
                if let Ok(mut guard) = LINUX_CLIPBOARD_FALLBACK.lock() {
                    *guard = None;
                }
                return Ok(None);
            }
        }
    }

    if std::env::var_os("DISPLAY").is_some() {
        if let Some(targets) = read_cmd_stdout("xclip", &["-selection", "clipboard", "-o", "-t", "TARGETS"]) {
            let has_gnome = targets.lines().any(|l| l.trim() == "x-special/gnome-copied-files");
            let has_uri = targets.lines().any(|l| l.trim() == "text/uri-list");
            if has_gnome {
                if let Some(raw) = read_cmd_stdout(
                    "xclip",
                    &["-selection", "clipboard", "-o", "-t", "x-special/gnome-copied-files"],
                ) {
                    return Ok(parse_clipboard_payload(&raw, None));
                }
            } else if has_uri {
                if let Some(raw) = read_cmd_stdout(
                    "xclip",
                    &["-selection", "clipboard", "-o", "-t", "text/uri-list"],
                ) {
                    return Ok(parse_clipboard_payload(&raw, Some(ClipboardEffect::Copy)));
                }
            } else {
                if let Ok(mut guard) = LINUX_CLIPBOARD_FALLBACK.lock() {
                    *guard = None;
                }
                return Ok(None);
            }
        }
    }

    if let Ok(guard) = LINUX_CLIPBOARD_FALLBACK.lock() {
        return Ok(guard.clone());
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::super::ContextMenuLabels;
    use super::*;
    use crate::config::ContextMenuItemsConfig;

    fn sample_opts(exe: PathBuf) -> IntegrationOptions {
        IntegrationOptions {
            scope: InstallScope::CurrentUser,
            exe_path: exe,
            icon_path: None,
            shell_ext_dll: None,
            extensions: vec!["rar".into(), "zip".into(), "7z".into(), "tar".into(), "gz".into()],
            integrate_into_shell: true,
            cascaded_context_menus: true,
            icons_in_context_menus: true,
            legacy_context_menus: false,
            context_items: ContextMenuItemsConfig::default(),
            labels: ContextMenuLabels::default(),
            register_default_app: true,
            set_as_default_mime: true,
        }
    }

    #[test]
    fn test_mime_and_desktop_generation() {
        let exts = vec!["rar".into(), "zip".into(), "7z".into(), "zst".into()];
        let mimes = mime_types_for_extensions(&exts);
        assert!(mimes.contains(&"application/vnd.rar".to_string()));
        assert!(mimes.contains(&"application/zip".to_string()));
        assert!(mimes.contains(&"application/x-7z-compressed".to_string()));
        assert!(mimes.contains(&"application/zstd".to_string()));

        let desktop = render_desktop_entry(Path::new("/opt/My Folder/RaRust"), "rarust", &mimes);
        assert!(desktop.contains("Exec=\"/opt/My Folder/RaRust\" %F"));
        assert!(desktop.contains("StartupWMClass=RaRust"));
        assert!(desktop.contains("application/vnd.rar;"));
    }

    #[test]
    fn test_thunar_uca_merge_preserves_existing_and_strips_cleanly() {
        let existing = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
            <actions>\n\
            <action>\n\
            \t<icon>utilities-terminal</icon>\n\
            \t<name>Open Terminal Here</name>\n\
            \t<unique-id>user-term-1</unique-id>\n\
            \t<command>xfce4-terminal</command>\n\
            \t<patterns>*</patterns>\n\
            \t<directories/>\n\
            </action>\n\
            </actions>\n";
        let opts = sample_opts(PathBuf::from("/usr/local/bin/RaRust"));
        let merged = merge_thunar_uca_xml(Some(existing), &opts.exe_path, "rarust", &opts);
        assert!(merged.contains("<unique-id>user-term-1</unique-id>"));
        assert!(merged.contains("<unique-id>rarust-ctx-extract-here</unique-id>"));
        assert!(merged.contains("<submenu>RaRust</submenu>"));
        assert!(merged.contains("--ctx-extract-here %f"));
        assert!(merged.contains("--ctx-add-quick %F"));
        assert!(merged.contains("--ctx-add-quick-zip %F"));

        let stripped = strip_rarust_thunar_actions(&merged);
        assert!(stripped.contains("<unique-id>user-term-1</unique-id>"));
        assert!(!stripped.contains("rarust-ctx-"));
    }

    #[test]
    fn test_dolphin_nemo_and_mimeapps_helpers() {
        let opts = sample_opts(PathBuf::from("/usr/local/bin/RaRust"));
        let mimes = mime_types_for_extensions(&opts.extensions);
        let arch_sm = render_dolphin_archive_servicemenu(&opts.exe_path, "rarust", &mimes, &opts)
            .expect("dolphin archive servicemenu");
        assert!(arch_sm.contains("X-KDE-Submenu=RaRust"));
        assert!(arch_sm.contains("--ctx-extract-here %f"));
        assert!(arch_sm.contains("--ctx-extract-to-folder %f"));

        let gen_sm = render_dolphin_general_servicemenu(&opts.exe_path, "rarust", &opts)
            .expect("dolphin general servicemenu");
        assert!(gen_sm.contains("MimeType=all/all;inode/directory;"));
        assert!(gen_sm.contains("--ctx-add-quick %F"));
        assert!(gen_sm.contains("--ctx-add-quick-zip %F"));

        let existing_mime = "[Default Applications]\ntext/plain=gedit.desktop\n";
        let updated = update_mimeapps_content(existing_mime, &mimes, true, false);
        assert!(updated.contains("text/plain=gedit.desktop"));
        assert!(updated.contains("application/vnd.rar=rarust.desktop"));
        let cleaned = update_mimeapps_content(&updated, &[], false, true);
        assert!(cleaned.contains("text/plain=gedit.desktop"));
        assert!(!cleaned.contains("rarust.desktop"));
    }

    #[test]
    fn test_file_uri_and_clipboard_payload_roundtrip() {
        let p1 = PathBuf::from("/tmp/My Folder/file [1] #2.rar");
        let p2 = PathBuf::from("/tmp/plain.zip");
        let payload = format_gnome_copied_files(&[p1.clone(), p2.clone()], ClipboardEffect::Move);
        assert!(payload.starts_with("cut\nfile:///tmp/My%20Folder/file%20%5B1%5D%20%232.rar\nfile:///tmp/plain.zip"));

        let (parsed_paths, eff) = parse_clipboard_payload(&payload, None).unwrap();
        assert_eq!(eff, ClipboardEffect::Move);
        assert_eq!(parsed_paths, vec![p1.clone(), p2.clone()]);

        let uri_list = "# comment\r\nfile://localhost/tmp/My%20Folder/file%20%5B1%5D%20%232.rar\r\n";
        let (uri_paths, uri_eff) = parse_clipboard_payload(uri_list, Some(ClipboardEffect::Copy)).unwrap();
        assert_eq!(uri_eff, ClipboardEffect::Copy);
        assert_eq!(uri_paths, vec![p1]);
    }

    #[test]
    fn test_clipboard_files_fallback_roundtrip() {
        let td = tempfile::tempdir().unwrap();
        let f = td.path().join("sample.txt");
        std::fs::write(&f, b"clip").unwrap();
        set_clipboard_files(std::slice::from_ref(&f), ClipboardEffect::Copy).unwrap();
        let got = get_clipboard_files().unwrap();
        assert!(got.is_some());
        let (paths, eff) = got.unwrap();
        assert_eq!(eff, ClipboardEffect::Copy);
        assert_eq!(paths.len(), 1);
        set_clipboard_files(&[], ClipboardEffect::Copy).unwrap();
    }
}
