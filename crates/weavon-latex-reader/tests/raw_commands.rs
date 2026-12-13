//! Tests that compare the LaTeX reader with the Pandoc oracle: the unknown
//! commands and group words that it skips or keeps as raw TeX, and the text
//! of arguments and options.

mod support;

use support::eval;

/// Pandoc reads an unknown command with its star, overlays, options,
/// dimension and groups, and reports each command that it skips. A failed
/// try to read raw blocks or a group keeps its messages, so some messages
/// come two times. Each row holds the reader, the input, and the exit code,
/// the native output and the log of the Pandoc oracle with `--verbose`. Without
/// `--verbose`, the exit code and the output stay the same.
#[test]
fn raw_commands_and_group_words_match_pandoc() {
    #[rustfmt::skip]
    let rows = [
        ("latex", "\\newif\\iffoo A\\footrue   B\n", (0, "[ Para [ Str \"AB\" ] ]\n", "")),
        ("latex", "\\newif\\iffoo\\begingroup\\footrue\\endgroup\\iffoo a\\else b\\fi\n", (0, "[ Para [ Str \"b\" ] ]\n", "[INFO] Skipped '\\begingroup' at line 1 column 24\n[INFO] Skipped '\\def\\iffalse{\\iftrue}' at line 1 column 32\n[INFO] Skipped '\\endgroup' at line 1 column 41\n")),
        ("latex", "\\newif\\iffoo\\footrue\\begingroup\\foofalse\\endgroup\\iffoo a\\else b\\fi\n", (0, "[ Para [ Str \"a\" ] ]\n", "[INFO] Skipped '\\begingroup' at line 1 column 32\n[INFO] Skipped '\\def\\iftrue{\\iffalse}' at line 1 column 41\n[INFO] Skipped '\\endgroup' at line 1 column 50\n")),
        ("latex", "\\newif\\iffoo\\begingroup\\global\\footrue\\endgroup\\iffoo a\\else b\\fi\n", (0, "[ Para [ Str \"a\" ] ]\n", "[INFO] Skipped '\\begingroup' at line 1 column 24\n[INFO] Skipped '\\global' at line 1 column 31\n[INFO] Skipped '\\def\\iffalse{\\iftrue}' at line 1 column 39\n[INFO] Skipped '\\endgroup' at line 1 column 48\n")),
        ("latex", "\\newif\\iffoo\\begingroup\\footrue x\\endgroup\\iffoo a\\else b\\fi\n", (0, "[ Para [ Span ( \"\" , [] , [] ) [ Str \"x\" ] , Str \"b\" ] ]\n", "[INFO] Skipped '\\begingroup' at line 1 column 24\n[INFO] Skipped '\\def\\iffalse{\\iftrue}' at line 1 column 33\n")),
        ("latex+raw_tex", "\\newif\\iffoo\\bgroup\\footrue\\egroup\n\\iffoo a\\else b\\fi\n", (0, "[ RawBlock (Format \"latex\") \"\\\\bgroup\"\n, RawBlock (Format \"latex\") \"\\\\def\\\\iffalse{\\\\iftrue}\"\n, RawBlock (Format \"latex\") \"\\\\egroup\"\n, Para [ Str \"b\" ]\n]\n", "")),
        ("latex", "\\documentclass{article}\n\\newenvironment{boxed}{}{}\n\\begin{document}\nFirst paragraph.\n\n\\begin{boxed}\nBoxed words.\n\\end{boxed}\n\nLast paragraph.\n\\end{document}\n", (0, "[ Para [ Str \"First\" , Space , Str \"paragraph.\" ]\n, Para [ Str \"Boxed\" , Space , Str \"words.\" ]\n, Para [ Str \"Last\" , Space , Str \"paragraph.\" ]\n]\n", "[INFO] Skipped '\\bgroup ' at line 6 column 14\n[INFO] Skipped '\\egroup ' at line 8 column 12\n")),
        ("latex", "\\only<1>{o}\n", (0, "[]\n", "[INFO] Skipped '\\only<1>{o}' at line 1 column 12\n")),
        ("latex+raw_tex", "\\only<1>{o}\n", (0, "[ RawBlock (Format \"latex\") \"\\\\only<1>{o}\" ]\n", "")),
        ("latex", "\\foo b\n", (0, "[ Para [ Str \"b\" ] ]\n", "[INFO] Skipped '\\foo ' at line 1 column 6\n[INFO] Skipped '\\foo ' at line 1 column 6\n")),
        ("latex", "\\foo\\baz b\n", (0, "[ Para [ Str \"b\" ] ]\n", "[INFO] Skipped '\\foo' at line 1 column 5\n[INFO] Skipped '\\baz ' at line 1 column 10\n[INFO] Skipped '\\foo' at line 1 column 5\n[INFO] Skipped '\\baz ' at line 1 column 10\n")),
        ("latex+raw_tex", "\\foo\\baz\n", (0, "[ RawBlock (Format \"latex\") \"\\\\foo\"\n, RawBlock (Format \"latex\") \"\\\\baz\"\n]\n", "")),
        ("latex+raw_tex", "\\foo{x} \n", (0, "[ RawBlock (Format \"latex\") \"\\\\foo{x}\" ]\n", "")),
        ("latex+raw_tex", "\\foo\\section{A}\n", (0, "[ RawBlock (Format \"latex\") \"\\\\foo\"\n, Header 1 ( \"a\" , [] , [] ) [ Str \"A\" ]\n]\n", "")),
        ("latex", "\\foo[x] {o}\n", (0, "[]\n", "[INFO] Skipped '\\foo[x] {o}' at line 1 column 12\n")),
        ("latex", "\\foo* {o}\n", (0, "[]\n", "[INFO] Skipped '\\foo*{o}' at line 1 column 10\n")),
        ("latex", "\\only*<1>{o}\n", (0, "[]\n", "[INFO] Skipped '\\only*<1>{o}' at line 1 column 13\n")),
        ("latex", "\\only[x]<1>{o}\n", (0, "[]\n", "[INFO] Skipped '\\only[x]<1>{o}' at line 1 column 15\n")),
        ("latex+raw_tex", "\\bgroup\n\nb\n\n\\egroup\n", (0, "[ RawBlock (Format \"latex\") \"\\\\bgroup\"\n, Para [ Str \"b\" ]\n, RawBlock (Format \"latex\") \"\\\\egroup\"\n]\n", "")),
        ("latex", "\\bgroup b\n", (0, "[ Para [ Str \"b\" ] ]\n", "[INFO] Skipped '\\bgroup ' at line 1 column 9\n[INFO] Skipped '\\bgroup ' at line 1 column 9\n")),
        ("latex", "\\begin{quote}\nb\n\\egroup\n\\end{quote}\n", (0, "[ BlockQuote [ Para [ Str \"b\" ] ] ]\n", "[INFO] Skipped '\\egroup' at line 3 column 8\n")),
        ("latex", "\\begingroup\n\\def\\x{a}\n\\endgroup\n\\x\n", (0, "[ Para [ Str \"a\" ] ]\n", "[INFO] Skipped '\\begingroup' at line 1 column 12\n[INFO] Skipped '\\endgroup' at line 3 column 10\n")),
        ("latex+raw_tex", "\\newenvironment{bx}{}{}\n\\begin{bx}\n\\def\\x{a}\n\\end{bx}\n\\x\n", (0, "[ RawBlock (Format \"latex\") \"\\\\bgroup \"\n, RawBlock (Format \"latex\") \"\\\\egroup \"\n, Para [ Str \"a\" ]\n]\n", "")),
        ("latex", "\\newenvironment{bx}{X}{Y}\n\\begin{bx}\nb\n\\end{bx}\n", (0, "[ Para\n    [ Span\n        ( \"\" , [] , [] )\n        [ Str \"X\" , SoftBreak , Str \"b\" , SoftBreak , Str \"Y\" ]\n    ]\n]\n", "[INFO] Skipped '\\bgroup ' at line 2 column 1\n")),
        ("latex+raw_tex", "\\newenvironment{bx}{}{}\n\\begin{bx}\nb\n\n\\end{bx} c\n", (0, "[ RawBlock (Format \"latex\") \"\\\\bgroup \"\n, Para [ Str \"b\" ]\n, Para\n    [ RawInline (Format \"latex\") \"\\\\egroup \" , Space , Str \"c\" ]\n]\n", "")),
        ("latex", "a \\foo[x] b\n", (0, "[ Para [ Str \"a\" , Space , Str \"b\" ] ]\n", "[INFO] Skipped '\\foo[x] ' at line 1 column 11\n")),
        ("latex", "a \\foo* {o} b\n", (0, "[ Para [ Str \"a\" , Space , Str \"b\" ] ]\n", "[INFO] Skipped '\\foo*{o}' at line 1 column 12\n")),
        ("latex", "a \\foo[x]\n{o} b\n", (0, "[ Para [ Str \"a\" , Space , Str \"b\" ] ]\n", "[INFO] Skipped '\\foo[x]\n  {o}' at line 2 column 4\n")),
        ("latex", "a \\foo[x]<1> {o} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"o\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "[INFO] Skipped '\\foo[x]<1>' at line 1 column 13\n")),
        ("latex", "\\foo <1>{o} b\n", (0, "[ Para [ Str \"b\" ] ]\n", "[INFO] Skipped '\\foo <1>{o}' at line 1 column 12\n[INFO] Skipped '\\foo {o}' at line 1 column 12\n")),
        ("latex", "\\bgroup\\baz b\n", (0, "[ Para [ Str \"b\" ] ]\n", "[INFO] Skipped '\\bgroup' at line 1 column 8\n[INFO] Skipped '\\baz ' at line 1 column 13\n[INFO] Skipped '\\baz ' at line 1 column 13\n[INFO] Skipped '\\bgroup' at line 1 column 8\n[INFO] Skipped '\\baz ' at line 1 column 13\n")),
        ("latex", "a \\bgroup\\bf b\\egroup c\n", (0, "[ Para [ Str \"a\" , Space , Strong [ Str \"bc\" ] ] ]\n", "[INFO] Skipped '\\egroup ' at line 1 column 23\n[INFO] Skipped '\\bgroup' at line 1 column 10\n[INFO] Skipped '\\egroup ' at line 1 column 23\n")),
        ("latex", "\\begingroup\\bf b\\endgroup\n", (0, "[ Para [ Strong [ Str \"b\" ] ] ]\n", "[INFO] Skipped '\\begingroup' at line 1 column 12\n[INFO] Skipped '\\endgroup' at line 1 column 26\n[INFO] Skipped '\\begingroup' at line 1 column 12\n[INFO] Skipped '\\endgroup' at line 1 column 26\n")),
        ("latex+raw_tex", "a \\bgroup b\\egroup c\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"b\" ]\n    , Str \"c\"\n    ]\n]\n", "")),
        ("latex", "\\bgroup<1>{o}<2> b\n", (0, "[ Para [ Str \"<2>\" , Space , Str \"b\" ] ]\n", "[INFO] Skipped '\\bgroup<1>{o}' at line 1 column 14\n[INFO] Skipped '\\bgroup{o}' at line 1 column 14\n")),
        ("latex+raw_tex", "\\egroup<1>*\n", (0, "[ Para [ RawInline (Format \"latex\") \"\\\\egroup\" , Str \"*\" ] ]\n", "")),
        ("latex", "\\newenvironment{bx}{\\foo X}{\\baz Y}\n\\begin{bx}b\n\\end{bx}\n", (0, "[ Para\n    [ Span ( \"\" , [] , [] ) [ Str \"Xb\" , SoftBreak , Str \"Y\" ] ]\n]\n", "[INFO] Skipped '\\bgroup ' at line 2 column 1\n[INFO] Skipped '\\foo ' at line 2 column 1\n[INFO] Skipped '\\foo ' at line 2 column 1\n[INFO] Skipped '\\baz ' at line 3 column 1\n")),
        ("latex", "\\newenvironment{bx}{X}{Y}\n\n\\begin{bx}\nb \\foo c\n\nd \\baz\n\\end{bx}\n", (0, "[ Para [ Str \"X\" , SoftBreak , Str \"b\" , Space , Str \"c\" ]\n, Para [ Str \"d\" , SoftBreak , Str \"Y\" ]\n]\n", "[INFO] Skipped '\\bgroup ' at line 3 column 1\n[INFO] Skipped '\\foo ' at line 4 column 8\n[INFO] Skipped '\\bgroup ' at line 3 column 1\n[INFO] Skipped '\\foo ' at line 4 column 8\n[INFO] Skipped '\\baz' at line 6 column 7\n[INFO] Skipped '\\egroup ' at line 7 column 9\n")),
        ("latex", "\\newenvironment{bx}{}{}\na \\begin{bx}b \\foo\\end{bx} c\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"b\" , Space ]\n    , Space\n    , Str \"c\"\n    ]\n]\n", "[INFO] Skipped '\\foo' at line 2 column 19\n")),
        ("latex", "\\def\\x{\\foo}\n\\x 1\n", (0, "[]\n", "[INFO] Skipped '\\foo 1' at line 2 column 5\n")),
        ("latex+raw_tex", "\\def\\x{\\foo\\baz}\n\\x b\n", (0, "[ Para\n    [ RawInline (Format \"latex\") \"\\\\foo\"\n    , RawInline (Format \"latex\") \"\\\\baz \"\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "\\def\\x{bar}\n\\foo\\x baz\n", (0, "[ Para [ Str \"barbaz\" ] ]\n", "[INFO] Skipped '\\foo' at line 2 column 5\n[INFO] Skipped '\\foo' at line 2 column 5\n")),
        ("latex", "\\newenvironment{bx}{}{}\n\\begin{bx}\\foo1\\end{bx}\n", (0, "[]\n", "[INFO] Skipped '\\bgroup ' at line 2 column 11\n[INFO] Skipped '\\foo1' at line 2 column 16\n[INFO] Skipped '\\egroup ' at line 2 column 24\n")),
        ("latex", "\\newenvironment{bx}{\\em}{}\na \\begin{bx}b\\end{bx} c\n", (0, "[ Para\n    [ Str \"a\" , Space , Emph [ Str \"b\" , Space , Str \"c\" ] ]\n]\n", "[INFO] Skipped '\\egroup ' at line 2 column 22\n[INFO] Skipped '\\bgroup ' at line 2 column 3\n[INFO] Skipped '\\egroup ' at line 2 column 22\n")),
        ("latex", "\\foo{a\\begingroup b}c\n", (0, "[ Para [ Str \"c\" ] ]\n", "[INFO] Skipped '\\foo{a\\begingroup b}' at line 1 column 21\n[INFO] Skipped '\\foo{a\\begingroup b}' at line 1 column 21\n")),
        ("latex", "x\\foo{a\\endgroup b}c\n", (0, "[ Para [ Str \"xc\" ] ]\n", "[INFO] Skipped '\\foo{a\\endgroup b}' at line 1 column 20\n")),
        ("latex", "aaa bbb \\foo{a\\begingroup b} ccc ddd\n", (0, "[ Para\n    [ Str \"aaa\"\n    , Space\n    , Str \"bbb\"\n    , Space\n    , Str \"ccc\"\n    , Space\n    , Str \"ddd\"\n    ]\n]\n", "[INFO] Skipped '\\foo{a\\begingroup b}' at line 1 column 29\n")),
        ("latex", "x\\foo[{\\endgroup]}]c\n", (0, "[ Para [ Str \"xc\" ] ]\n", "[INFO] Skipped '\\foo[{\\endgroup]}]' at line 1 column 20\n")),
        ("latex", "x\\foo\\begingroup a\\endgroup c\n", (0, "[ Para\n    [ Str \"x\" , Span ( \"\" , [] , [] ) [ Str \"a\" ] , Str \"c\" ]\n]\n", "[INFO] Skipped '\\foo' at line 1 column 6\n")),
        ("latex", "\\begin{itemize}\n\\item x\\foo{a\\endgroup b}c\n\\end{itemize}\n", (0, "[ BulletList [ [ Para [ Str \"xc\" ] ] ] ]\n", "[INFO] Skipped '\\foo{a\\endgroup b}' at line 2 column 26\n")),
        ("latex", "\\section[{\\endgroup]}]{a}\n", (0, "[ Header 1 ( \"a\" , [] , [] ) [ Str \"a\" ] ]\n", "")),
        ("latex", "\\textcolor[{\\endgroup]}]{red}{x}\n", (0, "[ Para\n    [ Span\n        ( \"\" , [] , [ ( \"style\" , \"color: red\" ) ] ) [ Str \"x\" ]\n    ]\n]\n", "")),
        ("latex+raw_tex", "x\\foo{a\\endgroup b}c\n", (0, "[ Para\n    [ Str \"x\"\n    , RawInline (Format \"latex\") \"\\\\foo{a\\\\endgroup b}\"\n    , Str \"c\"\n    ]\n]\n", "")),
    ];
    check(&rows);
}

