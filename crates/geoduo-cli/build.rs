use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=geoduo.rc");
    println!("cargo:rerun-if-changed=../../assets/geoduo.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR missing"));
    let res_path = out_dir.join("geoduo.res");

    // Try rc.exe on PATH first, then fall back to standard Windows Kits locations.
    let rc_bin = find_rc_exe();
    let status = Command::new(rc_bin)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg("geoduo.rc")
        .status();

    if let Ok(st) = status
        && st.success()
        && res_path.exists()
    {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}

fn find_rc_exe() -> PathBuf {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return PathBuf::from("rc.exe");
    }
    let kits_bin = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(&kits_bin) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("x64").join("rc.exe").exists())
            .collect();
        versions.sort();
        if let Some(latest) = versions.pop() {
            return latest.join("x64").join("rc.exe");
        }
    }
    PathBuf::from("rc.exe")
}
