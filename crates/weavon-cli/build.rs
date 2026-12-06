//! Platform linker flags for the `weavon` CLI binary.

use std::io;
use std::path::PathBuf;

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=link/elf-no-eh-frame.ld");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        // Drop unused system dylibs (such as libiconv.2.dylib) to cut cold-start cost.
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,-dead_strip_dylibs");
        if std::env::var("CARGO_CFG_DEBUG_ASSERTIONS").is_err() {
            // Release/dist binaries strip symbols; omit the 59 KB LC_FUNCTION_STARTS
            // table generated for LLVM's AArch64 machine-outlined stubs.
            println!("cargo:rustc-link-arg-bin=weavon=-Wl,-no_function_starts");
        }
    } else if target_os == "linux" && std::env::var("CARGO_CFG_PANIC").as_deref() == Ok("abort") {
        let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?;
        let script = PathBuf::from(manifest_dir)
            .join("link")
            .join("elf-no-eh-frame.ld")
            .canonicalize()?;
        let script = script
            .to_str()
            .ok_or_else(|| io::Error::other("link/elf-no-eh-frame.ld path is not valid UTF-8"))?;
        // With panic = "abort", Linux dist binaries do not unwind through ELF
        // .eh_frame tables; discarding them alongside ICF saves ~1.5-2.0 MB.
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,--icf=all");
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,-O2");
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,{script}");
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
            // DT_RELR is supported by musl 1.2+; omit for gnu to keep glibc 2.35 compatibility.
            println!("cargo:rustc-link-arg-bin=weavon=-Wl,-z,pack-relative-relocs");
        }
    } else if target_os == "windows"
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && std::env::var("CARGO_CFG_PANIC").as_deref() == Ok("abort")
    {
        // Enable dead-code stripping and identical COMDAT folding on Windows MSVC dist builds.
        println!("cargo:rustc-link-arg-bin=weavon=/OPT:REF");
        println!("cargo:rustc-link-arg-bin=weavon=/OPT:ICF=5");
        println!("cargo:rustc-link-arg-bin=weavon=/INCREMENTAL:NO");
        println!("cargo:rustc-link-arg-bin=weavon=/DEBUG:NONE");
    }

    Ok(())
}
