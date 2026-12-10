//! The run time system options of Pandoc in compat mode, which come from
//! `+RTS ... -RTS` on the command line and from the `GHCRTS` variable.
//!
//! Pandoc reads these options before its own options. Weavon reads them
//! from the same places. `-M<size>` sets the memory limit of the conversion,
//! and each other option has no effect. Native mode does not read them.

use std::io::Write;

use weavon::memory::{MEMORY_EXIT_CODE, MemoryLimit};

const OPTION_EXIT_CODE: i32 = 1;

/// The smallest heap limit that Pandoc accepts, in bytes. Pandoc rounds a
/// limit down to a multiple of this size.
const MIN_HEAP: u64 = 4096;

/// Under this heap limit Pandoc warns that the limit is smaller than its
/// allocation area.
const MIN_ALLOCATION_AREA: u64 = 8 << 20;

#[derive(Debug, PartialEq, Eq)]
struct Options {
    args: Vec<String>,
    max_heap: Option<u64>,
}

/// Returns `true` when no run time system option can apply before the
/// command line: in native mode, and in compat mode without `GHCRTS`. An
/// error in `GHCRTS` comes before `--version`.
pub(crate) fn no_options(mode: weavon::CompatMode) -> bool {
    mode.is_native() || std::env::var_os("GHCRTS").is_none()
}

/// Reads the run time system options of `args`, the program name and its
/// arguments, in compat mode. Removes them from `args` and bounds the
/// conversion by `-M`. Returns the exit code when the program must stop.
pub(crate) fn apply(program: &str, args: &mut Vec<String>) -> Option<i32> {
    let variable = std::env::var(crate::native::COMPAT_VARIABLE).ok();
    let rest = args.get(1..).unwrap_or_default();
    let (mode, ..) =
        crate::native::resolve_mode_with_origin(rest, variable.as_deref(), program).ok()?;
    if mode.is_native() {
        return None;
    }
    let ghcrts = std::env::var("GHCRTS").ok();
    let options = match read(program, rest, ghcrts.as_deref()) {
        Ok(options) => options,
        Err(message) => {
            let _ = std::io::stderr().write_all(message.as_bytes());
            return Some(OPTION_EXIT_CODE);
        }
    };
    args.truncate(1);
    args.extend(options.args);
    let bytes = options.max_heap?;
    if bytes < MIN_ALLOCATION_AREA && !super::child::in_child() {
        let _ = writeln!(
            std::io::stderr(),
            "{program}: maximum heap size (-M) is smaller than minimum alloc area size (-A)"
        );
    }
    let report = heap_message(program, bytes);
    match super::child::limit(MemoryLimit::from_bytes(bytes), report.clone()) {
        Ok(code) => code,
        Err(error) if error.kind() == std::io::ErrorKind::OutOfMemory => {
            let _ = std::io::stderr().write_all(report.as_bytes());
            Some(MEMORY_EXIT_CODE)
        }
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{program}: {error}");
            Some(OPTION_EXIT_CODE)
        }
    }
}

/// Returns the message of Pandoc when the heap limit `bytes` stops it.
fn heap_message(program: &str, bytes: u64) -> String {
    format!(
        "{program}: Heap exhausted;\n{program}: Current maximum heap size is {bytes} bytes ({} MB).\n{program}: Use `+RTS -M<size>' to increase it.\n",
        bytes >> 20
    )
}

/// A later `-M` replaces an earlier one, and the command line comes after
/// `GHCRTS`.
fn read(program: &str, args: &[String], ghcrts: Option<&str>) -> Result<Options, String> {
    let heap_option = |option: &str, size: &str| {
        heap_size(size).ok_or_else(|| {
            format!(
                "{program}: error in RTS option {option}: size outside allowed range ({MIN_HEAP} - {})\n",
                u64::MAX
            )
        })
    };
    let mut max_heap = None;
    let mut errors = String::new();
    for option in ghcrts.unwrap_or_default().split_whitespace() {
        match option {
            "--RTS" => errors.push_str(&format!("{program}: unknown RTS option: --RTS\n")),
            option if option.starts_with("-M") => {
                max_heap = Some(heap_option(option, &option[2..])?);
            }
            option => errors.push_str(&rts_error(program, option)),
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
            option if in_rts => {
                if let Some(size) = option.strip_prefix("-M") {
                    max_heap = Some(heap_option(option, size)?);
                } else {
                    errors.push_str(&rts_error(program, option));
                }
            }
            _ => rest.push(word.clone()),
        }
    }
    if errors.is_empty() {
        Ok(Options {
            args: rest,
            max_heap,
        })
    } else {
        Err(errors)
    }
}

/// Returns the error of an option of the run time system other than `-M`:
/// a word that is not an option, and a profiling option `-R`. Weavon
/// ignores each other option, so the error is empty.
fn rts_error(program: &str, option: &str) -> String {
    if !option.starts_with('-') {
        format!("{program}: unexpected RTS argument: {option}\n")
    } else if option.starts_with("-R") {
        format!("{program}: the flag {option} requires the program to be built with -prof\n")
    } else {
        String::new()
    }
}

