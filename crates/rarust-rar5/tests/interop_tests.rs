use std::path::{Path, PathBuf};
use std::process::Command;

use rarust_rar5::{
    CompressionMethod, Rar5Error, Rar5InputEntry, Rar5UpdateMode, Rar5WriteOptions,
    add_recovery_record, delete_entries, inspect_rar5, lock_archive, reconstruct_volumes,
    rename_entry, repair_rar5_archive, set_comment, update_entries, write_rar5_archive,
};

fn verify_with_external_unrar(path: &Path, password: Option<&str>) {
    let Some(exe) = std::env::var_os("RARUST_EXTERNAL_UNRAR") else {
        return;
    };
    let exe_path = PathBuf::from(exe);
    if !exe_path.is_file() {
        return;
    }
    let mut cmd = Command::new(&exe_path);
    cmd.arg("t").arg("-y");
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p-");
    }
    cmd.arg(path);
    let out = cmd.output().expect("Failed to launch external unrar binary");
    assert!(
        out.status.success(),
        "External unrar t failed for {} (code {:?}):\nstdout:\n{}\nstderr:\n{}",
        path.display(),
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn verify_with_unrar_rs(path: &Path, expected: &[(&str, &[u8])], password: Option<&str>) {
    let f = std::fs::File::open(path).expect("open rar");
    let mut arch = match password {
        Some(pw) => unrar_rs::RarArchive::open_with_password(f, pw).expect("unrar-rs open pw"),
        None => unrar_rs::RarArchive::open(f).expect("unrar-rs open"),
    };
    for (name, exp_bytes) in expected {
        let mut got = Vec::new();
        arch.by_name(name)
            .expect("unrar-rs by_name")
            .copy_to(&mut got)
            .expect("unrar-rs copy_to");
        assert_eq!(got.as_slice(), *exp_bytes, "Content mismatch for {name}");
    }
}

fn sample_entries() -> Vec<(String, Vec<u8>)> {
    let text = "RaRust RAR5 Archive Engine Test Payload — repeated text block! ".repeat(400);
    let mut binary = Vec::with_capacity(700_000);
    for i in 0..700_000usize {
        if i % 64 < 32 {
            binary.push((i % 7) as u8);
        } else {
            binary.push(((i.wrapping_mul(2654435761) >> 16) & 0xFF) as u8);
        }
    }
    vec![
        ("hello.txt".to_string(), b"Hello RaRust RAR5!".to_vec()),
        ("empty.bin".to_string(), Vec::new()),
        ("one.bin".to_string(), vec![0x42]),
        ("sub/repeated.txt".to_string(), text.into_bytes()),
        ("sub/large_multiblock.bin".to_string(), binary),
    ]
}

#[test]
fn test_all_compression_methods_and_solid() {
    let dir = tempfile::tempdir().unwrap();
    let samples = sample_entries();
    let inputs: Vec<Rar5InputEntry> = samples
        .iter()
        .map(|(n, d)| Rar5InputEntry::file(n.clone(), d.clone()))
        .collect();
    let expected: Vec<(&str, &[u8])> = samples
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();

    for (idx, &(method, solid)) in [
        (CompressionMethod::Store, false),
        (CompressionMethod::Fastest, false),
        (CompressionMethod::Fast, false),
        (CompressionMethod::Normal, false),
        (CompressionMethod::Good, false),
        (CompressionMethod::Best, false),
        (CompressionMethod::Normal, true),
        (CompressionMethod::Best, true),
    ]
    .iter()
    .enumerate()
    {
        let out_rar = dir.path().join(format!("test_{idx}.rar"));
        let opts = Rar5WriteOptions {
            method,
            dict_size: 1024 * 1024,
            solid,
            use_blake2: true,
            comment: Some(format!("RaRust comment method={method:?} solid={solid}")),
            ..Default::default()
        };
        let res = write_rar5_archive(&out_rar, &inputs, &opts).unwrap();
        assert_eq!(res.volume_paths.len(), 1);
        verify_with_unrar_rs(&out_rar, &expected, None);
        verify_with_external_unrar(&out_rar, None);

        let meta = inspect_rar5(&out_rar, None).unwrap();
        assert_eq!(meta.is_solid, solid);
        assert!(meta.comment.as_deref().unwrap().contains("RaRust comment"));
    }
}

#[test]
fn test_encryption_p_and_hp() {
    let dir = tempfile::tempdir().unwrap();
    let samples = sample_entries();
    let inputs: Vec<Rar5InputEntry> = samples
        .iter()
        .map(|(n, d)| Rar5InputEntry::file(n.clone(), d.clone()))
        .collect();
    let expected: Vec<(&str, &[u8])> = samples
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();

    let p_rar = dir.path().join("enc_p.rar");
    let opts_p = Rar5WriteOptions {
        method: CompressionMethod::Normal,
        password: Some("Sifre123!".into()),
        encrypt_headers: false,
        use_blake2: true,
        ..Default::default()
    };
    write_rar5_archive(&p_rar, &inputs, &opts_p).unwrap();
    verify_with_unrar_rs(&p_rar, &expected, Some("Sifre123!"));
    verify_with_external_unrar(&p_rar, Some("Sifre123!"));

    let hp_rar = dir.path().join("enc_hp.rar");
    let opts_hp = Rar5WriteOptions {
        method: CompressionMethod::Normal,
        password: Some("HeaderPass99".into()),
        encrypt_headers: true,
        use_blake2: true,
        ..Default::default()
    };
    write_rar5_archive(&hp_rar, &inputs, &opts_hp).unwrap();
    verify_with_unrar_rs(&hp_rar, &expected, Some("HeaderPass99"));
    verify_with_external_unrar(&hp_rar, Some("HeaderPass99"));
}

#[test]
fn test_multivolume_and_rev_reconstruct() {
    let dir = tempfile::tempdir().unwrap();
    let mut big = Vec::with_capacity(420_000);
    let mut rng: u64 = 0x1234_5678_9ABC_DEF0;
    for _ in 0..420_000usize {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        big.push((rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8);
    }
    let inputs = vec![
        Rar5InputEntry::file("parted_a.bin", big[..200_000].to_vec()),
        Rar5InputEntry::file("parted_b.bin", big[200_000..].to_vec()),
    ];
    let out_rar = dir.path().join("multi.rar");
    let opts = Rar5WriteOptions {
        method: CompressionMethod::Fast,
        volume_size: Some(120 * 1024),
        recovery_volumes: 2,
        ..Default::default()
    };
    let res = write_rar5_archive(&out_rar, &inputs, &opts).unwrap();
    assert!(res.volume_paths.len() >= 3, "Expected >= 3 parts, got {:?}", res.volume_paths);
    assert_eq!(res.recovery_volume_paths.len(), 2);

    verify_with_external_unrar(&res.volume_paths[0], None);

    let missing = res.volume_paths[1].clone();
    std::fs::remove_file(&missing).unwrap();
    let mut all_paths: Vec<PathBuf> = res.volume_paths.clone();
    all_paths.extend(res.recovery_volume_paths.clone());
    let restored = reconstruct_volumes(&all_paths, true).unwrap();
    assert!(!restored.is_empty());
    assert!(missing.exists());
    verify_with_external_unrar(&res.volume_paths[0], None);
}

#[test]
fn test_recovery_record_and_repair() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = Vec::with_capacity(150_000);
    for i in 0..150_000usize {
        data.push(((i * 37) ^ (i >> 3)) as u8);
    }
    let inputs = vec![Rar5InputEntry::file("payload.bin", data.clone())];
    let out_rar = dir.path().join("protected.rar");
    let opts = Rar5WriteOptions {
        method: CompressionMethod::Normal,
        recovery_percent: Some(10),
        ..Default::default()
    };
    write_rar5_archive(&out_rar, &inputs, &opts).unwrap();
    verify_with_external_unrar(&out_rar, None);

    let mut bytes = std::fs::read(&out_rar).unwrap();
    let corrupt_pos = bytes.len() / 3;
    for b in &mut bytes[corrupt_pos..corrupt_pos + 256] {
        *b ^= 0xFF;
    }
    std::fs::write(&out_rar, &bytes).unwrap();

    let rep_dir = dir.path().join("repaired");
    std::fs::create_dir_all(&rep_dir).unwrap();
    let rep = repair_rar5_archive(&out_rar, &rep_dir).unwrap();
    assert!(rep.used_recovery_record, "Expected RR repair: {:?}", rep.log);
    assert!(rep.sectors_recovered > 0);
    verify_with_external_unrar(&rep.repaired_path, None);
    verify_with_unrar_rs(&rep.repaired_path, &[("payload.bin", &data)], None);
}

#[test]
fn test_lock_and_modify_operations() {
    let dir = tempfile::tempdir().unwrap();
    let out_rar = dir.path().join("mod.rar");
    let inputs = vec![
        Rar5InputEntry::file("a.txt", b"Alpha".to_vec()),
        Rar5InputEntry::file("b.txt", b"Beta".to_vec()),
    ];
    write_rar5_archive(&out_rar, &inputs, &Rar5WriteOptions::default()).unwrap();

    set_comment(&out_rar, Some("Updated comment".into()), None).unwrap();
    assert!(rename_entry(&out_rar, "a.txt", "renamed_a.txt", None).unwrap());
    assert_eq!(delete_entries(&out_rar, &["b.txt".into()], None).unwrap(), 1);
    update_entries(
        &out_rar,
        &[Rar5InputEntry::file("c.txt", b"Gamma".to_vec())],
        Rar5UpdateMode::AddAndReplace,
        &Rar5WriteOptions::default(),
    )
    .unwrap();
    add_recovery_record(&out_rar, 5, None).unwrap();

    verify_with_external_unrar(&out_rar, None);
    verify_with_unrar_rs(
        &out_rar,
        &[("renamed_a.txt", b"Alpha"), ("c.txt", b"Gamma")],
        None,
    );

    lock_archive(&out_rar, None).unwrap();
    let err = set_comment(&out_rar, Some("Should fail".into()), None).unwrap_err();
    assert!(matches!(err, Rar5Error::LockedArchive));
}

#[test]
fn test_reverse_interop_from_external_rar() {
    let Some(exe) = std::env::var_os("RARUST_EXTERNAL_RAR") else {
        return;
    };
    let exe_path = PathBuf::from(exe);
    if !exe_path.is_file() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("sample.txt");
    let payload = "External RAR5 reference archive test content!\n".repeat(100);
    std::fs::write(&src, &payload).unwrap();

    let real_rar = dir.path().join("official.rar");
    let out = Command::new(&exe_path)
        .args(["a", "-ma5", "-m3", "-ep1"])
        .arg(&real_rar)
        .arg(&src)
        .output()
        .expect("external rar binary");
    assert!(out.status.success(), "External rar binary failed");

    let meta = inspect_rar5(&real_rar, None).unwrap();
    assert_eq!(meta.file_count, 1);
    verify_with_unrar_rs(&real_rar, &[("sample.txt", payload.as_bytes())], None);
}
