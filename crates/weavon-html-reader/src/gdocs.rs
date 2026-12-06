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
use weavon_ast::{Inline, Text};
use weavon_core::shared::{IdentifierSet, auto_identifier};
use weavon_core::{Extension, Extensions};
use weavon_tagsoup::{
    BorrowedTokenKind, BorrowedTokens, escape_into, render_close, render_comment, render_open,
};

/// Maximum open-element stack depth tracked during normalization.
const MAX_STACK_DEPTH: usize = 512;

/// Maximum byte length of a decoded Google redirect target URL.
const MAX_REDIRECT_URL_BYTES: usize = 8_192;

/// Semantic inline formatting derived from Google Docs CSS classes and inline styles.
///
/// Uses tri-state `Option<bool>` fields so an inline declaration such as
/// `font-style: normal` or `font-weight: 400` clears an inherited class style.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct InlineStyle {
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    mono: Option<bool>,
}

impl InlineStyle {
    fn merge(&mut self, other: Self) {
        if other.bold.is_some() {
            self.bold = other.bold;
        }
        if other.italic.is_some() {
            self.italic = other.italic;
        }
        if other.strike.is_some() {
            self.strike = other.strike;
        }
        if other.mono.is_some() {
            self.mono = other.mono;
        }
    }

    fn semantic_tags(self) -> Vec<&'static str> {
        let mut tags = Vec::new();
        if self.bold == Some(true) {
            tags.push("strong");
        }
        if self.italic == Some(true) {
            tags.push("em");
        }
        if self.strike == Some(true) {
            tags.push("del");
        }
        if self.mono == Some(true) {
            tags.push("code");
        }
        tags
    }
}

/// Returns `true` when `input` carries real Google Docs HTML export or clipboard markers.
///
/// Ordinary HTML pages that merely contain a `google.com/url?q=` redirect link
/// or mention marker substrings in body text or HTML comments are NOT classified
/// as Google Docs HTML so their styles and markup stay intact.
pub fn is_google_docs_html(input: &str) -> bool {
    #[inline(always)]
    fn has_zero_byte_raw(x: u64) -> u64 {
        x.wrapping_sub(0x0101_0101_0101_0101) & !x
    }

    const DASH: u64 = u64::from_le_bytes([b'-'; 8]);
    const UNDERSCORE: u64 = u64::from_le_bytes([b'_'; 8]);
    const LT: u64 = u64::from_le_bytes([b'<'; 8]);
    const SEMI: u64 = u64::from_le_bytes([b';'; 8]);

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut has_candidate = false;

    let check_at = |i: usize, has_candidate: &mut bool| -> bool {
        match bytes[i] {
            b'-' => {
                if i >= 13
                    && i + 6 <= len
                    && bytes[i + 1] == b'g'
                    && &bytes[i + 1..i + 6] == b"guid-"
                    && &bytes[i - 13..i] == b"docs-internal"
                {
                    *has_candidate = true;
                    return true;
                }
            }
            b'_' => {
                if i >= 7 && bytes[i - 1] == b'x' && &bytes[i - 7..i] == b"lst-kix" {
                    *has_candidate = true;
                    return true;
                }
            }
            b'<' => {
                if i + 6 <= len
                    && (bytes[i + 1] | 0x20) == b's'
                    && bytes[i + 1..i + 6].eq_ignore_ascii_case(b"style")
                {
                    *has_candidate = true;
                    return true;
                }
            }
            b';' if i >= 18
                && i + 16 <= len
                && bytes[i + 1] == b' '
                && matches!(bytes[i - 10], b'"' | b'\'')
                && bytes[i + 15] == bytes[i - 10]
                && bytes[i + 1..i + 15].eq_ignore_ascii_case(b" charset=utf-8")
                && bytes[i - 9..i].eq_ignore_ascii_case(b"text/html")
                && bytes[i - 18..i - 10].eq_ignore_ascii_case(b"content=") =>
            {
                *has_candidate = true;
                return true;
            }
            _ => {}
        }
        false
    };

    let (chunks, tail) = bytes.as_chunks::<8>();
    let mut base = 0usize;
    'scan: for chunk in chunks {
        let w = u64::from_le_bytes(*chunk);
        let mut mask = (has_zero_byte_raw(w ^ DASH)
            | has_zero_byte_raw(w ^ UNDERSCORE)
            | has_zero_byte_raw(w ^ LT)
            | has_zero_byte_raw(w ^ SEMI))
            & 0x8080_8080_8080_8080;
        while mask != 0 {
            let offset = (mask.trailing_zeros() >> 3) as usize;
            if check_at(base + offset, &mut has_candidate) {
                break 'scan;
            }
            mask &= mask - 1;
        }
        base += 8;
    }
    if !has_candidate {
        for offset in 0..tail.len() {
            if check_at(base + offset, &mut has_candidate) {
                break;
            }
        }
    }
    if !has_candidate {
        return false;
    }
    verify_google_docs_tokens(input)
}

