//! Oracle-verified Pandoc 3.14 compatibility tests for `weavon-latex-reader`.
//!
//! Each expected native output, standalone document, error message, or log line
//! in this file was captured from the live Pandoc 3.14 oracle.

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use weavon_core::{
        CompatMode, Context, FormatSpec, PureHost, Reader, ReaderOptions, Sources, Verbosity,
        Writer, WriterOptions,
    };

    fn eval(
        from: &str,
        input: &str,
        standalone: bool,
        verbose: bool,
        files: &[(&str, &str)],
    ) -> (i32, String, String) {
        let Reader::Text(reader) = weavon_latex_reader::reader("latex").expect("latex reader")
        else {
            panic!("expected text reader");
        };
        let Writer::Text(writer) = weavon_native::writer("native").expect("native writer") else {
            panic!("expected text writer");
        };
        let mut host = PureHost::default();
        host.environment
            .insert("SOURCE_DATE_EPOCH".into(), "1700000000".into());
        for &(name, content) in files {
            host.files.insert(name.into(), content.as_bytes().to_vec());
        }
        let mut context = Context::new(Box::new(host)).with_compat(CompatMode::Pandoc3_14);
        let verbosity = if verbose {
            Verbosity::Info
        } else {
            Verbosity::Warning
        };
        context.state.verbosity = verbosity;
        let mut reader_opts = ReaderOptions::default();
        reader_opts.extensions = FormatSpec::parse(from).extensions().expect("extensions");
        let sources = Sources::from_text(input);
        match reader.read(&sources, &reader_opts, &mut context) {
            Ok(doc) => {
                let mut writer_opts = WriterOptions::default();
                if standalone {
                    writer_opts.template = Some(Default::default());
                }
                let mut rendered = writer
                    .write(&doc, &writer_opts, &mut context)
                    .expect("native write")
                    .into_string();
                if !standalone {
                    rendered.push('\n');
                }
                let stderr = format_logs(context.log(), verbosity);
                (0, rendered, stderr)
            }
            Err(error) => {
                let mut stderr = format_logs(context.log(), verbosity);
                let _ = writeln!(stderr, "{error}");
                (error.exit_code(), String::new(), stderr)
            }
        }
    }

    fn format_logs(messages: &[weavon_core::LogMessage], verbosity: Verbosity) -> String {
        let mut out = String::new();
        for message in messages {
            if message.level() <= verbosity {
                let _ = writeln!(out, "[{}] {}", message.level().label(), message.text());
            }
        }
        out
    }

    fn assert_ok(from: &str, input: &str, expected_native: &str) {
        let (code, stdout, stderr) = eval(from, input, false, false, &[]);
        assert_eq!(
            (code, stderr.as_str(), stdout.as_str()),
            (0, "", expected_native),
            "input: {input:?}"
        );
    }

    fn assert_err(from: &str, input: &str, expected_stderr: &str) {
        let (code, stdout, stderr) = eval(from, input, false, false, &[]);
        assert_eq!(
            (code, stdout.as_str(), stderr.as_str()),
            (64, "", expected_stderr),
            "input: {input:?}"
        );
    }

    #[test]
    fn group1_multicitation_and_citation_key_validation() {
        assert_err(
            "latex",
            "\\cites[ x\n",
            "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n",
        );
        assert_err(
            "latex",
            "\\cites(a\n",
            "Error at (line 2, column 2):\nunexpected ()\n\n ^\n",
        );
        assert_ok(
            "latex",
            "\\cites{a}[ x\n",
            "[ Para\n    [ Cite\n        [ Citation\n            { citationId = \"a\"\n            , citationPrefix = []\n            , citationSuffix = []\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cites{a}\" ]\n    , Str \"[\"\n    , Space\n    , Str \"x\"\n    ]\n]\n",
        );
        assert_ok(
            "latex",
            "\\cite{a b}\n",
            "[ Para\n    [ Cite\n        [ Citation\n            { citationId = \"a\"\n            , citationPrefix = []\n            , citationSuffix = []\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        , Citation\n            { citationId = \"b\"\n            , citationPrefix = []\n            , citationSuffix = []\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite{a b}\" ]\n    ]\n]\n",
        );
        assert_ok(
            "latex",
            "\\cite{a_b, c:d-e.f/g}\n",
            "[ Para\n    [ Cite\n        [ Citation\n            { citationId = \"a_b\"\n            , citationPrefix = []\n            , citationSuffix = []\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        , Citation\n            { citationId = \"c:d-e.f/g\"\n            , citationPrefix = []\n            , citationSuffix = []\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite{a_b, c:d-e.f/g}\" ]\n    ]\n]\n",
        );
        assert_err(
            "latex",
            "\\cite{\\foo}\n",
            "Error at (line 1, column 7):\nunexpected \\foo\n\\cite{\\foo}\n      ^\n",
        );
        assert_err(
            "latex",
            "\\cite{a{b}}\n",
            "Error at (line 1, column 8):\nunexpected {\n\\cite{a{b}}\n       ^\n",
        );
        assert_err(
            "latex",
            "\\cite{a$b}\n",
            "Error at (line 1, column 8):\nunexpected $\n\\cite{a$b}\n       ^\n",
        );
    }

    #[test]
    fn group1_required_arguments_and_unbraced_forms() {
        for input in ["\\textup\n", "\\textmd\n", "\\textnormal\n"] {
            assert_err(
                "latex",
                input,
                "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n",
            );
        }
        assert_ok(
            "latex",
            "\\textup a\n",
            "[ Para [ Span ( \"\" , [ \"upright\" ] , [] ) [ Str \"a\" ] ] ]\n",
        );
        assert_ok(
            "latex",
            "\\hypertarget{a} b\n",
            "[ Para [ Span ( \"a\" , [] , [] ) [ Str \"b\" ] ] ]\n",
        );
        assert_err(
            "latex",
            "\\hypertarget{a}\n",
            "Error at (line 2, column 2):\nunexpected ()\n\n ^\n",
        );
        assert_ok(
            "latex",
            "\\hyperref[a] b\n",
            "[ Para [ Link ( \"\" , [] , [] ) [ Str \"b\" ] ( \"#a\" , \"\" ) ] ]\n",
        );
        assert_err(
            "latex",
            "\\hyperref{a}{b}\n",
            "Error at (line 1, column 16):\nunexpected \n\n\\hyperref{a}{b}\n               ^\n",
        );
        assert_err(
            "latex",
            "\\hyperref{a}{b}{c}\n",
            "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n",
        );
        assert_err(
            "latex",
            "\\hyperlink{a}\n",
            "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n",
        );
        assert_ok(
            "latex",
            "\\textcolor{red} x\n",
            "[ Para\n    [ Span\n        ( \"\" , [] , [ ( \"style\" , \"color: red\" ) ] ) [ Str \"x\" ]\n    ]\n]\n",
        );
        assert_ok(
            "latex",
            "\\colorbox{red} x\n",
            "[ Para\n    [ Span\n        ( \"\" , [] , [ ( \"style\" , \"background-color: red\" ) ] )\n        [ Str \"x\" ]\n    ]\n]\n",
        );
        assert_err(
            "latex",
            "\\texorpdfstring{a}\n",
            "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n",
        );
        assert_err(
            "latex",
            "\\addtocounter{c} {1}\n",
            "Error at (line 1, column 17):\nunexpected  \n\\addtocounter{c} {1}\n                ^\n",
        );
        assert_err(
            "latex",
            "\\addtocounter{c}\n",
            "Error at (line 1, column 17):\nunexpected \n\n\\addtocounter{c}\n                ^\n",
        );
        assert_err(
            "latex",
            "\\parbox{1cm}\n",
            "Error at (line 2, column 2):\nunexpected ()\n\n ^\n",
        );
        assert_err(
            "latex",
            "\\newenvironment{e}\n",
            "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n",
        );
        assert_err(
            "latex",
            "\\newenvironment{e}{a}\n",
            "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n",
        );
    }

    #[test]
    fn group1_kern_si_and_inline_listings() {
        assert_ok(
            "latex+raw_tex",
            "\\kern foo\n",
            "[ Para [ RawInline (Format \"latex\") \"\\\\kern \" , Str \"foo\" ]\n]\n",
        );
        assert_ok(
            "latex+raw_tex",
            "\\kern 1em x\n",
            "[ Para\n    [ RawInline (Format \"latex\") \"\\\\kern 1em\"\n    , Space\n    , Str \"x\"\n    ]\n]\n",
        );
        assert_ok(
            "latex",
            "\\si\\metre\\per\\second\n",
            "[ Para [ Str \"m\\160s\" , Superscript [ Str \"\\8722\\&1\" ] ] ]\n",
        );
        assert_err(
            "latex",
            "\\si\n",
            "Error at (line 2, column 2):\nunexpected ()\n\n ^\n",
        );
        assert_err(
            "latex",
            "\\lstinline\n",
            "Error at (line 1, column 11):\nunexpected \n\n\\lstinline\n          ^\n",
        );
        assert_ok(
            "latex",
            "\\lstinline[language=C]\n|a|\n",
            "[ Para [ Code ( \"\" , [ \"objectivec\" ] , [] ) \"a\" ] ]\n",
        );
        assert_err(
            "latex",
            "\\lstinline[language=C]\n\n|a|\n",
            "Error at (line 3, column 1):\nunexpected ()\n|a|\n^\n",
        );
        assert_err(
            "latex",
            "\\mintinline\n",
            "Error at (line 2, column 2):\nunexpected ()\n\n ^\n",
        );
        assert_err(
            "latex",
            "\\mintinline\n{py}|a|\n",
            "Error at (line 2, column 1):\nunexpected {\n{py}|a|\n^\n",
        );
        assert_ok(
            "latex",
            "\\mintinline[x]\n{py}|a|\n",
            "[ Para [ Code ( \"\" , [ \"py\" ] , [] ) \"a\" ] ]\n",
        );
        assert_err(
            "latex",
            "\\mintinline{py} |a|\n",
            "Error at (line 1, column 16):\nunexpected  \n\\mintinline{py} |a|\n               ^\n",
        );
    }
}
