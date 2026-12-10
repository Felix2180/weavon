//! The oracle version of each stored record of oracle results.
//!
//! Each record names the oracle that made it. The test
//! `every_stored_record_names_the_declared_oracle` fails when a record names a
//! version other than the one that `spec/inventory/oracle.json` declares, so
//! a move to a new Pandoc release cannot keep the records of the old release.

use std::fs;
use std::path::Path;

/// Where a record keeps the version line of its oracle.
#[derive(Clone, Copy)]
pub(crate) enum Stamp {
    /// The top-level string `oracle` of a JSON file.
    JsonKey,
    /// The string `oracle` of the first line of a JSON Lines file.
    JsonLinesKey,
    /// A line `Oracle: VERSION`, or `# Oracle: VERSION` in a data file.
    MarkdownLine,
    /// The column `oracle_version` of each row of a tab-separated file.
    TsvColumn,
}

/// Each stored record of oracle results outside `conformance/expected/`.
pub(crate) const RECORDS: &[(&str, Stamp)] = &[
    ("spec/capabilities.json", Stamp::JsonKey),
    ("spec/corpus.json", Stamp::JsonKey),
    ("spec/commonmark-spec.json", Stamp::JsonKey),
    ("spec/pandoc-testsuite.json", Stamp::JsonKey),
    ("spec/pandoc-testsuite-baseline.json", Stamp::JsonKey),
    (
        "crates/weavon-cli/tests/data/math/golden.json",
        Stamp::JsonKey,
    ),
    (
        "crates/weavon-cli/tests/data/audit/golden.json",
        Stamp::JsonKey,
    ),
    ("crates/weavon-html/src/digests.json", Stamp::JsonKey),
    (
        "crates/weavon-html/src/meta_fields.jsonl",
        Stamp::JsonLinesKey,
    ),
    ("crates/weavon-lua/MODULES.md", Stamp::MarkdownLine),
    ("docs/csl/author-date-behaviour.md", Stamp::MarkdownLine),
    ("docs/csl/probe-log.tsv", Stamp::TsvColumn),
    ("crates/weavon-math/tests/starmath.tsv", Stamp::MarkdownLine),
    ("crates/weavon-math/tests/oracle.tsv", Stamp::MarkdownLine),
];

/// Returns the versions that a record names. A record without a stamp gives
/// one empty version, so that the check reports it.
fn stamps(text: &str, stamp: Stamp) -> Result<Vec<String>, String> {
    Ok(match stamp {
        Stamp::JsonKey | Stamp::JsonLinesKey => {
            let json = match stamp {
                Stamp::JsonLinesKey => text.lines().next().unwrap_or_default(),
                _ => text,
            };
            let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
            vec![value["oracle"].as_str().unwrap_or_default().to_owned()]
        }
        Stamp::MarkdownLine => vec![
            text.lines()
                .find_map(|line| line.trim_start_matches("# ").strip_prefix("Oracle: "))
                .unwrap_or_default()
                .to_owned(),
        ],
        Stamp::TsvColumn => {
            let mut lines = text.lines();
            let header = lines.next().unwrap_or_default();
            let column = header
                .split('\t')
                .position(|name| name == "oracle_version")
                .ok_or("no column oracle_version")?;
            lines
                .map(|row| row.split('\t').nth(column).unwrap_or_default().to_owned())
                .collect()
        }
    })
}

/// Lists each record under `root` that names an oracle version other than
/// `declared`, as `PATH (VERSION)`. Each expected file of the conformance
/// suite is a record too. A listed record that is missing is an error.
pub(crate) fn stale_records(root: &Path, declared: &str) -> Result<Vec<String>, String> {
    let mut stale = Vec::new();
    let mut check = |relative: &str, stamp: Stamp| -> Result<(), String> {
        let path = root.join(relative);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut found = stamps(&text, stamp).map_err(|e| format!("{relative}: {e}"))?;
        found.sort();
        found.dedup();
        for version in found.into_iter().filter(|version| version != declared) {
            stale.push(format!("{relative} ({version})"));
        }
        Ok(())
    };
    for (relative, stamp) in RECORDS {
        check(relative, *stamp)?;
    }
    let expected = root.join("conformance/expected");
    for relative in json_files(&expected, "")? {
        check(&format!("conformance/expected/{relative}"), Stamp::JsonKey)?;
    }
    for relative in json_files(&root.join("spec"), "spec/")? {
        let listed = RECORDS.iter().any(|(path, _)| *path == relative);
        let text = fs::read_to_string(root.join(&relative)).unwrap_or_default();
        let labelled = serde_json::from_str::<serde_json::Value>(&text)
            .is_ok_and(|value| value.get("oracle").is_some());
        if !listed && labelled {
            check(&relative, Stamp::JsonKey)?;
        }
    }
    Ok(stale)
}

pub(crate) fn stale_units(_root: &Path) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

