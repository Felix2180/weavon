use super::*;

#[test]
fn wrap_none_0_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_0_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_0_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_0_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> b </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_1_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_1_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_1_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a  </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_1_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>  b  </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_2_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_2_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_2_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_2_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> b </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_3_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_3_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_3_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a  </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_3_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>  b  </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_4_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_4_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_4_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a  </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_4_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>  b  </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_5_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_5_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_5_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a  </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_5_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>  b  </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_6_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a<br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_6_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p><br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_6_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}]}]}"###;
    let expected = "<p>a<br />\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_6_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "LineBreak"}, {"t": "Str", "c": "b"}, {"t": "LineBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em><br />\nb<br />\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_7_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a<br />\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_7_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "LineBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p><br />\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_7_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a<br />\n </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_7_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "LineBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "LineBreak"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em><br />\n b<br />\n </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_8_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a <br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_8_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> <br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_8_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "LineBreak"}]}]}"###;
    let expected = "<p>a <br />\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_8_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "LineBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> <br />\nb <br />\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_9_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a<br />\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_9_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "LineBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p><br />\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_9_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a<br />\n </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_9_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "LineBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "LineBreak"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em><br />\n b<br />\n </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_10_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a <br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_10_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> <br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_10_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "LineBreak"}]}]}"###;
    let expected = "<p>a <br />\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_10_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}, {"t": "LineBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> <br />\nb <br />\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_11_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "  "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_11_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "  "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_11_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "  "}]}]}"###;
    let expected = "<p>a  </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_11_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Str", "c": "  "}, {"t": "Str", "c": "b"}, {"t": "Str", "c": "  "}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>  b  </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_12_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": " "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_12_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": " "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_12_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": " "}]}]}"###;
    let expected = "<p>a </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_12_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Str", "c": " "}, {"t": "Str", "c": "b"}, {"t": "Str", "c": " "}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> b </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_13_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "\u200b"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a\u{200b} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_13_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "\u200b"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>\u{200b} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_13_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "\u200b"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a\u{200b} </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_13_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Str", "c": "\u200b"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Str", "c": "\u200b"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>\u{200b} b\u{200b} </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_14_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a \u{a0} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_14_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> \u{a0} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_14_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a \u{a0} </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_none_14_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapNone;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> \u{a0} b \u{a0} </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_0_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_0_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_0_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_0_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> b </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_1_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_1_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_1_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a  </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_1_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>  b  </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_2_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_2_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_2_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_2_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>\nb\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_3_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a \nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_3_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> \nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_3_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a \n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_3_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> \nb \n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_4_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_4_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_4_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a\n </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_4_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>\n b\n </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_5_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a\n\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_5_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>\n\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_5_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a\n\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_5_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>\n\nb\n\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_6_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a<br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_6_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p><br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_6_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}]}]}"###;
    let expected = "<p>a<br />\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_6_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "LineBreak"}, {"t": "Str", "c": "b"}, {"t": "LineBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em><br />\nb<br />\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_7_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a<br />\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_7_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "LineBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p><br />\n b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_7_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a<br />\n </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_7_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "LineBreak"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "LineBreak"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em><br />\n b<br />\n </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_8_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a <br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_8_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> <br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_8_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "LineBreak"}]}]}"###;
    let expected = "<p>a <br />\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_8_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "LineBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> <br />\nb <br />\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_9_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a<br />\n\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_9_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "LineBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p><br />\n\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_9_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "LineBreak"}, {"t": "SoftBreak"}]}]}"###;
    let expected = "<p>a<br />\n\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_9_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "LineBreak"}, {"t": "SoftBreak"}, {"t": "Str", "c": "b"}, {"t": "LineBreak"}, {"t": "SoftBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em><br />\n\nb<br />\n\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_10_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a\n<br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_10_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "SoftBreak"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>\n<br />\nb</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_10_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "SoftBreak"}, {"t": "LineBreak"}]}]}"###;
    let expected = "<p>a\n<br />\n</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_10_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "SoftBreak"}, {"t": "LineBreak"}, {"t": "Str", "c": "b"}, {"t": "SoftBreak"}, {"t": "LineBreak"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>\n<br />\nb\n<br />\n</em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_11_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "  "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_11_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "  "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>  b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_11_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "  "}]}]}"###;
    let expected = "<p>a  </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_11_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Str", "c": "  "}, {"t": "Str", "c": "b"}, {"t": "Str", "c": "  "}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>  b  </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_12_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": " "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_12_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": " "}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_12_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": " "}]}]}"###;
    let expected = "<p>a </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_12_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Str", "c": " "}, {"t": "Str", "c": "b"}, {"t": "Str", "c": " "}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> b </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_13_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "\u200b"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a\u{200b} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_13_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "\u200b"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>\u{200b} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_13_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Str", "c": "\u200b"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a\u{200b} </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_13_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Str", "c": "\u200b"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Str", "c": "\u200b"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em>\u{200b} b\u{200b} </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_14_middle() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p>a \u{a0} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_14_start() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}, {"t": "Str", "c": "b"}]}]}"###;
    let expected = "<p> \u{a0} b</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_14_end() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}]}]}"###;
    let expected = "<p>a \u{a0} </p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}

#[test]
fn wrap_preserve_14_in_emph() {
    let mut options = WriterOptions::default();
    options.wrap_text = WrapOption::WrapPreserve;
    let doc = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Emph", "c": [{"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}, {"t": "Str", "c": "b"}, {"t": "Space"}, {"t": "Str", "c": "\u00a0"}, {"t": "Space"}]}, {"t": "Str", "c": "c"}]}]}"###;
    let expected = "<p>a<em> \u{a0} b \u{a0} </em>c</p>\n";
    let warnings: &[&str] = &[];
    check(doc, &options, Version::Html5, expected, warnings);
}
