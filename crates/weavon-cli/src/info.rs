//! The information commands: `--help`, `--version`, the lists and the
//! printing of the default files.

use weavon::ast::SortCold as _;
use weavon::{CompatMode, Error, Result, format_extensions};

use crate::cli::{HIGHLIGHT_STYLES, InfoCommand, Shell};
use crate::subsystem;

/// The input formats of Pandoc 3.13, one per line, as `--list-input-formats` prints them.
const INPUT_FORMATS_TEXT: &str = concat!(
    "asciidoc\nbiblatex\nbibtex\nbits\ncommonmark\ncommonmark_x\ncreole\ncsljson\n",
    "csv\ndjot\ndocbook\ndocx\ndokuwiki\nendnotexml\nepub\nfb2\nfodt\ngfm\n",
    "haddock\nhtml\nipynb\njats\njira\njson\nlatex\nman\nmarkdown\n",
    "markdown_github\nmarkdown_mmd\nmarkdown_phpextra\nmarkdown_strict\nmdoc\n",
    "mediawiki\nmuse\nnative\nodt\nopml\norg\npod\npptx\nris\nrst\nrtf\n",
    "t2t\ntextile\ntikiwiki\ntsv\ntwiki\ntypst\nvimwiki\nxlsx\nxml\n",
);

/// The output formats of Pandoc 3.13, one per line, as `--list-output-formats` prints them.
const OUTPUT_FORMATS_TEXT: &str = concat!(
    "ansi\nasciidoc\nasciidoc_legacy\nasciidoctor\nbbcode\nbbcode_fluxbb\n",
    "bbcode_hubzilla\nbbcode_phpbb\nbbcode_steam\nbbcode_xenforo\nbeamer\nbiblatex\n",
    "bibtex\nchunkedhtml\ncommonmark\ncommonmark_x\ncontext\ncsljson\ndjot\n",
    "docbook\ndocbook4\ndocbook5\ndocx\ndokuwiki\ndzslides\nepub\nepub2\nepub3\n",
    "fb2\nfodt\ngfm\nhaddock\nhtml\nhtml4\nhtml5\nicml\nipynb\njats\n",
    "jats_archiving\njats_articleauthoring\njats_publishing\njira\njson\nlatex\n",
    "man\nmarkdown\nmarkdown_github\nmarkdown_mmd\nmarkdown_phpextra\n",
    "markdown_strict\nmarkua\nmediawiki\nms\nmuse\nnative\nodt\nopendocument\n",
    "opml\norg\npdf\nplain\npptx\nrevealjs\nrst\nrtf\ns5\nslideous\nslidy\n",
    "t2t\ntei\ntexinfo\ntextile\ntypst\nvimdoc\nxml\nxwiki\nzimwiki\n",
);

/// Returns the input format names of Pandoc 3.13.
pub fn input_formats() -> std::str::Lines<'static> {
    INPUT_FORMATS_TEXT.lines()
}

/// Returns the output format names of Pandoc 3.13.
pub fn output_formats() -> std::str::Lines<'static> {
    OUTPUT_FORMATS_TEXT.lines()
}

/// The languages that `--list-highlight-languages` prints, one per line.
const HIGHLIGHT_LANGUAGES_TEXT: &str = concat!(
    "abc\nabnf\nactionscript\nada\nagda\napache\nasciidoc\nasn1\nasp\nats\nawk\nbash\n",
    "bibtex\nboo\nc\ncabal\nchangelog\nclojure\ncmake\ncobol\ncoffee\ncoldfusion\ncomments\n",
    "commonlisp\ncontext\ncpp\ncrystal\ncs\ncss\ncsv\ncurry\nd\ndart\ndebiancontrol\n",
    "default\ndesktop\ndiff\ndjangotemplate\ndockerfile\ndosbat\ndot\ndoxygen\ndoxygenlua\n",
    "dtd\neiffel\nelixir\nelixireex\nelixirheex\nelm\nemail\nerlang\nfasm\nfortranfixed\n",
    "fortranfree\nfsharp\ngap\ngcc\ngdscript\ngleam\nglsl\ngnuassembler\ngo\ngpr\ngraphql\n",
    "groovy\nhaml\nhamlet\nhaskell\nhaxe\nhtml\nidl\nidris\nini\nisocpp\nj\njava\njavadoc\n",
    "javascript\njavascriptreact\njinja\njira\njson\njsp\njulia\nk\nkotlin\nlatex\nlex\n",
    "lilypond\nliteratecurry\nliteratehaskell\nllvm\nlogfile\nlua\nm4\nmakefile\nmandoc\n",
    "markdown\nmathematica\nmatlab\nmaxima\nmediawiki\nmermaid\nmeson\nmetafont\nmips\n",
    "modelines\nmodula2\nmodula3\nmonobasic\nmustache\nnasm\nnginx\nnim\nninja\nnix\nnoweb\n",
    "objectivec\nobjectivecpp\nocaml\nocamllex\nocamlyacc\noctave\nodin\nopencl\norgmode\n",
    "pascal\nperl\nphp\npike\npostscript\npovray\npowershell\nprolog\nprotobuf\npure\n",
    "purebasic\npurescript\npython\nq\nqml\nquarto\nr\nracket\nraku\nrdoc\nrelaxng\n",
    "relaxngcompact\nrest\nrhtml\nrmarkdown\nroff\nrtf\nruby\nrust\nsas\nsass\nscala\n",
    "scheme\nsci\nscss\nsed\nsgml\nsml\nsparql\nspdxcomments\nsql\nsqlmysql\nsqlpostgresql\n",
    "stan\nstata\nswift\nsystemverilog\ntcl\ntcsh\nterraform\ntexinfo\ntextile\ntlaplus\n",
    "todo\ntoml\ntypescript\ntypst\nverilog\nvhdl\nvue\nxml\nxorg\nxslt\nxul\nyacc\nyaml\n",
    "zig\nzsh\n",
);

