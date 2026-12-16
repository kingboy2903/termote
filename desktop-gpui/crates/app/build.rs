//! On Windows, puts the app's icon (and its version) into the exe as
//! resources: Explorer, the taskbar and Alt+Tab show icon 1, and GPUI loads
//! the same icon 1 for its windows (gpui_platform_windows load_icon).
//! Compiled with windres from llvm-mingw: build-windows.sh names it in
//! RC_x86_64_pc_windows_gnullvm. Elsewhere this does nothing.

use std::path::PathBuf;
use std::process::Command;

include!("src/app_name.rs");

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/app_name.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let target = std::env::var("TARGET").unwrap_or_default();
    let rc_var = format!("RC_{}", target.replace('-', "_"));
    println!("cargo:rerun-if-env-changed={rc_var}");
    println!("cargo:rerun-if-env-changed=RC");
    let rc = std::env::var(&rc_var).or_else(|_| std::env::var("RC")).unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());

    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon = dir.join("assets").join("app-icon.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let nums: Vec<u32> = version.split(['.', '-']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    let (a, b, c) = (nums.first().copied().unwrap_or(0), nums.get(1).copied().unwrap_or(0), nums.get(2).copied().unwrap_or(0));
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "{APP_NAME}"
      VALUE "ProductName", "{APP_NAME}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "termote-gpui.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
    );
    let rc_file = out.join("app.rc");
    let obj = out.join("app-res.o");
    std::fs::write(&rc_file, script).expect("write app.rc");
    let status = Command::new(&rc)
        .arg("-O")
        .arg("coff")
        .arg("-i")
        .arg(&rc_file)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap_or_else(|e| panic!("{rc} (the resource compiler; set {rc_var}) did not run: {e}"));
    assert!(status.success(), "{rc} failed on {}", rc_file.display());
    // The object is linked whole into the exe: nothing refers to its symbols.
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
