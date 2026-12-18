use std::env;
use std::path::PathBuf;

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the interface didn't compile");
    mpv();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows();
    }
}

/// The libmpv a release ships with: `TUBCAL_MPV_LIB_DIR` holds what the app links
/// against (bundle.py's `mpv` step: mpv.lib for Windows' DLL, the Mac's dylibs,
/// linux/libmpv.sh's libmpv.so.2), and the app looks for the library in `lib/`
/// beside itself (Windows finds the DLL beside the program anyway). Without it, the
/// computer's own libmpv, as in any build from the repository.
fn mpv() {
    println!("cargo:rerun-if-env-changed=TUBCAL_MPV_LIB_DIR");
    let Ok(dir) = env::var("TUBCAL_MPV_LIB_DIR") else { return };
    println!("cargo:rustc-link-search=native={dir}");
    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path/lib"),
        Ok("linux") => println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN/lib"),
        _ => {}
    }
}

/// Windows: the program's icon and details (Task Manager names a program by its
/// description).
fn windows() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = root.join("windows").join("tubcal.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let num = |part: &str| env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap();
    let (major, minor, patch) = (num("MAJOR"), num("MINOR"), num("PATCH"));
    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Tubcal"
      VALUE "FileDescription", "Tubcal"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "Tubcal"
      VALUE "LegalCopyright", "GPL-3.0-or-later"
      VALUE "OriginalFilename", "Tubcal.exe"
      VALUE "ProductName", "Tubcal"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "\\\\"),
    );
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("tubcal.rc");
    std::fs::write(&out, rc).expect("the resource script");
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().expect("the Windows resources");
}
