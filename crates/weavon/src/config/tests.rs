use weavon_core::PureHost;

use super::*;

fn host(files: &[(&str, &str)]) -> PureHost {
    let mut host = PureHost::sandboxed();
    for (path, text) in files {
        host.files.insert((*path).into(), text.as_bytes().to_vec());
    }
    host
}

#[test]
fn discovery_walks_up_to_the_project_file() {
    let mut host = host(&[
        ("/home/u/repo/.git/HEAD", "ref"),
        ("/home/u/repo/weavon.yaml", "to: html\n"),
        ("/home/u/repo/docs/guide/page.md", "x"),
    ]);
    assert_eq!(
        discover_config_path("/home/u/repo/docs/guide", &mut host).as_deref(),
        Some("/home/u/repo/weavon.yaml")
    );
}

#[test]
fn discovery_prefers_the_nearest_file_and_the_plain_name() {
    let mut host = host(&[
        ("/r/.git/HEAD", "ref"),
        ("/r/weavon.yaml", "to: html\n"),
        ("/r/docs/.weavon.yaml", "to: pdf\n"),
        ("/r/docs/weavon.yaml", "to: docx\n"),
    ]);
    assert_eq!(
        discover_config_path("/r/docs", &mut host).as_deref(),
        Some("/r/docs/weavon.yaml")
    );
    let mut host = self::host(&[
        ("/r/.git/HEAD", "ref"),
        ("/r/docs/.weavon.yaml", "to: pdf\n"),
    ]);
    assert_eq!(
        discover_config_path("/r/docs/sub", &mut host).as_deref(),
        Some("/r/docs/.weavon.yaml")
    );
}

#[test]
fn discovery_stops_at_the_git_folder() {
    let mut host = host(&[
        ("/outer/weavon.yaml", "to: html\n"),
        ("/outer/repo/.git/HEAD", "ref"),
        ("/outer/repo/docs/a.md", "x"),
    ]);
    assert_eq!(discover_config_path("/outer/repo/docs", &mut host), None);
    let mut host = self::host(&[
        ("/outer/weavon.yaml", "to: html\n"),
        ("/outer/repo/docs/a.md", "x"),
    ]);
    assert_eq!(
        discover_config_path("/outer/repo/docs", &mut host).as_deref(),
        Some("/outer/weavon.yaml")
    );
}

#[test]
fn discovery_of_relative_folders_without_a_working_folder() {
    let mut host = host(&[("weavon.yaml", "to: html\n"), ("docs/a.md", "x")]);
    assert_eq!(
        discover_config_path("docs", &mut host).as_deref(),
        Some("weavon.yaml")
    );
    let mut host = self::host(&[]);
    assert_eq!(discover_config_path("docs", &mut host), None);
}

const PROJECT: &str = "\
from: markdown
to: html
standalone: true
columns: 72
bibliography: refs.bib
filters:
  - number.lua
  - pandoc-crossref
  - {type: lua, path: strip.filter}
metadata:
  title: Guide
  lang: en
  version: 3.10
variables:
  mainfont: Inter
toc: true
profiles:
  pdf:
    to: pdf
    output-file: book.pdf
    metadata:
      lang: de
  llm:
    to: llm-markdown
    clean: true
    main-content: true
    base-url: https://example.com/docs/
    jobs: 4
    keep-going: true
    emit-llms-txt: true
    bibliography: [a.bib, b.bib]
";

#[test]
fn the_top_level_loads_with_origins() {
    let mut host = host(&[("/p/weavon.yaml", PROJECT)]);
    let cfg = load_project_config("/p/weavon.yaml", None, &mut host).unwrap();
    let file = ConfigOrigin::ProjectFile("/p/weavon.yaml".into());
    assert_eq!(cfg.from.as_deref(), Some("markdown"));
    assert_eq!(cfg.to.as_deref(), Some("html"));
    assert_eq!(cfg.standalone, Some(true));
    assert_eq!(cfg.columns, Some(72));
    assert_eq!(cfg.bibliography, ["/p/refs.bib"]);
    assert_eq!(cfg.filters, ["pandoc-crossref"]);
    assert_eq!(cfg.lua_filters, ["/p/number.lua", "/p/strip.filter"]);
    assert_eq!(
        cfg.metadata.get("version").map(String::as_str),
        Some("3.10")
    );
    assert_eq!(
        cfg.variables.get("mainfont").map(String::as_str),
        Some("Inter")
    );
    assert_eq!(cfg.available_profiles, ["llm", "pdf"]);
    assert_eq!(cfg.config_path.as_deref(), Some("/p/weavon.yaml"));
    assert_eq!(cfg.origins.get("to"), Some(&file));
    assert_eq!(cfg.origins.get("metadata.lang"), Some(&file));
}

