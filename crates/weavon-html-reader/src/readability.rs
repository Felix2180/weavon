//! Main content extraction wrappers delegating to `weavon-html-reader-cold`.

use weavon_ast::Pandoc;
use weavon_core::{Context, ReaderOptions, Result, Sources};
use weavon_html_reader_cold::readability::extract;
pub use weavon_html_reader_cold::readability::{MainContentOptions, extract_main_html};

/// Reads HTML and keeps only the main content, with the default settings.
pub fn read_html_main_content(
    sources: &Sources,
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<Pandoc> {
    read_html_main_content_with(sources, options, &MainContentOptions::default(), context)
}

/// Reads HTML and keeps only the main content.
///
/// The function selects the main content of the input, then gives the
/// result to the normal HTML reader. Thus tables, code, math, lists,
/// headings, links, and images have the normal document tree.
pub fn read_html_main_content_with(
    sources: &Sources,
    options: &ReaderOptions,
    main_opts: &MainContentOptions,
    context: &mut Context,
) -> Result<Pandoc> {
    let input = sources.concat();
    let gdocs_cleaned = (context.compat_mode().is_native()
        && crate::gdocs::is_google_docs_html(&input))
    .then(|| crate::gdocs::normalize_google_docs_html(&input));
    let effective = gdocs_cleaned.as_deref().unwrap_or(&input);
    let mut html = {
        let check = || context.check_deadline();
        extract(effective, main_opts, &check)?
    };
    if !html.is_empty() {
        html.push('\n');
    }
    crate::read_html(&html, crate::SOURCE_NAME, options, context)
}

#[cfg(test)]
mod tests {
    use super::*;
    use weavon_ast::json;
    use weavon_core::{Extension, Extensions};

    fn options() -> ReaderOptions {
        let mut options = ReaderOptions::default();
        options.extensions = Extensions::from_list(&[
            Extension::AutoIdentifiers,
            Extension::NativeDivs,
            Extension::NativeSpans,
        ]);
        options
    }

    fn read_main(html: &str) -> Pandoc {
        let mut context = Context::pure();
        read_html_main_content(&Sources::from_text(html), &options(), &mut context)
            .expect("the page reads")
    }

    fn blocks(doc: &Pandoc) -> String {
        json::value_to_json(&doc.blocks)
    }

    const PARAGRAPH: &str = "The tokenizer reads each tag, each comment, and each text run \
        of the input. It never fails, so broken markup becomes text.";

    fn full_page() -> String {
        format!(
            "<!DOCTYPE html><html><head><title>Site | Tokens</title>\
             <style>body {{ color: red }}</style><script>track('x');</script></head>\
             <body><header role=\"banner\"><a href=\"/\">SiteLogo</a></header>\
             <nav><ul><li><a href=\"/a\">NavHome</a></li><li><a href=\"/b\">NavBlog</a></li></ul></nav>\
             <div class=\"cookie-banner\">CookieNotice we use cookies, accept them all.\
             <button>AcceptAll</button></div>\
             <main><article><h1>How tokens work</h1><p>{PARAGRAPH}</p>\
             <h2>Code</h2><pre><code>let x = 1;</code></pre>\
             <p>See <a href=\"https://example.com/spec\">the spec</a> for details, \
             and more, and more.</p>\
             <table><tr><th>Name</th><th>Kind</th></tr><tr><td>p</td><td>block</td></tr></table>\
             <p>{PARAGRAPH}</p></article></main>\
             <aside class=\"sidebar\"><h3>SidebarTitle</h3><p>SidebarText, with commas, many.</p></aside>\
             <div class=\"newsletter-popup\" style=\"display: none\">NewsletterText</div>\
             <footer><p>FooterText copyright.</p></footer></body></html>"
        )
    }

    #[test]
    fn a_full_page_keeps_only_the_article() {
        let doc = read_main(&full_page());
        let text = blocks(&doc);
        for gone in [
            "SiteLogo",
            "NavHome",
            "CookieNotice",
            "AcceptAll",
            "SidebarTitle",
            "SidebarText",
            "NewsletterText",
            "FooterText",
            "track",
            "color",
        ] {
            assert!(!text.contains(gone), "{gone} stays in {text}");
        }
        for kept in [
            "\"Header\",\"c\":[1",
            "How",
            "\"Header\",\"c\":[2",
            "CodeBlock",
            "let x = 1;",
            "https://example.com/spec",
            "Table",
            "block",
            "tokenizer",
        ] {
            assert!(text.contains(kept), "{kept} is missing in {text}");
        }
        // The article has an `<h1>`, so the title is not necessary.
        assert!(!doc.meta.0.contains_key("title"));
    }

    #[test]
    fn the_title_stays_when_the_content_has_no_h1() {
        let page = format!(
            "<html><head><title>Real &amp; Title</title></head><body>\
             <nav><a href=\"/\">Home</a></nav><article><p>{PARAGRAPH}</p><p>{PARAGRAPH}</p>\
             </article></body></html>"
        );
        let doc = read_main(&page);
        let title = format!("{:?}", doc.meta.0.get("title"));
        assert!(title.contains("Real"), "{title}");
        assert!(!blocks(&doc).contains("Home"));

        let options = MainContentOptions {
            preserve_title: false,
            ..MainContentOptions::default()
        };
        let html = extract_main_html(&page, &options);
        assert!(!html.contains("Title"), "{html}");
        assert!(html.contains("tokenizer"));
    }

    #[test]
    fn text_density_selects_the_article_div_in_div_soup() {
        let links: String = (0..30)
            .map(|n| format!("<li><a href=\"/p/{n}\">Related link number {n}, more</a></li>"))
            .collect();
        let page = format!(
            "<html><body><div id=\"top\"><span>BrandName</span></div>\
             <div class=\"wrapper\"><div class=\"widgets\"><ul>{links}</ul></div>\
             <div class=\"x1\"><h2>The real story</h2><p>{PARAGRAPH}</p><p>{PARAGRAPH}</p>\
             <p>{PARAGRAPH}</p></div></div>\
             <div class=\"bottom\">Small print</div></body></html>"
        );
        let html = extract_main_html(&page, &MainContentOptions::default());
        assert!(html.contains("The real story"), "{html}");
        assert!(html.contains("tokenizer"));
        for gone in ["Related link", "BrandName", "Small print"] {
            assert!(!html.contains(gone), "{gone} stays in {html}");
        }
    }

    #[test]
    fn a_short_fragment_keeps_its_content() {
        let doc = read_main("<p>Hello world</p>");
        assert_eq!(
            blocks(&doc),
            "[{\"t\":\"Para\",\"c\":[{\"t\":\"Str\",\"c\":\"Hello\"},{\"t\":\"Space\"},\
             {\"t\":\"Str\",\"c\":\"world\"}]}]"
        );
        assert_eq!(
            extract_main_html("<p>Hello world</p>", &MainContentOptions::default()),
            "<p>Hello world</p>"
        );
        assert_eq!(extract_main_html("", &MainContentOptions::default()), "");
    }

    #[test]
    fn a_page_of_navigation_only_keeps_the_navigation() {
        let html = extract_main_html(
            "<nav><a href=\"/a\">Only links</a></nav><footer>Only footer</footer>",
            &MainContentOptions::default(),
        );
        assert!(
            html.contains("Only links") && html.contains("Only footer"),
            "{html}"
        );
    }

    #[test]
    fn a_positive_name_protects_an_element() {
        let page = format!(
            "<body><div class=\"post-content share-target\"><p>{PARAGRAPH}</p><p>{PARAGRAPH}</p></div>\
             <div class=\"share-bar\">ShareText</div><div class=\"stock-ticker\">\
             <p>{PARAGRAPH}</p></div></body>"
        );
        let html = extract_main_html(&page, &MainContentOptions::default());
        assert!(html.contains("tokenizer"), "{html}");
        assert!(!html.contains("ShareText"), "{html}");
    }

    #[test]
    fn hidden_elements_go() {
        for hidden in [
            "hidden",
            "aria-hidden=\"TRUE\"",
            "style=\"visibility : hidden\"",
        ] {
            let page = format!("<p>{PARAGRAPH}</p><div {hidden}>HiddenText</div>");
            let html = extract_main_html(&page, &MainContentOptions::default());
            assert!(!html.contains("HiddenText"), "{hidden}: {html}");
            assert!(html.contains("tokenizer"));
        }
    }

    #[test]
    fn the_extraction_is_deterministic() {
        let page = full_page();
        let first = extract_main_html(&page, &MainContentOptions::default());
        assert_eq!(
            first,
            extract_main_html(&page, &MainContentOptions::default())
        );
    }

    #[test]
    fn deep_and_large_input_stays_bounded() {
        let depth = 100_000;
        let page = format!(
            "{}<p>{PARAGRAPH}</p>{}",
            "<div>".repeat(depth),
            "</div>".repeat(depth)
        );
        let html = extract_main_html(&page, &MainContentOptions::default());
        assert!(html.contains("tokenizer"));
        assert!(html.len() <= page.len());

        let unclosed = "<section><li><td><p>x".repeat(50_000);
        let html = extract_main_html(&unclosed, &MainContentOptions::default());
        assert!(html.len() <= unclosed.len() * 2);

        let wide = format!("<p>{PARAGRAPH}</p>").repeat(600_000 / PARAGRAPH.len());
        let html = extract_main_html(&wide, &MainContentOptions::default());
        assert!(html.contains("tokenizer"));
    }

    #[test]
    fn the_reader_checks_the_deadline() {
        let mut context = Context::pure();
        context.set_deadline(Some(std::time::Instant::now()));
        let result =
            read_html_main_content(&Sources::from_text(full_page()), &options(), &mut context);
        assert!(result.is_err());

        let deep = "<div>".repeat(20_000);
        let calls = std::cell::Cell::new(0);
        let check = || {
            calls.set(calls.get() + 1);
            Ok(())
        };
        extract(&deep, &MainContentOptions::default(), &check).expect("no deadline");
        assert!(calls.get() > 20_000 / weavon_html_reader_cold::readability::CHECK_EVERY);
    }

    #[test]
    fn the_html_reader_is_unchanged() {
        let page =
            format!("<nav><a href=\"/\">Home</a></nav><article><p>{PARAGRAPH}</p></article>");
        let mut context = Context::pure();
        let plain = crate::read_html(&page, "", &options(), &mut context).expect("reads");
        assert!(blocks(&plain).contains("Home"));
        assert!(!blocks(&read_main(&page)).contains("Home"));
    }
}
