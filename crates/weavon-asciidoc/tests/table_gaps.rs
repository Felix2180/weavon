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
