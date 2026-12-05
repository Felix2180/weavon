//! Google Docs HTML normalization for native mode.
//!
//! Google Docs HTML exports and clipboard fragments wrap ordinary prose in
//! generated `.cN` classes, inline `style="..."` spans, `google.com/url?q=...`
//! redirect wrappers, comment superscript anchors (`#cmnt1` / `#cmnt_ref1`),
//! and random heading identifiers (`id="h.xxx"`).
//!
//! In native mode only (never in `--compat=pandoc-3.13`), [`is_google_docs_html`]
//! detects those markers and [`normalize_google_docs_html`] rewrites the token
//! stream into clean semantic HTML before the standard HTML reader parses it.

use std::borrow::Cow;
use std::collections::HashMap;

use weavon_archive::media::decode_percent_bytes;
use weavon_ast::Text;
use weavon_tagsoup::{
    BorrowedTokenKind, BorrowedTokens, escape_into, render_close, render_comment, render_open,
};

/// Maximum open-element stack depth tracked during normalization.
const MAX_STACK_DEPTH: usize = 512;

/// Maximum byte length of a decoded Google redirect target URL.
const MAX_REDIRECT_URL_BYTES: usize = 8_192;

/// Semantic inline formatting derived from Google Docs CSS classes and inline styles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct InlineStyle {
    bold: bool,
    normal_weight: bool,
    italic: bool,
    strike: bool,
    mono: bool,
}

impl InlineStyle {
    fn merge(&mut self, other: Self) {
        if other.bold {
            self.bold = true;
            self.normal_weight = false;
        }
        if other.normal_weight {
            self.normal_weight = true;
            self.bold = false;
        }
        self.italic |= other.italic;
        self.strike |= other.strike;
        self.mono |= other.mono;
    }

    fn semantic_tags(self) -> Vec<&'static str> {
        let mut tags = Vec::new();
        if self.bold && !self.normal_weight {
            tags.push("strong");
        }
        if self.italic {
            tags.push("em");
        }
        if self.strike {
            tags.push("del");
        }
        if self.mono {
            tags.push("code");
        }
        tags
    }
}

/// Returns `true` when `input` carries Google Docs HTML export or clipboard markers.
pub fn is_google_docs_html(input: &str) -> bool {
    if input.contains("docs-internal-guid-")
        || input.contains("google.com/url?q=")
        || input.contains("lst-kix_")
    {
        return true;
    }
    let has_doc_content = input.contains("doc-content") && input.contains("<style");
    if has_doc_content {
        return true;
    }
    let has_gdocs_head = contains_ascii_ci(input, "content=\"text/html; charset=utf-8\"")
        || contains_ascii_ci(input, "content='text/html; charset=utf-8'")
        || (contains_ascii_ci(input, "<style")
            && (input.contains(".c0{") || input.contains(".c1{") || input.contains(".c0 {")));
    if !has_gdocs_head {
        return false;
    }
    input.contains("id=\"h.")
        || input.contains("id='h.")
        || input.contains("id=\"cmnt_ref")
        || input.contains("href=\"#cmnt")
        || input.contains("class=\"c0\"")
        || input.contains("class=\"c1\"")
        || input.contains("class=\"c2\"")
}