/// A string of `EXTENSION_ORDER_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn extension_order_text((start, end): Span) -> &'static str {
    EXTENSION_ORDER_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// The text of `EXTENSION_ORDER`.
const EXTENSION_ORDER_TEXT: &str = concat!(
    "lists_without_preceding_blanklinewikilinks_title_before_pipeimplicit_header_referenceswi",
    "kilinks_title_after_pipetex_math_double_backslashtex_math_single_backslashangle_brackets",
    "_escapableshortcut_reference_linksblank_before_blockquotemarkdown_in_html_blockseast_asi",
    "an_line_breaksfenced_code_attributesinline_code_attributesmmd_header_identifiersspaced_r",
    "eference_linksall_symbols_escapableintraword_underscoresrebase_relative_pathsshort_subsu",
    "perscriptsbacktick_code_blocksgfm_auto_identifiersblank_before_headerescaped_line_breaks",
    "mmd_link_attributesspace_in_atx_headeryaml_metadata_blockautolink_bare_urisfenced_code_b",
    "locksignore_line_breaksmarkdown_attributepandoc_title_blockascii_identifierselement_cita",
    "tionsheader_attributesdefinition_listsempty_paragraphshard_line_breaksimplicit_figuresli",
    "terate_haskellmultiline_tablesnative_numberingtable_attributestex_math_dollarsbracketed_",
    "spansfour_space_rulemmd_title_blockspecial_stringsepub_html_extstable_captionsabbreviati",
    "onsexample_listsraw_attributesimple_tablesinline_noteslatex_macrosnative_spansraw_markdo",
    "wnsmart_quotestex_math_gfmxrefs_numberfancy_listsfenced_divsgrid_tablesline_blocksnative",
    "_divspipe_tablesold_dashestask_listsxrefs_namefootnotesgutenbergsourceposstrikeoutsubscr",
    "iptraw_htmlstartnumraw_textaggingalertsstylesamuseemojintb",
);

/// The extensions in the order of `--list-extensions`: the order of the
/// extension type of Pandoc, which is not alphabetical.
static EXTENSION_ORDER: [Span; 90] = [
    (958, 971),
    (1265, 1271),
    (366, 387),
    (1277, 1282),
    (162, 186),
    (675, 692),
    (290, 300),
    (474, 490),
    (585, 603),
    (450, 470),
    (210, 233),
    (490, 509),
    (870, 885),
    (700, 709),
    (726, 742),
    (256, 278),
    (692, 709),
    (1282, 1287),
    (742, 758),
    (930, 944),
    (509, 528),
    (971, 984),
    (1094, 1105),
    (278, 300),
    (603, 621),
    (1105, 1116),
    (1190, 1199),
    (885, 900),
    (470, 490),
    (1116, 1127),
    (1199, 1208),
    (758, 774),
    (709, 726),
    (822, 838),
    (1287, 1290),
    (1271, 1277),
    (838, 854),
    (621, 639),
    (774, 790),
    (60, 86),
    (300, 322),
    (1010, 1022),
    (387, 408),
    (1022, 1034),
    (1127, 1138),
    (532, 547),
    (0, 33),
    (790, 806),
    (233, 237),
    (639, 657),
    (233, 256),
    (322, 344),
    (528, 547),
    (900, 915),
    (806, 822),
    (1138, 1149),
    (1034, 1046),
    (1160, 1170),
    (657, 675),
    (1149, 1160),
    (984, 997),
    (1235, 1243),
    (1251, 1258),
    (1046, 1058),
    (408, 429),
    (429, 450),
    (186, 210),
    (997, 1010),
    (1058, 1063),
    (1058, 1070),
    (1208, 1217),
    (547, 566),
    (344, 366),
    (915, 930),
    (1243, 1251),
    (1217, 1226),
    (1226, 1235),
    (438, 449),
    (1258, 1265),
    (1170, 1180),
    (944, 958),
    (854, 870),
    (112, 137),
    (1070, 1082),
    (137, 162),
    (86, 112),
    (33, 60),
    (1180, 1190),
    (1082, 1094),
    (566, 585),
];