/// Verifies candidate Google Docs markers against the tokenized HTML structure
/// so body text and comments cannot trigger normalization.
fn verify_google_docs_tokens(input: &str) -> bool {
    let (tokens, _) = weavon_tagsoup::tokenize_compact(input);
    let mut in_style = false;
    let mut has_style_tag = false;
    let mut has_utf8_meta = false;
    let mut has_doc_content = false;
    let mut has_gdocs_css = false;
    let mut has_gdocs_struct = false;
    let mut has_c_class = false;
    let mut has_google_redirect = false;

    for token in &tokens.tokens {
        match token.kind() {
            weavon_tagsoup::CompactKind::Open => {
                let name = tokens.resolve(input, token.text);
                if name.eq_ignore_ascii_case("style") {
                    in_style = true;
                    has_style_tag = true;
                }
                let is_meta = name.eq_ignore_ascii_case("meta");
                for attr in tokens
                    .attrs
                    .get(token.attr_range().as_range())
                    .unwrap_or(&[])
                {
                    let key = tokens.resolve(input, attr.key);
                    let val = tokens.resolve(input, attr.value);
                    if key.eq_ignore_ascii_case("id") {
                        if val.starts_with("docs-internal-guid-") {
                            return true;
                        }
                        if is_gdocs_heading_id(val) || val.starts_with("cmnt_ref") {
                            has_gdocs_struct = true;
                        }
                    } else if key.eq_ignore_ascii_case("class") {
                        for cls in val.split_whitespace() {
                            if cls.starts_with("lst-kix_") {
                                return true;
                            }
                            if cls == "doc-content" {
                                has_doc_content = true;
                            } else if matches!(cls, "c0" | "c1" | "c2") {
                                has_c_class = true;
                            }
                        }
                    } else if key.eq_ignore_ascii_case("href") {
                        if val.starts_with("#cmnt") {
                            has_gdocs_struct = true;
                        } else if val.contains("google.com/url?q=") {
                            has_google_redirect = true;
                        }
                    } else if is_meta
                        && key.eq_ignore_ascii_case("content")
                        && val.trim().eq_ignore_ascii_case("text/html; charset=utf-8")
                    {
                        has_utf8_meta = true;
                    }
                }
            }
            weavon_tagsoup::CompactKind::Close => {
                if tokens
                    .resolve(input, token.text)
                    .eq_ignore_ascii_case("style")
                {
                    in_style = false;
                }
            }
            weavon_tagsoup::CompactKind::Text if in_style => {
                let css = tokens.resolve(input, token.text);
                if css.contains("lst-kix_") {
                    return true;
                }
                if css.contains("doc-content") {
                    has_doc_content = true;
                }
                if css.contains(".c0{") || css.contains(".c1{") || css.contains(".c0 {") {
                    has_gdocs_css = true;
                }
            }
            weavon_tagsoup::CompactKind::Text | weavon_tagsoup::CompactKind::Comment => {}
        }
    }

    if has_style_tag && has_doc_content {
        return true;
    }
    if !has_gdocs_css && !has_utf8_meta {
        return false;
    }
    if has_gdocs_struct {
        return true;
    }
    has_gdocs_css && (has_c_class || has_google_redirect)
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
    let heading_id_map = extract_heading_id_map(&tokens);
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

                let cleaned = clean_element_attrs(&lower, attrs, &heading_id_map);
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
    resolve_inline_style(attrs, css_map).bold == Some(false)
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
                    style.bold = Some(true);
                } else if matches!(
                    val.as_str(),
                    "normal" | "lighter" | "100" | "200" | "300" | "400" | "500"
                ) {
                    style.bold = Some(false);
                }
            }
            "font-style" => {
                if val == "italic" || val == "oblique" {
                    style.italic = Some(true);
                } else if val == "normal" {
                    style.italic = Some(false);
                }
            }
            "text-decoration" | "text-decoration-line" => {
                if val.contains("line-through") {
                    style.strike = Some(true);
                } else if matches!(val.as_str(), "none" | "underline" | "overline") {
                    style.strike = Some(false);
                }
            }
            "font-family" if !val.is_empty() => {
                style.mono = Some(is_monospace_font_family(&val));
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

fn extract_heading_id_map(tokens: &BorrowedTokens<'_>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut ids = IdentifierSet::new();
    let auto_ext = Extensions::from_list(&[Extension::AutoIdentifiers]);
    let mut skip_stack: Vec<String> = Vec::new();
    let mut idx = 0usize;

    while idx < tokens.tokens.len() {
        match &tokens.tokens[idx].kind {
            BorrowedTokenKind::Open(name, range) => {
                let lower = name.to_ascii_lowercase();
                let attrs = tokens.attrs.get(range.as_range()).unwrap_or(&[]);
                if !skip_stack.is_empty() {
                    if !is_void_or_decl(&lower) && skip_stack.len() < MAX_STACK_DEPTH {
                        skip_stack.push(lower);
                    }
                    idx += 1;
                    continue;
                }
                if lower == "style"
                    || (lower == "sup" && is_comment_sup(tokens, idx))
                    || (lower == "a" && is_comment_anchor_attrs(attrs))
                {
                    skip_stack.push(lower);
                    idx += 1;
                    continue;
                }
                if is_heading_tag(&lower) {
                    let raw_id = attr_value(attrs, "id");
                    if let Some(explicit) = raw_id
                        && !explicit.is_empty()
                        && !is_gdocs_heading_id(explicit)
                        && !explicit.starts_with("docs-internal-guid-")
                    {
                        ids.register(explicit);
                    } else {
                        let text = collect_heading_text(tokens, idx, &lower);
                        let inlines = plain_text_inlines(&text);
                        let base = auto_identifier(&inlines, auto_ext);
                        let slug = ids.unique(&base);
                        if let Some(gdocs_id) = raw_id
                            && is_gdocs_heading_id(gdocs_id)
                        {
                            map.insert(gdocs_id.to_owned(), slug.into_string());
                        }
                    }
                }
            }
            BorrowedTokenKind::Close(name) => {
                let lower = name.to_ascii_lowercase();
                if let Some(pos) = skip_stack.iter().rposition(|tag| tag == &lower) {
                    skip_stack.truncate(pos);
                }
            }
            BorrowedTokenKind::Text(_) | BorrowedTokenKind::Comment(_) => {}
        }
        idx += 1;
    }
    map
}

fn collect_heading_text(tokens: &BorrowedTokens<'_>, start: usize, heading_tag: &str) -> String {
    let mut text = String::new();
    let mut skip_stack: Vec<String> = Vec::new();
    let mut i = start + 1;
    while i < tokens.tokens.len() {
        match &tokens.tokens[i].kind {
            BorrowedTokenKind::Open(name, range) => {
                let lower = name.to_ascii_lowercase();
                let attrs = tokens.attrs.get(range.as_range()).unwrap_or(&[]);
                if !skip_stack.is_empty() {
                    if !is_void_or_decl(&lower) && skip_stack.len() < MAX_STACK_DEPTH {
                        skip_stack.push(lower);
                    }
                    i += 1;
                    continue;
                }
                if is_heading_tag(&lower) {
                    break;
                }
                if lower == "style"
                    || (lower == "sup" && is_comment_sup(tokens, i))
                    || (lower == "a" && is_comment_anchor_attrs(attrs))
                {
                    skip_stack.push(lower);
                }
            }
            BorrowedTokenKind::Close(name) => {
                let lower = name.to_ascii_lowercase();
                if let Some(pos) = skip_stack.iter().rposition(|tag| tag == &lower) {
                    skip_stack.truncate(pos);
                } else if lower == heading_tag {
                    break;
                }
            }
            BorrowedTokenKind::Text(t) if skip_stack.is_empty() => {
                text.push_str(t);
            }
            _ => {}
        }
        i += 1;
    }
    text
}

fn plain_text_inlines(text: &str) -> Vec<Inline> {
    let mut inlines = Vec::new();
    for word in text.split_whitespace() {
        if !inlines.is_empty() {
            inlines.push(Inline::Space);
        }
        inlines.push(Inline::Str(Text::from(word)));
    }
    inlines
}

fn clean_element_attrs(
    tag_lower: &str,
    attrs: &[(Cow<'_, str>, Cow<'_, str>)],
    heading_id_map: &HashMap<String, String>,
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
            let final_href = if let Some(target_id) = unwrapped.strip_prefix('#')
                && let Some(slug) = heading_id_map.get(target_id)
            {
                Cow::Owned(format!("#{slug}"))
            } else {
                unwrapped
            };
            out.push((Text::from("href"), Text::from(final_href.as_ref())));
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
            r#"<html><head><meta content="text/html; charset=UTF-8" http-equiv="content-type"><style type="text/css">.c0{font-weight:700}</style></head><body class="c1 doc-content"><h1 id="h.abc123" class="c0">Hi</h1></body></html>"#
        ));
        // Ordinary HTML containing a single google.com/url?q= link must NOT trigger full cleanup.
        assert!(!is_google_docs_html(
            r#"<html><head><style>.lead{color:#333}</style></head><body><p class="lead"><a href="https://www.google.com/url?q=https%3A%2F%2Fweavon.org&sa=D">Weavon</a></p></body></html>"#
        ));
        assert!(!is_google_docs_html(
            r#"<html><head><title>Plain</title></head><body><h1 id="intro">Hello</h1><p class="lead">World</p></body></html>"#
        ));
    }

    #[test]
    fn normalizes_spans_links_comments_and_heading_ids() {
        let html = r##"<html><head><meta content="text/html; charset=UTF-8" http-equiv="content-type"><style type="text/css">.c0{color:#000}.c1{font-weight:700}.c2{font-style:italic}.c3{text-decoration:line-through}.c4{font-family:"Courier New"}</style></head><body class="c0 doc-content"><h1 class="c0" id="h.30j0zll"><span class="c1">Overview</span></h1><h2 class="c0" id="h.dup1">Overview</h2><p class="c0"><a href="#h.30j0zll">Top</a> <a href="#h.dup1">Second</a> <span class="c1">Bold</span> <span class="c2">Italic</span> <span class="c2" style="font-style:normal">ResetItalic</span> <span class="c3">Strike</span> <span class="c3" style="text-decoration:none">ResetStrike</span> <span class="c4">code_fn()</span><sup class="c0"><a href="#cmnt1" id="cmnt_ref1">[a]</a></sup> <a class="c0" href="https://www.google.com/url?q=https%3A%2F%2Fexample.com%2Fguide&sa=D&ust=99">Guide</a></p></body></html>"##;
        let out = normalize_google_docs_html(html);
        assert!(out.contains("<h1><strong>Overview</strong></h1>"), "{out}");
        assert!(out.contains(r##"<a href="#overview">Top</a>"##), "{out}");
        assert!(
            out.contains(r##"<a href="#overview-1">Second</a>"##),
            "{out}"
        );
        assert!(out.contains("<strong>Bold</strong>"), "{out}");
        assert!(out.contains("<em>Italic</em>"), "{out}");
        assert!(
            !out.contains("<em>ResetItalic</em>") && out.contains("ResetItalic"),
            "inline font-style:normal must clear class italic: {out}"
        );
        assert!(out.contains("<del>Strike</del>"), "{out}");
        assert!(
            !out.contains("<del>ResetStrike</del>") && out.contains("ResetStrike"),
            "inline text-decoration:none must clear class strike: {out}"
        );
        assert!(out.contains("<code>code_fn()</code>"), "{out}");
        assert!(out.contains(r#"href="https://example.com/guide""#), "{out}");
        assert!(!out.contains("cmnt1"), "{out}");
        assert!(!out.contains("cmnt_ref1"), "{out}");
        assert!(!out.contains("class=\"c0\""), "{out}");
        assert!(!out.contains("h.30j0zll"), "{out}");
        assert!(!out.contains("h.dup1"), "{out}");
    }
}