/// Rewrites Google Docs HTML into clean semantic HTML before standard parsing.
///
/// The rewrite:
/// - unwraps `google.com/url?q=...` redirect links,
/// - collapses `<span style="...">` and `.cN` class wrappers into semantic
///   `<strong>`, `<em>`, `<del>`, and `<code>` elements while stripping noisy
///   empty/styling spans and `<b id="docs-internal-guid-...">` wrappers,
/// - strips Google Docs comment superscript anchors (`#cmnt1` / `#cmnt_ref1`),
/// - strips random Google Docs heading identifiers (`id="h.xxx"`) so heading
///   auto-identifiers normalize cleanly, and
/// - removes generated `cN` / `doc-content` / `lst-kix_*` classes and inline
///   `style` clutter.
pub fn normalize_google_docs_html(input: &str) -> String {
    let tokens = weavon_tagsoup::tokenize_borrowed(input);
    let css_map = extract_css_styles(&tokens);
    let mut out = String::with_capacity(input.len());

    enum StackEntry {
        /// A normal tag that was emitted verbatim.
        Emit(String),
        /// A rewritten wrapper (e.g. `<span>` or guid `<b>`) whose close tag
        /// emits these closing tags in order (empty means unwrap completely).
        CloseTags {
            source: String,
            emit: Vec<&'static str>,
        },
        /// A skipped subtree (e.g. `<style>` or comment anchor `<sup>`).
        Skip(String),
    }

    let mut stack: Vec<StackEntry> = Vec::new();
    let mut skip_depth: usize = 0;

    let mut idx = 0usize;
    while idx < tokens.tokens.len() {
        let token = &tokens.tokens[idx];
        match &token.kind {
            BorrowedTokenKind::Text(text) => {
                if skip_depth == 0 {
                    escape_into(text, &mut out);
                }
            }
            BorrowedTokenKind::Comment(comment) => {
                if skip_depth == 0 {
                    render_comment(comment, &mut out);
                }
            }
            BorrowedTokenKind::Open(name, attr_range) => {
                let lower = name.to_ascii_lowercase();
                let attrs = tokens.attrs.get(attr_range.as_range()).unwrap_or(&[]);

                if skip_depth > 0 {
                    if !is_void_or_decl(&lower) && stack.len() < MAX_STACK_DEPTH {
                        stack.push(StackEntry::Skip(lower));
                        skip_depth += 1;
                    }
                    idx += 1;
                    continue;
                }

                if lower == "style" {
                    if stack.len() < MAX_STACK_DEPTH {
                        stack.push(StackEntry::Skip(lower));
                        skip_depth = 1;
                    }
                    idx += 1;
                    continue;
                }

                // Strip Google Docs comment anchor superscripts:
                // `<sup><a href="#cmnt1" id="cmnt_ref1">[a]</a></sup>`
                if lower == "sup" && is_comment_sup(&tokens, idx) {
                    if stack.len() < MAX_STACK_DEPTH {
                        stack.push(StackEntry::Skip(lower));
                        skip_depth = 1;
                    }
                    idx += 1;
                    continue;
                }

                // Strip bare comment reference links `<a href="#cmnt..." id="cmnt_ref...">`
                // and back-reference markers `<a href="#cmnt_ref..." id="cmnt...">`.
                if lower == "a" && is_comment_anchor_attrs(attrs) {
                    if stack.len() < MAX_STACK_DEPTH {
                        stack.push(StackEntry::Skip(lower));
                        skip_depth = 1;
                    }
                    idx += 1;
                    continue;
                }

                // Google Docs clipboard wraps whole documents in
                // `<b id="docs-internal-guid-..." style="font-weight:normal;">`.
                if lower == "b" && is_gdocs_guid_b(attrs, &css_map) {
                    if stack.len() < MAX_STACK_DEPTH {
                        stack.push(StackEntry::CloseTags {
                            source: lower,
                            emit: Vec::new(),
                        });
                    }
                    idx += 1;
                    continue;
                }

                if lower == "span" {
                    let style = resolve_inline_style(attrs, &css_map);
                    let semantic = style.semantic_tags();
                    for &tag in &semantic {
                        render_open(tag, &[], &mut out);
                    }
                    if stack.len() < MAX_STACK_DEPTH {
                        let mut close = semantic;
                        close.reverse();
                        stack.push(StackEntry::CloseTags {
                            source: lower,
                            emit: close,
                        });
                    }
                    idx += 1;
                    continue;
                }

                let cleaned = clean_element_attrs(&lower, attrs);
                render_open(name, &cleaned, &mut out);
                if !is_void_or_decl(&lower) && stack.len() < MAX_STACK_DEPTH {
                    stack.push(StackEntry::Emit(lower));
                }
            }
            BorrowedTokenKind::Close(name) => {
                let lower = name.to_ascii_lowercase();
                if let Some(pos) = stack.iter().rposition(|entry| match entry {
                    StackEntry::Emit(tag)
                    | StackEntry::CloseTags { source: tag, .. }
                    | StackEntry::Skip(tag) => tag == &lower,
                }) {
                    while stack.len() > pos {
                        if let Some(entry) = stack.pop() {
                            match entry {
                                StackEntry::Skip(_) => {
                                    skip_depth = skip_depth.saturating_sub(1);
                                }
                                StackEntry::CloseTags { emit, .. } => {
                                    if skip_depth == 0 {
                                        for tag in emit {
                                            render_close(tag, &mut out);
                                        }
                                    }
                                }
                                StackEntry::Emit(tag) => {
                                    if skip_depth == 0 {
                                        render_close(&tag, &mut out);
                                    }
                                }
                            }
                        }
                    }
                } else if skip_depth == 0 && !is_void_or_decl(&lower) {
                    render_close(name, &mut out);
                }
            }
        }
        idx += 1;
    }

    // Close any unclosed semantic wrappers cleanly.
    while let Some(entry) = stack.pop() {
        match entry {
            StackEntry::Skip(_) => {
                skip_depth = skip_depth.saturating_sub(1);
            }
            StackEntry::CloseTags { emit, .. } if skip_depth == 0 => {
                for tag in emit {
                    render_close(tag, &mut out);
                }
            }
            _ => {}
        }
    }

    out
}

