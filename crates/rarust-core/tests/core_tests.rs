use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use rarust_core::archive::{
    CreateOptions, ExtractOptions, NoopProgress, OperationControl, OverwriteMode,
};
use rarust_core::format::{ArchiveFormat, detect_format};
use rarust_core::formats_io::{
    create_or_update_archive, extract_archive, inspect_archive, read_archive_entry_bytes,
    repair_archive, set_archive_comment, test_archive,
};
use rarust_core::passwords::{
    PasswordRecord, PasswordVault, candidate_passwords_for_archive, load_vault, save_vault,
};
use rarust_core::security::sanitize_extract_path;
use rarust_core::sfx::{SfxConfig, SfxSilentMode, convert_archive_to_sfx};
use rarust_core::tools::benchmark::run_benchmark_loop;
use rarust_core::tools::convert::{ConvertOptions, convert_archives};
use rarust_core::tools::find::{FindOptions, find_files};
use rarust_core::tools::prognosis::{compute_folder_stats, estimate_compression_prognosis};
use rarust_core::tools::report::{ReportFormat, ReportOptions, generate_report};
use rarust_core::unix_z::decompress_unix_z;

#[test]
fn test_all_creatable_formats_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(src_dir.join("nested")).unwrap();
    std::fs::write(src_dir.join("a.txt"), "Merhaba Dünya RaRust ğüşıöç!".repeat(50)).unwrap();
    std::fs::write(src_dir.join("nested/b.bin"), vec![0xABu8; 4096]).unwrap();

    let ctrl = OperationControl::new();
    for fmt in ArchiveFormat::creatable_formats() {
        let arc_path = dir.path().join(format!("test_{:?}.{}", fmt, fmt.extension()));
        let opts = CreateOptions {
            format: *fmt,
            password: if fmt.supports_encryption() {
                Some("Pass123!".into())
            } else {
                None
            },
            comment: if fmt.supports_comment() {
                Some("Format comment".into())
            } else {
                None
            },
            ..Default::default()
        };
        let srcs = vec![src_dir.join("a.txt"), src_dir.join("nested")];
        create_or_update_archive(&arc_path, &srcs, Some(&src_dir), &opts, &ctrl, &NoopProgress)
            .unwrap_or_else(|e| panic!("Create failed for {fmt:?}: {e}"));

        assert_eq!(detect_format(&arc_path), Some(*fmt));
        let info = inspect_archive(&arc_path, opts.password.as_deref()).unwrap();
        assert!(info.file_count >= 2, "Missing files in {fmt:?}");

        test_archive(&arc_path, opts.password.as_deref(), &ctrl, &NoopProgress).unwrap();

        let out_dir = dir.path().join(format!("out_{fmt:?}"));
        let ext_opts = ExtractOptions {
            dest_dir: out_dir.clone(),
            overwrite_mode: OverwriteMode::OverwriteAll,
            password: opts.password.clone(),
            ..Default::default()
        };
        extract_archive(&arc_path, &ext_opts, &ctrl, &NoopProgress).unwrap();
        assert_eq!(
            std::fs::read(out_dir.join("a.txt")).unwrap(),
            std::fs::read(src_dir.join("a.txt")).unwrap()
        );
        assert_eq!(
            std::fs::read(out_dir.join("nested/b.bin")).unwrap(),
            std::fs::read(src_dir.join("nested/b.bin")).unwrap()
        );
    }
}

#[test]
fn test_sfx_build_and_execute_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("hello.txt");
    std::fs::write(&src, b"Self extracting archive payload!").unwrap();
    let rar_path = dir.path().join("base.rar");
    let ctrl = OperationControl::new();
    create_or_update_archive(
        &rar_path,
        std::slice::from_ref(&src),
        Some(dir.path()),
        &CreateOptions::default(),
        &ctrl,
        &NoopProgress,
    )
    .unwrap();

    let sfx_exe = dir.path().join("installer.exe");
    let cfg = SfxConfig {
        silent_mode: SfxSilentMode::HideAll,
        ..Default::default()
    };
    convert_archive_to_sfx(&rar_path, &sfx_exe, &cfg, None).unwrap();
    assert_eq!(detect_format(&sfx_exe), Some(ArchiveFormat::Rar5));

    let out_dir = dir.path().join("sfx_out");
    let status = Command::new(&sfx_exe)
        .arg("-s")
        .arg("-y")
        .arg(format!("-d{}", out_dir.display()))
        .status()
        .unwrap();
    assert!(status.success(), "SFX exe exited with {status:?}");
    assert_eq!(
        std::fs::read(out_dir.join("hello.txt")).unwrap(),
        b"Self extracting archive payload!"
    );
}

