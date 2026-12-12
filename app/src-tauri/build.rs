fn main() {
    // Android phones are moving from 4 KB to 16 KB memory pages. A library
    // laid out for 4 KB will not load on a 16 KB phone, and Android warns
    // about it on the rest; laid out for 16 KB it loads on both. NDK 28
    // and later do this unasked; this project builds with NDK 26. It is
    // set here because the Android build sets RUSTFLAGS itself, which
    // makes cargo ignore the same setting in a config file.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg=-Wl,-z,max-page-size=16384");
        println!("cargo:rustc-link-arg=-Wl,-z,common-page-size=16384");
    }
    tauri_build::build()
}
