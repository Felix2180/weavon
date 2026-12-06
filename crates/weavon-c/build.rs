//! Sets the macOS shared library install name (`LC_ID_DYLIB`) to
//! `@rpath/libweavon_c.dylib` so local builds, wheels, and release archives
//! never embed a hardcoded build-machine path.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libweavon_c.dylib");
    }
}
