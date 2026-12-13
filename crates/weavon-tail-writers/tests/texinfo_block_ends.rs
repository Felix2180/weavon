//! Checks the blank lines that the Texinfo writer writes around code blocks in items, quotes, divs and notes, as Pandoc does.

use weavon_core::{Context, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(format: &str, blocks: &str) -> TestResult<String> {
    let json = format!(r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":{blocks}}}"#);
    let doc = weavon_ast::json::from_json(&json)?;
    let writer = weavon_tail_writers::writer(format).ok_or("Missing writer.")?;
    let output = writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?;
    let mut text = String::from_utf8(output.into_bytes())?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

#[test]
fn texinfo_writer_spaces_code_blocks_in_containers_like_pandoc() -> TestResult {
    let cases = [
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\n\n@verbatim\nx\n@end verbatim\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Para","c":[{"t":"Str","c":"a"}]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\na\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\na\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x"]},{"t":"Para","c":[{"t":"Str","c":"a"}]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\n\n@verbatim\nx\n@end verbatim\n\na\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\na\n\n@verbatim\nx\n@end verbatim\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\na\n@item\n\n@verbatim\nx\n@end verbatim\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"BlockQuote","c":[{"t":"Para","c":[{"t":"Str","c":"a"}]}]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\n@quotation\na\n@end quotation\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"RawBlock","c":["texinfo","x"]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\nx\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\n\n@verbatim\nx\n@end verbatim\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"HorizontalRule"}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\n@iftex\n@bigskip@hrule@bigskip\n@end iftex\n@ifnottex\n------------------------------------------------------------------------\n@end ifnottex\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"OrderedList","c":[[1,{"t":"Decimal"},{"t":"Period"}],[[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]]}]"#,
            "@node Top\n@top Top\n\n@enumerate \n@item\n\n@verbatim\nx\n@end verbatim\n\n@end enumerate\n",
        ),
        (
            "texinfo",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]]]}]"#,
            "@node Top\n@top Top\n\n@table @asis\n@item t\n\n@verbatim\nx\n@end verbatim\n\n@end table\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"x"]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n\n@verbatim\nx\n@end verbatim\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"Para","c":[{"t":"Str","c":"a"}]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\na\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\na\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"x"]},{"t":"Para","c":[{"t":"Str","c":"a"}]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n\n@verbatim\nx\n@end verbatim\n\na\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"x"]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\na\n\n@verbatim\nx\n@end verbatim\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"BlockQuote","c":[{"t":"Para","c":[{"t":"Str","c":"a"}]}]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@quotation\na\n@end quotation\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"RawBlock","c":["texinfo","x"]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\nx\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n\n@verbatim\nx\n@end verbatim\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"HorizontalRule"}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@iftex\n@bigskip@hrule@bigskip\n@end iftex\n@ifnottex\n------------------------------------------------------------------------\n@end ifnottex\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@itemize\n@item\na\n@end itemize\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "@node Top\n@top Top\n\n@verbatim\nx\n@end verbatim\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "@node Top\n@top Top\n\na\n\n@verbatim\nx\n@end verbatim\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Div","c":[["",[],[]],[{"t":"Para","c":[{"t":"Str","c":"a"}]}]]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\na\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Div","c":[["",[],[]],[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\na\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"Div","c":[["",[],[]],[{"t":"Para","c":[{"t":"Str","c":"a"}]}]]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\na\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Div","c":[["",[],[]],[{"t":"Para","c":[{"t":"Str","c":"a"}]}]]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "@node Top\n@top Top\n\na\nb\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "@node Top\n@top Top\n\n@verbatim\nx\n@end verbatim\n\nb\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Div","c":[["",[],[]],[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]}]]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\na\n@end itemize\n\nb\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Div","c":[["",[],[]],[{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "@node Top\n@top Top\n\n@verbatim\nx\n@end verbatim\n\nb\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]},{"t":"Para","c":[{"t":"Str","c":"a"}]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\n\n@verbatim\nx\n@end verbatim\n\na\n\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]]]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@table @asis\n@item t\n\nd\n@end table\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"Table","c":[["",[],[]],[null,[]],[[{"t":"AlignDefault"},{"t":"ColWidthDefault"}]],[["",[],[]],[]],[[["",[],[]],0,[],[[["",[],[]],[[["",[],[]],{"t":"AlignDefault"},1,1,[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]]]]]],[["",[],[]],[]]]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@multitable {c} \n@item \nc\n@end multitable\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"OrderedList","c":[[1,{"t":"Decimal"},{"t":"Period"}],[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@enumerate \n@item\na\n@end enumerate\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"x"]},{"t":"CodeBlock","c":[["",[],[]],"y"]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n\n@verbatim\nx\n@end verbatim\n\n@verbatim\ny\n@end verbatim\n\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"x"]}]}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n@quotation\n\n@verbatim\nx\n@end verbatim\n\n@end quotation\n@end quotation\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"x"]}]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "@node Top\n@top Top\n\n@quotation\n\n@verbatim\nx\n@end verbatim\n\n@end quotation\nb\n",
        ),
        (
            "texinfo",
            r#"[{"t":"BulletList","c":[[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"x"]}]}]]}]"#,
            "@node Top\n@top Top\n\n@itemize\n@item\n@quotation\n\n@verbatim\nx\n@end verbatim\n\n@end quotation\n@end itemize\n",
        ),
        (
            "texinfo",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x"]},{"t":"CodeBlock","c":[["",[],[]],"y"]}]"#,
            "@node Top\n@top Top\n\n@verbatim\nx\n@end verbatim\n\n@verbatim\ny\n@end verbatim\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"x"]}]"#,
            "@node Top\n@top Top\n\na\n\n@verbatim\nx\n@end verbatim\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Header","c":[1,["h",[],[]],[{"t":"Str","c":"H"}]]},{"t":"CodeBlock","c":[["",[],[]],"x"]}]"#,
            "@node Top\n@top Top\n\n@menu\n* H::\n@end menu\n\n@node H\n@chapter H\n\n@verbatim\nx\n@end verbatim\n",
        ),
        (
            "texinfo",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"},{"t":"Note","c":[{"t":"CodeBlock","c":[["",[],[]],"x"]}]}]}]"#,
            "@node Top\n@top Top\n\na@footnote{\n\n@verbatim\nx\n@end verbatim\n\n}\n",
        ),
    ];
    for (format, blocks, expected) in cases {
        assert_eq!(write(format, blocks)?, expected, "{format} {blocks}");
    }
    Ok(())
}
