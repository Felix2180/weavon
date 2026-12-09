use super::rules;
use weavon_core::search_path::Platform;

const WINDOWS: &str = include_str!("../../tests/data/path-windows.tsv");
const UNIX: &str = include_str!("../../tests/data/path-unix.tsv");

enum Arg {
    Text(String),
    List(Vec<String>),
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes.get(index) == Some(&b'\\')
            && bytes.get(index + 1) == Some(&b'x')
            && bytes
                .get(index + 2..index + 4)
                .is_some_and(|hex| hex.iter().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F')));
        if escaped {
            let hex = std::str::from_utf8(&bytes[index + 2..index + 4]).unwrap_or("00");
            out.push(u8::from_str_radix(hex, 16).unwrap_or(0));
            index += 4;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode(text: &str) -> String {
    let mut out = String::from("\"");
    for byte in text.bytes() {
        if (32..=126).contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("\\x{byte:02X}"));
        }
    }
    out.push('"');
    out
}

fn encode_list(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|item| encode(item)).collect();
    format!("[{}]", items.join(","))
}

/// The arguments of a row: strings and lists of strings that a comma separates.
fn arguments(text: &str) -> Vec<Arg> {
    let mut result = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (arg, after) = if let Some(inner) = rest.strip_prefix('[') {
            let end = inner.find(']').expect("a closed list");
            let items = inner[..end]
                .split("\",\"")
                .filter(|item| !item.is_empty())
                .map(|item| decode(item.trim_matches('"')))
                .collect();
            (Arg::List(items), &inner[end + 1..])
        } else {
            let inner = rest.strip_prefix('"').expect("a string");
            let end = inner.find('"').expect("a closed string");
            (Arg::Text(decode(&inner[..end])), &inner[end + 1..])
        };
        result.push(arg);
        rest = after.strip_prefix(',').unwrap_or(after);
    }
    result
}

fn text(arg: &Arg) -> &str {
    match arg {
        Arg::Text(text) => text,
        Arg::List(_) => panic!("a string"),
    }
}

fn call(platform: Platform, function: &str, args: &[Arg]) -> String {
    match function {
        "directory" => encode(&rules::take_directory(platform, text(&args[0]))),
        "filename" => encode(rules::take_file_name(platform, text(&args[0]))),
        "is_absolute" => rules::is_absolute(platform, text(&args[0])).to_string(),
        "is_relative" => (!rules::is_absolute(platform, text(&args[0]))).to_string(),
        "normalize" => encode(&rules::normalise(platform, text(&args[0]))),
        "split" => encode_list(&rules::split_directories(platform, text(&args[0]))),
        "split_extension" => {
            let (base, extension) = rules::split_extension(platform, text(&args[0]));
            format!("{} {}", encode(base), encode(&extension))
        }
        "join" => match &args[0] {
            Arg::List(parts) => encode(&rules::join_path(platform, parts)),
            Arg::Text(_) => panic!("a list"),
        },
        "make_relative" => encode(&rules::make_relative(
            platform,
            text(&args[1]),
            text(&args[0]),
        )),
        "make_relative_unsafe" => encode(&rules::make_relative_unsafe(
            platform,
            text(&args[0]),
            text(&args[1]),
        )),
        "div" => encode(&rules::combine(platform, text(&args[0]), text(&args[1]))),
        "add" => encode(&rules::add_extension(
            platform,
            text(&args[0]),
            text(&args[1]),
        )),
        other => panic!("unknown function {other}"),
    }
}

/// Runs the rows of one function and returns each row that differs.
fn differences(platform: Platform, table: &str, function: &str) -> Vec<String> {
    let mut found = 0;
    let mut wrong = Vec::new();
    for line in table.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields[1] != function {
            continue;
        }
        found += 1;
        let got = call(platform, function, &arguments(fields[2]));
        if got != fields[3] {
            wrong.push(format!(
                "{} {}: expected {}, got {}",
                fields[0], fields[2], fields[3], got
            ));
        }
    }
    assert!(found > 0, "no row of {function}");
    wrong
}

macro_rules! table_tests {
    ($($name:ident: $platform:expr, $table:expr, $function:expr;)*) => {$(
        #[test]
        fn $name() {
            let wrong = differences($platform, $table, $function);
            assert!(wrong.is_empty(), "{} rows differ:\n{}", wrong.len(), wrong.join("\n"));
        }
    )*};
}

table_tests! {
    windows_directory_p01_to_p88: Platform::Windows, WINDOWS, "directory";
    windows_filename_p01_to_p88: Platform::Windows, WINDOWS, "filename";
    windows_is_absolute_p01_to_p88: Platform::Windows, WINDOWS, "is_absolute";
    windows_is_relative_p01_to_p88: Platform::Windows, WINDOWS, "is_relative";
    windows_normalize_p01_to_p88: Platform::Windows, WINDOWS, "normalize";
    windows_split_p01_to_p88: Platform::Windows, WINDOWS, "split";
    windows_split_extension_p01_to_p88: Platform::Windows, WINDOWS, "split_extension";
    windows_join_j01_to_j36: Platform::Windows, WINDOWS, "join";
    windows_make_relative_q01_to_q32: Platform::Windows, WINDOWS, "make_relative";
    windows_make_relative_unsafe_q01_to_q32: Platform::Windows, WINDOWS, "make_relative_unsafe";
    windows_div_o01_to_o23: Platform::Windows, WINDOWS, "div";
    windows_add_o01_to_o23: Platform::Windows, WINDOWS, "add";
    unix_directory_p01_to_p88: Platform::Unix, UNIX, "directory";
    unix_filename_p01_to_p88: Platform::Unix, UNIX, "filename";
    unix_is_absolute_p01_to_p88: Platform::Unix, UNIX, "is_absolute";
    unix_is_relative_p01_to_p88: Platform::Unix, UNIX, "is_relative";
    unix_normalize_p01_to_p88: Platform::Unix, UNIX, "normalize";
    unix_split_p01_to_p88: Platform::Unix, UNIX, "split";
    unix_split_extension_p01_to_p88: Platform::Unix, UNIX, "split_extension";
    unix_join_j01_to_j36: Platform::Unix, UNIX, "join";
    unix_make_relative_q01_to_q32: Platform::Unix, UNIX, "make_relative";
    unix_make_relative_unsafe_q01_to_q32: Platform::Unix, UNIX, "make_relative_unsafe";
    unix_div_o01_to_o23: Platform::Unix, UNIX, "div";
    unix_add_o01_to_o23: Platform::Unix, UNIX, "add";
}
