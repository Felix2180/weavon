//! The argument parser of the subcommands.
//!
//! An option is `--name`, `--name=VALUE`, `--name VALUE`, `-x`, `-xVALUE`
//! or `-x VALUE`. `--` ends the options, and `-` is standard input.

use weavon::{Error, Result, did_you_mean};

/// One argument.
pub(super) enum Arg {
    /// An option as the user typed its name (`--from`, `-f`) and the value
    /// after `=` or after a short name.
    Option(String, Option<String>),
    /// An input.
    Positional(String),
}

/// The arguments of one subcommand.
pub(super) struct Args<'a> {
    rest: std::slice::Iter<'a, String>,
    only_inputs: bool,
    command: &'static str,
    known: &'static [&'static str],
}

impl<'a> Args<'a> {
    /// `known` holds the long option names of the subcommand, for the
    /// "did you mean?" hint.
    pub(super) fn new(
        command: &'static str,
        known: &'static [&'static str],
        args: &'a [String],
    ) -> Self {
        Args {
            rest: args.iter(),
            only_inputs: false,
            command,
            known,
        }
    }

    /// Returns the next argument.
    pub(super) fn next_arg(&mut self) -> Option<Arg> {
        let arg = self.rest.next()?;
        if self.only_inputs || arg == "-" || !arg.starts_with('-') {
            return Some(Arg::Positional(arg.clone()));
        }
        if arg == "--" {
            self.only_inputs = true;
            return self.next_arg();
        }
        if let Some(long) = arg.strip_prefix("--") {
            return Some(match long.split_once('=') {
                Some((name, value)) => Arg::Option(format!("--{name}"), Some(value.to_owned())),
                None => Arg::Option(arg.clone(), None),
            });
        }
        let mut chars = arg[1..].chars();
        let short = chars.next().map(String::from).unwrap_or_default();
        let tail = chars.as_str();
        Some(Arg::Option(
            format!("-{short}"),
            (!tail.is_empty()).then(|| tail.to_owned()),
        ))
    }

    /// Returns the value of an option: the inline value, else the next
    /// argument.
    pub(super) fn value(&mut self, name: &str, inline: Option<String>) -> Result<String> {
        match inline {
            Some(value) => Ok(value),
            None => self.rest.next().cloned().ok_or_else(|| {
                Error::Option(
                    format!(
                        "weavon {}: option `{name}' requires an argument",
                        self.command
                    )
                    .into(),
                )
            }),
        }
    }

    /// Returns the value of an option as a whole number.
    pub(super) fn number(&mut self, name: &str, inline: Option<String>) -> Result<usize> {
        let value = self.value(name, inline)?;
        value.parse().map_err(|_| {
            Error::Option(
                format!(
                    "weavon {}: option `{name}' needs a whole number, not '{value}'",
                    self.command
                )
                .into(),
            )
        })
    }

    /// Checks that a flag has no value.
    pub(super) fn flag(&self, name: &str, inline: Option<String>) -> Result<()> {
        match inline {
            None => Ok(()),
            Some(_) => Err(Error::Option(
                format!(
                    "weavon {}: option `{name}' doesn't allow an argument",
                    self.command
                )
                .into(),
            )),
        }
    }

    /// Returns the error for an unknown option, with a "did you mean?" hint.
    pub(super) fn unknown(&self, name: &str) -> Error {
        let mut message = format!("weavon {}: unknown option {name}.", self.command);
        if let Some(near) = name
            .strip_prefix("--")
            .and_then(|long| did_you_mean(long, self.known.iter().copied()))
        {
            message.push_str(&format!("\nDid you mean '--{near}'?"));
        }
        message.push_str(&format!(
            "\nTry weavon {} --help for more information.",
            self.command
        ));
        Error::Option(message.into())
    }

    /// Returns the error for an extra input.
    pub(super) fn extra(&self, input: &str) -> Error {
        Error::Option(format!(
            "weavon {}: unexpected argument '{input}'.\nTry weavon {} --help for more information.",
            self.command, self.command
        ).into())
    }
}
