/// Returns `text` with the line ends of standard output and of Lua
/// `io.stderr`: CRLF on Windows, as in Pandoc, and LF elsewhere.
pub(super) fn native(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}
