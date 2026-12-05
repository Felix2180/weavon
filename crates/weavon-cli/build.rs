//! Platform linker flags for the `weavon` CLI binary.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Drop unused system dylibs (such as libiconv.2.dylib) to cut cold-start cost.
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,-dead_strip_dylibs");
        if std::env::var("CARGO_CFG_DEBUG_ASSERTIONS").is_err() {
            // Release/dist binaries strip symbols; omit the 59 KB LC_FUNCTION_STARTS
            // table generated for LLVM's AArch64 machine-outlined stubs.
            println!("cargo:rustc-link-arg-bin=weavon=-Wl,-no_function_starts");
        }
    }
}
