use std::ffi::OsString;
use std::path::Path;

/// Returns a `PATH` with `fakes` first, then each folder of the `PATH` of
/// the test that holds one of `tools`. The fake programs find the system
/// tools that they call, also in a Nix build sandbox with no `/usr/bin`,
/// and the program under test sees no other folder of the test `PATH`.
pub(super) fn with_tools(fakes: &Path, tools: &[&str]) -> OsString {
    let outer = std::env::var_os("PATH").unwrap_or_default();
    let mut folders = vec![fakes.to_path_buf()];
    for tool in tools {
        let found = std::env::split_paths(&outer).find(|folder| folder.join(tool).is_file());
        if let Some(folder) = found.filter(|folder| !folders.contains(folder)) {
            folders.push(folder);
        }
    }
    std::env::join_paths(folders).expect("the folders form a PATH")
}
