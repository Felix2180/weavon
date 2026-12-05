//! `weavon audit`: the conversion loss and fidelity report of a document.

use weavon::audit::{FailOn, LossReport};
use weavon::{
    CompatMode, DiagnosticFormat, Error, Result, TrackChanges, Verbosity, WEAVON_VERSION,
};

use super::args::{Arg, Args};
use super::document::write_output;
use crate::convert::RunHooks;
use crate::settings::Settings;

pub(super) const USAGE: &str = "\
Usage: weavon audit [INPUT] --to FORMAT [OPTIONS]

Converts a document in memory and reports the content that the conversion
to FORMAT drops, degrades or flattens, with the source line and column of
each element. It writes no output file. With no input, it reads standard
input.

Options:
  -t, --to FORMAT            The output format to audit, for example plain,
                             docx or pdf. This option is necessary.
  -f, --from FORMAT          The input format.
      --format FORM          human, json or sarif (SARIF 2.1.0). The
                             default is human.
      --fail-on LEVEL        dropped, degraded, any or never. The default
                             is dropped.
      --track-changes MODE   accept, reject or all, for DOCX input. The
                             default is accept.
      --sandbox              Read no file other than the input.
  -h, --help                 Show this text.

The exit code is 1 when an event has the --fail-on level or higher.
";

const KNOWN: &[&str] = &[
    "to",
    "from",
    "format",
    "fail-on",
    "track-changes",
    "sandbox",
    "help",
];

fn option_error(text: String) -> Error {
    Error::Option(text.into())
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("audit", KNOWN, arguments);
    let mut settings = Settings::default();
    let mut format = DiagnosticFormat::Human;
    let mut fail_on = FailOn::default();
    let mut input = None;
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "-t" | "--to" => settings.to = Some(args.value(&name, value)?),
                "-f" | "--from" => settings.from = Some(args.value(&name, value)?),
                "--format" => {
                    let value = args.value(&name, value)?;
                    format = DiagnosticFormat::parse(&value).ok_or_else(|| {
                        option_error(format!(
                            "weavon audit: unknown --format value '{value}'. The values are human, json and sarif."
                        ))
                    })?;
                }
                "--fail-on" => {
                    let value = args.value(&name, value)?;
                    fail_on = FailOn::parse(&value).ok_or_else(|| {
                        option_error(format!(
                            "weavon audit: unknown --fail-on value '{value}'. The values are dropped, degraded, any and never."
                        ))
                    })?;
                }
                "--track-changes" => {
                    let value = args.value(&name, value)?;
                    settings.track_changes = match value.as_str() {
                        "accept" => TrackChanges::AcceptChanges,
                        "reject" => TrackChanges::RejectChanges,
                        "all" => TrackChanges::AllChanges,
                        _ => {
                            return Err(option_error(format!(
                                "weavon audit: unknown --track-changes value '{value}'. The values are accept, reject and all."
                            )));
                        }
                    };
                }
                "--sandbox" => {
                    args.flag(&name, value)?;
                    settings.sandbox = true;
                }
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(path) => {
                if input.is_some() {
                    return Err(args.extra(&path));
                }
                input = Some(path);
            }
        }
    }
    let Some(to) = settings.to.clone() else {
        return Err(option_error(
            "weavon audit: the option --to FORMAT is necessary.\nTry weavon audit --help for more information."
                .to_owned(),
        ));
    };
    settings.native.mode = CompatMode::Native;
    settings.native.loss_report = Some(format);
    // The output stays in memory. An output name stops the check that
    // refuses binary output to a terminal.
    settings.output_file = Some("-".to_owned());
    // The report holds the warnings, so the run does not print them.
    settings.verbosity = Verbosity::Error;
    if to == "pdf" {
        settings.pdf_engine = Some(weavon_pdf::EMBEDDED_ENGINE.to_owned());
    }
    let input = input.unwrap_or_else(|| "-".to_owned());
    let report = audit(settings, input)?;
    let text = report.render(format, false, WEAVON_VERSION);
    write_output(None, text.as_bytes())?;
    Ok(i32::from(fail_on.fails(&report)))
}

/// Runs the conversion on a thread with the stack of a conversion and
/// returns its loss report.
fn audit(settings: Settings, input: String) -> Result<LossReport> {
    let thread = std::thread::Builder::new()
        .stack_size(crate::CONVERSION_STACK_BYTES)
        .spawn(move || -> Result<LossReport> {
            let mut output = None;
            let mut report = None;
            let hooks = RunHooks {
                output: Some(&mut output),
                loss_report: Some(&mut report),
                ..RunHooks::default()
            };
            crate::convert::run_with(settings, vec![input], hooks)?;
            Ok(report.unwrap_or_default())
        })
        .map_err(|error| Error::ShouldNeverHappen(format!("The audit thread: {error}").into()))?;
    thread
        .join()
        .unwrap_or_else(|_| Err(Error::ShouldNeverHappen("The audit thread stopped.".into())))
}