const COPYRIGHT: &str = "Copyright (C) 2026 The Weavon contributors.\n\
This is free software; licensed under MIT OR Apache-2.0. There is no\n\
warranty, not even for merchantability or fitness for a particular purpose.\n";

/// Appends the first two lines of `--version` without formatting overhead.
///
/// The first line names Pandoc when the program name is `pandoc`, so that
/// tools that check the version keep working. The second line names Weavon.
fn push_version_head(buf: &mut String, program: &str) {
    if program == "pandoc" {
        buf.push_str("pandoc ");
        buf.push_str(weavon::PANDOC_VERSION);
        buf.push_str("\nWeavon ");
        buf.push_str(weavon::WEAVON_VERSION);
        buf.push_str(" (compatible with Pandoc ");
        buf.push_str(weavon::PANDOC_VERSION);
        buf.push_str(")\n");
    } else {
        buf.push_str("weavon ");
        buf.push_str(weavon::WEAVON_VERSION);
        buf.push_str(" (compatible with Pandoc ");
        buf.push_str(weavon::PANDOC_VERSION);
        buf.push_str(")\n");
    }
}

/// Returns the text of `--version` or `-v` as a separate argument.
pub fn version_text(program: &str, user_data_dir: &str) -> String {
    let data_dirs = crate::pandoc_data_dirs_raw();
    version_text_with_data_dirs(program, user_data_dir, data_dirs.as_deref())
}

/// Returns the text of `--version` with an explicit `PANDOC_DATA_DIRS` value.
pub fn version_text_with_data_dirs(
    program: &str,
    user_data_dir: &str,
    pandoc_data_dirs: Option<&str>,
) -> String {
    let mut text = String::with_capacity(
        256 + user_data_dir.len() + pandoc_data_dirs.map_or(0, |v| v.len() + 20),
    );
    push_version_head(&mut text, program);
    text.push_str("Features: ");
    text.push_str(SERVER_FEATURE);
    text.push(' ');
    text.push_str(LUA_FEATURE);
    text.push_str("\nUser data directory: ");
    text.push_str(user_data_dir);
    text.push('\n');
    if let Some(dirs) = pandoc_data_dirs {
        text.push_str("PANDOC_DATA_DIRS: ");
        text.push_str(dirs);
        text.push('\n');
    }
    text.push_str(COPYRIGHT);
    text
}

const SERVER_FEATURE: &str = if cfg!(feature = "server") {
    "+server"
} else {
    "-server"
};

const LUA_FEATURE: &str = if cfg!(feature = "lua") {
    "+lua"
} else {
    "-lua"
};

/// Returns the text of a version option that the parser finds, for example `-sv`.
pub fn short_version_text(program: &str, user_data_dir: &str) -> String {
    let data_dirs = crate::pandoc_data_dirs_raw();
    short_version_text_with_data_dirs(program, user_data_dir, data_dirs.as_deref())
}

/// Returns the short version text with an explicit `PANDOC_DATA_DIRS` value.
pub fn short_version_text_with_data_dirs(
    program: &str,
    user_data_dir: &str,
    pandoc_data_dirs: Option<&str>,
) -> String {
    let mut text = String::with_capacity(
        240 + user_data_dir.len() + pandoc_data_dirs.map_or(0, |v| v.len() + 20),
    );
    push_version_head(&mut text, program);
    text.push_str("User data directory: ");
    text.push_str(user_data_dir);
    text.push('\n');
    if let Some(dirs) = pandoc_data_dirs {
        text.push_str("PANDOC_DATA_DIRS: ");
        text.push_str(dirs);
        text.push('\n');
    }
    text.push_str(COPYRIGHT);
    text
}

fn lines<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let mut text = String::new();
    for item in items {
        text.push_str(item);
        text.push('\n');
    }
    text
}

