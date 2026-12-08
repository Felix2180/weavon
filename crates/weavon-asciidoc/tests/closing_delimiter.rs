//! Where the closing delimiter goes when formatted text ends in a hard
//! break or a space.
//!
//! Both modes put the delimiter before a trailing space, as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->
//! does: `**a** y`. Before a trailing hard break, Pandoc mode also puts the
//! delimiter first, `**a +**`, and Asciidoctor then prints ` +` literally
//! and loses the break. Asciidoctor also cannot close a constrained mark at
//! the start of a line, so native mode moves the whole break out instead,
//! as in `*a* +` followed by the next line.

mod support;

use support::{DIALECTS, from_html, from_native, write};
use weavon_ast::Pandoc;
use weavon_core::WrapOption;

fn check(doc: &Pandoc, pandoc: &str, native: &str) {
    for format in DIALECTS {
        assert_eq!(
            write(doc, format, WrapOption::WrapNone, false),
            pandoc,
            "{format}"
        );
        assert_eq!(
            write(doc, format, WrapOption::WrapNone, true),
            native,
            "{format}"
        );
    }
}

#[test]
fn trailing_break_or_space_in_strong() {
    for (inlines, pandoc, native) in [
        (
            r#"Str "x", Strong [Str "a", LineBreak], Str "y""#,
            "x**a +**\ny\n",
            "x**a** +\ny\n",
        ),
        (
            r#"Str "x", Strong [Str "a", LineBreak, Space], Str "y""#,
            "x**a +**\ny\n",
            "x**a** +\ny\n",
        ),
        (
            r#"Str "x", Strong [Str "a", Space], Str "y""#,
            "x**a** y\n",
            "x**a** y\n",
        ),
        (
            r#"Str "x", Strong [Str "a", Emph [Str "b", LineBreak]], Str "y""#,
            "x**a__b +__**\ny\n",
            "x**a__b__** +\ny\n",
        ),
    ] {
        check(&from_native(inlines), pandoc, native);
    }
}

#[test]
fn every_formatting_delimiter_moves() {
    for (html, pandoc, native) in [
        ("<p>x <i>a<br></i> y</p>", "x _a +_\ny\n", "x _a_ +\ny\n"),
        (
            "<p>x <s>a<br></s> y</p>",
            "x [line-through]#a +#\ny\n",
            "x [line-through]#a# +\ny\n",
        ),
        (
            "<p>x <u>a<br></u> y</p>",
            "x [.underline]#a +#\ny\n",
            "x [.underline]#a# +\ny\n",
        ),
        (
            "<p>x <span class=\"smallcaps\">a<br></span> y</p>",
            "x [smallcaps]#a +#\ny\n",
            "x [smallcaps]#a# +\ny\n",
        ),
    ] {
        check(&from_html(html), pandoc, native);
    }
}

/// Pandoc keeps the break inside spans, quotes and links, which only
/// renders when the closing mark is unconstrained.
#[test]
fn spans_quotes_and_links_move_the_break_in_native_mode() {
    for (html, pandoc, native) in [
        (
            "<p>x <span id=\"q\">a<br></span> y</p>",
            "x [#q]#a +\n# y\n",
            "x [#q]#a# +\ny\n",
        ),
        (
            "<p>x<span class=\"c\">a<br></span>y</p>",
            "x[.c]##a +\n##y\n",
            "x[.c]##a## +\ny\n",
        ),
        (
            "<p>x <mark>a<br></mark> y</p>",
            "x #a +\n# y\n",
            "x #a# +\ny\n",
        ),
        (
            "<p>x <q>a<br></q> y</p>",
            "x \"`a +\n`\" y\n",
            "x \"`a`\" +\ny\n",
        ),
        (
            "<p>x<a href=\"foo\">a<br></a>y</p>",
            "xlink:foo[a +\n]y\n",
            "xlink:foo[a] +\ny\n",
        ),
    ] {
        let doc = from_html(html);
        for format in ["asciidoc", "asciidoctor"] {
            assert_eq!(
                write(&doc, format, WrapOption::WrapNone, false),
                pandoc,
                "{format}"
            );
            assert_eq!(
                write(&doc, format, WrapOption::WrapNone, true),
                native,
                "{format}"
            );
        }
    }
}

/// Formatting whose only content is a hard break shows nothing, so native
/// mode writes just the break. Quotes and links keep the break inside,
/// as Pandoc does, and a span with an id keeps its anchor.
#[test]
fn a_lone_break() {
    for (html, pandoc, native) in [
        ("<p>x<b><br></b>y</p>", "x** +**\ny\n", "x +\ny\n"),
        (
            "<p>x <s><br></s> y</p>",
            "x [line-through]# +#\ny\n",
            "x  +\ny\n",
        ),
        (
            "<p>x<b><br><br></b>y</p>",
            "x** +\n +**\ny\n",
            "x** +\n** +\ny\n",
        ),
        ("<p>x<sup><br></sup>y</p>", "x^ +^\ny\n", "x +\ny\n"),
        (
            "<p>x<a href=\"u\"><br></a>y</p>",
            "xlink:u[ +\n]y\n",
            "xlink:u[ +\n]y\n",
        ),
    ] {
        check(&from_html(html), pandoc, native);
    }
    for (html, pandoc, native) in [
        (
            "<p>x <span id=\"q\"><br></span> y</p>",
            "x [#q]# +\n# y\n",
            "x [[q]] +\ny\n",
        ),
        (
            "<p>x <q><br></q> y</p>",
            "x \"` +\n`\" y\n",
            "x \"` +\n`\" y\n",
        ),
    ] {
        let doc = from_html(html);
        for format in ["asciidoc", "asciidoctor"] {
            assert_eq!(
                write(&doc, format, WrapOption::WrapNone, false),
                pandoc,
                "{format}"
            );
            assert_eq!(
                write(&doc, format, WrapOption::WrapNone, true),
                native,
                "{format}"
            );
        }
    }
}

/// Native superscript spacing is covered by `sup_sub_hard_break.rs`.
#[test]
fn superscript_and_subscript_close_first_in_pandoc_mode() {
    for (html, pandoc) in [
        ("<p>x<sup><br></sup>y</p>", "x^ +^\ny\n"),
        ("<p>x<sub>a<br></sub> y</p>", "x~a +~\ny\n"),
        ("<p>x<sup><b>a<br></b></sup>y</p>", "x^*a +*^\ny\n"),
    ] {
        let doc = from_html(html);
        for format in DIALECTS {
            assert_eq!(
                write(&doc, format, WrapOption::WrapNone, false),
                pandoc,
                "{format}"
            );
        }
    }
}

/// A line that starts with a space is literal text in Asciidoctor, so
/// native mode starts a paragraph that opens with a hard break with
/// `{empty}`. Pandoc writes ` +`, which becomes a literal block.
#[test]
fn a_break_at_the_start_of_a_paragraph() {
    for inlines in [r#"LineBreak, Str "s""#, r#"Strong [LineBreak], Str "s""#] {
        let doc = from_native(inlines);
        for format in DIALECTS {
            assert_eq!(
                write(&doc, format, WrapOption::WrapNone, true),
                "{empty} +\ns\n",
                "{format}"
            );
        }
    }
    check(
        &from_native(r#"LineBreak, Str "s""#),
        " +\ns\n",
        "{empty} +\ns\n",
    );
}
