//! Integration tests for <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatibility features.

#![allow(
    clippy::expect_used,
    reason = "a failed program start or file write stops the test"
)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");

struct Work(PathBuf);

impl Work {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("weavon-pandoc-3-14-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).expect("remove old test directory");
        }
        std::fs::create_dir_all(&dir).expect("create test directory");
        Self(dir)
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent directory");
        }
        std::fs::write(&path, content).expect("write test file");
        path
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_stdin(work: &Work, args: &[&str], input: &str, setup: impl FnOnce(&mut Command)) -> Run {
    let mut cmd = Command::new(WEAVON);
    cmd.args(args)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", work.0.join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    setup(&mut cmd);
    let mut child = cmd.spawn().expect("spawn weavon");
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes()).expect("write stdin");
    }
    let out = child.wait_with_output().expect("wait for weavon");
    Run {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[test]
fn compat_target_defaults_to_3_14_and_accepts_3_13_alias() {
    let work = Work::new("compat-alias");

    let native_ver = run_stdin(&work, &["--version"], "", |_| {});
    assert_eq!(native_ver.code, 0, "{}", native_ver.stderr);
    assert!(
        native_ver.stdout.contains("(compatible with Pandoc 3.14)"),
        "{}",
        native_ver.stdout
    );

    let compat_pandoc = run_stdin(&work, &["--compat=pandoc", "--version"], "", |_| {});
    assert_eq!(compat_pandoc.code, 0, "{}", compat_pandoc.stderr);
    assert!(
        compat_pandoc
            .stdout
            .contains("(compatible with Pandoc 3.14)"),
        "{}",
        compat_pandoc.stdout
    );

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let as_pandoc_argv0 = run_stdin(&work, &["--version"], "", |cmd| {
            cmd.arg0("pandoc");
        });
        assert_eq!(as_pandoc_argv0.code, 0, "{}", as_pandoc_argv0.stderr);
        assert_eq!(as_pandoc_argv0.stdout.lines().next(), Some("pandoc 3.14"));
    }

    let compat_314 = run_stdin(&work, &["--compat=pandoc-3.14", "--version"], "", |_| {});
    assert_eq!(compat_314.code, 0, "{}", compat_314.stderr);
    assert!(
        compat_314.stdout.contains("(compatible with Pandoc 3.14)"),
        "{}",
        compat_314.stdout
    );

    let compat_313 = run_stdin(&work, &["--compat=pandoc-3.13", "--version"], "", |_| {});
    assert_eq!(compat_313.code, 0, "{}", compat_313.stderr);
    assert!(
        compat_313.stdout.contains("(compatible with Pandoc 3.14)"),
        "{}",
        compat_313.stdout
    );
}

#[test]
fn pandoc_data_dirs_version_output_and_lookup_order() {
    let work = Work::new("data-dirs");
    let user_dir = work.0.join("user-data");
    let dir1 = work.0.join("dir1");
    let dir2 = work.0.join("dir2");
    std::fs::create_dir_all(&user_dir).expect("create user dir");
    std::fs::create_dir_all(&dir1).expect("create dir1");
    std::fs::create_dir_all(&dir2).expect("create dir2");

    // Version output omits PANDOC_DATA_DIRS when unset, prints it when set (even empty).
    let unset = run_stdin(&work, &["--compat=pandoc-3.14", "--version"], "", |_| {});
    assert!(
        !unset.stdout.contains("PANDOC_DATA_DIRS:"),
        "{}",
        unset.stdout
    );

    let empty_env = run_stdin(&work, &["--compat=pandoc-3.14", "--version"], "", |cmd| {
        cmd.env("PANDOC_DATA_DIRS", "");
    });
    assert!(
        empty_env.stdout.contains("PANDOC_DATA_DIRS: \n"),
        "{}",
        empty_env.stdout
    );

    let raw_dirs = format!("relative/ignored:{}:{}", dir1.display(), dir2.display());
    let with_env = run_stdin(&work, &["--compat=pandoc-3.14", "--version"], "", |cmd| {
        cmd.env("PANDOC_DATA_DIRS", &raw_dirs);
    });
    assert!(
        with_env
            .stdout
            .contains(&format!("PANDOC_DATA_DIRS: {raw_dirs}\n")),
        "{}",
        with_env.stdout
    );

    // Lookup order for templates: user data dir > dir1 > dir2 > built-in.
    work.write("relative/ignored/templates/custom.html", "REL:$body$");
    work.write("dir2/templates/custom.html", "DIR2:$body$");
    let from_dir2 = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "--data-dir",
            user_dir.to_str().expect("utf8"),
            "-f",
            "markdown",
            "-t",
            "html",
            "-s",
            "--template=custom",
        ],
        "hi\n",
        |cmd| {
            cmd.env("PANDOC_DATA_DIRS", &raw_dirs);
        },
    );
    assert_eq!(from_dir2.code, 0, "{}", from_dir2.stderr);
    assert_eq!(from_dir2.stdout, "DIR2:<p>hi</p>");

    work.write("dir1/templates/custom.html", "DIR1:$body$");
    let from_dir1 = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "--data-dir",
            user_dir.to_str().expect("utf8"),
            "-f",
            "markdown",
            "-t",
            "html",
            "-s",
            "--template=custom",
        ],
        "hi\n",
        |cmd| {
            cmd.env("PANDOC_DATA_DIRS", &raw_dirs);
        },
    );
    assert_eq!(from_dir1.code, 0, "{}", from_dir1.stderr);
    assert_eq!(from_dir1.stdout, "DIR1:<p>hi</p>");

    work.write("user-data/templates/custom.html", "USER:$body$");
    let from_user = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "--data-dir",
            user_dir.to_str().expect("utf8"),
            "-f",
            "markdown",
            "-t",
            "html",
            "-s",
            "--template=custom",
        ],
        "hi\n",
        |cmd| {
            cmd.env("PANDOC_DATA_DIRS", &raw_dirs);
        },
    );
    assert_eq!(from_user.code, 0, "{}", from_user.stderr);
    assert_eq!(from_user.stdout, "USER:<p>hi</p>");

    // Defaults and Lua filters also resolve through PANDOC_DATA_DIRS.
    work.write(
        "dir2/defaults/mydef.yaml",
        "to: html\nmetadata:\n  tag: from-dir2\n",
    );
    work.write(
        "dir1/filters/add.lua",
        "function Str(el) if el.text == 'hi' then return pandoc.Str('hello') end end\n",
    );
    let from_defaults = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "--data-dir",
            user_dir.to_str().expect("utf8"),
            "-d",
            "mydef",
            "-L",
            "add.lua",
        ],
        "hi\n",
        |cmd| {
            cmd.env("PANDOC_DATA_DIRS", &raw_dirs);
        },
    );
    assert_eq!(from_defaults.code, 0, "{}", from_defaults.stderr);
    assert_eq!(from_defaults.stdout, "<p>hello</p>\n");
}