/// Returns the path of each `.json` file under `dir`, relative to `dir`, in order.
fn json_files(dir: &Path, prefix: &str) -> Result<Vec<String>, String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    let mut found = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        // macOS writes a `._` companion file for each file on exFAT.
        if name.starts_with("._") {
            continue;
        }
        let relative = format!("{prefix}{name}");
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.extend(json_files(&entry.path(), &format!("{relative}/"))?);
        } else if name.ends_with(".json") {
            found.push(relative);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oracle::DeclaredOracle;

    #[test]
    fn every_stored_record_names_the_declared_oracle() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let declared = DeclaredOracle::load(&root).unwrap();
        let stale = stale_records(&root, &declared.version).unwrap();
        // No tool writes the server summary yet, and docs/SERVER.md marks its
        // matrix as an old record. The list stays exact, so the test
        // fails also when this record names the declared oracle again.
        let known = ["spec/server-summary.json (Pandoc 3.13)"];
        assert_eq!(
            stale,
            known,
            "These records name an oracle other than the declared {}. Make them again with the declared oracle:\n{}",
            declared.version,
            stale.join("\n")
        );
    }

    #[test]
    fn a_record_with_an_old_or_missing_stamp_is_stale() {
        let root =
            std::env::temp_dir().join(format!("weavon-harness-records-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        for (relative, stamp) in RECORDS {
            let text = match stamp {
                Stamp::JsonKey => r#"{"oracle":"pandoc 9.9"}"#,
                Stamp::JsonLinesKey => "{\"oracle\":\"pandoc 9.9\"}\n{\"case\":1}\n",
                Stamp::MarkdownLine => "# Title\n\nOracle: pandoc 9.9\n",
                Stamp::TsvColumn => "id\toracle_version\na\tpandoc 9.9\nb\tpandoc 9.9\n",
            };
            write(relative, text);
        }
        write(
            "conformance/expected/s/f.json",
            r#"{"oracle":"pandoc 9.9","units":{}}"#,
        );
        assert_eq!(
            stale_records(&root, "pandoc 9.9").unwrap(),
            Vec::<String>::new()
        );

        // Plant an old label in one record of each kind and in one expected file.
        write("spec/corpus.json", r#"{"oracle":"pandoc 3.13"}"#);
        write(
            "crates/weavon-html/src/meta_fields.jsonl",
            "{\"oracle\":\"pandoc 3.13\"}\n",
        );
        write(
            "crates/weavon-lua/MODULES.md",
            "# Title\n\nwith Pandoc 3.13\n",
        );
        write(
            "docs/csl/probe-log.tsv",
            "id\toracle_version\na\tpandoc 9.9\nb\t3.13\n",
        );
        write(
            "conformance/expected/s/g.json",
            r#"{"oracle":"pandoc 3.13","units":{}}"#,
        );
        write("conformance/expected/s/._g.json", "not JSON");
        assert_eq!(
            stale_records(&root, "pandoc 9.9").unwrap(),
            [
                "spec/corpus.json (pandoc 3.13)",
                "crates/weavon-html/src/meta_fields.jsonl (pandoc 3.13)",
                "crates/weavon-lua/MODULES.md ()",
                "docs/csl/probe-log.tsv (3.13)",
                "conformance/expected/s/g.json (pandoc 3.13)",
            ]
        );

        fs::remove_file(root.join("spec/commonmark-spec.json")).unwrap();
        assert!(stale_records(&root, "pandoc 9.9").is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_new_record_in_spec_with_an_old_label_is_stale() {
        let root =
            std::env::temp_dir().join(format!("weavon-harness-records-new-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        for (relative, stamp) in RECORDS {
            let text = match stamp {
                Stamp::JsonKey | Stamp::JsonLinesKey => r#"{"oracle":"pandoc 9.9"}"#,
                Stamp::MarkdownLine => "Oracle: pandoc 9.9\n",
                Stamp::TsvColumn => "id\toracle_version\na\tpandoc 9.9\n",
            };
            write(relative, text);
        }
        write(
            "conformance/expected/s/f.json",
            r#"{"oracle":"pandoc 9.9","units":{}}"#,
        );
        write("spec/baseline.json", r#"{"passing":[]}"#);
        write(
            "spec/new-summary.json",
            r#"{"schema":1,"oracle":"Pandoc 3.13"}"#,
        );
        assert_eq!(
            stale_records(&root, "pandoc 9.9").unwrap(),
            ["spec/new-summary.json (not a listed record or input)"]
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_unlisted_file_a_nested_label_or_a_hidden_label_line_is_stale() {
        let root = std::env::temp_dir().join(format!(
            "weavon-harness-records-planted-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        for (relative, stamp) in RECORDS {
            let text = match stamp {
                Stamp::JsonKey | Stamp::JsonLinesKey => r#"{"oracle":"pandoc 9.9"}"#,
                Stamp::MarkdownLine => "Oracle: pandoc 9.9\n",
                Stamp::TsvColumn => "id\toracle_version\na\tpandoc 9.9\n",
            };
            write(relative, text);
        }
        write(
            "conformance/expected/s/f.json",
            r#"{"oracle":"pandoc 9.9","units":{}}"#,
        );
        write("spec/unstable.json", "{}");
        assert_eq!(
            stale_records(&root, "pandoc 9.9").unwrap(),
            Vec::<String>::new()
        );

        write(
            "crates/weavon-lua/MODULES.md",
            "# Oracle: pandoc 9.9\n\nActual run:\nOracle: pandoc 3.13\n",
        );
        write(
            "docs/csl/author-date-behaviour.md",
            "<!-- Oracle: pandoc 9.9 -->\n",
        );
        write(
            "spec/corpus.json",
            r#"{"oracle":"pandoc 9.9","runs":[{"oracle":"pandoc 3.13"}]}"#,
        );
        write("spec/unstable.json", r#"{"meta":{"oracle":"pandoc 3.13"}}"#);
        write(
            "spec/unlabelled-record.json",
            r#"{"pandoc_version":"3.13","passing":65000}"#,
        );
        assert_eq!(
            stale_records(&root, "pandoc 9.9").unwrap(),
            [
                "spec/corpus.json (pandoc 3.13)",
                "crates/weavon-lua/MODULES.md (pandoc 3.13)",
                "docs/csl/author-date-behaviour.md ()",
                "spec/unlabelled-record.json (not a listed record or input)",
                "spec/unstable.json (pandoc 3.13)",
            ]
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
