use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(out) = Command::new("where").arg("rc.exe").output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
                return Some(PathBuf::from(first));
            }
        }
    }

    let arch_dir = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };

    let kits_root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(kits_root) {
        let mut candidates: Vec<(String, PathBuf)> = Vec::new();
        for ent in entries.flatten() {
            let p = ent.path().join(arch_dir).join("rc.exe");
            if p.is_file() {
                candidates.push((ent.file_name().to_string_lossy().into_owned(), p));
            }
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0));
        if let Some((_, best)) = candidates.into_iter().next() {
            return Some(best);
        }
    }
    None
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    println!("cargo:rerun-if-changed=assets/canopy.rc");
    println!("cargo:rerun-if-changed=assets/canopy.ico");

    let rc_exe = find_rc_exe().expect("Windows SDK rc.exe not found");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR missing"));
    let res_path = out_dir.join("canopy.res");

    let status = Command::new(rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg("assets/canopy.rc")
        .status()
        .expect("failed to invoke rc.exe");

    assert!(status.success(), "rc.exe failed to compile assets/canopy.rc");
    println!("cargo:rustc-link-arg-bin=canopy={}", res_path.display());
}
