//! Regression tests for AsciiDoc table writer parity with Pandoc 3.14.

#![allow(clippy::unwrap_used)]

mod support;

use support::check;
use weavon_ast::Pandoc;
use weavon_core::WrapOption;

fn from_native_blocks(blocks: &str) -> Pandoc {
    let block = weavon_native::read_block(blocks, 64).unwrap();
    Pandoc {
        blocks: vec![block],
        ..Pandoc::default()
    }
}

#[test]
fn short_rows_do_not_pad_trailing_empty_cells() {
    let table = r#"Table ("",[],[]) (Caption Nothing []) [(AlignLeft, ColWidthDefault), (AlignCenter, ColWidthDefault), (AlignRight, ColWidthDefault)] (TableHead ("",[],[]) [Row ("",[],[]) [Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "H1"]]]]) [TableBody ("",[],[]) (RowHeadColumns 0) [] [Row ("",[],[]) [Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "a"]], Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "b"]], Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "c"]]], Row ("",[],[]) [Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "d"]]], Row ("",[],[]) []]] (TableFoot ("",[],[]) [Row ("",[],[]) [Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "F1"]], Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "F2"]]]])"#;
    check(
        &from_native_blocks(table),
        WrapOption::WrapNone,
        "[cols=\"<,^,>\",options=\"header,footer\",]\n|===\n|H1\n|a |b |c\n|d\n| | |\n|F1 |F2\n|===\n",
    );
}

#[test]
fn table_cells_wrap_under_wrap_auto() {
    let table = r#"Table ("",[],[]) (Caption Nothing []) [(AlignLeft, ColWidthDefault), (AlignCenter, ColWidthDefault)] (TableHead ("",[],[]) []) [TableBody ("",[],[]) (RowHeadColumns 0) [] [Row ("",[],[]) [Cell ("",[],[]) AlignLeft (RowSpan 1) (ColSpan 1) [Plain [Str "This",Space,Str "is",Space,Str "a",Space,Str "fairly",Space,Str "long",Space,Str "table",Space,Str "cell",Space,Str "that",Space,Str "might",Space,Str "wrap."]], Cell ("",[],[]) AlignCenter (RowSpan 1) (ColSpan 1) [Plain [Str "Another",Space,Str "long",Space,Str "centered",Space,Str "cell",Space,Str "with",Space,Str "many",Space,Str "words."]]]]] (TableFoot ("",[],[]) [])"#;
    check(
        &from_native_blocks(table),
        WrapOption::WrapAuto,
        "[cols=\"<,^\",]\n|===\n<|This is a fairly\nlong table cell that\nmight wrap.\n^|Another long\ncentered cell with\nmany words.\n|===\n",
    );
    let wrapped_rows = support::from_html(
        "<table><tr><td><b>Head1</b><br></td><td><b>Head2</b><br></td></tr>\
         <tr><td>a<br></td><td>b</td></tr></table>",
    );
    check(
        &wrapped_rows,
        WrapOption::WrapAuto,
        "[width=\"100%\",cols=\"50%,50%\",]\n|===\n|*Head1* +\n|*Head2* +\n\n|a + |b\n|===\n",
    );
}

#[test]
fn table_starting_a_list_item_uses_blank_and_continuation() {
    let bullet =
        support::from_html("<ul><li><table><tr><td align=\"right\">L</td></tr></table></li></ul>");
    check(
        &bullet,
        WrapOption::WrapNone,
        "* {blank}\n+\n[cols=\">\",]\n|===\n>|L\n|===\n",
    );
    let ordered =
        support::from_html("<ol><li><table><tr><td>L</td></tr></table><p>after</p></li></ol>");
    check(
        &ordered,
        WrapOption::WrapNone,
        ". {blank}\n+\n[cols=\"\",]\n|===\n|L\n|===\n+\nafter\n",
    );
}

#[test]
fn non_image_figure_does_not_emit_caption_or_anchor() {
    let table_fig = support::from_html(
        "<figure id=\"f1\"><table><tr><td align=\"left\">X</td>\
         <td align=\"center\">Y</td></tr></table><figcaption>Cap</figcaption></figure>",
    );
    check(
        &table_fig,
        WrapOption::WrapNone,
        "[cols=\"<,^\",]\n|===\n<|X ^|Y\n|===\n",
    );
    let img_fig = support::from_html(
        "<figure id=\"f1\"><img src=\"a.png\" alt=\"alt\"><figcaption>Cap</figcaption></figure>",
    );
    check(
        &img_fig,
        WrapOption::WrapNone,
        ".Cap\n[#f1]\nimage::a.png[alt]\n",
    );
}

#[test]
fn row_spans_exceeding_row_count_are_not_clamped() {
    let huge = r#"Table ("",[],[]) (Caption Nothing []) [(AlignCenter, ColWidthDefault), (AlignRight, ColWidthDefault)] (TableHead ("",[],[]) []) [TableBody ("",[],[]) (RowHeadColumns 0) [] [Row ("",[],[]) [Cell ("",[],[]) AlignCenter (RowSpan 99999) (ColSpan 99999) [Plain [Str "huge"]]]]] (TableFoot ("",[],[]) [])"#;
    check(
        &from_native_blocks(huge),
        WrapOption::WrapNone,
        "[cols=\"^,>\",]\n|===\n99999.99999+^|huge\n|===\n",
    );
    let head_split = r#"Table ("",[],[]) (Caption Nothing []) [(AlignDefault, ColWidthDefault), (AlignDefault, ColWidthDefault), (AlignDefault, ColWidthDefault), (AlignDefault, ColWidthDefault)] (TableHead ("",[],[]) [Row ("",[],[]) [Cell ("",[],[]) AlignDefault (RowSpan 3) (ColSpan 1) [Plain [Str "H1"]], Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "H2"]], Cell ("",[],[]) AlignDefault (RowSpan 2) (ColSpan 1) [Plain [Str "H3"]], Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "H4"]]], Row ("",[],[]) [Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "R2C1"]]], Row ("",[],[]) [Cell ("",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str "R3C1"]]]]) [TableBody ("",[],[]) (RowHeadColumns 0) [] []] (TableFoot ("",[],[]) [])"#;
    check(
        &from_native_blocks(head_split),
        WrapOption::WrapNone,
        "[cols=\",,,\",options=\"header\",]\n|===\n|H1 |H2 |H3 |H4\n.2+| |R2C1 |\n|R3C1\n|===\n",
    );
}