#[test]
fn a_profile_overrides_the_top_level() {
    let mut host = host(&[("/p/weavon.yaml", PROJECT)]);
    let cfg = load_project_config("/p/weavon.yaml", Some("pdf"), &mut host).unwrap();
    let profile = ConfigOrigin::Profile {
        file: "/p/weavon.yaml".into(),
        name: "pdf".into(),
    };
    let file = ConfigOrigin::ProjectFile("/p/weavon.yaml".into());
    assert_eq!(cfg.to.as_deref(), Some("pdf"));
    assert_eq!(cfg.output_file.as_deref(), Some("/p/book.pdf"));
    assert_eq!(cfg.metadata.get("lang").map(String::as_str), Some("de"));
    assert_eq!(cfg.metadata.get("title").map(String::as_str), Some("Guide"));
    assert_eq!(cfg.origins.get("to"), Some(&profile));
    assert_eq!(cfg.origins.get("metadata.lang"), Some(&profile));
    assert_eq!(cfg.origins.get("metadata.title"), Some(&file));
    assert_eq!(cfg.origins.get("from"), Some(&file));

    let cfg = load_project_config("/p/weavon.yaml", Some("llm"), &mut host).unwrap();
    assert_eq!(cfg.to.as_deref(), Some("llm-markdown"));
    assert_eq!(cfg.clean, Some(true));
    assert_eq!(cfg.main_content, Some(true));
    assert_eq!(cfg.base_url.as_deref(), Some("https://example.com/docs/"));
    assert_eq!(cfg.jobs, Some(4));
    assert_eq!(cfg.keep_going, Some(true));
    assert_eq!(cfg.emit_llms_txt, Some(true));
    assert_eq!(cfg.bibliography, ["/p/a.bib", "/p/b.bib"]);
}

#[test]
fn an_unknown_profile_gets_a_hint() {
    let mut host = host(&[("/p/weavon.yaml", PROJECT)]);
    let error = load_project_config("/p/weavon.yaml", Some("pfd"), &mut host).unwrap_err();
    assert_eq!(
        error,
        Error::Option("/p/weavon.yaml: unknown profile 'pfd'. Did you mean 'pdf'?".into())
    );
    let error = load_project_config("/p/weavon.yaml", Some("zzzzzz"), &mut host).unwrap_err();
    assert_eq!(
        error,
        Error::Option(
            "/p/weavon.yaml: unknown profile 'zzzzzz'. The profiles are: llm, pdf".into()
        )
    );
}

#[test]
fn bad_values_and_files_are_errors() {
    let mut host = host(&[
        ("bad-type.yaml", "columns: wide\n"),
        ("bad-yaml.yaml", "to: [html\n"),
        ("list.yaml", "- a\n- b\n"),
        ("empty.yaml", ""),
    ]);
    let error = load_project_config("bad-type.yaml", None, &mut host).unwrap_err();
    assert_eq!(
        error,
        Error::Option("bad-type.yaml: line 1: `columns` must be a whole number".into())
    );
    assert!(matches!(
        load_project_config("bad-yaml.yaml", None, &mut host),
        Err(Error::Option(_))
    ));
    assert!(matches!(
        load_project_config("list.yaml", None, &mut host),
        Err(Error::Option(_))
    ));
    assert!(matches!(
        load_project_config("missing.yaml", None, &mut host),
        Err(Error::Option(_))
    ));
    let cfg = load_project_config("empty.yaml", None, &mut host).unwrap();
    assert_eq!(cfg.config_path.as_deref(), Some("empty.yaml"));
    assert!(cfg.to.is_none());
}

#[test]
fn print_config_shows_values_and_origins() {
    let mut host = host(&[("/p/weavon.yaml", PROJECT)]);
    let mut cfg = load_project_config("/p/weavon.yaml", Some("pdf"), &mut host).unwrap();
    cfg.columns = Some(100);
    cfg.origins.insert("columns".into(), ConfigOrigin::Cli);
    let text = format_resolved_config(&cfg);
    let expected = "\
# project file: /p/weavon.yaml
# profiles: llm, pdf
from: markdown  # /p/weavon.yaml
to: pdf  # profile pdf in /p/weavon.yaml
standalone: true  # /p/weavon.yaml
output-file: /p/book.pdf  # profile pdf in /p/weavon.yaml
toc: true  # /p/weavon.yaml
columns: 100  # command line
bibliography:  # /p/weavon.yaml
  - /p/refs.bib
filters:  # /p/weavon.yaml
  - pandoc-crossref
lua-filters:  # /p/weavon.yaml
  - /p/number.lua
  - /p/strip.filter
metadata:
  lang: de  # profile pdf in /p/weavon.yaml
  title: Guide  # /p/weavon.yaml
  version: \"3.10\"  # /p/weavon.yaml
variables:
  mainfont: Inter  # /p/weavon.yaml
";
    assert_eq!(text, expected);
    assert!(weavon_yaml::parse_single(&text, weavon_yaml::Limits::default()).is_ok());
    let empty = format_resolved_config(&ResolvedConfig::default());
    assert_eq!(empty, "# project file: none\n");
}

