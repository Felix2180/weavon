//! Platform linker flags for the `weavon` CLI binary.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Drop unused system dylibs (such as libiconv.2.dylib) to cut cold-start cost.
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,-dead_strip_dylibs");
    }
}
