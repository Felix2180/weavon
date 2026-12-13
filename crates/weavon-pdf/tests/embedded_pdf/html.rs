use super::*;

fn raw_block(text: &str) -> Block {
    Block::raw_block(Format::new("html"), text.into())
}

fn logo() -> Vec<u8> {
    png_rows(2, 2, &[vec![10, 20, 30, 40, 50, 60]], 0)
}

fn native_media(files: &[(&str, &[u8])]) -> Context {
    let mut context = media_context(files);
    context.set_compat_mode(CompatMode::Native);
    context
}

/// The raw HTML document of the Markdown reader with
/// `-markdown_in_html_blocks-native_divs`, as the reader gives it.
fn html_document() -> Pandoc {
    doc(
        &[],
        vec![
            raw_block(
                "<div class=\"wrap\">\n<figure id=\"a\"><img src=\"logo.png\" alt=\"one\" \
                 width=\"24\"><figcaption>Cap <b>bold</b></figcaption></figure>\n</div>",
            ),
            Block::Para(vec![
                Inline::Str("Go".into()),
                Inline::Space,
                raw_html("<a href=\"#a\">"),
                Inline::Str("here".into()),
                Inline::Space,
                Inline::Emph(words("now")),
                raw_html("</a>"),
                Inline::Space,
                raw_html("<IMG SRC=\"logo.png\" ALT=\"A &amp; B\" WIDTH=\"24\">"),
            ]),
            raw_block(
                "<table><thead><tr><th>Head</th><th>Other</th></tr></thead><tbody>\
                 <tr><th scope=\"row\">Row</th><td rowspan=\"2\">Tall</td></tr>\
                 <tr><td>Last</td></tr></tbody></table>",
            ),
        ],
    )
}

#[test]
fn native_mode_draws_common_raw_html_as_document_structure() {
    let mut context = native_media(&[("logo.png", &logo())]);
    let pdf = render_with(&html_document(), &mut context);
    let body = text(&pdf);
    assert!(codes(&context).is_empty(), "{:?}", codes(&context));
    for needle in [
        "/S /Figure",
        "/S /Caption",
        "/S /Link",
        "/S /Table",
        "/O /Table /Scope /Column",
        "/O /Table /Scope /Row",
        "/RowSpan 2",
    ] {
        assert!(body.contains(needle), "{needle}");
    }
    assert_eq!(body.matches("/S /TH").count(), 3);
    assert_eq!(body.matches("/Border [0 0 0] /Dest [").count(), 1);
    for alt in ["one", "A & B"] {
        assert!(body.contains(&format!("/Alt {}", utf16_hex(alt))), "{alt}");
    }
    assert_eq!(image_objects(&pdf).len(), 1, "both images share one object");
    let words = extracted_text(&pdf);
    for word in [
        "Cap", "bold", "Go", "here", "now", "Head", "Row", "Tall", "Last",
    ] {
        assert!(words.contains(word), "{word}: {words}");
    }
}

#[test]
fn compat_mode_keeps_raw_html_as_raw() {
    let mut context = media_context(&[("logo.png", &logo())]);
    let pdf = render_with(&html_document(), &mut context);
    let body = text(&pdf);
    assert!(!body.contains("/S /Table"));
    assert!(!body.contains("/Alt "));
    assert!(codes(&context).contains(&"W_PDF_RAW_HTML_IGNORED".to_owned()));
}

#[test]
fn an_empty_alt_draws_the_image_as_an_artifact() {
    let decorative = doc(
        &[],
        vec![Block::Para(vec![raw_html(
            "<img src=\"logo.png\" alt=\"\">",
        )])],
    );
    let mut context = native_media(&[("logo.png", &logo())]);
    let pdf = render_with(&decorative, &mut context);
    let body = text(&pdf);
    assert!(!body.contains("/S /Figure"));
    assert_eq!(image_objects(&pdf).len(), 1);
    assert!(
        content_streams(&pdf)
            .iter()
            .any(|s| s.contains("/Artifact BMC"))
    );

    let missing = doc(
        &[],
        vec![Block::Para(vec![raw_html("<img src=\"logo.png\">")])],
    );
    let mut context = native_media(&[("logo.png", &logo())]);
    let pdf = render_with(&missing, &mut context);
    let body = text(&pdf);
    assert!(
        body.contains("/S /Figure"),
        "a missing alt is not decoration"
    );
    assert!(!body.contains("/Alt "));
    assert!(
        !content_streams(&pdf)
            .iter()
            .any(|s| s.contains("/Artifact BMC"))
    );
}