#[test]
fn latex_writer_deferred_notes_and_repeat_caption() {
    let work = Work::new("latex-deferred");
    let md = "| A | B |\n|---|---|\n| 1 | 2[^1] |\n\nTerm[^2]\n: def\n\n[^1]: table note\n[^2]: term note\n";
    let body = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "markdown", "-t", "latex"],
        md,
        |_| {},
    );
    assert_eq!(body.code, 0, "{}", body.stderr);
    assert!(
        body.stdout.contains(r"\pandocfootnotemark{1}"),
        "{}",
        body.stdout
    );
    assert!(
        body.stdout.contains(r"\pandocfootnotetext{1}{table note}"),
        "{}",
        body.stdout
    );
    assert!(
        body.stdout.contains(r"\pandocfootnotemark{2}"),
        "{}",
        body.stdout
    );
    assert!(
        body.stdout.contains(r"\pandocfootnotetext{2}{term note}"),
        "{}",
        body.stdout
    );

    let standalone = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "-f",
            "markdown",
            "-t",
            "latex",
            "-s",
        ],
        md,
        |_| {},
    );
    assert_eq!(standalone.code, 0, "{}", standalone.stderr);
    assert!(
        standalone
            .stdout
            .contains(r"\protected\def\pandocfootnotemark#1"),
        "{}",
        standalone.stdout
    );

    let repeat_md = "| A |\n|---|\n| 1 |\n\n: My Cap {#t .repeat-caption}\n";
    let repeat = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "markdown", "-t", "latex"],
        repeat_md,
        |_| {},
    );
    assert_eq!(repeat.code, 0, "{}", repeat.stderr);
    assert!(
        repeat.stdout.contains(r"\endfirsthead")
            && repeat.stdout.contains(r"\caption[]{My Cap}\tabularnewline"),
        "{}",
        repeat.stdout
    );
}

