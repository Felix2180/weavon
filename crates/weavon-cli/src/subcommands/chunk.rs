//! `weavon chunk`: JSON Lines chunks for retrieval (ADR 34 item 6).

use weavon::rag::{ChunkOptions, chunk_document, chunks_to_jsonl};
use weavon::{Error, Result};

use super::args::{Arg, Args};
use super::document::{LoadOptions, load, native_context, write_output};

pub(super) const USAGE: &str = "\
Usage: weavon chunk [INPUT] [OPTIONS]

Splits a document into chunks for retrieval and writes one JSON object per
line. Each chunk has its heading path and a token estimate.

Options:
  -f, --from FORMAT     The input format. The default comes from the file
                        extension or from the content.
      --max-tokens N    The largest token estimate of a chunk (512).
      --overlap N       The tokens that a chunk repeats from the previous
                        chunk (64).
      --main-content    Keep only the main article of HTML input.
      --clean           Remove raw HTML, attributes and wrappers.
      --base-url URL    Resolve relative links and images against URL.
  -o, --output FILE     Write to FILE instead of standard output.
  -h, --help            Show this text.
";

const KNOWN: &[&str] = &[
    "from",
    "max-tokens",
    "overlap",
    "main-content",
    "clean",
    "base-url",
    "output",
    "help",
];

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("chunk", KNOWN, arguments);
    let mut load_options = LoadOptions::default();
    let mut chunk_options = ChunkOptions::default();
    let mut input = None;
    let mut output = None;
    let mut overlap_given = false;
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "-f" | "--from" => load_options.from = Some(args.value(&name, value)?),
                "--max-tokens" => chunk_options.max_tokens = args.number(&name, value)?,
                "--overlap" => {
                    chunk_options.overlap_tokens = args.number(&name, value)?;
                    overlap_given = true;
                }
                "--main-content" => {
                    args.flag(&name, value)?;
                    load_options.main_content = true;
                }
                "--clean" => {
                    args.flag(&name, value)?;
                    load_options.clean = true;
                }
                "--base-url" => load_options.base_url = Some(args.value(&name, value)?),
                "-o" | "--output" => output = Some(args.value(&name, value)?),
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(path) if input.is_none() => input = Some(path),
            Arg::Positional(path) => return Err(args.extra(&path)),
        }
    }
    if chunk_options.max_tokens == 0 {
        return Err(Error::Option(
            "weavon chunk: --max-tokens must be 1 or more.".into(),
        ));
    }
    // The default overlap (64) is at most half of a smaller chunk, so only
    // an explicit --overlap must be less than --max-tokens.
    if overlap_given && chunk_options.overlap_tokens >= chunk_options.max_tokens {
        return Err(Error::Option(
            format!(
                "weavon chunk: --overlap ({}) must be less than --max-tokens ({}).",
                chunk_options.overlap_tokens, chunk_options.max_tokens
            )
            .into(),
        ));
    }
    let mut context = native_context();
    let loaded = load(input.as_deref(), &load_options, &mut context)?;
    let chunks = chunk_document(&loaded.doc, &chunk_options, &mut context)?;
    write_output(output.as_deref(), chunks_to_jsonl(&chunks).as_bytes())?;
    Ok(0)
}
