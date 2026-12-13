use super::*;

#[test]
fn markdown_keeps_identifiers_that_need_quotes() {
    let work = Work::new("quoted-identifiers");
    let original = r#"[a]{id="|" label="|"} [b]{id="a &amp;amp; \" \\ b"} [c]{#A:B-c_d.3}"#;
    let write = |args: &[&str], text: &str| {
        let result = work.run(args, text);
        assert_eq!(result.code, 0, "{result:?}");
        result.stdout
    };
    let markdown = write(
        &["-f", "markdown", "-t", "markdown", "--wrap=none"],
        original,
    );
    assert_eq!(markdown.trim(), original);
    assert_eq!(write(&["fmt"], original).trim(), original);
    let read = ["-f", "markdown", "-t", "json"];
    assert_eq!(write(&read, &markdown), write(&read, original));
    let compat = write(
        &["--compat=pandoc", "-f", "markdown", "-t", "markdown"],
        r#"[a]{id="|"}"#,
    );
    assert_eq!(compat.trim(), "[a]{#|}");
}

#[test]
fn standalone_latex_keeps_an_abstract_without_a_title() {
    let work = Work::new("titleless-abstract");
    let input = "---\nabstract: A short summary.\n---\n\nMain text.\n";
    let render = |extra: &[&str]| {
        let mut args = vec!["-f", "markdown", "-t", "latex", "-s"];
        args.extend_from_slice(extra);
        let run = work.run(&args, input);
        assert_eq!(run.code, 0, "{run:?}");
        run.stdout
    };
    let untitled = render(&[]);
    let summary = "\\begin{abstract}\nA short summary.\n\\end{abstract}";
    assert_eq!(untitled.matches(summary).count(), 1);
    assert!(!untitled.contains("\\maketitle"));
    let titled = render(&["-M", "title=Title"]);
    assert_eq!(titled.matches(summary).count(), 1);
    assert!(titled.contains("\\maketitle"));
    assert!(!render(&["--compat=pandoc"]).contains("A short summary."));
    let original = work.run(&["--print-default-template=latex"], "");
    assert_eq!(original.code, 0);
    work.write("templates/default.latex", &original.stdout);
    assert!(!render(&["--data-dir=."]).contains("A short summary."));
    assert!(!render(&["--template=templates/default.latex"]).contains("A short summary."));
}
