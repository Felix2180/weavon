//! Integration tests of the source spans in `weavon lint`, of the JSON
//! filter API versions, and of the Lua version globals.

#![allow(clippy::expect_used, reason = "a broken fixture stops the test")]

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::Value;

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");

/// A private work folder. `Drop` removes it.
struct Work(PathBuf);

impl Work {
    fn new(name: &str) -> Work {
        let dir = std::env::temp_dir().join(format!("weavon-spans-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the work folder is made");
        Work(dir.canonicalize().expect("the work folder has a path"))
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).expect("the file is written");
        path
    }

    /// Writes an executable JSON filter that ignores its input and writes
    /// `output`.
    #[cfg(unix)]
    fn filter(&self, name: &str, output: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let script = format!("#!/bin/sh\ncat >/dev/null\ncat <<'EOF'\n{output}\nEOF\n");
        let path = self.write(name, &script);
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("the filter is executable");
        path.to_string_lossy().into_owned()
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(work: &Work, args: &[&str], input: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(WEAVON)
        .args(args)
        .current_dir(&work.0)
        .env_remove("WEAVON_COMPAT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("weavon starts");
    child
        .stdin
        .take()
        .expect("standard input")
        .write_all(input.as_bytes())
        .expect("the input is written");
    child.wait_with_output().expect("weavon ends")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Returns `(code, start_line, start_col, end_line, end_col)` of each
/// finding of `weavon lint --diagnostics json`.
fn lint(work: &Work, name: &str, source: &str) -> Vec<(String, u64, u64, u64, u64)> {
    work.write(name, source);
    let out = run(
        work,
        &["lint", "--diagnostics", "json", "--fail-on", "never", name],
        "",
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let json: Value = serde_json::from_slice(&out.stdout).expect("JSON findings");
    json.as_array()
        .expect("a list")
        .iter()
        .map(|finding| {
            let at = |key: &str| finding["location"][key].as_u64().unwrap_or(0);
            (
                finding["code"].as_str().unwrap_or("").to_owned(),
                at("start_line"),
                at("start_col"),
                at("end_line"),
                at("end_col"),
            )
        })
        .collect()
}

#[test]
fn lint_findings_have_the_exact_range_of_their_node_in_markdown() {
    let work = Work::new("lint-md");
    // `Three` and the bad link are also on line 3, so a text search finds
    // the wrong place.
    let source = "# One\n\nThree [x](#nope) é.\n\n### Three\n\n😀 [x](#nope)\n";
    let found = lint(&work, "doc.md", source);
    assert!(found.contains(&("W001".into(), 5, 1, 5, 10)), "{found:?}");
    // A W005 finding has the range of the link destination, which its
    // suggestion replaces.
    assert!(found.contains(&("W005".into(), 3, 11, 3, 16)), "{found:?}");
    // The column counts characters: the emoji is one column.
    assert!(found.contains(&("W005".into(), 7, 7, 7, 12)), "{found:?}");
}

#[test]
fn lint_findings_have_exact_ranges_in_crlf_markdown() {
    let work = Work::new("lint-crlf");
    let source = "# One\r\n\r\n### Three\r\n";
    let found = lint(&work, "doc.md", source);
    assert_eq!(found, [("W001".into(), 3, 1, 3, 10)]);
}

#[test]
fn lint_findings_have_exact_ranges_in_other_formats() {
    let work = Work::new("lint-other");
    let latex = "\\section{One}\n\nText.\n\n\\subsubsection{Three}\n";
    assert_eq!(
        lint(&work, "doc.tex", latex),
        [("W001".into(), 5, 1, 5, 22)]
    );
    let html = "<h1>One</h1>\n<p>x <img src=\"a.png\"></p>\n<h3>Three</h3>\n";
    let found = lint(&work, "doc.html", html);
    assert!(found.contains(&("W001".into(), 3, 1, 3, 15)), "{found:?}");
    assert!(found.contains(&("W002".into(), 2, 6, 2, 23)), "{found:?}");
    let typst = "= One\n\nText.\n\n=== Three\n";
    assert_eq!(
        lint(&work, "doc.typ", typst),
        [("W001".into(), 5, 1, 5, 10)]
    );
}

#[test]
fn source_spans_do_not_change_the_json_output() {
    let work = Work::new("json");
    let source = "# T *x*\n\n- a `c`\n- [l](u)\n\n| a |\n|---|\n| 1 |\n";
    let plain = run(&work, &["-f", "markdown", "-t", "json"], source);
    let compat = run(
        &work,
        &["--compat=pandoc-3.13", "-f", "markdown", "-t", "json"],
        source,
    );
    assert!(plain.status.success());
    assert_eq!(text(&plain.stdout), text(&compat.stdout));
    assert!(text(&plain.stdout).starts_with(r#"{"pandoc-api-version":[1,23,1,2],"#));
}

#[cfg(unix)]
mod filters {
    use super::*;

    fn body(version: &str) -> String {
        format!(
            r#"{{"pandoc-api-version":[{version}],"meta":{{}},"blocks":[{{"t":"Para","c":[{{"t":"Str","c":"from-filter"}}]}}]}}"#
        )
    }

    #[test]
    fn json_filters_of_api_versions_1_23_and_1_23_1_work_in_both_modes() {
        let work = Work::new("filter-current");
        for version in ["1,23", "1,23,1", "1,23,1,2"] {
            let filter = work.filter("f.sh", &body(version));
            for mode in [None, Some("--compat=pandoc-3.13")] {
                let mut args: Vec<&str> = mode.into_iter().collect();
                args.extend(["--filter", &filter, "-t", "plain"]);
                let out = run(&work, &args, "x\n");
                assert!(out.status.success(), "{version} {}", text(&out.stderr));
                assert_eq!(text(&out.stdout), "from-filter\n");
            }
        }
    }

    #[test]
    fn a_json_filter_of_api_version_1_22_works_in_native_mode() {
        let work = Work::new("filter-legacy");
        let legacy = r#"{"pandoc-api-version":[1,22,2,1],"meta":{},"blocks":[{"t":"Null"},{"t":"Para","c":[{"t":"Image","c":[["fig1",[],[]],[{"t":"Str","c":"Cap"}],["a.png","fig:"]]}]}]}"#;
        let filter = work.filter("old.sh", legacy);
        let out = run(&work, &["--filter", &filter, "-t", "json"], "x\n");
        assert!(out.status.success(), "{}", text(&out.stderr));
        let doc: Value = serde_json::from_slice(&out.stdout).expect("JSON");
        assert_eq!(doc["pandoc-api-version"], serde_json::json!([1, 23, 1, 2]));
        let blocks = doc["blocks"].as_array().expect("blocks");
        assert_eq!(blocks.len(), 1, "the Null block goes away");
        assert_eq!(blocks[0]["t"], "Figure");
        assert_eq!(blocks[0]["c"][0][0], "fig1");
        // Compat mode keeps the error of Pandoc 3.13.
        let out = run(
            &work,
            &["--compat=pandoc-3.13", "--filter", &filter, "-t", "json"],
            "x\n",
        );
        assert_eq!(out.status.code(), Some(83));
        assert!(text(&out.stderr).contains(
            "Error in $: Incompatible API versions: encoded with [1,22,2,1] but attempted to decode with [1,23,1,2]."
        ));
    }

    #[test]
    fn json_filters_of_unsupported_api_versions_get_clear_errors() {
        let work = Work::new("filter-unsupported");
        for (version, shown) in [("1,20", "1.20"), ("2,0", "2.0"), ("1,24", "1.24")] {
            let filter = work.filter("new.sh", &body(version));
            let out = run(&work, &["--filter", &filter, "-t", "plain"], "x\n");
            assert_eq!(out.status.code(), Some(83), "{version}");
            let stderr = text(&out.stderr);
            assert!(
                stderr.contains(&format!("Error running filter '{filter}'")),
                "{stderr}"
            );
            assert!(
                stderr.contains(&format!(
                    "The filter wrote pandoc-api-version {shown}, which Weavon cannot read."
                )),
                "{stderr}"
            );
            assert!(stderr.contains("pandoc-api-version 1.23.1.2"), "{stderr}");
            let out = run(
                &work,
                &["--compat=pandoc-3.13", "--filter", &filter, "-t", "plain"],
                "x\n",
            );
            assert!(
                text(&out.stderr).contains(&format!(
                    "Incompatible API versions: encoded with [{version}] but attempted to decode with [1,23,1,2]."
                )),
                "{version}"
            );
        }
    }

    #[test]
    fn json_filters_of_malformed_api_versions_get_clear_errors() {
        let work = Work::new("filter-malformed");
        for version in ["null", r#""1.22""#, "[]"] {
            let doc = format!(r#"{{"pandoc-api-version":{version},"meta":{{}},"blocks":[]}}"#);
            let filter = work.filter("bad.sh", &doc);
            let out = run(&work, &["--filter", &filter, "-t", "plain"], "x\n");
            assert_eq!(out.status.code(), Some(83), "{version}");
            let stderr = text(&out.stderr);
            assert!(
                stderr.contains(&format!(
                    "The filter wrote pandoc-api-version {version}, which is not a list of \
                     version numbers."
                )),
                "{stderr}"
            );
        }
    }

    #[test]
    fn a_json_filter_gets_the_api_version_in_native_mode() {
        let work = Work::new("filter-env");
        let script = "#!/bin/sh\ncat >/dev/null\nprintf '{\"pandoc-api-version\":[1,23],\"meta\":{},\"blocks\":[{\"t\":\"Para\",\"c\":[{\"t\":\"Str\",\"c\":\"%s/%s\"}]}]}' \"$PANDOC_VERSION\" \"$PANDOC_API_VERSION\"\n";
        let filter = work.filter("env.sh", "");
        std::fs::write(&filter, script).expect("the filter is written");
        let out = run(&work, &["--filter", &filter, "-t", "plain"], "x\n");
        assert_eq!(
            text(&out.stdout),
            "3.14/1.23.1.2\n",
            "{}",
            text(&out.stderr)
        );
        let out = run(
            &work,
            &["--compat=pandoc-3.14", "--filter", &filter, "-t", "plain"],
            "x\n",
        );
        assert_eq!(text(&out.stdout), "3.14/\n");
    }
}

#[test]
fn lua_filters_see_and_compare_the_versions() {
    let work = Work::new("lua-versions");
    work.write(
        "v.lua",
        r#"
assert(tostring(PANDOC_VERSION) == "3.14")
assert(tostring(PANDOC_API_VERSION) == "1.23.1.2")
assert(PANDOC_API_VERSION >= "1.23")
assert(PANDOC_API_VERSION >= {1, 23, 1})
assert(PANDOC_API_VERSION > "1.22")
assert(PANDOC_API_VERSION < "1.24")
assert(PANDOC_VERSION >= "3.0" and PANDOC_VERSION < "4")
assert(PANDOC_VERSION[1] == 3 and #PANDOC_API_VERSION == 4)
assert(pandoc.types.Version("1.22") < PANDOC_API_VERSION)
PANDOC_VERSION:must_be_at_least("3.1")
PANDOC_API_VERSION:must_be_at_least({1, 23})
assert(not pcall(PANDOC_API_VERSION.must_be_at_least, PANDOC_API_VERSION, "1.24"))
function Para() return pandoc.Para("ok") end
"#,
    );
    for mode in [None, Some("--compat=pandoc-3.13")] {
        let mut args: Vec<&str> = mode.into_iter().collect();
        args.extend(["-L", "v.lua", "-t", "plain"]);
        let out = run(&work, &args, "x\n");
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), "ok\n");
    }
}

#[test]
fn a_failed_lua_version_check_names_the_filter_and_the_versions() {
    let work = Work::new("lua-check");
    work.write("need.lua", "PANDOC_VERSION:must_be_at_least '3.99'\n");
    let out = run(&work, &["-L", "need.lua", "-t", "plain"], "x\n");
    assert_eq!(out.status.code(), Some(83));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("Error running filter 'need.lua'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("expected version 3.99 or newer, got 3.14"),
        "{stderr}"
    );
    assert!(
        stderr.contains("PANDOC_VERSION is 3.14 and PANDOC_API_VERSION is 1.23.1.2"),
        "{stderr}"
    );
    // Compat mode keeps the text of Pandoc.
    let out = run(
        &work,
        &["--compat=pandoc-3.13", "-L", "need.lua", "-t", "plain"],
        "x\n",
    );
    let stderr = text(&out.stderr);
    assert!(stderr.contains("expected version 3.99 or newer, got 3.14"));
    assert!(!stderr.contains("PANDOC_API_VERSION is"), "{stderr}");
    // A custom message stays as the filter wrote it.
    work.write(
        "custom.lua",
        "PANDOC_API_VERSION:must_be_at_least('1.30', 'need API %s, have %s')\n",
    );
    let out = run(&work, &["-L", "custom.lua", "-t", "plain"], "x\n");
    let stderr = text(&out.stderr);
    assert!(stderr.contains("need API 1.30, have 1.23.1.2"), "{stderr}");
}
