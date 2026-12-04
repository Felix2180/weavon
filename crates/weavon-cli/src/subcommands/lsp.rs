//! `weavon lsp`: the Language Server Protocol server.

use weavon::{Error, Result};

pub(super) const USAGE: &str = "\
Usage: weavon lsp [OPTIONS]

Serves the Language Server Protocol on standard input and standard output:
diagnostics, outline, definitions, references, hover, completion,
formatting and quick fixes.

Options:
      --stdio           Use standard input and output (the default).
      --preview         Also start a live preview of the edited document.
      --port N          The preview port (0: any free port).
      --format FORMAT   The preview format: html, slides or pdf (html).
  -h, --help            Show this text.
";

#[cfg(not(feature = "server"))]
pub(super) fn run(_arguments: &[String]) -> Result<i32> {
    Err(Error::App("weavon lsp needs the `server` feature".into()))
}

#[cfg(feature = "server")]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    use weavon_server::preview::{PreviewConfig, start_preview};

    use super::args::{Arg, Args};

    const KNOWN: &[&str] = &["stdio", "preview", "port", "format", "help"];
    let mut args = Args::new("lsp", KNOWN, arguments);
    let (mut preview, mut port, mut format) = (false, 0, super::preview::Format::default());
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "--stdio" => args.flag(&name, value)?,
                "--preview" => {
                    args.flag(&name, value)?;
                    preview = true;
                }
                "--port" => port = args.number(&name, value)?,
                "--format" => format = super::preview::Format::parse(&args.value(&name, value)?)?,
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(input) => return Err(args.extra(&input)),
        }
    }
    let fail = |error: std::io::Error| Error::App(format!("weavon lsp: {error}").into());
    let preview = match preview {
        true => Some(
            start_preview(PreviewConfig {
                input: None,
                from: None,
                format: format.0,
                addr: format!("127.0.0.1:{port}"),
            })
            .map_err(fail)?,
        ),
        false => None,
    };
    if let Some(preview) = &preview {
        super::document::note(&format!("weavon lsp: preview at {}", preview.url()));
    }
    weavon_server::run_lsp_stdio(preview.as_ref()).map_err(fail)
}