#[test]
fn html_images_load_through_the_host_with_its_rules() {
    let document = doc(
        &[],
        vec![Block::Para(vec![
            raw_html("<img src=\"pics/logo.png\" alt=\"local\">"),
            raw_html("<img src=\"https://example.org/x.png\" alt=\"remote\">"),
            raw_html("<img src=\"missing.png\" alt=\"gone\">"),
        ])],
    );
    let mut host = PureHost::sandboxed();
    host.files.insert("pics/logo.png".into(), logo());
    let mut context = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    let pdf = render_with(&document, &mut context);
    assert_eq!(image_objects(&pdf).len(), 1);
    let fallbacks = codes(&context)
        .iter()
        .filter(|code| *code == "W_PDF_IMAGE_FALLBACK")
        .count();
    assert_eq!(fallbacks, 2);
    let words = extracted_text(&pdf);
    assert!(
        words.contains("[remote]") && words.contains("[gone]"),
        "{words}"
    );
}

#[test]
fn unsupported_tags_keep_their_text_and_their_warning() {
    let document = doc(
        &[],
        vec![raw_block(
            "<div><section>Kept</section> <abbr title=\"x\">HTML</abbr>\
             <script>hidden()</script> <a href=\"javascript:run()\">Plain</a></div>",
        )],
    );
    let mut context = native_media(&[]);
    let pdf = render_with(&document, &mut context);
    let ignored: Vec<_> = context
        .diagnostics()
        .iter()
        .filter(|d| d.code == "W_PDF_RAW_HTML_IGNORED")
        .collect();
    assert_eq!(ignored.len(), 1);
    for tag in ["section", "abbr", "script"] {
        assert!(ignored[0].message.contains(tag), "{}", ignored[0].message);
    }
    let words = extracted_text(&pdf);
    for word in ["Kept", "HTML", "Plain"] {
        assert!(words.contains(word), "{word}: {words}");
    }
    assert!(!words.contains("hidden"), "{words}");
    assert!(!text(&pdf).contains("/Subtype /Link"));
}

#[test]
fn html_table_cells_keep_spans_classes_and_styles() {
    let document = doc(
        &[],
        vec![raw_block(
            "<table><tr><th colspan=\"2\" style=\"text-align: right\">Wide</th></tr>\
             <tr><td class=\"x\">a</td><td>b</td></tr><tfoot><tr><td>f</td><td>g</td></tr>\
             </tfoot></table>",
        )],
    );
    let mut context = native_media(&[]);
    let pdf = render_with(&document, &mut context);
    let body = text(&pdf);
    assert!(
        body.contains("/O /Table /Scope /Column /ColSpan 2"),
        "{body}"
    );
    assert_eq!(body.matches("/S /TD").count(), 4);
    let words = extracted_text(&pdf);
    for word in ["Wide", "a", "b", "f", "g"] {
        assert!(words.contains(word), "{word}: {words}");
    }
}

#[test]
fn a_formula_inside_raw_html_keeps_the_path_of_the_read_tree() {
    let document = doc(
        &[],
        vec![
            raw_block("<div class=\"note\">"),
            Block::Para(vec![
                Inline::Str("See".into()),
                Inline::Space,
                math(weavon_ast::MathType::InlineMath, r"\frac{a"),
            ]),
            raw_block("</div>"),
        ],
    );
    let mut context = native_media(&[]);
    render_with(&document, &mut context);
    let index = context
        .diagnostics()
        .iter()
        .position(|diagnostic| diagnostic.code == "W_PDF_MATH_FALLBACK")
        .expect("a math fallback");
    let path = context
        .diagnostic_node(index)
        .expect("the node of the formula");
    assert_eq!(path.indices(), [1, 2]);
}