/// Reads the size of `-M<size>`: a number as the C function `strtod`
/// reads it, times the unit that the last character gives. The units are
/// `k`, `m`, `g` and `t` (either case) and `w`, a word of 8 bytes. Each other
/// last character leaves the number in bytes. Returns the bytes, rounded
/// down to a page of [`MIN_HEAP`] bytes, or `None` for a size under
/// [`MIN_HEAP`]. A size above `u64::MAX` gives `u64::MAX`.
fn heap_size(text: &str) -> Option<u64> {
    let scale = match text.bytes().last().map(|byte| byte.to_ascii_lowercase()) {
        Some(b'k') => 1024.0,
        Some(b'm') => 1_048_576.0,
        Some(b'g') => 1_073_741_824.0,
        Some(b't') => 1_099_511_627_776.0,
        Some(b'w') => 8.0,
        _ => 1.0,
    };
    let bytes = c_number(text) * scale;
    if bytes.is_nan() || bytes < MIN_HEAP as f64 {
        return None;
    }
    // The cast gives `u64::MAX` for a larger number.
    let bytes = bytes as u64;
    Some(bytes - bytes % MIN_HEAP)
}

/// Reads the number at the start of `text` as `strtod` does: a decimal
/// number with an optional exponent, a hexadecimal number with an optional
/// binary exponent, `inf` or `nan`. Returns 0 when no number starts `text`.
fn c_number(text: &str) -> f64 {
    let text = text.trim_start();
    let (sign, body) = match text.as_bytes().first() {
        Some(b'-') => (-1.0, &text[1..]),
        Some(b'+') => (1.0, &text[1..]),
        _ => (1.0, text),
    };
    let lower = body.get(..8).unwrap_or(body).to_ascii_lowercase();
    let magnitude = if lower.starts_with("inf") {
        f64::INFINITY
    } else if lower.starts_with("nan") {
        f64::NAN
    } else if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        hex_number(hex)
    } else {
        decimal_number(body)
    };
    sign * magnitude
}

