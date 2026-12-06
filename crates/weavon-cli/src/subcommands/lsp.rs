//! `weavon lsp`: the Language Server Protocol server.

use weavon::Result;

#[cfg(not(feature = "server"))]
#[inline(never)]
pub(super) fn run(_arguments: &[String]) -> Result<i32> {
    Err(crate::app_err("weavon lsp needs the `server` feature"))
}

#[cfg(feature = "server")]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    use weavon_server::preview::{PreviewConfig, start_preview};

    use super::args::{Arg, Args};

    const KNOWN: &str = "stdio preview port format help";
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
    let fail = |error: std::io::Error| crate::app_err_fmt(format_args!("weavon lsp: {error}"));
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
        super::document::note(&weavon_data::concat2(
            "weavon lsp: preview at ",
            &(preview.url()),
        ));
    }
    weavon_server::run_lsp_stdio(preview.as_ref()).map_err(fail)
}
