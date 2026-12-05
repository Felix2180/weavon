//! `weavon preview`: the live preview server.

use weavon::{Error, Result};

pub(super) const USAGE: &str = "\
Usage: weavon preview FILE [OPTIONS]

Serves a live preview of FILE on 127.0.0.1 with bidirectional scroll sync.
The page updates after each change of FILE or of a file that it includes.

Sync endpoints:
  GET  /sourcemap       JSON mapping of rendered HTML blocks to source lines.
  POST /sync, /scroll   Jump preview to a source line ({\"line\": N, \"file\": \"...\"}).
  POST /cursor          Report visible preview line range to editors.
  GET  /cursor          Read the latest preview cursor position.
  GET  /events          SSE stream of reload, scroll, and cursor events.

Options:
  -f, --from FORMAT     The input format. The default comes from the file or content.
      --format FORMAT   The preview: html, slides or pdf (html).
      --port N          The port (0: any free port).
      --open            Open the page in the default browser.
  -h, --help            Show this text.
";

/// The `--format` value of `preview` and `lsp`.
#[cfg(feature = "server")]
#[derive(Clone, Copy)]
pub(super) struct Format(pub(super) weavon_server::PreviewFormat);

#[cfg(feature = "server")]
impl Default for Format {
    fn default() -> Self {
        Format(weavon_server::PreviewFormat::Html)
    }
}

#[cfg(feature = "server")]
impl Format {
    pub(super) fn parse(value: &str) -> Result<Self> {
        weavon_server::PreviewFormat::parse(value)
            .map(Format)
            .ok_or_else(|| {
                Error::Option(
                    format!("unknown preview format '{value}': use html, slides or pdf").into(),
                )
            })
    }
}

#[cfg(not(feature = "server"))]
pub(super) fn run(_arguments: &[String]) -> Result<i32> {
    Err(Error::App(
        "weavon preview needs the `server` feature".into(),
    ))
}

#[cfg(feature = "server")]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    use weavon_server::preview::{PreviewConfig, start_preview};

    use super::args::{Arg, Args};

    const KNOWN: &[&str] = &["from", "format", "port", "open", "help"];
    let mut args = Args::new("preview", KNOWN, arguments);
    let (mut input, mut from, mut format, mut port, mut open) =
        (None, None, Format::default(), 0, false);
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "-f" | "--from" => from = Some(args.value(&name, value)?),
                "--format" => format = Format::parse(&args.value(&name, value)?)?,
                "--port" => port = args.number(&name, value)?,
                "--open" => {
                    args.flag(&name, value)?;
                    open = true;
                }
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(path) if input.is_none() => input = Some(path),
            Arg::Positional(path) => return Err(args.extra(&path)),
        }
    }
    let Some(input) = input else {
        return Err(Error::Option(
            "weavon preview: give a FILE.\nTry weavon preview --help for more information.".into(),
        ));
    };
    if !std::path::Path::new(&input).is_file() {
        return Err(weavon::error::io_error(
            &input,
            "withBinaryFile",
            &std::io::Error::from(std::io::ErrorKind::NotFound),
        ));
    }
    let handle = start_preview(PreviewConfig {
        input: Some(input.clone().into()),
        from,
        format: format.0,
        addr: format!("127.0.0.1:{port}"),
    })
    .map_err(|error| Error::App(format!("weavon preview: {error}").into()))?;
    let url = handle.url();
    super::document::note(&format!("weavon preview: {input} at {url}"));
    if open {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(opener).arg(&url).spawn();
    }
    handle.wait();
    Ok(0)
}
