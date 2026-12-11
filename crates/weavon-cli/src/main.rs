//! The `weavon` program.

fn main() {
    if let Some(code) = weavon_cli::try_fast_version() {
        if code == 0 {
            return;
        }
        std::process::exit(code);
    }
    // The `dist` profile aborts on a panic, so a panic does not reach the
    // join of the conversion thread. The hook prints the message as the
    // default hook does and ends the process with 62, the Pandoc exit code
    // of an internal error. A profile that unwinds keeps the default hook:
    // the join gives 62, and the server answers 500 and continues.
    #[cfg(panic = "abort")]
    {
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            print(info);
            std::process::exit(62);
        }));
    }
    // Pandoc decodes each argument with replacement characters, so an
    // argument that is not UTF-8 is not an error.
    // Server dispatch also uses the executable name.
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let args = weavon_cli::memory::child::enter(args);
    std::process::exit(weavon_cli::main_with_args(args));
}