/// Pandoc expands macros while it reads a group. So a group word such as
/// `\begingroup` opens a group when a macro in the same paragraph gives the
/// group word that closes it, and the definitions in the group end there.
#[test]
fn group_words_closed_by_macros_match_pandoc() {
    #[rustfmt::skip]
    let rows = [
        ("latex", "\\newcommand\\eg{\\endgroup}z \\begingroup a\\eg b\n", (0, "[ Para\n    [ Str \"z\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"a\" ]\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "\\newcommand\\eg{\\endgroup}z \\begingroup\\def\\x{1}\\eg\\x\n", (0, "[ Para [ Str \"z\" ] ]\n", "[INFO] Skipped '\\x' at line 1 column 53\n")),
        ("latex", "\\newcommand\\eg{\\egroup}z \\bgroup a\\eg b\n", (0, "[ Para\n    [ Str \"z\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"a\" ]\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "\\newcommand\\eg{\\endgroup}\\newcommand\\fg{\\eg}z \\begingroup\\def\\x{1}\\fg\\x\n", (0, "[ Para [ Str \"z\" ] ]\n", "[INFO] Skipped '\\x' at line 1 column 72\n")),
        ("latex", "\\newcommand\\eg[1]{#1\\endgroup}z \\begingroup\\def\\x{1}\\eg{y}\\x\n", (0, "[ Para\n    [ Str \"z\" , Space , Span ( \"\" , [] , [] ) [ Str \"y\" ] ]\n]\n", "[INFO] Skipped '\\x' at line 1 column 61\n")),
        ("latex", "\\newcommand\\eg{\\endgroup}a \\begingroup b \\begingroup c\\eg d\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Str \"b\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"c\" ]\n    , Str \"d\"\n    ]\n]\n", "[INFO] Skipped '\\begingroup ' at line 1 column 40\n")),
        ("latex", "\\newcommand\\eg{\\endgroup}z \\begingroup\\def\\x{1}\\textbf{\\eg}\\x\n", (0, "[ Para\n    [ Str \"z\" , Space , Span ( \"\" , [] , [] ) [ Strong [] ] ]\n]\n", "[INFO] Skipped '\\x' at line 1 column 62\n")),
        ("latex", "\\newcommand\\eg{\\endgroup}\\newcommand\\bg{\\begingroup}z \\begingroup\\def\\x{1}\\bg\\eg\\x\n", (0, "[ Para [ Str \"z\" , Space , Str \"1\" ] ]\n", "[INFO] Skipped '\\begingroup' at line 1 column 66\n")),
        ("latex", "\\newcommand\\eg{\\endgroup}\\newcommand\\bg{\\begingroup}z \\begingroup\\def\\x{1}\\bg\\eg\\eg\\x\n", (0, "[ Para [ Str \"z\" ] ]\n", "[INFO] Skipped '\\x' at line 1 column 86\n")),
        ("latex", "\\providecommand\\href[0]{\\begingroup \\hrefa}\\providecommand\\hrefa[1]{\\hrefb}\\providecommand\\hrefb[1]{\\endgroup#1}\na \\href{u0}{t0} b a \\href{u1}{t1} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Str \"t0\"\n    , Space\n    , Str \"b\"\n    , Space\n    , Str \"a\"\n    , Space\n    , Str \"t1\"\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "\\providecommand\\href[0]{\\begingroup \\hrefa}\\providecommand\\hrefa[1]{\\hrefb}\\providecommand\\hrefb[1]{\\endgroup#1}\na \\begingroup b \\href{u}{t} c\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Str \"b\"\n    , Space\n    , Str \"t\"\n    , Space\n    , Str \"c\"\n    ]\n]\n", "[INFO] Skipped '\\begingroup ' at line 2 column 15\n")),
    ];
    check(&rows);
}

/// Pandoc keeps the control words of a URL, and drops the `\` only before
/// some characters. A command that reads its argument as text does not
/// accept a group word in place of `{`. Most options are read up to the first
/// `]` outside `{}`, and their text ends at a token that starts no inline. A
/// `{` that no `}` closes is plain text in an option. An unknown command has
/// no option when no `]` ends it.
#[test]
fn argument_and_option_text_match_pandoc() {
    #[rustfmt::skip]
    let rows = [
        ("latex", "\\url{a\\relax}b\n", (0, "[ Para\n    [ Link\n        ( \"\" , [ \"uri\" ] , [] )\n        [ Str \"a\\\\relax\" ]\n        ( \"a\\\\relax\" , \"\" )\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "\\url{a\\%b\\#c\\_d\\&e\\~f\\$g\\{h\\}i\\\\j\\-k}\n", (0, "[ Para\n    [ Link\n        ( \"\" , [ \"uri\" ] , [] )\n        [ Str \"a%b#c_d&e~f$g{h}i\\\\j\\\\-k\" ]\n        ( \"a%b#c_d&e~f$g{h}i\\\\j\\\\-k\" , \"\" )\n    ]\n]\n", "")),
        ("latex", "\\href{a\\relax\\%b\\-c}{x}\n", (0, "[ Para\n    [ Link\n        ( \"\" , [] , [] ) [ Str \"x\" ] ( \"a\\\\relax%b\\\\-c\" , \"\" )\n    ]\n]\n", "")),
        ("latex", "\\nolinkurl{a\\relax\\%b\\-c}\n", (0, "[ Para [ Code ( \"\" , [] , [] ) \"a\\\\relax%b\\\\-c\" ] ]\n", "")),
        ("latex", "\\passthrough{\\lstinline!a\\relax\\%b\\_c\\\\d!}\n", (0, "[ Para [ Code ( \"\" , [] , [] ) \"a\\\\relax%b\\\\_c\\\\d\" ] ]\n", "")),
        ("latex", "\\url\\begingroup a\\endgroup b\n", (64, "", "Error at (line 1, column 5):\nunexpected \\begingroup \n\\url\\begingroup a\\endgroup b\n    ^\n")),
        ("latex", "a\\label\\begingroup b\\endgroup{c}{d} e\n", (64, "", "Error at (line 1, column 8):\nunexpected \\begingroup \na\\label\\begingroup b\\endgroup{c}{d} e\n       ^\n")),
        ("latex", "a\\SI\\begingroup b\\endgroup{c}{d} e\n", (64, "", "Error at (line 1, column 5):\nunexpected \\begingroup \na\\SI\\begingroup b\\endgroup{c}{d} e\n    ^\n")),
        ("latex", "a\\textbf\\begingroup b\\endgroup{c}{d} e\n", (0, "[ Para\n    [ Str \"a\"\n    , Strong [ Str \"b\" ]\n    , Span ( \"\" , [] , [] ) [ Str \"c\" ]\n    , Span ( \"\" , [] , [] ) [ Str \"d\" ]\n    , Space\n    , Str \"e\"\n    ]\n]\n", "")),
        ("latex", "a\\cite\\begingroup b\\endgroup{c}{d} e\n", (0, "[ Para\n    [ Str \"a\"\n    , Cite\n        [ Citation\n            { citationId = \"b\"\n            , citationPrefix = []\n            , citationSuffix = []\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline\n            (Format \"latex\") \"\\\\cite\\\\begingroup b\\\\endgroup\"\n        ]\n    , Span ( \"\" , [] , [] ) [ Str \"c\" ]\n    , Span ( \"\" , [] , [] ) [ Str \"d\" ]\n    , Space\n    , Str \"e\"\n    ]\n]\n", "")),
        ("latex", "a \\cite[{\\endgroup]}]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"]\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[{\\\\endgroup]}]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "a \\cite[x}y][z]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = [ Str \"x\" ]\n            , citationSuffix = [ Str \"z\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[x}y][z]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "a \\cite[a\n\nb]{k} c\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"a\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[a\\n\\nb]{k}\" ]\n    , Space\n    , Str \"c\"\n    ]\n]\n", "")),
        ("latex", "a \\cite[\\endgroup x]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"x\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[\\\\endgroup x]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "[INFO] Skipped '\\endgroup ' at line 1 column 19\n")),
        ("latex", "\\begin{itemize}\n\\item[x}y] z\n\\end{itemize}\n", (0, "[ BulletList [ [ Para [ Str \"z\" ] ] ] ]\n", "")),
        ("latex", "\\begin{itemize}\n\\item[{\\endgroup]}] x\n\\end{itemize}\n", (0, "[ BulletList [ [ Para [ Str \"x\" ] ] ] ]\n", "")),
        ("latex", "\\newtheorem{thm}{Theorem}\n\\begin{thm}[x}y]z\\end{thm}\n", (0, "[ Div\n    ( \"\" , [ \"thm\" ] , [] )\n    [ Para\n        [ Strong [ Str \"Theorem\" , Space , Str \"1\" ]\n        , Space\n        , Str \"(x).\"\n        , Space\n        , Space\n        , Emph [ Str \"z\" ]\n        ]\n    ]\n]\n", "")),
        ("latex", "\\begin{proof}[a\\endgroup b]x\\end{proof}\n", (0, "[ Div\n    ( \"\" , [ \"proof\" ] , [] )\n    [ Para\n        [ Emph [ Str \"ab.\" ] , Space , Str \"x\" , Str \"\\160\\9723\" ]\n    ]\n]\n", "[INFO] Skipped '\\endgroup ' at line 1 column 26\n")),
        ("latex", "\\blockcquote[x}y]{k}{q}\n", (0, "[ BlockQuote\n    [ Para [ Str \"q\" ]\n    , Para\n        [ Cite\n            [ Citation\n                { citationId = \"k\"\n                , citationPrefix = []\n                , citationSuffix = [ Str \"x\" ]\n                , citationMode = NormalCitation\n                , citationNoteNum = 0\n                , citationHash = 0\n                }\n            ]\n            []\n        ]\n    ]\n]\n", "")),
        ("latex", "\\caption[{\\endgroup]}]{x}\n", (64, "", "Error at (line 1, column 21):\nunexpected }\n\\caption[{\\endgroup]}]{x}\n                    ^\n")),
        ("latex", "a\\caption}\n", (64, "", "Error at (line 1, column 10):\nunexpected }\na\\caption}\n         ^\n")),
        ("latex", "\\caption[x]\n", (64, "", "Error at (line 2, column 2):\nunexpected end of input\n\n ^\n")),
        ("latex", "\\caption x\n", (0, "[]\n", "")),
        ("latex", "\\begin{figure}\n\\caption[s]{l}\n\\end{figure}\n", (0, "[ Figure\n    ( \"\" , [] , [] )\n    (Caption (Just [ Str \"s\" ]) [ Plain [ Str \"l\" ] ])\n    []\n]\n", "")),
        ("latex+raw_tex", "a \\cite[x}y]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"x\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[x}y]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "a \\cite[x {y\\endgroup z]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix =\n                [ Str \"x\"\n                , Space\n                , Span ( \"\" , [] , [] ) [ Str \"y\" ]\n                , Str \"z\"\n                ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[x {y\\\\endgroup z]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "a \\cite[{x]{k} b {c] d\n", (64, "", "Error at (line 2, column 2):\nunexpected ()\n\n ^\n")),
        ("latex", "a \\cite[x}y{z]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"x\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[x}y{z]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "a \\foo[x {y] b\n", (0, "[ Para [ Str \"a\" , Space , Str \"b\" ] ]\n", "[INFO] Skipped '\\foo[x {y] ' at line 1 column 14\n")),
        ("latex", "a \\foo[x b\n", (0, "[ Para [ Str \"a\" , Space , Str \"[x\" , Space , Str \"b\" ] ]\n", "[INFO] Skipped '\\foo' at line 1 column 7\n")),
        ("latex", "a \\fbox[x b\n", (0, "[ Para [ Str \"a\" , Space , Str \"[x\" , Space , Str \"b\" ] ]\n", "[INFO] Skipped '\\fbox' at line 1 column 8\n")),
        ("latex", "a \\foo[x {y]\n}z\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Str \"[x\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"y]\" , SoftBreak ]\n    , Str \"z\"\n    ]\n]\n", "[INFO] Skipped '\\foo' at line 1 column 7\n")),
        ("latex", "\\foo[x {y]\n}z\n", (0, "[ Para\n    [ Str \"[x\"\n    , Space\n    , Span ( \"\" , [] , [] ) [ Str \"y]\" , SoftBreak ]\n    , Str \"z\"\n    ]\n]\n", "[INFO] Skipped '\\foo' at line 1 column 5\n[INFO] Skipped '\\foo' at line 1 column 5\n")),
        ("latex", "\\section[x {y]{A}\n", (0, "[ Header 1 ( \"a\" , [] , [] ) [ Str \"A\" ] ]\n", "")),
        ("latex", "a\\footnote[x {y]{n} b\n", (0, "[ Para\n    [ Str \"a\" , Note [ Para [ Str \"n\" ] ] , Space , Str \"b\" ]\n]\n", "")),
        ("latex", "\\begin{itemize}\n\\item[x {y] z\n\\end{itemize}\n", (0, "[ BulletList [ [ Para [ Str \"z\" ] ] ] ]\n", "")),
        ("latex", "a \\textcolor[x {y]{red}{z} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Span\n        ( \"\" , [] , [ ( \"style\" , \"color: red\" ) ] ) [ Str \"z\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "\\SI[x {y]{1}{m}\n", (0, "[ Para [ Str \"1\\160m\" ] ]\n", "")),
        ("latex+raw_tex", "a \\foo[x {y] b\n\nc }\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , RawInline (Format \"latex\") \"\\\\foo\"\n    , Str \"[x\"\n    ]\n, Para [ Str \"y]\" , Space , Str \"b\" ]\n, Para [ Str \"c\" ]\n]\n", "")),
        ("latex", "\\newcommand{\\m}[x b\n", (0, "[ Para [ Str \"x\" , Space , Str \"b\" ] ]\n", "")),
        ("latex", "a \\cite[\\bgroup a]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"a\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[\\\\bgroup a]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "[INFO] Skipped '\\bgroup ' at line 1 column 17\n")),
        ("latex", "a \\cite[x\\egroup y]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"xy\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[x\\\\egroup y]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "[INFO] Skipped '\\egroup ' at line 1 column 18\n")),
        ("latex", "\\newcommand{\\gcc}{g\\,cm$^{-3}$}\na \\cite[1 \\gcc]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix =\n                [ Str \"1\"\n                , Space\n                , Str \"g\\8198cm\"\n                , Math InlineMath \"^{-3}\"\n                ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[1 g\\\\,cm$^{-3}$]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "")),
        ("latex", "\\newcommand{\\ob}{\\alpha}\na \\cite[\\ob 1]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = []\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[\\\\alpha 1]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "[INFO] Skipped '\\alpha 1' at line 2 column 14\n")),
        ("latex", "\\newcommand{\\ob}{\\alpha}\\newcommand{\\oc}{x}\na \\cite[\\ob\\oc]{k} b\n", (0, "[ Para\n    [ Str \"a\"\n    , Space\n    , Cite\n        [ Citation\n            { citationId = \"k\"\n            , citationPrefix = []\n            , citationSuffix = [ Str \"x\" ]\n            , citationMode = NormalCitation\n            , citationNoteNum = 0\n            , citationHash = 0\n            }\n        ]\n        [ RawInline (Format \"latex\") \"\\\\cite[\\\\alpha x]{k}\" ]\n    , Space\n    , Str \"b\"\n    ]\n]\n", "[INFO] Skipped '\\alpha' at line 2 column 12\n")),
    ];
    check(&rows);
}

/// Pandoc reads a flag command after an unknown command at the start of a
/// block as raw text, and keeps the toggle commands. A failed attempt to read
/// raw blocks keeps no flag. Only the output is compared, because Pandoc also
/// reports the raw text of the flag command.
#[test]
fn flags_after_raw_block_commands_match_pandoc() {
    #[rustfmt::skip]
    let rows = [
        ("\\newif\\iffoo\\begingroup\\footrue\\endgroup\\iffoo a\\else b\\fi\n", "[ Para [ Str \"b\" ] ]\n"),
        ("\\newif\\iffoo\\begingroup\\footrue\\endgroup\n\n\\iffoo a\\else b\\fi\n", "[ Para [ Str \"b\" ] ]\n"),
        ("\\newif\\iffoo\\foo\\footrue\n\n\\iffoo a\\else b\\fi\n", "[ Para [ Str \"b\" ] ]\n"),
        ("\\newtoggle{t}\\foo\\toggletrue{t}\n\n\\iftoggle{t}{a}{b}\n", "[ Para [ Str \"a\" ] ]\n"),
    ];
    for (input, native) in rows {
        let (code, output, _) = eval("latex", input, false, false, &[]);
        assert_eq!((code, output.as_str()), (0, native), "{input:?}");
    }
}

type Row<'a> = (&'a str, &'a str, (i32, &'a str, &'a str));

fn check(rows: &[Row]) {
    for &(from, input, (code, native, log)) in rows {
        let expected = (code, native.to_string(), log.to_string());
        assert_eq!(
            eval(from, input, false, true, &[]),
            expected,
            "{from} {input:?}"
        );
        let (quiet_code, quiet_native, _) = eval(from, input, false, false, &[]);
        assert_eq!(
            (quiet_code, quiet_native.as_str()),
            (code, native),
            "quiet {from} {input:?}"
        );
    }
}
