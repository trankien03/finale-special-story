//! Builds the app icon into finale.exe on Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/finale.rc");
    println!("cargo:rerun-if-changed=assets/finale.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Only warn if no resource compiler is found: the app still builds,
        // just without its icon in Explorer.
        if let Err(e) = embed_resource::compile("assets/finale.rc", embed_resource::NONE).manifest_optional() {
            println!("cargo:warning=App icon not built into the exe: {e}");
        }
    }
}
