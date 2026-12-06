//! `weavon preview`: the live preview server.

use weavon::Result;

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
                crate::opt_err_fmt(format_args!(
                    "unknown preview format '{value}': use html, slides or pdf"
                ))
            })
    }
}

#[cfg(not(feature = "server"))]
#[inline(never)]
pub(super) fn run(_arguments: &[String]) -> Result<i32> {
    Err(crate::app_err("weavon preview needs the `server` feature"))
}

#[cfg(feature = "server")]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    use weavon_server::preview::{PreviewConfig, start_preview};

    use super::args::{Arg, Args};

    const KNOWN: &str = "from format port open help";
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
        return Err(crate::opt_err(
            "weavon preview: give a FILE.\nTry weavon preview --help for more information.",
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
    .map_err(|error| crate::app_err_fmt(format_args!("weavon preview: {error}")))?;
    let url = handle.url();
    super::document::note(&weavon_data::concat4(
        "weavon preview: ",
        &input,
        " at ",
        &url,
    ));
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