#[test]
fn yaml_text_quotes_when_needed() {
    assert_eq!(yaml_text("plain"), "plain");
    assert_eq!(yaml_text("a: b"), "\"a: b\"");
    assert_eq!(yaml_text("- x"), "\"- x\"");
    assert_eq!(yaml_text(""), "\"\"");
    assert_eq!(yaml_text("say \"hi\""), "say \"hi\"");
    assert_eq!(yaml_text("#tag"), "\"#tag\"");
    assert_eq!(yaml_text("3.10"), "\"3.10\"");
    assert_eq!(yaml_text("true"), "\"true\"");
    assert_eq!(yaml_text("null"), "\"null\"");
}

#[test]
fn discovery_stops_at_the_home_folder() {
    let mut host = host(&[
        ("/home/weavon.yaml", "to: html\n"),
        ("/home/u/docs/a.md", "x"),
    ]);
    host.environment.insert("HOME".into(), "/home/u".into());
    assert_eq!(discover_config_path("/home/u/docs", &mut host), None);
    host.files
        .insert("/home/u/weavon.yaml".into(), b"to: html\n".to_vec());
    assert_eq!(
        discover_config_path("/home/u/docs", &mut host).as_deref(),
        Some("/home/u/weavon.yaml")
    );
}

#[test]
fn relative_paths_start_at_the_folder_of_the_file() {
    let mut host = host(&[(
        "docs/weavon.yaml",
        "filters: [./f.sh, pandoc-crossref, f.lua]\noutput-file: ../out.txt\noutput-dir: site\ncsl: https://x.test/a.csl\nreference-doc: /abs/ref.docx\nbibliography: refs.bib\n",
    )]);
    let cfg = load_project_config("docs/weavon.yaml", None, &mut host).unwrap();
    assert_eq!(cfg.filters, ["docs/f.sh", "pandoc-crossref"]);
    assert_eq!(cfg.lua_filters, ["docs/f.lua"]);
    assert_eq!(cfg.output_file.as_deref(), Some("out.txt"));
    assert_eq!(cfg.output_dir.as_deref(), Some("docs/site"));
    assert_eq!(cfg.csl.as_deref(), Some("https://x.test/a.csl"));
    assert_eq!(cfg.reference_doc.as_deref(), Some("/abs/ref.docx"));
    assert_eq!(cfg.bibliography, ["docs/refs.bib"]);
}

#[test]
fn unsafe_keys_are_reported() {
    let mut host = host(&[("/p/weavon.yaml", PROJECT)]);
    let cfg = load_project_config("/p/weavon.yaml", Some("pdf"), &mut host).unwrap();
    assert_eq!(
        cfg.unsafe_keys_present(),
        ["filters", "output-file", "bibliography"]
    );
    // `filters:` containing only `.lua` entries must report `filters`, not `lua-filters`.
    let mut lua_in_filters_host = self::host(&[("/p/weavon.yaml", "filters:\n  - myfilter.lua\n")]);
    let lua_in_filters =
        load_project_config("/p/weavon.yaml", None, &mut lua_in_filters_host).unwrap();
    assert_eq!(lua_in_filters.unsafe_keys_present(), ["filters"]);
    // Explicit `lua-filters:` still reports `lua-filters`.
    let mut explicit_lua_host =
        self::host(&[("/p/weavon.yaml", "lua-filters:\n  - myfilter.lua\n")]);
    let explicit_lua = load_project_config("/p/weavon.yaml", None, &mut explicit_lua_host).unwrap();
    assert_eq!(explicit_lua.unsafe_keys_present(), ["lua-filters"]);
    let cfg = ResolvedConfig {
        from: Some("markdown+smart+x_include".into()),
        ..ResolvedConfig::default()
    };
    assert_eq!(cfg.unsafe_keys_present(), ["from (x_include)"]);
    assert!(!enables_include("markdown+x_include-x_include"));
    assert_eq!(strip_include("markdown+x_include+smart"), "markdown+smart");
    assert_eq!(strip_include("gfm-smart+X_INCLUDE"), "gfm-smart");
    let chart_cfg = ResolvedConfig {
        from: Some("markdown+x_charts".into()),
        ..ResolvedConfig::default()
    };
    assert_eq!(chart_cfg.unsafe_keys_present(), ["from (x_charts)"]);
    assert!(!enables_charts("markdown+x_charts-x_charts"));
    assert_eq!(strip_charts("markdown+x_charts+smart"), "markdown+smart");
    assert!(ResolvedConfig::default().unsafe_keys_present().is_empty());
}

