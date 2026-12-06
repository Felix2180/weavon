//! Oracle matrix test for Haskell `show` string escaping (`tools/show_matrix.py`).

use weavon_ast::json::show_string;

#[test]
fn show_string_gives_the_text_of_the_oracle_for_each_string_of_the_matrix() {
    let table = include_str!("show_matrix.tsv");
    let mut count = 0;
    for line in table.lines() {
        let (hex, expected) = line.split_once('\t').expect("tab-separated row");
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex byte"))
            .collect();
        let text = String::from_utf8(bytes).expect("utf-8 bytes");
        assert_eq!(show_string(&text), expected, "{text:?}");
        count += 1;
    }
    assert_eq!(count, 2600);
}