/// Returns the lines of two lists of names, sorted.
fn sorted_lines<'a>(first: impl IntoIterator<Item = &'a str>, second: &[&'a str]) -> String {
    let mut names: Vec<&str> = first.into_iter().chain(second.iter().copied()).collect();
    names.sort_cold();
    names.dedup();
    lines(names)
}

/// Returns the lines of the native extensions of a format, each off by
/// default (`-x_include`).
fn native_extensions(format: &str) -> String {
    let pandoc = weavon::supported_extensions(format);
    let mut text = String::new();
    for extension in weavon::supported_extensions_for_mode(format, CompatMode::Native).iter() {
        if !pandoc.contains(extension) {
            text.push('-');
            text.push_str(extension.name());
            text.push('\n');
        }
    }
    text
}

/// Sorts extension names in the order of the extension type of Pandoc.
pub fn sort_extensions(names: &mut [&str]) {
    names.sort_cold_by_key(|name| {
        EXTENSION_ORDER
            .iter()
            .position(|&span| extension_order_text(span) == *name)
    });
}

/// Returns the output of `--list-extensions` for a format.
pub fn list_extensions(format: &str) -> Result<String> {
    // PDF output goes through another writer, so Pandoc has no extensions for `pdf`.
    let (default, supported) = (format != "pdf")
        .then(|| format_extensions(format))
        .flatten()
        .ok_or_else(|| {
            Error::Option(format!("{format} is not a recognized reader or writer format").into())
        })?;
    let mut names: Vec<(&str, bool)> = supported
        .iter()
        .map(|ext| (ext.name(), default.contains(ext)))
        .collect();
    names.sort_cold_by_key(|(name, _)| {
        EXTENSION_ORDER
            .iter()
            .position(|&span| extension_order_text(span) == *name)
    });
    let mut text = String::new();
    for (name, enabled) in names {
        text.push(if enabled { '+' } else { '-' });
        text.push_str(name);
        text.push('\n');
    }
    Ok(text)
}

/// Returns the name of the default template of an output format.
pub(crate) fn template_name(format: &str) -> String {
    let name = match format {
        "html" => "html5",
        "epub" => "epub3",
        "docx" => "openxml",
        "odt" | "fodt" => "opendocument",
        "docbook" => "docbook5",
        "jats" => "jats_archiving",
        "gfm" | "commonmark" | "commonmark_x" => "commonmark",
        "markdown_strict" | "markdown_phpextra" | "markdown_github" | "markdown_mmd" => "markdown",
        "asciidoctor" | "asciidoc_legacy" => "asciidoc",
        "beamer" => "beamer",
        "bbcode_fluxbb" | "bbcode_hubzilla" | "bbcode_phpbb" | "bbcode_steam"
        | "bbcode_xenforo" => "bbcode",
        other => other,
    };
    if name.is_empty() {
        return "templates/default".to_owned();
    }
    format!("templates/default.{name}")
}

/// Returns a shell completion script for the options of the option table.
///
/// Weavon writes its own scripts. The scripts of Pandoc are GPL text.
pub fn completion_script(shell: Shell) -> String {
    let mut longs = Vec::new();
    let mut shorts = Vec::new();
    for def in crate::opts::OPTIONS {
        longs.extend(def.long_names().map(|name| format!("--{name}")));
        shorts.extend(def.short().chars().map(|c| format!("-{c}")));
    }
    match shell {
        Shell::Bash => format!(
            "# Bash completion for pandoc. Generated by Weavon from its option table.\n\
             _pandoc() {{\n\
             \x20   local cur=\"${{COMP_WORDS[COMP_CWORD]}}\"\n\
             \x20   if [[ \"$cur\" == -* ]]; then\n\
             \x20       COMPREPLY=( $(compgen -W \"{} {}\" -- \"$cur\") )\n\
             \x20   else\n\
             \x20       COMPREPLY=( $(compgen -f -- \"$cur\") )\n\
             \x20   fi\n\
             }}\n\
             complete -o default -F _pandoc pandoc\n",
            shorts.join(" "),
            longs.join(" ")
        ),
        Shell::Zsh => format!(
            "#compdef pandoc\n\
             # Zsh completion for pandoc. Generated by Weavon from its option table.\n\
             _pandoc() {{\n\
             \x20 if [[ $PREFIX == -* ]]; then\n\
             \x20   compadd -- {} {}\n\
             \x20 else\n\
             \x20   _files\n\
             \x20 fi\n\
             }}\n\
             compdef _pandoc pandoc\n",
            shorts.join(" "),
            longs.join(" ")
        ),
        Shell::Fish => {
            let mut text = String::from(
                "# Fish completion for pandoc. Generated by Weavon from its option table.\n",
            );
            for def in crate::opts::OPTIONS {
                text.push_str("complete -c pandoc");
                for c in def.short().chars() {
                    text.push_str(&format!(" -s {c}"));
                }
                for name in def.long_names() {
                    text.push_str(&format!(" -l {name}"));
                }
                if matches!(def.arg(), crate::opts::Arg::Required(_)) {
                    text.push_str(" -r");
                }
                text.push('\n');
            }
            text
        }
    }
}