#[test]
fn compat_is_rejected_and_unknown_keys_warn() {
    let mut host = host(&[
        ("c.yaml", "compat: pandoc-3.14\n"),
        ("u.yaml", "filter: [a.lua]\ntoc: true\nzzzzqq: 1\n"),
    ]);
    let error = load_project_config("c.yaml", None, &mut host).unwrap_err();
    assert!(
        error.to_string().contains("`compat` is not permitted"),
        "{error}"
    );
    let cfg = load_project_config("u.yaml", None, &mut host).unwrap();
    assert_eq!(
        cfg.unknown_key_warnings,
        [
            "u.yaml: line 1: unknown key `filter`. Did you mean `filters`?",
            "u.yaml: line 3: unknown key `zzzzqq`",
        ]
    );
}

#[test]
fn print_config_escapes_control_characters() {
    assert_eq!(yaml_text("a\rb"), "\"a\\rb\"");
    assert_eq!(yaml_text("a\u{1b}b"), "\"a\\x1Bb\"");
    let text = yaml_text("x\r\u{7}y");
    let node = weavon_yaml::parse_single(&text, weavon_yaml::Limits::default()).unwrap();
    assert_eq!(node.scalar_text(), Some("x\r\u{7}y"));
}

#[test]
fn multi_target_book_config_supports_list_and_map_targets() {
    let list_yaml = "\
title: Rust Systems Book
author: Ada Lovelace
output-dir: dist
chapters:
  - ch01.md
  - sub/ch02.md
targets: [pdf, epub, docx, html]
search: true
number-sections: true
";
    let mut h = host(&[("book/weavon.yaml", list_yaml)]);
    let cfg = load_project_config("book/weavon.yaml", None, &mut h).unwrap();
    assert!(cfg.is_multi_target());
    assert!(
        cfg.unknown_key_warnings.is_empty(),
        "{:?}",
        cfg.unknown_key_warnings
    );
    assert_eq!(cfg.title.as_deref(), Some("Rust Systems Book"));
    assert_eq!(cfg.author, ["Ada Lovelace"]);
    assert_eq!(cfg.output_dir.as_deref(), Some("book/dist"));
    assert_eq!(cfg.chapters, ["book/ch01.md", "book/sub/ch02.md"]);
    assert_eq!(cfg.search, Some(true));
    assert_eq!(cfg.number_sections, Some(true));
    let fmts: Vec<&str> = cfg.targets.iter().map(|t| t.format.as_str()).collect();
    assert_eq!(fmts, ["pdf", "epub", "docx", "html"]);

    let map_yaml = "\
title: Architecture Manual
author: [Alice, Bob]
output-dir: build
chapters: [intro.md, deep.md]
targets:
  pdf:
    preset: book
    standard: \"a-2u,ua-1\"
    css: print.css
  html:
    search: true
    css: \"body { margin: 0; }\"
  epub: {}
  docx:
    reference-doc: ref.docx
";
    let mut h = host(&[("proj/weavon.yaml", map_yaml)]);
    let cfg = load_project_config("proj/weavon.yaml", None, &mut h).unwrap();
    assert!(
        cfg.unknown_key_warnings.is_empty(),
        "{:?}",
        cfg.unknown_key_warnings
    );
    assert_eq!(cfg.author, ["Alice", "Bob"]);
    assert_eq!(cfg.targets.len(), 4);
    assert_eq!(cfg.targets[0].format, "pdf");
    assert_eq!(cfg.targets[0].preset.as_deref(), Some("book"));
    assert_eq!(cfg.targets[0].standard.as_deref(), Some("a-2u,ua-1"));
    assert_eq!(cfg.targets[0].css, ["proj/print.css"]);
    assert_eq!(cfg.targets[1].format, "html");
    assert_eq!(cfg.targets[1].search, Some(true));
    assert_eq!(cfg.targets[1].css, ["body { margin: 0; }"]);
    assert_eq!(cfg.targets[2].format, "epub");
    assert_eq!(cfg.targets[3].format, "docx");
    assert_eq!(
        cfg.targets[3].reference_doc.as_deref(),
        Some("proj/ref.docx")
    );
    let printed = format_resolved_config(&cfg);
    assert!(weavon_yaml::parse_single(&printed, weavon_yaml::Limits::default()).is_ok());
}

