//! The split of a list of folders, such as the argument of `--resource-path`.
//!
//! The rule depends on the platform. The platform is a value, so that the
//! tests of both rules run on each platform. Only a call site reads the
//! platform that the program runs on, with [`Platform::current`].

/// The platform whose rule splits a list of folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Unix and macOS.
    Unix,
    /// Windows.
    Windows,
}

impl Platform {
    /// The platform that this program runs on.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Unix
        }
    }

    /// The character that separates the entries of a list of folders.
    #[must_use]
    pub const fn separator(self) -> char {
        match self {
            Platform::Unix => ':',
            Platform::Windows => ';',
        }
    }
}

/// Splits `list` into folder entries with the rule of `platform`.
///
/// On Unix, `:` separates entries and an empty entry means `.`.
/// On Windows, `;` separates entries and `:` is part of an entry. An empty
/// entry is dropped, and a pair of `"` around a whole entry is removed.
#[must_use]
pub fn split_search_path(list: &str, platform: Platform) -> Vec<String> {
    match platform {
        Platform::Unix => list
            .split(platform.separator())
            .map(|entry| if entry.is_empty() { "." } else { entry })
            .map(str::to_owned)
            .collect(),
        Platform::Windows => list
            .split(platform.separator())
            .filter(|entry| !entry.is_empty())
            .map(|entry| {
                entry
                    .strip_prefix('"')
                    .and_then(|rest| rest.strip_suffix('"'))
                    .unwrap_or(entry)
                    .to_owned()
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows(list: &str) -> Vec<String> {
        split_search_path(list, Platform::Windows)
    }

    fn unix(list: &str) -> Vec<String> {
        split_search_path(list, Platform::Unix)
    }

    // The names carry the case numbers of the table that Pandoc 3.14 gave on
    // Windows for the same arguments (GitHub issue 94). The folders of the
    // cases hold one image each. The program finds the image of the first
    // folder of the list that holds it.

    #[test]
    fn windows_r01_r02_semicolon_separates_entries() {
        assert_eq!(windows("proj;empty"), ["proj", "empty"]);
        assert_eq!(windows("empty;proj"), ["empty", "proj"]);
    }

    #[test]
    fn windows_r03_r04_colon_is_not_a_separator() {
        assert_eq!(windows("empty:proj"), ["empty:proj"]);
        assert_eq!(windows("proj:empty"), ["proj:empty"]);
    }

    #[test]
    fn windows_a01_a02_a03_a05_a07_a08_drive_entries_stay_whole() {
        assert_eq!(windows(r"C:\work\proj"), [r"C:\work\proj"]);
        assert_eq!(windows(r"proj;C:\work\proj"), ["proj", r"C:\work\proj"]);
        assert_eq!(windows(r"C:\a;D:\b"), [r"C:\a", r"D:\b"]);
        assert_eq!(windows("C:/a"), ["C:/a"]);
        assert_eq!(windows(r"C:\a;C:\b"), [r"C:\a", r"C:\b"]);
    }

    #[test]
    fn windows_r08_a06_colon_inside_an_entry_is_kept() {
        assert_eq!(windows("a:b;c"), ["a:b", "c"]);
        assert_eq!(windows(r"C:\e:C:\p"), [r"C:\e:C:\p"]);
    }

    #[test]
    fn windows_r09_r19_r20_r21_m01_m02_m03_m05_empty_entries_are_dropped() {
        assert_eq!(windows(""), Vec::<String>::new());
        assert_eq!(windows(";"), Vec::<String>::new());
        assert_eq!(windows(";proj"), ["proj"]);
        assert_eq!(windows("proj;"), ["proj"]);
        assert_eq!(windows("empty;;proj"), ["empty", "proj"]);
    }

    #[test]
    fn windows_r12_r13_r14_q03_q04_q05_q06_a_pair_of_quotes_around_an_entry_is_removed() {
        assert_eq!(windows("\"q\""), ["q"]);
        assert_eq!(windows("\"empty\";proj"), ["empty", "proj"]);
        assert_eq!(windows("empty;\"proj\""), ["empty", "proj"]);
        assert_eq!(windows("\"sp ace\";empty"), ["sp ace", "empty"]);
        assert_eq!(windows("\"C:\\work\\proj\""), [r"C:\work\proj"]);
    }

    #[test]
    fn windows_r13_q01_q05_m08_a_quote_does_not_hold_a_semicolon_or_a_partial_entry() {
        assert_eq!(windows("\"proj;empty\""), ["\"proj", "empty\""]);
        assert_eq!(windows("\"semi;colon\""), ["\"semi", "colon\""]);
        assert_eq!(windows("\"proj;empty"), ["\"proj", "empty"]);
        assert_eq!(windows("\"..\\proj\"x"), ["\"..\\proj\"x"]);
        assert_eq!(windows("\""), ["\""]);
    }

    #[test]
    fn windows_m06_m07_a_pair_of_quotes_with_no_text_is_an_empty_entry() {
        assert_eq!(windows("\"\";proj"), ["", "proj"]);
        assert_eq!(windows("a;\"\""), ["a", ""]);
    }

    #[test]
    fn windows_r10_r11_r15_r16_r17_r18_spaces_and_dots_are_kept() {
        assert_eq!(windows("sp ace"), ["sp ace"]);
        assert_eq!(windows("empty;sp ace"), ["empty", "sp ace"]);
        assert_eq!(windows(r".\proj"), [r".\proj"]);
        assert_eq!(windows("./proj"), ["./proj"]);
        assert_eq!(windows(".;proj"), [".", "proj"]);
        assert_eq!(windows("proj;."), ["proj", "."]);
    }

    #[test]
    fn unix_colon_separates_entries() {
        assert_eq!(unix("empty:proj"), ["empty", "proj"]);
        assert_eq!(unix("a"), ["a"]);
    }

    #[test]
    fn unix_an_empty_entry_means_the_working_folder() {
        assert_eq!(unix(""), ["."]);
        assert_eq!(unix(":"), [".", "."]);
        assert_eq!(unix("a::b"), ["a", ".", "b"]);
        assert_eq!(unix(":a"), [".", "a"]);
        assert_eq!(unix("a:"), ["a", "."]);
    }

    #[test]
    fn unix_semicolon_and_quote_are_part_of_an_entry() {
        assert_eq!(unix("semi;colon"), ["semi;colon"]);
        assert_eq!(unix("\"a:b\""), ["\"a", "b\""]);
    }
}
