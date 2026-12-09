//! The rules of the functions of `pandoc.path`.
//!
//! Each function is pure. The platform is the first argument, so that the
//! tests of both rules run on each platform. The glue of the module and the
//! callers read the platform that the program runs on, with
//! `Platform::current`.

use weavon_core::search_path::Platform;

pub(crate) fn is_separator(_platform: Platform, c: char) -> bool {
    c == '/'
}

/// The drive of a POSIX path is its run of leading slashes.
fn split_drive(_platform: Platform, path: &str) -> (&str, &str) {
    let end = path.len() - path.trim_start_matches('/').len();
    path.split_at(end)
}

fn has_trailing_separator(platform: Platform, path: &str) -> bool {
    path.chars()
        .next_back()
        .is_some_and(|c| is_separator(platform, c))
}

fn has_leading_separator(platform: Platform, path: &str) -> bool {
    path.chars()
        .next()
        .is_some_and(|c| is_separator(platform, c))
}

fn trim_separators_start(platform: Platform, path: &str) -> &str {
    path.trim_start_matches(|c| is_separator(platform, c))
}

fn drop_trailing_separator(platform: Platform, path: &str) -> &str {
    let is_drive = !path.is_empty() && split_drive(platform, path).1.is_empty();
    if has_trailing_separator(platform, path) && !is_drive {
        let trimmed = path.trim_end_matches(|c| is_separator(platform, c));
        if trimmed.is_empty() {
            path.get(path.len() - 1..).unwrap_or_default()
        } else {
            trimmed
        }
    } else {
        path
    }
}

/// The directory part with its last separator, and the file name.
fn split_file_name_raw(platform: Platform, path: &str) -> (&str, &str) {
    match path.rfind(|c| is_separator(platform, c)) {
        Some(index) => path.split_at(index + 1),
        None => ("", path),
    }
}

fn split_file_name(platform: Platform, path: &str) -> (&str, &str) {
    let (directory, file) = split_file_name_raw(platform, path);
    (
        if directory.is_empty() {
            "./"
        } else {
            directory
        },
        file,
    )
}

pub(crate) fn take_directory(platform: Platform, path: &str) -> String {
    drop_trailing_separator(platform, split_file_name(platform, path).0).to_string()
}

pub(super) fn take_file_name(platform: Platform, path: &str) -> &str {
    split_file_name(platform, path).1
}

pub(super) fn is_absolute(platform: Platform, path: &str) -> bool {
    has_leading_separator(platform, path)
}

/// Each part with its separators, and the drive first.
fn split_path(platform: Platform, path: &str) -> Vec<&str> {
    let (drive, mut rest) = split_drive(platform, path);
    let mut parts = Vec::new();
    if !drive.is_empty() {
        parts.push(drive);
    }
    while !rest.is_empty() {
        let name = rest
            .find(|c| is_separator(platform, c))
            .unwrap_or(rest.len());
        let after = rest.get(name..).unwrap_or_default();
        let end = name + (after.len() - trim_separators_start(platform, after).len());
        let (part, next) = rest.split_at(end);
        parts.push(part);
        rest = next;
    }
    parts
}

pub(super) fn split_directories(platform: Platform, path: &str) -> Vec<String> {
    split_path(platform, path)
        .into_iter()
        .map(|part| drop_trailing_separator(platform, part).to_string())
        .collect()
}

fn combine_always(platform: Platform, first: &str, second: &str) -> String {
    if first.is_empty() {
        second.to_string()
    } else if second.is_empty() {
        first.to_string()
    } else if has_trailing_separator(platform, first) {
        format!("{first}{second}")
    } else {
        format!("{first}/{second}")
    }
}

pub(super) fn combine(platform: Platform, first: &str, second: &str) -> String {
    if has_leading_separator(platform, second) {
        second.to_string()
    } else {
        combine_always(platform, first, second)
    }
}