#[test]
fn unsafe_keys_detect_and_restrict_top_level_and_target_settings() {
    let yaml = "\
template: custom.html
css: style.css
targets:
  html:
    output-file: ../escape.html
    template: t.html
    css: t.css
  docx:
    reference-doc: ref.docx
";
    let mut h = host(&[("proj/weavon.yaml", yaml)]);
    let mut cfg = load_project_config("proj/weavon.yaml", None, &mut h).unwrap();
    assert_eq!(
        cfg.unsafe_keys_present(),
        ["output-file", "reference-doc", "template", "css"]
    );
    cfg.restrict_book_targets();
    assert!(cfg.template.is_none());
    assert!(cfg.css.is_empty());
    assert!(cfg.targets.iter().all(|t| t.output_file.is_none()
        && t.css.is_empty()
        && t.template.is_none()
        && t.reference_doc.is_none()));
    assert!(cfg.unsafe_keys_present().is_empty());
}

#[test]
fn raw_template_keys_include_in_header_and_program_engines_need_trust() {
    let project = "pdf-engine: embedded\ntoc: true\nnumber-sections: true\n\
                   include-in-header: [head.html]\n\
                   variables:\n  header-includes: x\n  title-prefix: T\n\
                   metadata:\n  include-before: y\n\
                   profiles:\n  tex:\n    pdf-engine: xelatex\n";
    let mut host = host(&[("/p/weavon.yaml", project)]);
    let cfg = load_project_config("/p/weavon.yaml", None, &mut host).unwrap();
    assert_eq!(cfg.pdf_engine.as_deref(), Some("embedded"));
    assert_eq!((cfg.toc, cfg.number_sections), (Some(true), Some(true)));
    assert_eq!(cfg.include_in_header, ["/p/head.html"]);
    assert_eq!(
        cfg.unsafe_keys_present(),
        ["include-in-header", "variables.header-includes"]
    );
    let printed = format_resolved_config(&cfg);
    for line in [
        "toc: true  # /p/weavon.yaml\n",
        "number-sections: true  # /p/weavon.yaml\n",
        "pdf-engine: embedded  # /p/weavon.yaml\n",
        "include-in-header:  # /p/weavon.yaml\n  - /p/head.html\n",
    ] {
        assert!(printed.contains(line), "{line}: {printed}");
    }
    let cfg = load_project_config("/p/weavon.yaml", Some("tex"), &mut host).unwrap();
    assert_eq!(cfg.unsafe_keys_present()[1], "pdf-engine");
    assert!(
        cfg.unknown_key_warnings.is_empty(),
        "{:?}",
        cfg.unknown_key_warnings
    );
}

#[test]
fn syntax_definitions_resolve_top_level_and_per_target_and_require_trust() {
    let yaml = "\
syntax-definitions:
  - syntax/custom.xml
targets:
  html:
    syntax_definitions: [syntax/extra.xml]
  pdf: {}
";
    let mut h = host(&[("book/weavon.yaml", yaml)]);
    let mut cfg = load_project_config("book/weavon.yaml", None, &mut h).unwrap();
    assert_eq!(cfg.syntax_definitions, ["book/syntax/custom.xml"]);
    assert_eq!(cfg.targets[0].syntax_definitions, ["book/syntax/extra.xml"]);
    assert!(
        cfg.unknown_key_warnings.is_empty(),
        "{:?}",
        cfg.unknown_key_warnings
    );
    assert_eq!(cfg.unsafe_keys_present(), ["syntax-definitions"]);
    let printed = format_resolved_config(&cfg);
    assert!(
        printed.contains("syntax-definitions:  # book/weavon.yaml\n  - book/syntax/custom.xml\n"),
        "{printed}"
    );
    cfg.restrict_book_targets();
    assert!(cfg.syntax_definitions.is_empty());
    assert!(cfg.targets[0].syntax_definitions.is_empty());
    assert!(cfg.unsafe_keys_present().is_empty());

    // Underscore alias at top level works too.
    let underscore_yaml = "syntax_definitions: syntax/single.xml\n";
    let mut h2 = host(&[("proj/weavon.yaml", underscore_yaml)]);
    let cfg2 = load_project_config("proj/weavon.yaml", None, &mut h2).unwrap();
    assert_eq!(cfg2.syntax_definitions, ["proj/syntax/single.xml"]);
    assert!(cfg2.unknown_key_warnings.is_empty());
}