fn decimal_number(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let whole = digits(0);
    let mut end = whole;
    if bytes.get(end) == Some(&b'.') {
        end += 1 + digits(end + 1);
    }
    // A number needs a digit before or after the point.
    if whole == 0 && end <= 1 {
        return 0.0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    text.get(..end)
        .and_then(|number| number.parse().ok())
        .unwrap_or(0.0)
}

fn hex_number(text: &str) -> f64 {
    let mut value = 0.0;
    let mut scale = 1.0;
    let mut fraction = false;
    let mut digits = 0;
    let mut rest = text;
    while let Some(byte) = rest.as_bytes().first() {
        if *byte == b'.' && !fraction {
            fraction = true;
        } else if let Some(digit) = char::from(*byte).to_digit(16) {
            digits += 1;
            if fraction {
                scale /= 16.0;
                value += f64::from(digit) * scale;
            } else {
                value = value * 16.0 + f64::from(digit);
            }
        } else {
            break;
        }
        rest = &rest[1..];
    }
    if digits == 0 {
        return 0.0;
    }
    if let Some(exponent) = rest.strip_prefix(['p', 'P']) {
        let (sign, digits) = match exponent.as_bytes().first() {
            Some(b'-') => (-1, &exponent[1..]),
            Some(b'+') => (1, &exponent[1..]),
            _ => (1, exponent),
        };
        let count = digits.bytes().take_while(u8::is_ascii_digit).count();
        if count > 0 {
            let power: i32 = digits[..count].parse().unwrap_or(i32::MAX);
            value *= 2f64.powi(sign * power);
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    fn rest(words: &[&str], ghcrts: Option<&str>) -> (Vec<String>, Option<u64>) {
        let options = read("pandoc", &args(words), ghcrts).unwrap();
        (options.args, options.max_heap)
    }

    #[test]
    fn rts_blocks_are_removed_where_the_oracle_removes_them() {
        let input = ["-f", "markdown", "in.md"];
        for words in [
            &["+RTS", "-N2", "-RTS", "-f", "markdown", "in.md"][..],
            &["-f", "+RTS", "-N2", "-RTS", "markdown", "in.md"],
            &["-f", "markdown", "in.md", "+RTS", "-N2"],
            &[
                "+RTS", "-RTS", "-f", "markdown", "in.md", "+RTS", "-s", "-RTS",
            ],
            &[
                "+RTS", "-Z", "-A64m", "-K100m", "--foo", "-?", "-RTS", "-f", "markdown", "in.md",
            ],
            &["--RTS", "-f", "markdown", "in.md"],
        ] {
            assert_eq!(rest(words, None), (args(&input), None), "{words:?}");
        }
        assert_eq!(
            rest(&["-f", "--RTS", "+RTS", "in.md"], None).0,
            args(&["-f", "+RTS", "in.md"])
        );
    }

    #[test]
    fn heap_sizes_have_the_units_and_the_rounding_of_the_oracle() {
        let max = u64::MAX - (MIN_HEAP - 1);
        for (text, bytes) in [
            ("3g", 3 << 30),
            ("100m", 100 << 20),
            ("100M", 100 << 20),
            ("200000k", 200_000 << 10),
            ("200000000", 199_999_488),
            ("1G", 1 << 30),
            ("1.5g", 3 << 29),
            ("4096", 4096),
            ("5000b", 4096),
            ("100000000B", 99_999_744),
            ("100000000p", 99_999_744),
            ("1t", 1 << 40),
            ("1T", 1 << 40),
            ("1250000w", 9_998_336),
            ("10000000.9", 9_998_336),
            ("1e7", 9_998_336),
            ("0x989680", 9_998_336),
            ("0x1p20", 1 << 20),
            (" 100m", 100 << 20),
            ("+5m", 5 << 20),
            ("5 m", 5 << 20),
            (".5g", 1 << 29),
            ("5.g", 5 << 30),
            ("18446744073709551616", max),
            ("99999999999999999999999g", max),
            ("inf", max),
        ] {
            assert_eq!(heap_size(text), Some(bytes), "{text}");
        }
        for text in [
            "1k", "0", "", "abc", "4095", "12x", "-5m", ".", "1.5", "nan", "-inf", "5e-3k", "0.5k",
            "m5", "5mb", "1t1",
        ] {
            assert_eq!(heap_size(text), None, "{text}");
        }
    }

    #[test]
    fn rts_options_end_where_the_oracle_ends_them() {
        let html = ["-f", "markdown", "-t", "html"];
        assert_eq!(
            rest(&["+RTS", "--RTS", "-f", "markdown", "-t", "html"], None).0,
            args(&html)
        );
        assert_eq!(
            rest(&["-RTS", "-f", "markdown", "-t", "html"], None).0,
            args(&html)
        );
        assert_eq!(
            rest(
                &["+RTS", "+RTS", "-RTS", "-f", "markdown", "-t", "html"],
                None
            )
            .0,
            args(&html)
        );
        let after = ["-f", "markdown", "--", "+RTS", "-M1k", "-RTS"];
        assert_eq!(rest(&after, None), (args(&after), None));
        assert_eq!(
            rest(&["+RTS", "--", "-RTS", "-t"], None).0,
            args(&["--", "-RTS", "-t"])
        );
    }

    #[test]
    fn ghcrts_gives_the_errors_of_the_oracle() {
        let error = |ghcrts| read("pandoc", &args(&["in.md"]), Some(ghcrts)).unwrap_err();
        assert_eq!(
            error("foo -M100m"),
            "pandoc: unexpected RTS argument: foo\n"
        );
        assert_eq!(
            error("+RTS -M100m -RTS"),
            "pandoc: unexpected RTS argument: +RTS\npandoc: the flag -RTS requires the program to be built with -prof\n"
        );
        assert_eq!(error("--RTS"), "pandoc: unknown RTS option: --RTS\n");
        assert_eq!(
            read("pandoc", &args(&["+RTS", "-Rfoo", "-RTS"]), None).unwrap_err(),
            "pandoc: the flag -Rfoo requires the program to be built with -prof\n"
        );
    }

    #[test]
    fn a_bad_limit_and_a_stray_argument_give_the_errors_of_the_oracle() {
        assert_eq!(
            read("pandoc", &args(&["+RTS", "-M1k", "-RTS", "in.md"]), None),
            Err("pandoc: error in RTS option -M1k: size outside allowed range (4096 - 18446744073709551615)\n".to_owned())
        );
        assert_eq!(
            read("pandoc", &args(&["+RTS", "-f", "markdown", "in.md"]), None),
            Err("pandoc: unexpected RTS argument: markdown\npandoc: unexpected RTS argument: in.md\n".to_owned())
        );
    }

    #[test]
    fn the_command_line_limit_comes_after_ghcrts() {
        assert_eq!(rest(&["in.md"], Some("-N2 -M100m")).1, Some(100 << 20));
        assert_eq!(rest(&["in.md"], Some("-Z")).1, None);
        assert_eq!(
            read("pandoc", &args(&["in.md"]), Some("-Mbad -M1g")),
            Err("pandoc: error in RTS option -Mbad: size outside allowed range (4096 - 18446744073709551615)\n".to_owned())
        );
        assert_eq!(
            rest(&["+RTS", "-M200m", "-RTS", "in.md"], Some("-M100m")).1,
            Some(200 << 20)
        );
    }

    #[test]
    fn the_heap_message_names_the_limit_as_the_oracle_does() {
        assert_eq!(
            heap_message("pandoc", 100 << 20),
            "pandoc: Heap exhausted;\npandoc: Current maximum heap size is 104857600 bytes (100 MB).\npandoc: Use `+RTS -M<size>' to increase it.\n"
        );
    }
}
