//! Checks how the Haddock writer ends code blocks and spaces lists and rules, as Pandoc does.

use weavon_core::{Context, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(format: &str, blocks: &str) -> TestResult<String> {
    let json = format!(r#"{{"pandoc-api-version":[1,23,1,2],"meta":{{}},"blocks":{blocks}}}"#);
    let doc = weavon_ast::json::from_json(&json)?;
    let writer = weavon_light::writer(format).ok_or("Missing writer.")?;
    let output = writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?;
    let mut text = String::from_utf8(output.into_bytes())?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

#[test]
fn haddock_writer_spaces_code_blocks_and_lists_like_pandoc() -> TestResult {
    let cases = [
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],""]}]"#,
            "\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n"]}]"#,
            "\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]"#,
            ">\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n\n\n"]}]"#,
            ">\n>\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x\n\n"]}]"#,
            "> x\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x\n\n\n"]}]"#,
            "> x\n>\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\nx"]}]"#,
            ">\n> x\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"a\n\nb"]}]"#,
            "> a\n>\n> b\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]]," \n"]}]"#,
            ">  \n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x\n \n"]}]"#,
            "> x\n>  \n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n\nx"]}]"#,
            ">\n>\n> x\n",
        ),
        (
            "haddock",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"\n"]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],""]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]]}]"#,
            "-   \n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "-   x\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x\n\n"]}]]}]"#,
            "-   x\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x\n\n\n"]}]]}]"#,
            "-   x\n    >\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\nx"]}]]}]"#,
            "-   \n    > x\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"a\n\nb"]}]]}]"#,
            "-   a\n    >\n    > b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n\n"]}]]}]"#,
            "-   \n    >\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n\nx"]}]]}]"#,
            "-   \n    >\n    >\n    > x\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x\r\n"]}]"#,
            "> x\r\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"a\r\nb"]}]"#,
            "> a\r\n> b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]}]"#,
            ">\n",
        ),
        (
            "haddock",
            r#"[{"t":"Div","c":[["",[],[]],[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]]}]"#,
            ">\n",
        ),
        (
            "haddock",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"\n\n"]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\n>\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n"]}]"#,
            "\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]"#,
            ">\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n\n\n"]}]"#,
            ">\n>\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x\n\n\n"]}]"#,
            "> x\n>\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x"]}]"#,
            "> x\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x\n"]}]"#,
            "> x\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\nx"]}]"#,
            ">\n> x\n",
        ),
        (
            "haddock",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"\n\n"]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\n>\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"x\n\n"]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\n> x\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]},{"t":"CodeBlock","c":[["",[],[]],"y"]}]"#,
            ">\n> y\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]]}]"#,
            "-   \n",
        ),
        (
            "haddock",
            r#"[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]}]"#,
            ">\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x\n\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   x\n    >\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n    >\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\nx"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n    > x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]},{"t":"Plain","c":[{"t":"Str","c":"c"}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n    c\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    >\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"x\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    > x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]},{"t":"Plain","c":[{"t":"Str","c":"b"}]}]"#,
            ">\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"\n"]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "b\n",
        ),
        (
            "haddock",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"\n"]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"BlockQuote","c":[{"t":"CodeBlock","c":[["",[],[]],"\n\n"]}]},{"t":"Para","c":[{"t":"Str","c":"b"}]}]"#,
            ">\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"Plain","c":[{"t":"Str","c":"c"}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    c\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    -   c\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Div","c":[["",[],[]],[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}],[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "-   a\n\n-   x\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}],[{"t":"CodeBlock","c":[["",[],[]],"x"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n\n-   x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"HorizontalRule"}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n    ________________________________________________________________________\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"x"]}]]}]"#,
            "-   a\n    > x\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"Para","c":[{"t":"Str","c":"c"}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    c\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Para","c":[{"t":"Str","c":"a"}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"OrderedList","c":[[1,{"t":"Decimal"},{"t":"Period"}],[[{"t":"CodeBlock","c":[["",[],[]],"x"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]]}]"#,
            "1.  x\n\n2.  b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"BlockQuote","c":[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"RawBlock","c":["haddock","r"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   r\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"CodeBlock","c":[["",[],[]],"x"]},{"t":"Plain","c":[{"t":"Str","c":"b"}]}]"#,
            "> x\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"x"]}]"#,
            "a\n> x\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]]]}]"#,
            "[t]\n    > x\n\n[u]\n    d\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"b"}]}],[{"t":"Para","c":[{"t":"Str","c":"a"}]}]]}]"#,
            "-   b\n\n-   a\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"b"}]}],[{"t":"Para","c":[{"t":"Str","c":"a"}]}],[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]}]"#,
            "-   b\n\n-   a\n\n-   c\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]},{"t":"Plain","c":[{"t":"Str","c":"d"}]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   a\n    -   c\n\n    d\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"BulletList","c":[[{"t":"Para","c":[{"t":"Str","c":"c"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   a\n    -   c\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}],[{"t":"Para","c":[{"t":"Str","c":"e"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   a\n    -   c\n\n    -   e\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Header","c":[1,["",[],[]],[{"t":"Str","c":"h"}]]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   = h\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"LineBlock","c":[[{"t":"Str","c":"l"}]]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   l\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]]]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   [t]\n        d\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Para","c":[{"t":"Str","c":"d"}]}]]]]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   [t]\n        d\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Div","c":[["",[],[]],[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]},{"t":"Plain","c":[{"t":"Str","c":"c"}]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   a\n\n    c\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Div","c":[["",[],[]],[]]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   \n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"BlockQuote","c":[{"t":"Para","c":[{"t":"Str","c":"a"}]}]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   a\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x"]},{"t":"Para","c":[{"t":"Str","c":"c"}]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   x\n\n    c\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"RawBlock","c":["html","r"]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   \n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"Plain","c":[{"t":"Str","c":"c"}]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   a\n\n    c\n\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"CodeBlock","c":[["",[],[]],"\n\n\n"]}],[{"t":"Plain","c":[{"t":"Str","c":"z"}]}]]}]"#,
            "-   a\n    >\n    >\n-   z\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]},{"t":"Para","c":[{"t":"Str","c":"p"}]}]"#,
            "-   a\n\np\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]},{"t":"Para","c":[{"t":"Str","c":"p"}]}]"#,
            "-   x\n\np\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"CodeBlock","c":[["",[],[]],"\n\n\n"]}]]},{"t":"Para","c":[{"t":"Str","c":"p"}]}]"#,
            "-   \n    >\np\n",
        ),
        (
            "haddock",
            r#"[{"t":"Div","c":[["",[],[]],[{"t":"Plain","c":[{"t":"Str","c":"a"}]}]]},{"t":"Plain","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"Div","c":[["",[],[]],[]]},{"t":"Plain","c":[{"t":"Str","c":"b"}]}]"#,
            "b\n",
        ),
        (
            "haddock",
            r#"[{"t":"OrderedList","c":[[9,{"t":"Decimal"},{"t":"Period"}],[[{"t":"CodeBlock","c":[["",[],[]],"x"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]]}]"#,
            "9.  x\n\n10. b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}],[]]}]"#,
            "-   a\n-   \n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}],[],[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]}]"#,
            "-   a\n-   \n\n-   c\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"RawBlock","c":["haddock","r"]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    r\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"RawBlock","c":["haddock","r"]},{"t":"Plain","c":[{"t":"Str","c":"c"}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    r\n    c\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   -   c\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]},{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    -   c\n\n    -   d\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"OrderedList","c":[[1,{"t":"Decimal"},{"t":"Period"}],[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}],[{"t":"Para","c":[{"t":"Str","c":"x"}]}]]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    1.  c\n\n    2.  x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    [t]\n        d\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"Div","c":[["",[],[]],[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n    c\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"CodeBlock","c":[["",[],[]],"x"]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]]]}]"#,
            "[t]\n    > x\n\n[u]\n    d\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"e"}]}]]]]}]"#,
            "[t]\n    d\n[u]\n    e\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]},{"t":"Para","c":[{"t":"Str","c":"e"}]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"f"}]}]]]]}]"#,
            "[t]\n    d\n    e\n[u]\n    f\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Para","c":[{"t":"Str","c":"d"}]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"f"}]}]]]]}]"#,
            "[t]\n    d\n\n[u]\n    f\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}],[{"t":"Plain","c":[{"t":"Str","c":"e"}]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"f"}]}]]]]}]"#,
            "[t]\n    d\n    e\n[u]\n    f\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"CodeBlock","c":[["",[],[]],"x"]}],[{"t":"Plain","c":[{"t":"Str","c":"e"}]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"f"}]}]]]]}]"#,
            "[t]\n    > x\n\n    e\n\n[u]\n    f\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"CodeBlock","c":[["",[],[]],"\n\n\n"]}]]],[[{"t":"Str","c":"u"}],[[{"t":"Plain","c":[{"t":"Str","c":"f"}]}]]]]}]"#,
            "[t]\n    >\n    >\n[u]\n    f\n",
        ),
        (
            "haddock",
            r#"[{"t":"RawBlock","c":["haddock","r"]},{"t":"Plain","c":[{"t":"Str","c":"b"}]}]"#,
            "r\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"RawBlock","c":["haddock","r"]}]"#,
            "a\nr\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"OrderedList","c":[[1,{"t":"Decimal"},{"t":"Period"}],[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   1.  c\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"Plain","c":[{"t":"Str","c":"d"}]}]]]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   [t]\n        d\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]},{"t":"Para","c":[{"t":"Str","c":"x"}]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   -   c\n\n    x\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]}],[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"c"}]}]]}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n-   -   c\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"HorizontalRule"}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   \n\n    ________________________________________________________________________\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"BulletList","c":[[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"HorizontalRule"}],[{"t":"Plain","c":[{"t":"Str","c":"b"}]}]]}]"#,
            "-   a\n\n    ________________________________________________________________________\n\n-   b\n",
        ),
        (
            "haddock",
            r#"[{"t":"Plain","c":[{"t":"Str","c":"a"}]},{"t":"HorizontalRule"},{"t":"Plain","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\n________________________________________________________________________\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"Para","c":[{"t":"Str","c":"a"}]},{"t":"HorizontalRule"},{"t":"Plain","c":[{"t":"Str","c":"b"}]}]"#,
            "a\n\n________________________________________________________________________\n\nb\n",
        ),
        (
            "haddock",
            r#"[{"t":"HorizontalRule"}]"#,
            "________________________________________________________________________\n",
        ),
        (
            "haddock",
            r#"[{"t":"DefinitionList","c":[[[{"t":"Str","c":"t"}],[[{"t":"HorizontalRule"}]]]]}]"#,
            "[t]\n\n    ________________________________________________________________________\n",
        ),
    ];
    for (format, blocks, expected) in cases {
        assert_eq!(write(format, blocks)?, expected, "{format} {blocks}");
    }
    Ok(())
}