/// Unwraps a Google Docs redirect URL (`https://www.google.com/url?q=...&sa=D...`).
///
/// Returns the clean target URL when the input is a Google redirect with a safe
/// `q` query parameter, otherwise returns `href` unchanged.
pub fn unwrap_google_redirect(href: &str) -> Cow<'_, str> {
    let trimmed = href.trim();
    let lower = trimmed.to_ascii_lowercase();
    let is_google_redirect = lower.starts_with("https://www.google.com/url?")
        || lower.starts_with("http://www.google.com/url?")
        || lower.starts_with("https://google.com/url?")
        || lower.starts_with("http://google.com/url?")
        || lower.starts_with("//www.google.com/url?");
    if !is_google_redirect {
        return Cow::Borrowed(href);
    }
    let Some((_, query)) = trimmed.split_once('?') else {
        return Cow::Borrowed(href);
    };
    let mut target: Option<&str> = None;
    for part in query.split('&') {
        let part = part.strip_prefix("amp;").unwrap_or(part);
        if let Some(val) = part.strip_prefix("q=") {
            target = Some(val);
            break;
        }
    }
    let Some(raw) = target.filter(|v| !v.is_empty()) else {
        return Cow::Borrowed(href);
    };
    let Some(bytes) = decode_percent_bytes(raw, MAX_REDIRECT_URL_BYTES) else {
        return Cow::Borrowed(href);
    };
    let Ok(decoded) = String::from_utf8(bytes) else {
        return Cow::Borrowed(href);
    };
    let decoded_trimmed = decoded.trim();
    if decoded_trimmed.is_empty() || is_unsafe_scheme(decoded_trimmed) {
        return Cow::Borrowed(href);
    }
    Cow::Owned(decoded_trimmed.to_owned())
}

fn is_unsafe_scheme(url: &str) -> bool {
    let compact: String = url
        .chars()
        .filter(|c| !c.is_ascii_control() && !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    compact.starts_with("javascript:")
        || compact.starts_with("vbscript:")
        || compact.starts_with("data:")
}

fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|win| win.eq_ignore_ascii_case(n))
}

fn is_void_or_decl(lower: &str) -> bool {
    lower.starts_with(['!', '?'])
        || matches!(
            lower,
            "area"
                | "base"
                | "br"
                | "col"
                | "embed"
                | "hr"
                | "img"
                | "input"
                | "link"
                | "meta"
                | "param"
                | "source"
                | "track"
                | "wbr"
        )
}

fn attr_value<'a>(attrs: &'a [(Cow<'a, str>, Cow<'a, str>)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_ref())
}

fn is_comment_anchor_attrs(attrs: &[(Cow<'_, str>, Cow<'_, str>)]) -> bool {
    let id = attr_value(attrs, "id").unwrap_or("");
    let href = attr_value(attrs, "href").unwrap_or("");
    id.starts_with("cmnt_ref")
        || (id.starts_with("cmnt") && href.starts_with("#cmnt"))
        || (href.starts_with("#cmnt") && id.is_empty() && href.len() > 5)
}

fn is_comment_sup(tokens: &BorrowedTokens<'_>, sup_idx: usize) -> bool {
    let mut i = sup_idx + 1;
    while i < tokens.tokens.len() {
        match &tokens.tokens[i].kind {
            BorrowedTokenKind::Text(t) if t.trim().is_empty() => i += 1,
            BorrowedTokenKind::Open(name, range) if name.eq_ignore_ascii_case("a") => {
                let attrs = tokens.attrs.get(range.as_range()).unwrap_or(&[]);
                return is_comment_anchor_attrs(attrs);
            }
            _ => return false,
        }
    }
    false
}

fn is_gdocs_guid_b(
    attrs: &[(Cow<'_, str>, Cow<'_, str>)],
    css_map: &HashMap<String, InlineStyle>,
) -> bool {
    if attr_value(attrs, "id").is_some_and(|id| id.starts_with("docs-internal-guid-")) {
        return true;
    }
    let style = resolve_inline_style(attrs, css_map);
    style.normal_weight
}

