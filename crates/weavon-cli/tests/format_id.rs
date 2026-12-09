//! Each name of `--list-input-formats` and `--list-output-formats` has one
//! `FormatId` variant, and each variant is in one of the two lists.

#![allow(
    clippy::expect_used,
    reason = "a failed run of the weavon binary stops the test"
)]

use std::collections::BTreeSet;
use std::process::Command;

use weavon::FormatId;

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");

fn list(flag: &str) -> Vec<String> {
    let out = Command::new(WEAVON).arg(flag).output().expect("run weavon");
    assert!(out.status.success(), "{flag} failed");
    String::from_utf8(out.stdout)
        .expect("utf-8 list")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn listed_names() -> BTreeSet<String> {
    ["--list-input-formats", "--list-output-formats"]
        .into_iter()
        .flat_map(list)
        .collect()
}

#[test]
fn each_listed_name_round_trips() {
    let names = listed_names();
    assert!(!names.is_empty());
    for name in &names {
        let id: FormatId = name
            .parse()
            .unwrap_or_else(|_| panic!("no FormatId variant for `{name}`"));
        assert_eq!(id.as_str(), name);
        assert_eq!(id.to_string(), *name);
    }
}

#[test]
fn each_variant_is_listed() {
    let names = listed_names();
    for id in FormatId::ALL {
        assert!(names.contains(id.as_str()), "`{id}` is in no list");
    }
    assert_eq!(FormatId::ALL.len(), names.len());
}

#[test]
fn unknown_or_different_case_names_are_errors() {
    for name in ["", "nope", "HTML", "Markdown", " html", "html "] {
        assert!(name.parse::<FormatId>().is_err(), "`{name}` must not parse");
    }
}
