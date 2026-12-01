//! Gives the Windows programs the Wren icon in Explorer and shortcuts, and the
//! version details shown in their properties.
//!
//! It compiles `assets/wren.rc` with the Windows SDK's resource compiler
//! (`rc.exe`) and links the result into the binaries. If `rc.exe` cannot be
//! found, the build goes on without them and says so. The window's own icon is
//! set in code and does not depend on this.
//!
//! It also has Windows' media libraries loaded only when first used, which is
//! for FLAC and MP3 export. Some editions of Windows come without them, and the
//! programs must still start there.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/wren.rc");
    println!("cargo:rerun-if-changed=assets/wren.ico");
    println!("cargo:rerun-if-env-changed=RC");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows-msvc") {
        return;
    }
    for library in ["mfplat.dll", "mfreadwrite.dll"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    let Some(rc) = find_rc(&target) else {
        println!("cargo:warning=rc.exe not found: the programs are built without the Wren icon. Set RC to its path.");
        return;
    };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let out = out_dir.join("wren.res");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let part = |name: &str| std::env::var(name).expect("Cargo sets the version");
    let version = format!(
        "#define WREN_VERSION_NUMBERS {},{},{},0\n#define WREN_VERSION_TEXT \"{}\"\n",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH"),
        part("CARGO_PKG_VERSION"),
    );
    std::fs::write(out_dir.join("version.h"), version).expect("write version.h");
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/i")
        .arg(&out_dir)
        .arg("/fo")
        .arg(&out)
        .arg(manifest.join("assets").join("wren.rc"))
        .current_dir(manifest.join("assets"))
        .status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", out.display()),
        Ok(s) => println!("cargo:warning=rc.exe failed ({s}): the programs are built without the Wren icon."),
        Err(e) => println!("cargo:warning=could not run rc.exe ({e}): the programs are built without the Wren icon."),
    }
}

/// `RC` if set, else the newest Windows 10/11 SDK's compiler for this machine.
fn find_rc(target: &str) -> Option<PathBuf> {
    if let Some(rc) = std::env::var_os("RC") {
        return Some(rc.into());
    }
    let arch = if target.starts_with("aarch64") { "arm64" } else if target.starts_with("i686") { "x86" } else { "x64" };
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(kits).ok()?.flatten().map(|e| e.path()).collect();
    versions.sort();
    versions.into_iter().rev().map(|v| v.join(arch).join("rc.exe")).find(|rc| rc.is_file())
}
