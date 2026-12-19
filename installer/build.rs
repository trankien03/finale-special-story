//! Packs the release build of Finale (../target/release/finale.exe, or the
//! file named by FINALE_EXE) into the installer, and gives the installer
//! the app icon and a manifest (runs without asking for admin rights).

use std::io::Write;
use std::path::PathBuf;

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = here.parent().unwrap().to_owned();
    let exe = std::env::var_os("FINALE_EXE").map(PathBuf::from).unwrap_or_else(|| root.join("target/release/finale.exe"));
    println!("cargo:rerun-if-env-changed=FINALE_EXE");
    println!("cargo:rerun-if-changed={}", exe.display());
    println!("cargo:rerun-if-changed=setup.rc");
    println!("cargo:rerun-if-changed=setup.manifest");
    println!("cargo:rerun-if-changed=../assets/finale.ico");

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("payload.zip");
    match std::fs::read(&exe) {
        Ok(bytes) => {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&out).unwrap());
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .compression_level(Some(9));
            zip.start_file("finale.exe", opts).unwrap();
            zip.write_all(&bytes).unwrap();
            zip.finish().unwrap();
        }
        Err(_) => {
            // Still builds (e.g. `cargo check --workspace`); the installer
            // then says it has nothing to install.
            println!("cargo:warning=No Finale build at {}: run `cargo build --release` first", exe.display());
            std::fs::write(&out, []).unwrap();
        }
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if let Err(e) = embed_resource::compile("setup.rc", embed_resource::NONE).manifest_optional() {
            println!("cargo:warning=Installer icon not built in: {e}");
        }
    }
}
