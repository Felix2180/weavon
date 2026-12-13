use std::io::{self, Write};

pub(crate) fn text(text: &str) -> io::Result<()> {
    crate::terminal::write_stderr(weavon::terminal_text(text).as_bytes())
}

pub(crate) fn styled(text: &weavon::TerminalText) -> io::Result<()> {
    crate::terminal::write_stderr(text.as_str().as_bytes())
}

/// Writes the standard error of a child program, such as a filter,
/// unchanged. The child shares the standard error of the program, as in
/// Pandoc.
pub(crate) fn child(bytes: &[u8]) {
    let _ = crate::terminal::write_stderr(bytes);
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
