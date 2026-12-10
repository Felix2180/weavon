//! The run time system options of Pandoc in compat mode, which come from
//! `+RTS ... -RTS` on the command line and from the `GHCRTS` variable.
//!
//! Pandoc reads these options before its own options. Weavon removes them
//! from the same places and gives the errors of Pandoc for a word that is
//! not an option. Each option has no effect. Native mode does not read them.

use std::io::Write;

const OPTION_EXIT_CODE: i32 = 1;

/// Returns `true` when no run time system option can apply before the
/// command line: in native mode, and in compat mode without `GHCRTS`. An
/// error in `GHCRTS` comes before `--version`.
pub(crate) fn no_options(mode: weavon::CompatMode) -> bool {
    mode.is_native() || std::env::var_os("GHCRTS").is_none()
}

/// Removes the run time system options from `args`, the program name and
/// its arguments, in compat mode. Returns the exit code when an option is
/// bad.
pub(crate) fn apply(program: &str, args: &mut Vec<String>) -> Option<i32> {
    let variable = std::env::var(crate::native::COMPAT_VARIABLE).ok();
    let rest = args.get(1..).unwrap_or_default();
    let (mode, ..) =
        crate::native::resolve_mode_with_origin(rest, variable.as_deref(), program).ok()?;
    if mode.is_native() {
        return None;
    }
    let ghcrts = std::env::var("GHCRTS").ok();
    match read(program, rest, ghcrts.as_deref()) {
        Ok(rest) => {
            args.truncate(1);
            args.extend(rest);
            None
        }
        Err(message) => {
            let _ = std::io::stderr().write_all(message.as_bytes());
            Some(OPTION_EXIT_CODE)
        }
    }
}

/// Returns the arguments of the program, or the errors of the options.
fn read(program: &str, args: &[String], ghcrts: Option<&str>) -> Result<Vec<String>, String> {
    let mut errors = String::new();
    for option in ghcrts.unwrap_or_default().split_whitespace() {
        if option == "--RTS" {
            errors.push_str(&format!("{program}: unknown RTS option: --RTS\n"));
        } else {
            errors.push_str(&rts_error(program, option));
        }
    }
    let mut rest = Vec::with_capacity(args.len());
    let mut in_rts = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            // Both end the options of the run time system, and `--` stays
            // for the program.
            "--RTS" => {
                rest.extend(words.cloned());
                break;
            }
            "--" => {
                rest.push(word.clone());
                rest.extend(words.cloned());
                break;
            }
            "+RTS" => in_rts = true,
            "-RTS" => in_rts = false,
            option if in_rts => errors.push_str(&rts_error(program, option)),
            _ => rest.push(word.clone()),
        }
    }
    if errors.is_empty() {
        Ok(rest)
    } else {
        Err(errors)
    }
}

/// Returns the error of an option of the run time system: a word that is
/// not an option, and a profiling option `-R`. Weavon ignores each other
/// option, so the error is empty.
fn rts_error(program: &str, option: &str) -> String {
    if !option.starts_with('-') {
        format!("{program}: unexpected RTS argument: {option}\n")
    } else if option.starts_with("-R") {
        format!("{program}: the flag {option} requires the program to be built with -prof\n")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn rts_options_end_where_the_oracle_ends_them() {
        let after = ["-f", "markdown", "--", "+RTS", "-M1k", "-RTS"];
        assert_eq!(read("pandoc", &args(&after), None), Ok(args(&after)));
        assert_eq!(
            read("pandoc", &args(&["+RTS", "--", "-RTS", "-t"]), None),
            Ok(args(&["--", "-RTS", "-t"]))
        );
        assert_eq!(
            read("pandoc", &args(&["-f", "--RTS", "+RTS", "in.md"]), None),
            Ok(args(&["-f", "+RTS", "in.md"]))
        );
    }
}