/// The concise native `weavon --help` front door (~35 lines).
const NATIVE_HELP_START: &str = "\
Weavon converts documents between formats and speaks Pandoc 3.14.

Usage:
  weavon [OPTIONS] [FILES]
  weavon COMMAND [ARGS]
  weavon help [COMMAND]

Quick start:
  weavon notes.md -o notes.html                  Convert Markdown to HTML
  weavon notes.md -o notes.pdf                   Make a PDF (built-in engine, no TeX needed)
  weavon build docs --output-dir site            Convert a folder or book in parallel
  weavon diff old.docx new.docx -o redline.docx  Semantic diff with tracked changes
  weavon setup --as-pandoc                       Use Weavon as a drop-in pandoc 3.14

Commands:
";

const NATIVE_HELP_FOOTER: &str = "\
Run 'weavon --help-all' for all native and Pandoc conversion options,
or 'weavon help COMMAND' (or 'weavon COMMAND --help') for command help.
";

/// The native options in `weavon --help-all`, each with a concise description.
const NATIVE_OPTIONS_HELP: &str = "\
Native options:
  --compat=native|pandoc|pandoc-3.14   Select native or Pandoc 3.14 mode (pandoc-3.13 alias)
  --help-all                           Show all native and Pandoc options
  --diagnostics=human|json|sarif       Format diagnostics as text, JSON, or SARIF
  --loss-report[=human|json|sarif]     Report content dropped or degraded by conversion
  --loss-report-file=PATH              Write the loss report to PATH
  --clean                              Clean markup for LLM and retrieval output
  --main-content                       Extract only the main article from HTML input
  --base-url=URL                       Resolve relative links and images against URL
  --profile=NAME                       Apply a profile from weavon.yaml
  --config=PATH                        Use a specific weavon.yaml project file
  --trust-config                       Trust paths, styles, templates, and filters in weavon.yaml
  --print-config                       Show resolved settings and where each came from
  --no-config                          Ignore weavon.yaml project files
  --output-dir=DIR                     Convert multiple inputs in parallel into DIR
  -j N, --jobs=N                       Worker thread count for batch conversion
  --keep-going                         Continue converting other files after an error
  --emit-llms-txt                      Write llms.txt and llms-full.txt in --output-dir
  --include-root=DIR                   Confine x_include paths to DIR
  --allow-include-outside              Allow x_include paths outside the project root
  --preserve-yaml-types                Preserve plain YAML scalar text in metadata
  --resolve-citations=MODE             Resolve DOI/arXiv/PMID/ISBN keys (off|lockfile|update)
  --citations-lockfile=PATH            Path to the citation resolution lockfile
  --diagram-cache=DIR                  Cache folder for rendered x_diagrams SVGs
  --cache-dir=DIR                      Persistent incremental build cache directory
  --no-cache                           Disable the persistent incremental build cache
  --optimize-assets                    Deduplicate and downscale images during batch builds
  --max-image-width=PX                 Max pixel width for --optimize-assets (default: 1600)
  --pdf-preset=PRESET                  Embedded PDF layout (article|report|book|letter|resume|slides)
  --pdf-standard=STANDARD              PDF archival/accessibility standard (none|a-2b|a-2u|ua-1)
  --pdf-fallback=MODE                  External PDF fallback behavior (off|fragment|document)
  --pdf-prepend=FILE                   Prepend PDF pages before output (repeatable)
  --pdf-append=FILE                    Append PDF pages after output (repeatable)
  --pdf-watermark=TEXT                 Stamp a diagonal watermark across PDF pages
  --pdf-bates=SPEC                     Stamp sequential Bates numbers on PDF pages
  --pdf-check[=STANDARD]               Check PDF/A-2u and PDF/UA-1 compliance (pdfa-2u|pdfua-1|all)
  --docx-live-fields                   Emit live Word REF/SEQ and Zotero citation fields
  --math-svg                           Render TeX math to inline SVG in HTML output
  --offline                            Disable outbound HTTP/HTTPS network access

Pandoc options:
";