fn resolve_inline_style(
    attrs: &[(Cow<'_, str>, Cow<'_, str>)],
    css_map: &HashMap<String, InlineStyle>,
) -> InlineStyle {
    let mut style = InlineStyle::default();
    if let Some(classes) = attr_value(attrs, "class") {
        for class in classes.split_whitespace() {
            if let Some(&class_style) = css_map.get(class) {
                style.merge(class_style);
            }
        }
    }
    if let Some(inline_css) = attr_value(attrs, "style") {
        style.merge(parse_declarations(inline_css));
    }
    style
}

fn extract_css_styles(tokens: &BorrowedTokens<'_>) -> HashMap<String, InlineStyle> {
    let mut map = HashMap::new();
    let mut in_style = false;
    let mut css_buf = String::new();
    for token in &tokens.tokens {
        match &token.kind {
            BorrowedTokenKind::Open(name, _) if name.eq_ignore_ascii_case("style") => {
                in_style = true;
                css_buf.clear();
            }
            BorrowedTokenKind::Close(name) if name.eq_ignore_ascii_case("style") => {
                in_style = false;
                parse_css_rules(&css_buf, &mut map);
                css_buf.clear();
            }
            BorrowedTokenKind::Text(text) if in_style => {
                css_buf.push_str(text);
            }
            _ => {}
        }
    }
    if in_style && !css_buf.is_empty() {
        parse_css_rules(&css_buf, &mut map);
    }
    map
}

fn parse_css_rules(css: &str, out: &mut HashMap<String, InlineStyle>) {
    let mut rest = css;
    while let Some(open) = rest.find('{') {
        let selectors = rest[..open].trim();
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            break;
        };
        let decls = &after_open[..close];
        let style = parse_declarations(decls);
        if style != InlineStyle::default() {
            for sel in selectors.split(',') {
                let sel = sel.trim();
                // Handle `.c0`, `span.c0`, etc.
                if let Some(class_name) = sel.strip_prefix('.')
                    && is_simple_class_ident(class_name)
                {
                    out.entry(class_name.to_owned())
                        .and_modify(|existing| existing.merge(style))
                        .or_insert(style);
                } else if let Some(class_name) = sel.strip_prefix("span.")
                    && is_simple_class_ident(class_name)
                {
                    out.entry(class_name.to_owned())
                        .and_modify(|existing| existing.merge(style))
                        .or_insert(style);
                }
            }
        }
        rest = &after_open[close + 1..];
    }
}

