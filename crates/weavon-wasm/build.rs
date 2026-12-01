//! Gives the WebAssembly module a stack of 8 MiB in place of the default
//! 1 MiB of `wasm32-unknown-unknown`. The C ABI and the server run each call
//! on a thread with the same stack size. The stack is at the start of linear
//! memory, so an overflow is an out-of-bounds trap, not a silent write.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo:rustc-link-arg-cdylib=-zstack-size=8388608");
    }
}