fn push_grouped_commands(text: &mut String) {
    use crate::subcommands::Subcommand as S;
    let groups: &[(&str, &[(&str, &str)])] = &[
        (
            "Convert",
            &[
                (
                    "convert",
                    "Convert files or stdin (explicit alias for default action)",
                ),
                (S::Build.name(), S::Build.summary()),
                (S::Watch.name(), S::Watch.summary()),
                (S::Preview.name(), S::Preview.summary()),
                (S::Merge.name(), S::Merge.summary()),
            ],
        ),
        (
            "Check and compare",
            &[
                (S::Lint.name(), S::Lint.summary()),
                (S::Fmt.name(), S::Fmt.summary()),
                (S::Diff.name(), S::Diff.summary()),
                (S::Audit.name(), S::Audit.summary()),
                (S::Inspect.name(), S::Inspect.summary()),
            ],
        ),
        (
            "AI and retrieval",
            &[
                (S::Extract.name(), S::Extract.summary()),
                (S::Chunk.name(), S::Chunk.summary()),
                (S::Redact.name(), S::Redact.summary()),
                (S::Mcp.name(), S::Mcp.summary()),
            ],
        ),
        (
            "Project and setup",
            &[
                (S::Init.name(), S::Init.summary()),
                (S::Doctor.name(), S::Doctor.summary()),
                (S::Setup.name(), S::Setup.summary()),
                (S::Completions.name(), S::Completions.summary()),
                (S::GitSetup.name(), S::GitSetup.summary()),
            ],
        ),
    ];
    for (heading, items) in groups {
        text.push_str(&format!("  {heading}:\n"));
        for (name, summary) in *items {
            text.push_str(&format!("    {name:<13}{summary}\n"));
        }
    }
    text.push_str("  Servers:\n");
    text.push_str(&format!("    {:<13}{}\n", S::Lsp.name(), S::Lsp.summary()));
    if cfg!(feature = "server") {
        let (name, summary) = crate::subcommands::SERVER;
        text.push_str(&format!("    {name:<13}{summary}\n"));
    }
    text.push('\n');
}

/// Returns the concise `weavon --help` front door (~35 lines).
pub(crate) fn native_help() -> String {
    let mut text = String::from(NATIVE_HELP_START);
    push_grouped_commands(&mut text);
    text.push_str(NATIVE_HELP_FOOTER);
    text
}

/// Returns `weavon --help-all`: quick start, grouped commands, all native
/// options with descriptions, and the full Pandoc option table.
pub(crate) fn native_help_all() -> String {
    let mut text = String::from(NATIVE_HELP_START);
    push_grouped_commands(&mut text);
    text.push_str(NATIVE_OPTIONS_HELP);
    let pandoc = crate::opts::help_text();
    text.push_str(pandoc.split_once('\n').map_or("", |(_, options)| options));
    text
}