/// `foldr combine ""` in linear time: the pieces are collected from the
/// end, and a part that starts with `/` drops each part before it.
pub(super) fn join_path<S: AsRef<str>>(platform: Platform, parts: &[S]) -> String {
    let mut pieces: Vec<&str> = Vec::new();
    let mut rest_is_empty = true;
    for part in parts.iter().rev() {
        let part = part.as_ref();
        crate::steps::add(1);
        let rest_starts_with_slash = pieces
            .last()
            .is_some_and(|piece| has_leading_separator(platform, piece));
        if rest_starts_with_slash || part.is_empty() {
            continue;
        }
        if !rest_is_empty && !has_trailing_separator(platform, part) {
            pieces.push("/");
        }
        pieces.push(part);
        rest_is_empty = false;
    }
    crate::steps::add(pieces.iter().map(|piece| piece.len()).sum());
    pieces.iter().rev().copied().collect()
}

pub(super) fn normalise(platform: Platform, path: &str) -> String {
    crate::steps::add(path.len());
    let (drive, rest) = split_drive(platform, path);
    let parts: Vec<String> = split_directories(platform, rest)
        .into_iter()
        .filter(|part| part != ".")
        .collect();
    let joined = join_path(platform, &parts);
    let drive = if drive.is_empty() { "" } else { "/" };
    let result = if drive.is_empty() && joined.is_empty() {
        ".".to_string()
    } else {
        combine_always(platform, drive, &joined)
    };
    let is_directory = has_trailing_separator(platform, rest)
        || rest
            .strip_suffix('.')
            .is_some_and(|before| has_trailing_separator(platform, before));
    if is_directory && !has_trailing_separator(platform, &result) {
        result + "/"
    } else {
        result
    }
}

fn equal_file_path(platform: Platform, first: &str, second: &str) -> bool {
    let first = normalise(platform, first);
    let second = normalise(platform, second);
    drop_trailing_separator(platform, &first) == drop_trailing_separator(platform, &second)
}

/// `makeRelative root path` of `filepath`.
pub(super) fn make_relative(platform: Platform, root: &str, path: &str) -> String {
    if equal_file_path(platform, root, path) {
        return ".".to_string();
    }
    if split_drive(platform, root).0 != split_drive(platform, path).0 {
        return path.to_string();
    }
    // Slices of the inputs: each step copies only one directory name.
    fn next(platform: Platform, x: &str) -> (&str, &str) {
        let x = trim_separators_start(platform, x);
        let end = x.find(|c| is_separator(platform, c)).unwrap_or(x.len());
        let (a, b) = x.split_at(end);
        (a, trim_separators_start(platform, b))
    }
    let mut x = split_drive(platform, root).1;
    let mut y = split_drive(platform, path).1;
    loop {
        if x.is_empty() {
            return trim_separators_start(platform, y).to_string();
        }
        let (x1, x2) = next(platform, x);
        let (y1, y2) = next(platform, y);
        crate::steps::add(x1.len() + y1.len() + 1);
        if !equal_file_path(platform, x1, y1) {
            return path.to_string();
        }
        x = x2;
        y = y2;
    }
}

/// `makeRelative` of `hslua-module-path` with `unsafe` set: the result can
/// start with `..`.
pub(super) fn make_relative_unsafe(platform: Platform, path: &str, root: &str) -> String {
    if equal_file_path(platform, root, path) {
        return ".".to_string();
    }
    if split_drive(platform, root).0 != split_drive(platform, path).0 {
        return path.to_string();
    }
    let path_parts = split_directories(platform, &normalise(platform, path));
    let root_parts = split_directories(platform, &normalise(platform, root));
    let common = path_parts
        .iter()
        .zip(&root_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts = vec!["..".to_string(); root_parts.len() - common];
    parts.extend(path_parts.into_iter().skip(common));
    join_path(platform, &parts)
}

pub(super) fn split_extension(platform: Platform, path: &str) -> (&str, String) {
    match path.rfind('.') {
        Some(index) => {
            let extension = path.get(index + 1..).unwrap_or_default();
            if extension.contains(|c| is_separator(platform, c)) {
                (path, String::new())
            } else {
                (
                    path.get(..index).unwrap_or_default(),
                    format!(".{extension}"),
                )
            }
        }
        None => (path, String::new()),
    }
}

pub(super) fn add_extension(platform: Platform, file: &str, extension: &str) -> String {
    if extension.is_empty() {
        return file.to_string();
    }
    let (drive, rest) = split_drive(platform, file);
    let result = if extension.starts_with('.') {
        format!("{rest}{extension}")
    } else {
        format!("{rest}.{extension}")
    };
    combine_always(platform, drive, &result)
}
