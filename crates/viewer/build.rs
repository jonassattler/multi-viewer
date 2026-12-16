//! Windows only: the executable's icon, and what Explorer and the Task Manager say of it.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let icon = root.join("packaging/windows/multi-viewer.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let icon = icon.display().to_string().replace('\\', "/");
    let version = env!("CARGO_PKG_VERSION");
    let part = |name: &str| std::env::var(name).unwrap_or_default();
    let numbers = format!(
        "{},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH")
    );
    // 040904b0: in US English, as UTF-16.
    let text = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Jonas Sattler"
      VALUE "FileDescription", "multi-viewer"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "multi-viewer"
      VALUE "LegalCopyright", "Copyright (c) 2026, Jonas Sattler. BSD 3-Clause License"
      VALUE "OriginalFilename", "multi-viewer.exe"
      VALUE "ProductName", "multi-viewer"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let rc = Path::new(&std::env::var("OUT_DIR").expect("cargo sets it")).join("multi-viewer.rc");
    std::fs::write(&rc, text).expect("the build's folder can be written to");
    embed_resource::compile_for(&rc, ["multi-viewer"], embed_resource::NONE)
        .manifest_required()
        .expect("the executable's icon and version");
}
