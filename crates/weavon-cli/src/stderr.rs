//! The standard error of the program. Each write of the program to its
//! standard error goes through this module. The hygiene rule
//! `stderr-write` fails on a write in another place.

use std::io::{self, Write};

use weavon::{Host, NativeHost};

/// Writes text that can hold a character of a document, a file name or an
/// option. Each control character except a line break and a tab shows as
/// one visible character.
pub(crate) fn text(text: &str) -> io::Result<()> {
    io::stderr().write_all(weavon::terminal_text(text).as_bytes())
}

/// Writes a report of a renderer of `weavon`, for example `render_human`
/// or `render_machine`. The renderer shows or escapes each control
/// character itself, and keeps the colours of a terminal.
pub(crate) fn report(text: &str) -> io::Result<()> {
    io::stderr().write_all(text.as_bytes())
}

/// Writes the standard error of a child program, such as a filter,
/// unchanged. The child shares the standard error of the program, as in
/// Pandoc.
pub(crate) fn child(bytes: &[u8]) {
    NativeHost.show_process_stderr(bytes);
}

/// The writer of [`child`], for the standard error of a PDF engine.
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