#[test]
fn test_zip_repair_and_comment() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("doc.txt");
    std::fs::write(&src, b"Important ZIP content to recover!").unwrap();
    let zip_path = dir.path().join("broken.zip");
    create_or_update_archive(
        &zip_path,
        std::slice::from_ref(&src),
        Some(dir.path()),
        &CreateOptions {
            format: ArchiveFormat::Zip,
            method: 2,
            ..Default::default()
        },
        &OperationControl::new(),
        &NoopProgress,
    )
    .unwrap();
    set_archive_comment(&zip_path, Some("ZIP cmt".into()), None).unwrap();

    let mut bytes = std::fs::read(&zip_path).unwrap();
    let truncate_at = bytes.len() - 40;
    bytes.truncate(truncate_at);
    std::fs::write(&zip_path, &bytes).unwrap();

    let rep_dir = dir.path().join("rep");
    let rep = repair_archive(&zip_path, &rep_dir, Some(true)).unwrap();
    let recovered = read_archive_entry_bytes(&rep.repaired_path, "doc.txt", None).unwrap();
    assert_eq!(recovered, b"Important ZIP content to recover!");
}

#[test]
fn test_security_zipslip_and_prohibited() {
    assert!(sanitize_extract_path("../../etc/passwd", false).is_none());
    assert!(sanitize_extract_path("C:\\Windows\\system32\\cmd.exe", false).is_none());
    assert!(sanitize_extract_path("folder/CON.txt", false).is_none());
    assert_eq!(
        sanitize_extract_path("safe/sub/file.txt", false).unwrap(),
        PathBuf::from("safe").join("sub").join("file.txt")
    );
}

#[test]
fn test_unix_z_and_uue() {
    let raw_z = [0x1F, 0x9D, 0x89, 0x41, 0x84, 0x04];
    let out = decompress_unix_z(&raw_z).unwrap();
    assert_eq!(out, b"AB");

    let dir = tempfile::tempdir().unwrap();
    let encoded = uuencoding::encode(b"UUE_PAYLOAD", "uue_test.txt", 0o644);
    let uue_path = dir.path().join("test.uue");
    std::fs::write(&uue_path, encoded).unwrap();
    assert_eq!(detect_format(&uue_path), Some(ArchiveFormat::Uue));
    let got = read_archive_entry_bytes(&uue_path, "uue_test.txt", None).unwrap();
    assert_eq!(got, b"UUE_PAYLOAD");
}

