use super::*;

/// The language names and file extensions that the highlighter of Pandoc
/// knows (`pandoc --list-highlight-languages`, and common extensions).
/// The first class of a code block that is in this list becomes the info
/// string of a fence when the format has no code attributes.
const LANGUAGES: &[&str] = &[
    "abc",
    "abnf",
    "actionscript",
    "ada",
    "adb",
    "adoc",
    "ads",
    "agda",
    "apache",
    "asciidoc",
    "asm",
    "asn1",
    "asp",
    "ats",
    "awk",
    "bash",
    "bat",
    "bib",
    "bibtex",
    "boo",
    "c",
    "c++",
    "cabal",
    "cbl",
    "cc",
    "cfg",
    "changelog",
    "clj",
    "clojure",
    "cmake",
    "cmd",
    "cob",
    "cobol",
    "coffee",
    "coldfusion",
    "comments",
    "commonlisp",
    "conf",
    "context",
    "cpp",
    "crystal",
    "cs",
    "css",
    "csv",
    "curry",
    "cxx",
    "d",
    "dart",
    "debiancontrol",
    "default",
    "desktop",
    "diff",
    "djangotemplate",
    "do",
    "dockerfile",
    "dosbat",
    "dot",
    "doxygen",
    "doxygenlua",
    "dtd",
    "eiffel",
    "el",
    "elixir",
    "elixireex",
    "elixirheex",
    "elm",
    "email",
    "erl",
    "erlang",
    "ex",
    "exs",
    "f",
    "f90",
    "f95",
    "fasm",
    "fortranfixed",
    "fortranfree",
    "fs",
    "fsharp",
    "fsx",
    "gap",
    "gcc",
    "gdscript",
    "gleam",
    "glsl",
    "gnuassembler",
    "go",
    "gpr",
    "gql",
    "gradle",
    "graphql",
    "groovy",
    "h",
    "haml",
    "hamlet",
    "haskell",
    "haxe",
    "hh",
    "hpp",
    "hs",
    "htm",
    "html",
    "hx",
    "idl",
    "idr",
    "idris",
    "ini",
    "isocpp",
    "j",
    "java",
    "javadoc",
    "javascript",
    "javascriptreact",
    "jinja",
    "jira",
    "jl",
    "js",
    "json",
    "jsp",
    "jsx",
    "julia",
    "k",
    "kotlin",
    "kt",
    "l",
    "latex",
    "less",
    "lex",
    "lhs",
    "lilypond",
    "lisp",
    "literatecurry",
    "literatehaskell",
    "ll",
    "llvm",
    "logfile",
    "ls",
    "lua",
    "m",
    "m4",
    "makefile",
    "mandoc",
    "markdown",
    "mathematica",
    "matlab",
    "maxima",
    "md",
    "mediawiki",
    "mermaid",
    "meson",
    "metafont",
    "mips",
    "mk",
    "ml",
    "mli",
    "mm",
    "modelines",
    "modula2",
    "modula3",
    "monobasic",
    "mustache",
    "nasm",
    "nginx",
    "nim",
    "ninja",
    "nix",
    "noweb",
    "objectivec",
    "objectivecpp",
    "ocaml",
    "ocamllex",
    "ocamlyacc",
    "octave",
    "odin",
    "opencl",
    "org",
    "orgmode",
    "p6",
    "pas",
    "pascal",
    "patch",
    "perl",
    "php",
    "pike",
    "pl",
    "pm",
    "pod",
    "postscript",
    "povray",
    "powershell",
    "pp",
    "pro",
    "prolog",
    "protobuf",
    "ps1",
    "pure",
    "purebasic",
    "purescript",
    "purs",
    "py",
    "python",
    "q",
    "qmd",
    "qml",
    "quarto",
    "r",
    "racket",
    "raku",
    "rb",
    "rdoc",
    "relaxng",
    "relaxngcompact",
    "rest",
    "rhtml",
    "rkt",
    "rmarkdown",
    "rmd",
    "roff",
    "rs",
    "rst",
    "rtf",
    "ruby",
    "rust",
    "s",
    "sas",
    "sass",
    "scala",
    "scheme",
    "sci",
    "scm",
    "scss",
    "sed",
    "sgml",
    "sh",
    "sml",
    "sparql",
    "spdxcomments",
    "sql",
    "sqlmysql",
    "sqlpostgresql",
    "stan",
    "stata",
    "sty",
    "sv",
    "svg",
    "swift",
    "systemverilog",
    "tcl",
    "tcsh",
    "terraform",
    "tex",
    "texinfo",
    "textile",
    "tf",
    "tlaplus",
    "todo",
    "toml",
    "ts",
    "tsx",
    "typ",
    "typescript",
    "typst",
    "verilog",
    "vhd",
    "vhdl",
    "vue",
    "wiki",
    "xml",
    "xorg",
    "xsl",
    "xslt",
    "xul",
    "y",
    "yacc",
    "yaml",
    "yml",
    "yy",
    "zig",
    "zsh",
];

