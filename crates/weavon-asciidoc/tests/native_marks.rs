//! Native mode writes the constrained mark (`_a_`) only where Asciidoctor
//! reads it, and the unconstrained mark (`__a__`) in other places.
//! Asciidoctor 2.0.26 shows each expected string below as the format;
//! `tools/asciidoc-grid/grid.py` checks the full grid.

mod support;

use support::{DIALECTS, from_native, write};
use weavon_core::WrapOption;

fn native(inlines: &str, expected: &str) {
    let doc = from_native(inlines);
    for format in DIALECTS {
        assert_eq!(
            write(&doc, format, WrapOption::WrapNone, true),
            expected,
            "{format}: {inlines}"
        );
    }
}

#[test]
fn a_brace_or_a_combining_mark_before_the_mark_needs_the_unconstrained_mark() {
    native(r#"Str "a+", Emph [Str "x"]"#, "a{plus}__x__\n");
    native(r#"Str "e\769", Emph [Str "x"]"#, "e\u{301}__x__\n");
    native(r#"Emph [Str "x"], Str "\769b""#, "__x__\u{301}b\n");
}

#[test]
fn the_text_of_a_macro_is_not_read_as_a_role() {
    native(
        r#"Image ("",[],[]) [Str "x"] ("i.png",""), Emph [Str "F"]"#,
        "image:i.png[x]_F_\n",
    );
    native(
        r#"Link ("",[],[]) [Str "l"] ("http://e.com/",""), Emph [Str "F"]"#,
        "http://e.com/[l]{empty}__F__\n",
    );
}

#[test]
fn a_mark_inside_emphasis_sees_the_underscore() {
    native(r#"Emph [Code ("",[],[]) "c"]"#, "_``c``_\n");
    native(r#"Emph [Strong [Str "x"], Space, Str "y"]"#, "_**x** y_\n");
}

#[test]
fn a_role_span_after_a_word_uses_the_unconstrained_mark() {
    native(r#"Str "w", Strikeout [Str "x"]"#, "w[line-through]##x##\n");
}

#[test]
fn correct_constrained_marks_stay_short() {
    native(r#"Strong [Str "s"], Emph [Str "e"]"#, "**s**_e_\n");
    native(r#"Emph [Str "x"], Str ".""#, "_x_.\n");
    native(r#"Emph [Str "x\160"]"#, "_x\u{a0}_\n");
    native(r#"Str "a", Emph [Str "x"]"#, "a__x__\n");
}
