use rarust_cli::{exit_code, run_cli};
use tempfile::tempdir;

#[test]
fn cli_full_rar5_workflow() {
    let td = tempdir().unwrap();
    let src_dir = td.path().join("src");
    std::fs::create_dir_all(src_dir.join("sub")).unwrap();
    std::fs::write(src_dir.join("alpha.txt"), b"Alpha content repeated ".repeat(40)).unwrap();
    std::fs::write(src_dir.join("sub").join("beta.txt"), b"Beta payload 123456").unwrap();

    let cmt_file = td.path().join("cmt.txt");
    std::fs::write(&cmt_file, "CLI comment test").unwrap();

    let arc = td.path().join("pack.rar");

    let rc = run_cli(&[
        "a".into(),
        "-cfg-".into(),
        "-m3".into(),
        "-s".into(),
        "-htb".into(),
        "-rr3".into(),
        format!("-z{}", cmt_file.display()),
        arc.to_string_lossy().to_string(),
        src_dir.to_string_lossy().to_string(),
    ]);
    assert_eq!(rc, exit_code::SUCCESS);
    assert!(arc.exists());

    let rc = run_cli(&["t".into(), "-cfg-".into(), arc.to_string_lossy().to_string()]);
    assert_eq!(rc, exit_code::SUCCESS);

    assert_eq!(
        run_cli(&["vt".into(), "-cfg-".into(), arc.to_string_lossy().to_string()]),
        exit_code::SUCCESS
    );
    assert_eq!(
        run_cli(&["info".into(), "-cfg-".into(), arc.to_string_lossy().to_string()]),
        exit_code::SUCCESS
    );
    let exported_cmt = td.path().join("out_cmt.txt");
    assert_eq!(
        run_cli(&[
            "cw".into(),
            "-cfg-".into(),
            arc.to_string_lossy().to_string(),
            exported_cmt.to_string_lossy().to_string()
        ]),
        exit_code::SUCCESS
    );
    assert_eq!(std::fs::read_to_string(&exported_cmt).unwrap(), "CLI comment test");

    assert_eq!(
        run_cli(&[
            "rn".into(),
            "-cfg-".into(),
            arc.to_string_lossy().to_string(),
            "src/alpha.txt".into(),
            "src/alpha_ren.txt".into()
        ]),
        exit_code::SUCCESS
    );
    assert_eq!(
        run_cli(&[
            "d".into(),
            "-cfg-".into(),
            arc.to_string_lossy().to_string(),
            "src/sub/beta.txt".into()
        ]),
        exit_code::SUCCESS
    );

    let out_dir = td.path().join("extracted");
    assert_eq!(
        run_cli(&[
            "x".into(),
            "-cfg-".into(),
            "-y".into(),
            arc.to_string_lossy().to_string(),
            out_dir.to_string_lossy().to_string()
        ]),
        exit_code::SUCCESS
    );
    assert!(out_dir.join("src").join("alpha_ren.txt").exists());
    assert!(!out_dir.join("src").join("sub").join("beta.txt").exists());

    assert_eq!(
        run_cli(&["k".into(), "-cfg-".into(), arc.to_string_lossy().to_string()]),
        exit_code::SUCCESS
    );
    let rc_locked = run_cli(&[
        "d".into(),
        "-cfg-".into(),
        arc.to_string_lossy().to_string(),
        "src/alpha_ren.txt".into(),
    ]);
    assert_eq!(rc_locked, exit_code::LOCKED_ARCHIVE);
}

#[test]
fn cli_listfile_convert_find_report_and_volumes_rev() {
    let td = tempdir().unwrap();
    let f1 = td.path().join("doc1.txt");
    let f2 = td.path().join("doc2.txt");
    std::fs::write(&f1, b"needle-token inside document one").unwrap();
    std::fs::write(&f2, b"second document ".repeat(8000)).unwrap();

    let listfile = td.path().join("files.lst");
    std::fs::write(
        &listfile,
        format!("// listfile comment\n{}\n{}\n", f1.display(), f2.display()),
    )
    .unwrap();

    let zip_arc = td.path().join("bundle.zip");
    assert_eq!(
        run_cli(&[
            "a".into(),
            "-cfg-".into(),
            "-ep".into(),
            zip_arc.to_string_lossy().to_string(),
            format!("@{}", listfile.display()),
        ]),
        exit_code::SUCCESS
    );

    assert_eq!(
        run_cli(&[
            "find".into(),
            "-cfg-".into(),
            "-text=needle-token".into(),
            td.path().to_string_lossy().to_string(),
            "*.*".into(),
        ]),
        exit_code::SUCCESS
    );

    let conv_dir = td.path().join("conv");
    assert_eq!(
        run_cli(&[
            "convert".into(),
            "-cfg-".into(),
            "-fmt=rar5".into(),
            format!("-op{}", conv_dir.display()),
            zip_arc.to_string_lossy().to_string(),
        ]),
        exit_code::SUCCESS
    );
    assert!(conv_dir.join("bundle.rar").exists());

    let rep_html = td.path().join("report.html");
    assert_eq!(
        run_cli(&[
            "report".into(),
            "-cfg-".into(),
            "-report=html".into(),
            format!("-op{}", rep_html.display()),
            conv_dir.join("bundle.rar").to_string_lossy().to_string(),
        ]),
        exit_code::SUCCESS
    );
    assert!(std::fs::read_to_string(&rep_html).unwrap().contains("doc1.txt"));

    let big = td.path().join("big.bin");
    let data: Vec<u8> = (0..180_000u32).map(|i| ((i * 131 + i / 7) & 0xFF) as u8).collect();
    std::fs::write(&big, data).unwrap();
    let mv = td.path().join("mv.rar");
    assert_eq!(
        run_cli(&[
            "a".into(),
            "-cfg-".into(),
            "-m0".into(),
            "-v64k".into(),
            "-rv1".into(),
            mv.to_string_lossy().to_string(),
            big.to_string_lossy().to_string(),
        ]),
        exit_code::SUCCESS
    );
    let part2 = td.path().join("mv.part2.rar");
    let rev1 = td.path().join("mv.part1.rev");
    assert!(part2.exists());
    assert!(rev1.exists());
    let orig_bytes = std::fs::read(&part2).unwrap();
    std::fs::remove_file(&part2).unwrap();
    assert_eq!(
        run_cli(&["rc".into(), "-cfg-".into(), rev1.to_string_lossy().to_string()]),
        exit_code::SUCCESS
    );
    assert_eq!(std::fs::read(&part2).unwrap(), orig_bytes);
}