/// Returns `true` when the class names a language that the highlighter knows.
fn is_language(class: &str) -> bool {
    LANGUAGES
        .binary_search(&class.to_lowercase().as_str())
        .is_ok()
}
pub(super) enum CodeForm {
    Indented,
    BirdTrack,
    Fence(char),
}

impl W<'_> {
    pub(super) fn code_form(&self, attr: &Attr) -> CodeForm {
        // MDX has no indented code blocks, and a fence is clearer for a
        // language model: the native dialects always use a fence.
        if self.variant == Variant::Markua || self.dialect != crate::Dialect::Standard {
            return CodeForm::Fence('`');
        }
        if self.has(Extension::LiterateHaskell)
            && attr.classes.iter().any(|class| class == "haskell")
            && attr.classes.iter().any(|class| class == "literate")
        {
            return CodeForm::BirdTrack;
        }
        if self.plain() || attr.is_empty() {
            CodeForm::Indented
        } else if self.variant == Variant::Commonmark || self.has(Extension::BacktickCodeBlocks) {
            CodeForm::Fence('`')
        } else if self.has(Extension::FencedCodeBlocks) {
            CodeForm::Fence('~')
        } else {
            CodeForm::Indented
        }
    }

    pub(crate) fn code_block(&self, attr: &Attr, text: &str) -> Doc {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let fence_char = match self.code_form(attr) {
            CodeForm::Indented => {
                let pad = " ".repeat(crate::run_length(self.opts.tab_stop));
                let lines: Vec<Text> = text
                    .split('\n')
                    .map(|line| {
                        if line.is_empty() {
                            Text::new()
                        } else {
                            format!("{pad}{line}")
                        }
                    })
                    .collect();
                return literal(lines.join("\n")) + blankline();
            }
            CodeForm::BirdTrack => {
                let lines: Vec<Text> = text
                    .split_terminator('\n')
                    .map(|line| {
                        if line.is_empty() {
                            Text::from(">")
                        } else {
                            format!("> {line}")
                        }
                    })
                    .collect();
                return literal(lines.join("\n")) + blankline();
            }
            CodeForm::Fence(delimiter) => delimiter,
        };
        // Only a line of fence characters alone could close the fence.
        let run = text
            .split('\n')
            .map(|line| line.trim_matches(is_haskell_space))
            .filter(|line| line.chars().all(|c| c == fence_char))
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        let length = (run + 1).max(3);
        let fence: Text = std::iter::repeat_n(fence_char, length).collect();
        let attr_ext = self.has(Extension::FencedCodeAttributes) || self.has(Extension::Attributes);
        let info = if self.variant == Variant::Markua {
            Text::new()
        } else if attr_ext {
            if attr.id.is_empty() && attr.attributes.is_empty() && attr.classes.len() == 1 {
                format!(" {}", attr.classes[0])
            } else {
                format!(" {}", attr_text(&self.prefixed(attr)))
            }
        } else {
            // A known language comes after a space. Another class is
            // written with no space, as Pandoc does.
            match attr.classes.iter().find(|class| is_language(class)) {
                Some(language) => format!(" {language}"),
                None => attr.classes.first().cloned().unwrap_or_default(),
            }
        };
        let attributes = if self.variant == Variant::Markua {
            self.markua_attrs(attr, "", "")
                .map_or_else(empty, |attrs| literal(attrs) + cr())
        } else {
            empty()
        };
        attributes
            + literal(format!("{fence}{info}"))
            + cr()
            + literal(text)
            + cr()
            + literal(fence)
            + blankline()
    }
}
