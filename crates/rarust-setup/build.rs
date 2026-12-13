use std::env;
use std::path::PathBuf;
use std::process::Command;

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
    println!("cargo:rerun-if-changed=../../assets/rarust.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let src_ico = manifest_dir.join("../../assets/rarust.ico");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let ico_path = out_dir.join("rarust_setup.ico");
    std::fs::copy(&src_ico, &ico_path).expect("copy assets/rarust.ico");

    let rc_path = out_dir.join("rarust_setup.rc");
    let rc_content = format!(
        "1 ICON \"{}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION 1,0,0,0\n\
         PRODUCTVERSION 1,0,0,0\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904E4\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"RaRust\"\n\
               VALUE \"FileDescription\", \"RaRust 1.0 Setup & Uninstaller\"\n\
               VALUE \"FileVersion\", \"1.0.0\"\n\
               VALUE \"ProductName\", \"RaRust\"\n\
               VALUE \"ProductVersion\", \"1.0.0\"\n\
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
