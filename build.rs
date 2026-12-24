use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    slint_build::compile("ui/app.slint").unwrap();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        resources();
    }
}

/// Icona e versione dentro palmix.exe.
fn resources() {
    println!("cargo:rerun-if-changed=packaging/windows/palmix.ico");
    let (version, out) = (env::var("CARGO_PKG_VERSION").unwrap(), PathBuf::from(env::var("OUT_DIR").unwrap()));
    let numbers = version.replace('.', ",") + ",0";
    let text = format!(
        r#"1 ICON "packaging/windows/palmix.ico"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
{{ BLOCK "StringFileInfo" {{ BLOCK "040904b0" {{
     VALUE "ProductName", "PalMix"
     VALUE "FileDescription", "PalMix"
     VALUE "FileVersion", "{version}"
     VALUE "ProductVersion", "{version}"
     VALUE "OriginalFilename", "palmix.exe"
     VALUE "LegalCopyright", "GPL-3.0"
   }} }}
   BLOCK "VarFileInfo" {{ VALUE "Translation", 0x409, 1200 }} }}
"#
    );
    let (rc, object) = (out.join("palmix.rc"), out.join("palmix.o"));
    fs::write(&rc, text).unwrap();
    let done = Command::new("x86_64-w64-mingw32-windres").arg(&rc).arg(&object).status().expect("windres");
    assert!(done.success());
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
