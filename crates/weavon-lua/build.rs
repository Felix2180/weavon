//! Compiles Lua 5.4.8 with the configuration of the oracle build.
//!
//! The Haskell package `lua` 2.3.4 compiles the same 32 C files with one
//! platform define and without `LUA_COMPAT_5_3` (ADR 11). The crate
//! `mlua-sys` has the feature `external`, so it links nothing. The same
//! library holds the 6 C files of LPeg 1.1.0 without `LPEG_DEBUG`, as the
//! reference has them (ADR 19).
//!
//! The build also compresses the Lua sources of the crate with zlib. The
//! crate decompresses each source once, when a Lua state first needs it.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;

/// The Lua sources that the crate embeds compressed in one solid zlib stream.
const LUA_SOURCES: [&str; 5] = [
    "src/prelude.lua",
    "src/docs.lua",
    "src/cli.lua",
    "lpeg-1.1.0/re.lua",
    "src/sandbox.lua",
];

/// Writes `$OUT_DIR/chunks.zlib` with all Lua sources concatenated after u32 lengths.
fn compress_lua_sources() -> std::io::Result<()> {
    let out = PathBuf::from(
        std::env::var_os("OUT_DIR").ok_or_else(|| std::io::Error::other("OUT_DIR is missing"))?,
    );
    let mut bundle = Vec::new();
    for path in LUA_SOURCES {
        println!("cargo:rerun-if-changed={path}");
        let source = std::fs::read(path)?;
        let len = u32::try_from(source.len()).map_err(std::io::Error::other)?;
        bundle.extend_from_slice(&len.to_le_bytes());
        bundle.extend_from_slice(&source);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&bundle)?;
    std::fs::write(out.join("chunks.zlib"), encoder.finish()?)?;
    Ok(())
}

/// The C files of the Lua library: each `.c` file of the folder `src` of
/// `lua-5.4.8.tar.gz`, without `lua.c` and `luac.c`.
const SOURCES: [&str; 32] = [
    "lapi.c",
    "lauxlib.c",
    "lbaselib.c",
    "lcode.c",
    "lcorolib.c",
    "lctype.c",
    "ldblib.c",
    "ldebug.c",
    "ldo.c",
    "ldump.c",
    "lfunc.c",
    "lgc.c",
    "linit.c",
    "liolib.c",
    "llex.c",
    "lmathlib.c",
    "lmem.c",
    "loadlib.c",
    "lobject.c",
    "lopcodes.c",
    "loslib.c",
    "lparser.c",
    "lstate.c",
    "lstring.c",
    "lstrlib.c",
    "ltable.c",
    "ltablib.c",
    "ltm.c",
    "lundump.c",
    "lutf8lib.c",
    "lvm.c",
    "lzio.c",
];

/// The C files of LPeg: each `.c` file of `lpeg-1.1.0.tar.gz`.
const LPEG_SOURCES: [&str; 6] = [
    "lpcap.c",
    "lpcode.c",
    "lpcset.c",
    "lpprint.c",
    "lptree.c",
    "lpvm.c",
];

/// Compiles the C code of an optimized build for size and without unwind
/// tables.
///
/// Lua and LPeg report errors with `setjmp` and `longjmp`, not with C++
/// exceptions, and `mlua` stops each Rust panic before it reaches a C
/// frame. So no unwinder walks the C frames, and the tables (about 51 KB of
/// `__compact_unwind` on macOS) are not necessary. A debug build keeps the
/// flags of `cc`.
fn optimize_for_size(build: &mut cc::Build) {
    let optimized = std::env::var("OPT_LEVEL").is_ok_and(|level| level != "0");
    if !optimized {
        return;
    }
    let compiler = build.get_compiler();
    if compiler.is_like_msvc() {
        build.flag_if_supported("/O1");
        return;
    }
    // A later `-O` flag replaces the `-O` flag of `cc`.
    if compiler.is_like_clang() {
        build.flag_if_supported("-Oz");
    } else {
        build.flag_if_supported("-Os");
    }
    build.flag_if_supported("-fno-asynchronous-unwind-tables");
    build.flag_if_supported("-fno-unwind-tables");
}

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    compress_lua_sources()?;
    println!("cargo:rerun-if-changed=lua-5.4.8");
    println!("cargo:rerun-if-changed=lpeg-1.1.0");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if arch == "wasm32" {
        return Ok(());
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_features = std::env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
    let crt_static = target_features
        .split(',')
        .any(|feature| feature == "crt-static");
    let folder = Path::new("lua-5.4.8");
    let mut build = cc::Build::new();
    build.include(folder).warnings(false);
    match os.as_str() {
        "macos" => {
            build.define("LUA_USE_MACOSX", None);
        }
        "linux" => {
            if target_env == "musl" && crt_static {
                build.define("LUA_USE_POSIX", None);
            } else {
                build.define("LUA_USE_LINUX", None);
            }
        }
        "freebsd" | "netbsd" | "openbsd" | "dragonfly" => {
            build.define("LUA_USE_POSIX", None);
        }
        _ => {}
    }
    for name in SOURCES {
        build.file(folder.join(name));
    }
    let lpeg = Path::new("lpeg-1.1.0");
    for name in LPEG_SOURCES {
        build.file(lpeg.join(name));
    }
    optimize_for_size(&mut build);
    // rustc puts the archive directly after the rlib of this crate, before
    // the rlib of `mlua-sys`. A single-pass linker such as GNU `ld` then
    // drops `linit.o` and the `l*lib.o` files, because only `mlua-sys` uses
    // them (issue #2). `+whole-archive` keeps each object of the archive, so
    // the order of the rlibs has no effect.
    build.link_lib_modifier("+whole-archive");
    build.compile("weavonlua54");
    Ok(())
}
