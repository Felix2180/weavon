//! The run time system options of Pandoc in compat mode, which come from
//! `+RTS ... -RTS` on the command line and from the `GHCRTS` variable.
//!
//! Pandoc reads these options before its own options. Weavon reads them
//! from the same places. `-M<size>` sets the memory limit of the conversion,
//! and each other option has no effect. Native mode does not read them.

use std::io::Write;

use weavon::CompatMode;
use weavon::memory::{MEMORY_EXIT_CODE, MemoryLimit};

const OPTION_EXIT_CODE: i32 = 1;

/// The smallest heap limit that Pandoc accepts, in bytes.
const MIN_HEAP: u64 = 4096;

#[derive(Debug, PartialEq, Eq)]
struct Options {
    args: Vec<String>,
    max_heap: Option<u64>,
}

pub(crate) fn apply(program: &str, mode: CompatMode, args: &mut Vec<String>) -> Option<i32> {
    if mode.is_native() {
        return None;
    }
    let ghcrts = std::env::var("GHCRTS").ok();
    let options = match read(program, args, ghcrts.as_deref()) {
        Ok(options) => options,
        Err(message) => {
            let _ = std::io::stderr().write_all(message.as_bytes());
            return Some(OPTION_EXIT_CODE);
        }
    };
    *args = options.args;
    let bytes = options.max_heap?;
    let report = heap_message(program, bytes);
    match super::watch_with_report(MemoryLimit::from_bytes(bytes), report.clone()) {
        Ok(()) => None,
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
    for option in ghcrts.unwrap_or_default().split_whitespace() {
        if let Some(size) = option.strip_prefix("-M") {
            max_heap = Some(heap_option(option, size)?);
        }
    }
    let mut rest = Vec::with_capacity(args.len());
    let mut errors = String::new();
    let mut in_rts = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--RTS" if !in_rts => {
                rest.extend(words.cloned());
                break;
            }
            "+RTS" => in_rts = true,
            "-RTS" if in_rts => in_rts = false,
            option if in_rts => {
                if let Some(size) = option.strip_prefix("-M") {
                    max_heap = Some(heap_option(option, size)?);
                } else if !option.starts_with('-') {
                    errors.push_str(&format!("{program}: unexpected RTS argument: {option}\n"));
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

/// Reads the size of `-M<size>`, which is a number with an optional fraction
/// and an optional unit `k`, `m` or `g` (either case). Returns the bytes, or
/// `None` for a bad size or a size under [`MIN_HEAP`].
fn heap_size(text: &str) -> Option<u64> {
    let (number, scale) = match text.char_indices().last()? {
        (index, letter) if letter.is_ascii_alphabetic() => {
            let scale: u64 = match letter.to_ascii_lowercase() {
                'k' => 1 << 10,
                'm' => 1 << 20,
                'g' => 1 << 30,
                _ => return None,
            };
            (&text[..index], scale)
        }
        _ => (text, 1),
    };
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty() && fraction.is_empty()
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let fraction = fraction.get(..fraction.len().min(18)).unwrap_or_default();
    let numerator: u128 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().ok()?
    };
    let part = numerator * u128::from(scale) / 10u128.pow(u32::try_from(fraction.len()).ok()?);
    let bytes = whole
        .checked_mul(scale)?
        .checked_add(u64::try_from(part).ok()?)?;
    (bytes >= MIN_HEAP).then_some(bytes)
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
    fn heap_sizes_have_the_units_of_the_oracle() {
        for (text, bytes) in [
            ("3g", 3 << 30),
            ("100m", 100 << 20),
            ("100M", 100 << 20),
            ("200000k", 200_000 << 10),
            ("200000000", 200_000_000),
            ("1G", 1 << 30),
            ("1.5g", 3 << 29),
            ("4096", 4096),
        ] {
            assert_eq!(heap_size(text), Some(bytes), "{text}");
        }
        for text in [
            "1k", "0", "", "abc", "4095", "1.2.3m", "12x", "-5m", ".", "5000b",
        ] {
            assert_eq!(heap_size(text), None, "{text}");
        }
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