/// Runs an information command and returns the bytes for standard output.
///
/// Compat mode gives the text of Pandoc 3.13 byte for byte. Native mode
/// adds the subcommands and the native options to `--help`, the native
/// formats to the format lists, and the native extensions to
/// `--list-extensions`.
pub fn run(
    command: &InfoCommand,
    program: &str,
    user_data_dir: &str,
    mode: CompatMode,
) -> Result<Vec<u8>> {
    let native = mode.is_native();
    let text = match command {
        InfoCommand::Help if native => native_help(),
        InfoCommand::Help => crate::opts::help_text(),
        InfoCommand::HelpAll => native_help_all(),
        InfoCommand::Version => short_version_text(program, user_data_dir),
        InfoCommand::ListInputFormats if native => {
            sorted_lines(input_formats(), weavon::formats::native_reader_names())
        }
        InfoCommand::ListInputFormats => INPUT_FORMATS_TEXT.to_owned(),
        InfoCommand::ListOutputFormats if native => {
            sorted_lines(output_formats(), weavon::formats::native_writer_names())
        }
        InfoCommand::ListOutputFormats => OUTPUT_FORMATS_TEXT.to_owned(),
        InfoCommand::ListExtensions(format) => {
            let format = format.as_deref().unwrap_or("markdown");
            let mut text = list_extensions(format)?;
            if native {
                text.push_str(&native_extensions(format));
            }
            text
        }
        InfoCommand::ListHighlightLanguages => HIGHLIGHT_LANGUAGES_TEXT.to_owned(),
        InfoCommand::ListHighlightStyles => lines(HIGHLIGHT_STYLES),
        InfoCommand::Completion(shell) => completion_script(*shell),
        InfoCommand::PrintDefaultTemplate(format) => {
            let format = if native {
                crate::template::default_template_format(format)
            } else {
                format.as_str()
            };
            return subsystem::default_data_file(&template_name(format));
        }
        InfoCommand::PrintDefaultDataFile(name) => return subsystem::default_data_file(name),
        InfoCommand::PrintHighlightStyle(style) => {
            return crate::convert::print_highlight_style(style, |path| {
                weavon::read_real_file_limited(path, weavon_highlight::MAX_THEME_BYTES)
            });
        }
    };
    Ok(text.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_names_pandoc_first_when_the_program_name_is_pandoc() {
        let text = version_text("pandoc", "/h");
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("pandoc 3.14"));
        assert!(lines.next().is_some_and(|l| l.starts_with("Weavon ")));
        assert_eq!(
            lines.next().unwrap(),
            format!("Features: {SERVER_FEATURE} {LUA_FEATURE}")
        );
        assert_eq!(lines.next(), Some("User data directory: /h"));
        assert!(version_text("weavon", "/h").starts_with("weavon "));
        assert!(!short_version_text("pandoc", "/h").contains("Features"));
    }

    #[test]
    fn version_names_the_weavon_copyright_holders() {
        for program in ["pandoc", "weavon"] {
            for text in [
                version_text(program, "/h"),
                short_version_text(program, "/h"),
            ] {
                assert!(!text.contains("MacFarlane"));
                assert!(text.ends_with(COPYRIGHT));
                assert!(COPYRIGHT.starts_with("Copyright (C) 2026 The Weavon contributors.\n"));
            }
        }
    }

    #[test]
    fn commands_print_the_lists_of_pandoc() {
        let text = |c: InfoCommand| {
            String::from_utf8(run(&c, "pandoc", "/h", CompatMode::Pandoc3_14).unwrap_or_default())
                .unwrap_or_default()
        };
        assert!(text(InfoCommand::Help).starts_with(
            "pandoc [OPTIONS] [FILES]\n  -f FORMAT, -r FORMAT  --from=FORMAT, --read=FORMAT\n"
        ));
        assert!(text(InfoCommand::ListInputFormats).starts_with("asciidoc\nbiblatex\n"));
        assert!(text(InfoCommand::ListOutputFormats).starts_with("ansi\nasciidoc\n"));
        assert!(text(InfoCommand::ListHighlightLanguages).starts_with("abc\nabnf\n"));
        assert_eq!(text(InfoCommand::ListHighlightStyles).lines().count(), 8);
        let bash = text(InfoCommand::Completion(Shell::Bash));
        assert!(
            bash.contains(" --from --read ")
                && bash.ends_with("complete -o default -F _pandoc pandoc\n")
        );
        assert!(text(InfoCommand::Completion(Shell::Zsh)).starts_with("#compdef pandoc\n"));
        let fish = text(InfoCommand::Completion(Shell::Fish));
        assert!(fish.contains("complete -c pandoc -s f -s r -l from -l read -r\n"));
        assert_eq!(fish.lines().count(), 110);
        assert!(
            text(InfoCommand::ListExtensions(None))
                .starts_with("-abbreviations\n-alerts\n+all_symbols_escapable\n")
        );
        assert!(text(InfoCommand::Version).contains("User data directory: /h\n"));
        assert!(
            text(InfoCommand::PrintDefaultTemplate("plain".to_owned()))
                .starts_with("$if(titleblock)$")
        );
        assert!(
            run(
                &InfoCommand::PrintDefaultTemplate("json".to_owned()),
                "pandoc",
                "/h",
                CompatMode::Pandoc3_14
            )
            .is_err()
        );
        assert!(text(InfoCommand::PrintHighlightStyle("kate".to_owned())).starts_with("{"));
        assert!(
            run(
                &InfoCommand::PrintHighlightStyle("a.theme".to_owned()),
                "pandoc",
                "/h",
                CompatMode::Pandoc3_14
            )
            .is_err()
        );
        assert!(list_extensions("pdf").is_err());
    }

    #[test]
    fn native_mode_adds_subcommands_formats_and_extensions() {
        let text = |c: InfoCommand, mode: CompatMode| {
            String::from_utf8(run(&c, "weavon", "/h", mode).unwrap_or_default()).unwrap_or_default()
        };
        let compat = text(InfoCommand::Help, CompatMode::Pandoc3_14);
        let native = text(InfoCommand::Help, CompatMode::Native);
        let native_all = text(InfoCommand::HelpAll, CompatMode::Native);
        assert_eq!(compat, crate::opts::help_text());
        assert!(native.starts_with("Weavon converts documents"), "{native}");
        assert!(
            native.lines().count() <= 45,
            "concise native --help should stay compact, got {} lines:\n{native}",
            native.lines().count()
        );
        let (_, pandoc_options) = compat.split_once('\n').unwrap_or_default();
        assert!(native_all.ends_with(pandoc_options));
        assert!(native.find("Quick start:") < native.find("Commands:"));
        assert!(!native.contains("pandoc [OPTIONS]"));
        assert!(!native_all.contains("pandoc [OPTIONS]"));
        assert!(native.contains("weavon --help-all"));
        assert!(native.contains("weavon help COMMAND"));
        // No duplicate `--pdf-engine=embedded` in native options block.
        assert!(!native_all.contains("--pdf-engine=embedded"));
        for word in [
            "Commands:",
            "    completions  Print a shell completion script",
            "    build        Convert many files or multi-target books in parallel",
            "    watch ",
            "    mcp          Run the Model Context Protocol (MCP) server",
            "    lsp          Run the Language Server Protocol (LSP) server",
            "    preview      Start a live preview server with hot reload",
            "    extract      Extract documents or URLs to Markdown, JSON or chunks",
            "    redact       Redact PII, secrets and metadata deterministically",
            "    git-setup    Configure Git textconv diffs for Office and PDF files",
            "    merge        Generate documents in parallel from a template and dataset",
        ] {
            assert!(native.contains(word), "{word}");
            assert!(!compat.contains(word), "{word}");
        }
        for word in [
            "--trust-config",
            "--preserve-yaml-types",
            "--resolve-citations",
            "--citations-lockfile",
            "--diagram-cache",
            "--pdf-preset",
            "--pdf-standard",
            "--pdf-fallback",
            "--docx-live-fields",
            "--math-svg",
        ] {
            assert!(native_all.contains(word), "{word}");
            assert!(!compat.contains(word), "{word}");
        }
        let inputs = text(InfoCommand::ListInputFormats, CompatMode::Native);
        assert!(inputs.lines().any(|line| line == "obsidian"));
        assert_eq!(
            text(InfoCommand::ListInputFormats, CompatMode::Pandoc3_14),
            INPUT_FORMATS_TEXT
        );
        let outputs = text(InfoCommand::ListOutputFormats, CompatMode::Native);
        assert!(outputs.lines().any(|line| line == "llm-markdown"));
        assert_eq!(
            text(InfoCommand::ListOutputFormats, CompatMode::Pandoc3_14),
            OUTPUT_FORMATS_TEXT
        );
        let compat = text(InfoCommand::ListExtensions(None), CompatMode::Pandoc3_14);
        let native = text(InfoCommand::ListExtensions(None), CompatMode::Native);
        assert!(native.starts_with(&compat));
        assert!(native.lines().any(|line| line == "-x_include"), "{native}");
        assert!(native.lines().any(|line| line == "-x_charts"), "{native}");
        assert!(!compat.lines().any(|line| line[1..].starts_with("x_")));
    }

    #[test]
    fn extension_lists_mark_the_default_extensions() {
        let text = list_extensions("json").unwrap_or_default();
        assert_eq!(text, "-east_asian_line_breaks\n");
        assert!(list_extensions("markdown+smart").is_err());
        assert_eq!(template_name("html"), "templates/default.html5");
        assert_eq!(template_name("json"), "templates/default.json");
    }

    #[test]
    fn highlight_languages_and_extension_order_match_pre_pack_fingerprints() {
        assert_eq!(HIGHLIGHT_LANGUAGES_TEXT.lines().count(), 194);
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for lang in HIGHLIGHT_LANGUAGES_TEXT.lines() {
            for byte in lang.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0xc01e_7ec8_9366_7429);
        assert!(HIGHLIGHT_LANGUAGES_TEXT.ends_with('\n'));
        let mut efp: u64 = 0xcbf2_9ce4_8422_2325;
        for &span in &EXTENSION_ORDER {
            let name = EXTENSION_ORDER_TEXT
                .get(usize::from(span.0)..usize::from(span.1))
                .expect("valid span");
            for byte in name.bytes().chain([0xFF]) {
                efp = (efp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(efp, 0x1035_43e6_79ce_b4a9);

        let hash_lines = |text: &str| {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for item in text.lines() {
                for byte in item.bytes().chain([0xFF]) {
                    h = (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
                }
            }
            h
        };
        assert_eq!(input_formats().count(), 52);
        assert_eq!(hash_lines(INPUT_FORMATS_TEXT), 0x993a_dcb9_dc7a_fe42);
        assert_eq!(output_formats().count(), 77);
        assert_eq!(hash_lines(OUTPUT_FORMATS_TEXT), 0xc997_6759_cc72_97ae);
    }
}