fn is_simple_class_ident(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn parse_declarations(decls: &str) -> InlineStyle {
    let mut style = InlineStyle::default();
    for decl in decls.split(';') {
        let Some((raw_prop, raw_val)) = decl.split_once(':') else {
            continue;
        };
        let prop = raw_prop.trim().to_ascii_lowercase();
        let val = raw_val
            .trim()
            .trim_end_matches("!important")
            .trim()
            .to_ascii_lowercase();
        match prop.as_str() {
            "font-weight" => {
                if matches!(
                    val.as_str(),
                    "bold" | "bolder" | "600" | "700" | "800" | "900"
                ) {
                    style.bold = true;
                    style.normal_weight = false;
                } else if matches!(val.as_str(), "normal" | "400") {
                    style.normal_weight = true;
                    style.bold = false;
                }
            }
            "font-style" if val == "italic" || val == "oblique" => {
                style.italic = true;
            }
            "text-decoration" | "text-decoration-line" if val.contains("line-through") => {
                style.strike = true;
            }
            "font-family" if is_monospace_font_family(&val) => {
                style.mono = true;
            }
            _ => {}
        }
    }
    style
}

fn is_monospace_font_family(val_lower: &str) -> bool {
    const MONO_FAMILIES: &[&str] = &[
        "courier",
        "roboto mono",
        "consolas",
        "source code",
        "fira code",
        "inconsolata",
        "jetbrains mono",
        "menlo",
        "monaco",
        "monospace",
        "dejavu sans mono",
        "ubuntu mono",
        "ibm plex mono",
    ];
    MONO_FAMILIES.iter().any(|fam| val_lower.contains(fam))
}

fn is_gdocs_noise_class(class: &str) -> bool {
    if let Some(digits) = class.strip_prefix('c')
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    class == "doc-content"
        || class.starts_with("lst-kix_")
        || class.starts_with("li-bullet-")
        || class == "subtitle"
        || class == "title"
}

fn is_gdocs_heading_id(id: &str) -> bool {
    id.starts_with("h.")
        && id.len() > 2
        && id[2..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_heading_tag(lower: &str) -> bool {
    matches!(lower, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn clean_element_attrs(
    tag_lower: &str,
    attrs: &[(Cow<'_, str>, Cow<'_, str>)],
) -> Vec<(Text, Text)> {
    let mut out = Vec::with_capacity(attrs.len());
    for (k, v) in attrs {
        let key_lower = k.to_ascii_lowercase();
        if key_lower == "style" {
            continue;
        }
        if key_lower == "class" {
            let kept: Vec<&str> = v
                .split_whitespace()
                .filter(|cls| !is_gdocs_noise_class(cls))
                .collect();
            if !kept.is_empty() {
                out.push((Text::from("class"), Text::from(kept.join(" "))));
            }
            continue;
        }
        if key_lower == "id" {
            if (is_heading_tag(tag_lower) && is_gdocs_heading_id(v))
                || v.starts_with("docs-internal-guid-")
            {
                continue;
            }
            out.push((Text::from("id"), Text::from(v.as_ref())));
            continue;
        }
        if key_lower == "href" && tag_lower == "a" {
            let unwrapped = unwrap_google_redirect(v);
            out.push((Text::from("href"), Text::from(unwrapped.as_ref())));
            continue;
        }
        out.push((Text::from(k.as_ref()), Text::from(v.as_ref())));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps_google_redirect_urls_and_rejects_unsafe_schemes() {
        assert_eq!(
            unwrap_google_redirect(
                "https://www.google.com/url?q=https%3A%2F%2Fexample.com%2Fdocs%3Fa%3D1%26b%3D2&sa=D&source=editors&ust=1234&usg=AOvVaw123"
            ),
            "https://example.com/docs?a=1&b=2"
        );
        assert_eq!(
            unwrap_google_redirect("https://example.com/plain"),
            "https://example.com/plain"
        );
        // Never unwrap javascript: targets.
        let unsafe_url = "https://www.google.com/url?q=javascript%3Aalert(1)&sa=D";
        assert_eq!(unwrap_google_redirect(unsafe_url), unsafe_url);
    }

    #[test]
    fn detects_google_docs_markers_without_false_positives() {
        assert!(is_google_docs_html(
            r#"<b id="docs-internal-guid-abc123" style="font-weight:normal;"><p>Hi</p></b>"#
        ));
        assert!(is_google_docs_html(
            r#"<a href="https://www.google.com/url?q=https%3A%2F%2Fweavon.org&sa=D">Weavon</a>"#
        ));
        assert!(is_google_docs_html(
            r#"<html><head><meta content="text/html; charset=UTF-8" http-equiv="content-type"><style type="text/css">.c0{font-weight:700}</style></head><body class="c1 doc-content"><h1 id="h.abc123" class="c0">Hi</h1></body></html>"#
        ));
        assert!(!is_google_docs_html(
            r#"<html><head><title>Plain</title></head><body><h1 id="intro">Hello</h1><p class="lead">World</p></body></html>"#
        ));
    }

    #[test]
    fn normalizes_spans_links_comments_and_heading_ids() {
        let html = r##"<html><head><meta content="text/html; charset=UTF-8" http-equiv="content-type"><style type="text/css">.c0{color:#000}.c1{font-weight:700}.c2{font-style:italic}.c3{text-decoration:line-through}.c4{font-family:"Courier New"}</style></head><body class="c0 doc-content"><h1 class="c0" id="h.30j0zll"><span class="c1">Overview</span></h1><p class="c0"><span class="c1">Bold</span> <span class="c2">Italic</span> <span class="c3">Strike</span> <span class="c4">code_fn()</span><sup class="c0"><a href="#cmnt1" id="cmnt_ref1">[a]</a></sup> <a class="c0" href="https://www.google.com/url?q=https%3A%2F%2Fexample.com%2Fguide&sa=D&ust=99">Guide</a></p></body></html>"##;
        let out = normalize_google_docs_html(html);
        assert!(out.contains("<h1><strong>Overview</strong></h1>"), "{out}");
        assert!(out.contains("<strong>Bold</strong>"), "{out}");
        assert!(out.contains("<em>Italic</em>"), "{out}");
        assert!(out.contains("<del>Strike</del>"), "{out}");
        assert!(out.contains("<code>code_fn()</code>"), "{out}");
        assert!(out.contains(r#"href="https://example.com/guide""#), "{out}");
        assert!(!out.contains("cmnt1"), "{out}");
        assert!(!out.contains("cmnt_ref1"), "{out}");
        assert!(!out.contains("class=\"c0\""), "{out}");
        assert!(!out.contains("h.30j0zll"), "{out}");
    }
}
