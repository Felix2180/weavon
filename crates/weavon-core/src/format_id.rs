use std::fmt;
use std::str::FromStr;

macro_rules! format_ids {
    ($($variant:ident => $name:literal,)*) => {
        /// The name of one input format or output format of the `weavon` command line.
        ///
        /// Each variant matches one name of `--list-input-formats` or
        /// `--list-output-formats`. A name that both lists have is one variant.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum FormatId {
            $(
                #[doc = concat!("The format name `", $name, "`.")]
                $variant,
            )*
        }

        impl FormatId {
            /// Each variant, in alphabetical order of the names.
            pub const ALL: &'static [FormatId] = &[$(FormatId::$variant,)*];

            /// Returns the name as the command line spells it.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(FormatId::$variant => $name,)*
                }
            }
        }

        impl FromStr for FormatId {
            type Err = ParseFormatIdError;

            fn from_str(name: &str) -> Result<Self, Self::Err> {
                match name {
                    $($name => Ok(FormatId::$variant),)*
                    _ => Err(ParseFormatIdError { name: name.into() }),
                }
            }
        }
    };
}

format_ids! {
    Ansi => "ansi",
    Asciidoc => "asciidoc",
    AsciidocLegacy => "asciidoc_legacy",
    Asciidoctor => "asciidoctor",
    Bbcode => "bbcode",
    BbcodeFluxbb => "bbcode_fluxbb",
    BbcodeHubzilla => "bbcode_hubzilla",
    BbcodePhpbb => "bbcode_phpbb",
    BbcodeSteam => "bbcode_steam",
    BbcodeXenforo => "bbcode_xenforo",
    Beamer => "beamer",
    Biblatex => "biblatex",
    Bibtex => "bibtex",
    Bits => "bits",
    Chunkedhtml => "chunkedhtml",
    Commonmark => "commonmark",
    CommonmarkX => "commonmark_x",
    Confluence => "confluence",
    Context => "context",
    Creole => "creole",
    Csljson => "csljson",
    Csv => "csv",
    Djot => "djot",
    Docbook => "docbook",
    Docbook4 => "docbook4",
    Docbook5 => "docbook5",
    DocusaurusMdx => "docusaurus-mdx",
    Docx => "docx",
    Dokuwiki => "dokuwiki",
    Dzslides => "dzslides",
    Endnotexml => "endnotexml",
    Epub => "epub",
    Epub2 => "epub2",
    Epub3 => "epub3",
    Fb2 => "fb2",
    Fodt => "fodt",
    Gfm => "gfm",
    Haddock => "haddock",
    Html => "html",
    Html4 => "html4",
    Html5 => "html5",
    HugoMd => "hugo-md",
    Icml => "icml",
    Ipynb => "ipynb",
    Jats => "jats",
    JatsArchiving => "jats_archiving",
    JatsArticleauthoring => "jats_articleauthoring",
    JatsPublishing => "jats_publishing",
    Jira => "jira",
    Json => "json",
    Latex => "latex",
    LlmMarkdown => "llm-markdown",
    Man => "man",
    Markdown => "markdown",
    MarkdownGithub => "markdown_github",
    MarkdownMmd => "markdown_mmd",
    MarkdownPhpextra => "markdown_phpextra",
    MarkdownStrict => "markdown_strict",
    Markua => "markua",
    Mdoc => "mdoc",
    Mediawiki => "mediawiki",
    MkdocsMd => "mkdocs-md",
    Ms => "ms",
    Muse => "muse",
    MystMd => "myst-md",
    Native => "native",
    Notion => "notion",
    Obsidian => "obsidian",
    Odt => "odt",
    Opendocument => "opendocument",
    Opml => "opml",
    Org => "org",
    Pdf => "pdf",
    Plain => "plain",
    Pod => "pod",
    Pptx => "pptx",
    Revealjs => "revealjs",
    Ris => "ris",
    Rst => "rst",
    Rtf => "rtf",
    S5 => "s5",
    Slideous => "slideous",
    Slidy => "slidy",
    StarlightMd => "starlight-md",
    T2t => "t2t",
    Tei => "tei",
    Texinfo => "texinfo",
    Textile => "textile",
    Tikiwiki => "tikiwiki",
    Tsv => "tsv",
    Twiki => "twiki",
    Typst => "typst",
    Vimdoc => "vimdoc",
    Vimwiki => "vimwiki",
    Xlsx => "xlsx",
    Xml => "xml",
    Xwiki => "xwiki",
    Zimwiki => "zimwiki",
}

impl fmt::Display for FormatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The error of [`FormatId::from_str`]: the text is not the name of a format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFormatIdError {
    name: String,
}

impl ParseFormatIdError {
    /// Returns the text that is not a format name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for ParseFormatIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown format name `{}`", self.name)
    }
}

impl std::error::Error for ParseFormatIdError {}
