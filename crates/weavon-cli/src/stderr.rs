use std::io::{self, Write};

use weavon::{Host, NativeHost};

pub(crate) fn text(text: &str) -> io::Result<()> {
    io::stderr().write_all(weavon::terminal_text(text).as_bytes())
}

pub(crate) fn styled(text: &weavon::TerminalText) -> io::Result<()> {
    io::stderr().write_all(text.as_str().as_bytes())
}

/// Writes the standard error of a child program, such as a filter,
/// unchanged. The child shares the standard error of the program, as in
/// Pandoc.
pub(crate) fn child(bytes: &[u8]) {
    NativeHost.show_process_stderr(bytes);
}

pub(crate) struct Child;

impl Write for Child {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        child(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