#[test]
fn test_tools_find_convert_report_bench_prognosis_and_vault() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("data.txt");
    std::fs::write(&src, b"SecretMarkerHEX_CAFEBABE in text!").unwrap();
    let zip_path = dir.path().join("item.zip");
    let ctrl = OperationControl::new();

    create_or_update_archive(
        &zip_path,
        std::slice::from_ref(&src),
        Some(dir.path()),
        &CreateOptions {
            format: ArchiveFormat::Zip,
            ..Default::default()
        },
        &ctrl,
        &NoopProgress,
    )
    .unwrap();

    let hits = find_files(
        &FindOptions {
            search_area: dir.path().to_path_buf(),
            search_text: "CAFEBABE".into(),
            in_files: false,
            in_archives: true,
            ..Default::default()
        },
        &ctrl,
        |_| {},
    )
    .unwrap();
    assert_eq!(hits.len(), 1);

    let hex_hits = find_files(
        &FindOptions {
            search_area: dir.path().to_path_buf(),
            search_text: "43 41 46 45 42 41 42 45".into(),
            hex_search: true,
            in_files: true,
            in_archives: false,
            ..Default::default()
        },
        &ctrl,
        |_| {},
    )
    .unwrap();
    assert_eq!(hex_hits.len(), 1);

    let conv_dir = dir.path().join("converted");
    let stats = convert_archives(
        &ConvertOptions {
            archives: vec![zip_path.clone()],
            target_format: ArchiveFormat::Rar5,
            create_options: CreateOptions::default(),
            dest_folder: Some(conv_dir.clone()),
            delete_originals: false,
            skip_encrypted: false,
            lowest_allowed_ratio_pct: None,
            password: None,
        },
        &ctrl,
        &NoopProgress,
    )
    .unwrap();
    assert_eq!(stats.converted, 1);
    assert_eq!(detect_format(&conv_dir.join("item.rar")), Some(ArchiveFormat::Rar5));

    let rep_html = dir.path().join("report.html");
    let html = generate_report(
        std::slice::from_ref(&zip_path),
        &ReportOptions {
            output_file: Some(rep_html.clone()),
            format: ReportFormat::Html,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(html.contains("data.txt"));
    assert!(rep_html.exists());

    let fstats = compute_folder_stats(&[dir.path().to_path_buf()]);
    assert!(fstats.files >= 2);
    let prog = estimate_compression_prognosis(&[src.clone()], fstats.total_size);
    assert!(prog.estimated_packed_size > 0);

    let mut last_kbps = 0;
    run_benchmark_loop(
        true,
        2,
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        Some(Duration::from_millis(400)),
        |snap| {
            if snap.resulting_kbps > 0 {
                last_kbps = snap.resulting_kbps;
            }
        },
    );
    assert!(last_kbps > 0);

    let vault = PasswordVault {
        records: vec![PasswordRecord {
            password: "MyVaultSecret!".into(),
            label: "Work".into(),
            archive_masks: "*.rar;secret*".into(),
            accept_without_confirmation: true,
        }],
        autocomplete: true,
        autodetect: true,
        has_master_password: true,
    };
    let cands = candidate_passwords_for_archive(&vault, &conv_dir.join("item.rar"));
    assert_eq!(cands, vec!["MyVaultSecret!".to_string()]);
    let _ = (save_vault, load_vault);
}

#[test]
fn test_language_locale_detection_and_defaults() {
    use rarust_core::config::{AppConfig, Language};

    let cfg = AppConfig::default();
    assert_eq!(cfg.language, Language::Auto);
    assert_eq!(cfg.autodetect_label, "Auto-detect");
    assert_eq!(Language::ALL.len(), 49);

    assert_eq!(Language::from_locale_tag("en-US"), Language::English);
    assert_eq!(Language::from_locale_tag("de-DE"), Language::German);
    assert_eq!(Language::from_locale_tag("fr_FR.UTF-8"), Language::French);
    assert_eq!(Language::from_locale_tag("ja-JP"), Language::Japanese);
    assert_eq!(Language::from_locale_tag("ko-KR"), Language::Korean);
    assert_eq!(Language::from_locale_tag("zh-CN"), Language::ChineseSimplified);
    assert_eq!(Language::from_locale_tag("zh-TW"), Language::ChineseTraditional);
    assert_eq!(Language::from_locale_tag("zh-HK"), Language::ChineseTraditional);
    assert_eq!(Language::from_locale_tag("pt-BR"), Language::PortugueseBrazilian);
    assert_eq!(Language::from_locale_tag("pt-PT"), Language::Portuguese);
    assert_eq!(Language::from_locale_tag("es-ES"), Language::Spanish);
    assert_eq!(Language::from_locale_tag("es-MX"), Language::SpanishLatAm);
    assert_eq!(Language::from_locale_tag("sr-Latn-RS"), Language::SerbianLatin);
    assert_eq!(Language::from_locale_tag("sr-Cyrl-RS"), Language::SerbianCyrillic);
    assert_eq!(Language::from_locale_tag("ru-RU"), Language::Russian);
    assert_eq!(Language::from_locale_tag("ar-SA"), Language::Arabic);
    assert_eq!(Language::from_locale_tag("tr-TR"), Language::Turkish);
    assert_eq!(Language::from_locale_tag("xx-UNKNOWN"), Language::English);

    let resolved = Language::Auto.resolve();
    assert_ne!(resolved, Language::Auto);
}