#[test]
fn reader_fixes_for_pandoc_3_14() {
    let work = Work::new("readers");

    // LaTeX reader: deferred footnotes and ignored pandoc helper macro defs.
    let tex = r"\newcommand{\pandocbounded}[1]{#1}
\newcommand{\pandocfootnotemark}[1]{\footnotemark}
\newcommand{\pandocfootnotetext}[2]{\footnotetext{#2}}
Hello\pandocfootnotemark{1} world.
\pandocfootnotetext{1}{Deferred text.}
";
    let tex_out = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "latex", "-t", "native"],
        tex,
        |_| {},
    );
    assert_eq!(tex_out.code, 0, "{}", tex_out.stderr);
    assert!(
        tex_out
            .stdout
            .contains(r#"Note [ Para [ Str "Deferred" , Space , Str "text." ] ]"#),
        "{}",
        tex_out.stdout
    );

    // LaTeX reader: \addtocounter rejects optional bracket argument.
    let bad_counter = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "latex", "-t", "native"],
        "\\addtocounter[opt]{page}{2}\n",
        |_| {},
    );
    assert_eq!(bad_counter.code, 64);
    assert!(
        bad_counter.stderr.contains("unexpected ["),
        "{}",
        bad_counter.stderr
    );

    // Typst reader: columns: auto inside grid.
    let typst_out = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "typst", "-t", "native"],
        "#grid(columns: auto)[a][b]\n",
        |_| {},
    );
    assert_eq!(typst_out.code, 0, "{}", typst_out.stderr);
    assert!(typst_out.stdout.contains("Table"), "{}", typst_out.stdout);

    // HTML reader: <ol> and <hr> inside footnotes.
    let html = r##"<p>Body<a href="#fn1" class="footnote-ref" id="fnref1" role="doc-noteref"><sup>1</sup></a></p><section id="footnotes" class="footnotes" role="doc-endnotes"><hr /><ol><li id="fn1"><p>First</p><ol><li>Item</li></ol><hr /><p>After</p><a href="#fnref1" class="footnote-back" role="doc-backlink">↩︎</a></li></ol></section>"##;
    let html_out = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "html", "-t", "native"],
        html,
        |_| {},
    );
    assert_eq!(html_out.code, 0, "{}", html_out.stderr);
    assert!(
        html_out.stdout.contains("OrderedList"),
        "{}",
        html_out.stdout
    );
    assert!(
        html_out.stdout.contains("HorizontalRule"),
        "{}",
        html_out.stdout
    );

    // RST reader: minimum indentation stripping in directive bodies and option lists.
    let rst = ".. code-block:: python\n\n    if True:\n        pass\n\n-a\n  desc\n";
    let rst_out = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "rst", "-t", "native"],
        rst,
        |_| {},
    );
    assert_eq!(rst_out.code, 0, "{}", rst_out.stderr);
    assert!(
        rst_out.stdout.contains(r#""if True:\n    pass""#),
        "{}",
        rst_out.stdout
    );
    assert!(
        rst_out.stdout.contains("DefinitionList"),
        "{}",
        rst_out.stdout
    );

    // CommonMark sourcepos reset in footnotes.
    let cm = "Text[^1]\n\n[^1]: Note body\n";
    let cm_out = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "-f",
            "commonmark_x+sourcepos",
            "-t",
            "native",
        ],
        cm,
        |_| {},
    );
    assert_eq!(cm_out.code, 0, "{}", cm_out.stderr);
    assert!(cm_out.stdout.contains("data-pos"), "{}", cm_out.stdout);

    // Vimwiki rejected todo marker [-].
    let vw = "* [-] rejected task\n";
    let vw_out = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "vimwiki", "-t", "native"],
        vw,
        |_| {},
    );
    assert_eq!(vw_out.code, 0, "{}", vw_out.stderr);
    assert!(vw_out.stdout.contains(r#""rejected""#), "{}", vw_out.stdout);

    // LaTeX reader: control space at end of line does not shift line numbers (#12051).
    let ctrl_space = "line 1\\ \n\\label|\n";
    let ctrl_out = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "-f", "latex", "-t", "native"],
        ctrl_space,
        |_| {},
    );
    assert_eq!(ctrl_out.code, 64);
    assert!(
        ctrl_out.stderr.contains("line 2, column 7"),
        "{}",
        ctrl_out.stderr
    );

    // Multi-file LaTeX raw parser transition (#12072).
    let f1 = work.write("part1.tex", "First file.\n");
    let f2 = work.write("part2.tex", "Second file.\n");
    let multi = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "-f",
            "latex",
            "-t",
            "native",
            f1.to_str().expect("utf8"),
            f2.to_str().expect("utf8"),
        ],
        "",
        |_| {},
    );
    assert_eq!(multi.code, 0, "{}", multi.stderr);
    assert!(
        multi.stdout.contains(r#"Str "First""#) && multi.stdout.contains(r#"Str "Second""#),
        "{}",
        multi.stdout
    );

    // ODT/FODT list-extensions includes -styles.
    let odt_ext = run_stdin(
        &work,
        &["--compat=pandoc-3.14", "--list-extensions=odt"],
        "",
        |_| {},
    );
    assert_eq!(odt_ext.code, 0, "{}", odt_ext.stderr);
    assert!(odt_ext.stdout.contains("-styles"), "{}", odt_ext.stdout);

    // EPUB writer skips unnormalizable dates instead of failing (#12002).
    let epub_path = work.0.join("out.epub");
    let epub_out = run_stdin(
        &work,
        &[
            "--compat=pandoc-3.14",
            "-f",
            "markdown",
            "-t",
            "epub",
            "-M",
            "title=T",
            "-M",
            "date=not-a-date",
            "-o",
            epub_path.to_str().expect("utf8"),
        ],
        "Hello\n",
        |_| {},
    );
    assert_eq!(epub_out.code, 0, "{}", epub_out.stderr);
    assert!(epub_path.exists());
}
