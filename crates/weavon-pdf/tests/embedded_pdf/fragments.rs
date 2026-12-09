use super::*;

#[test]
fn fragment_fallback_imports_the_compiled_page_as_a_form() {
    let host = FragmentHost::new(fragment_pdf(), &["xelatex"]);
    let mut context = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    context.set_source_date_epoch(Some(1_700_000_000));
    context.set_trusted_pdf_fallback(Some("fragment".into()));
    let pdf = write_embedded_pdf(
        &tikz_document(None),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let body = text(&pdf);
    assert!(
        body.contains(
            "/Subtype /Form /BBox [0 0 200 100] /Matrix [0.005 0 0 0.01 0 0] /Resources <<"
        )
    );
    // The fragment brings its own font objects.
    assert_eq!(body.matches("/FontFile2 ").count(), 2);
    assert!(
        body.contains("/S /Figure")
            && body.contains(&utf16_hex(
                "\\begin{tikzpicture}\\draw (0,0) -- (1,1);\\end{tikzpicture}"
            ))
    );
    assert!(body.contains("(Before.) Tj") && body.contains("(After.) Tj"));
    // The form draws the text of the fragment page with its own fonts.
    let form = raw_streams(&pdf)
        .into_iter()
        .find(|stream| stream.dict.contains("/Subtype /Form"))
        .expect("the form");
    let content = String::from_utf8(inflate(&pdf[form.data])).unwrap();
    assert!(content.contains("BT ") && (content.contains("> Tj") || content.contains("] TJ")));

    // The reader opens the result.
    let read = weavon_pdf::read_pdf(
        &pdf,
        &weavon_core::ReaderOptions::default(),
        &mut Context::pure(),
    );
    assert!(read.is_ok());

    // With no engine, the block warns and the PDF skips it.
    let host = FragmentHost::new(Vec::new(), &[]);
    let mut context = Context::new(Box::new(host));
    let pdf = write_embedded_pdf(
        &tikz_document(None),
        &EmbeddedPdfOptions {
            fallback: Some(PdfFallbackMode::Fragment),
            ..EmbeddedPdfOptions::default()
        },
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    assert_eq!(
        codes(&context),
        ["W_PDF_FRAGMENT_FAILED", "W_PDF_UNSUPPORTED_RAW_LATEX"]
    );
    assert!(
        context.diagnostics()[0]
            .message
            .contains("lualatex is not installed")
    );
}

#[test]
fn fragment_fallback_tries_the_engines_in_order() {
    let host = FragmentHost::new(fragment_pdf(), &["pdflatex"]);
    let log = std::sync::Arc::clone(&host.log);
    let mut context = Context::new(Box::new(host));
    let options = EmbeddedPdfOptions {
        fallback: Some(PdfFallbackMode::Fragment),
        ..EmbeddedPdfOptions::default()
    };
    let header = MetaValue::MetaBlocks(vec![Block::raw_block(
        Format::new("latex"),
        "\\usetikzlibrary{arrows}".into(),
    )]);
    let mut document = tikz_document(None);
    document.meta.0.insert("header-includes".into(), header);
    let pdf = write_embedded_pdf(&document, &options, &mut context).unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let log = log.lock().unwrap().clone();
    let runs: Vec<&str> = log
        .iter()
        .filter(|entry| entry.starts_with("run "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        runs,
        [
            "run lualatex in /tmp/weavon-fragment1",
            "run xelatex in /tmp/weavon-fragment1",
            "run pdflatex in /tmp/weavon-fragment1"
        ]
    );
    let source = log
        .iter()
        .find(|entry| entry.starts_with("write /tmp/weavon-fragment1/fragment.tex"))
        .expect("the fragment source");
    assert!(source.contains("\\documentclass[preview,border=1pt]{standalone}"));
    assert!(source.contains("\\usepackage{tikz}") && source.contains("\\usetikzlibrary{arrows}"));
    assert!(source.contains("objcompresslevel"), "no object streams");
    let args: Vec<&String> = log
        .iter()
        .filter(|entry| entry.starts_with("args "))
        .collect();
    assert_eq!(args.len(), 3);
    for entry in args {
        assert_eq!(
            entry.as_str(),
            "args -no-shell-escape -interaction=nonstopmode -halt-on-error fragment.tex env openin_any=p openout_any=p shell_escape=f"
        );
    }
}

#[test]
fn document_metadata_never_starts_an_external_engine() {
    for mode in ["fragment", "document"] {
        let host = FragmentHost::new(fragment_pdf(), &["lualatex", "xelatex", "pdflatex"]);
        let log = std::sync::Arc::clone(&host.log);
        let mut context = Context::new(Box::new(host)).with_compat(CompatMode::Native);
        let pdf = write_embedded_pdf(
            &tikz_document(Some(mode)),
            &EmbeddedPdfOptions::default(),
            &mut context,
        )
        .unwrap();
        check_structure(&pdf);
        assert!(
            !log.lock()
                .unwrap()
                .iter()
                .any(|entry| entry.starts_with("run ")),
            "metadata pdf-fallback: {mode} ran a process"
        );
        assert_eq!(
            codes(&context),
            ["W_PDF_FALLBACK_UNTRUSTED", "W_PDF_UNSUPPORTED_RAW_LATEX"]
        );
    }
}

#[test]
fn document_fallback_returns_a_structured_error() {
    let mut context = Context::pure();
    let document_mode = EmbeddedPdfOptions {
        fallback: Some(PdfFallbackMode::Document),
        ..EmbeddedPdfOptions::default()
    };
    let error = write_embedded_pdf(&tikz_document(None), &document_mode, &mut context).unwrap_err();
    assert!(
        error.to_string().contains(PDF_FALLBACK_DOCUMENT_CODE),
        "{error}"
    );
    assert_eq!(codes(&context), ["W_PDF_FALLBACK_DOCUMENT"]);
    // A document that the engine can typeset does not fall back.
    let plain = doc(&[], vec![para("Fine.")]);
    assert!(write_embedded_pdf(&plain, &document_mode, &mut Context::pure()).is_ok());
}
