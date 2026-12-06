//! Pure HTML tag-name and comment classifiers used by the hot tokenizer and
//! block parser. Full HTML container / closer scanning lives in cold
//! `weavon-markdown`.

use weavon_ast::Text;

/// Block-level HTML tag names, grouped by role.
pub const BLOCK_TAGS: &[&str] = &[
    // Document and metadata
    "html",
    "head",
    "title",
    "meta",
    "body",
    "script",
    "noscript",
    "style",
    // Sectioning and grouping
    "main",
    "header",
    "footer",
    "nav",
    "section",
    "article",
    "aside",
    "address",
    "hgroup",
    "div",
    "p",
    "pre",
    "hr",
    "blockquote",
    "figure",
    "figcaption",
    "details",
    "summary",
    "ins",
    "del",
    // Headings
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    // Lists
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "menu",
    // Tables
    "table",
    "caption",
    "colgroup",
    "col",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "th",
    "td",
    // Forms and interactive elements
    "form",
    "fieldset",
    "button",
    "textarea",
    "output",
    "progress",
    // Embedded content and media
    "iframe",
    "embed",
    "object",
    "audio",
    "video",
    "source",
    "track",
    "canvas",
    "svg",
    "map",
    "area",
    // Legacy HTML4 block elements
    "applet",
    "center",
    "dir",
    "frameset",
    "isindex",
    "noframes",
];

/// The LaTeX environments that a paragraph reads as raw TeX inlines, not as
/// a raw block.
pub const MATH_ENVIRONMENTS: &[&str] = &[
    "align",
    "alignat",
    "displaymath",
    "eqnarray",
    "equation",
    "flalign",
    "gather",
    "math",
    "multline",
];

/// Block tags that do not end a paragraph after text on the same line.
pub const MID_LINE_INLINE_TAGS: &[&str] = &[
    "embed", "iframe", "map", "noscript", "object", "progress", "source", "style", "track", "video",
];

/// The block tags of elements that have no content and no closing tag.
pub const VOID_TAGS: &[&str] = &["area", "col", "embed", "hr", "meta", "source", "track"];

/// Block tags that start a raw block but do not end a paragraph.
pub const NON_INTERRUPTING_TAGS: &[&str] =
    &["applet", "area", "audio", "button", "del", "ins", "svg"];

/// Returns the name and the closing flag of an HTML tag at the start of `s`.
#[inline]
pub fn html_tag_name(s: &str) -> Option<(Text, bool)> {
    if !s.starts_with('<') {
        return None;
    }
    html_tag_name_inner(s)
}

fn html_tag_name_inner(s: &str) -> Option<(Text, bool)> {
    let t = s.strip_prefix('<')?;
    let (closing, t) = match t.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let name: Text = t
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == ':' || *c == '_')
        .collect();
    if name.is_empty() || !name.starts_with(char::is_alphabetic) || name.ends_with(':') {
        return None;
    }
    let after = t.get(name.len()..)?.chars().next();
    match after {
        None | Some(' ' | '>' | '/' | '\n') => Some((name.to_ascii_lowercase(), closing)),
        _ => None,
    }
}

/// Tells whether `s` starts a comment (`<!--` not followed by `>` or `->`)
/// or a processing instruction (`<?` and an ASCII letter).
pub fn starts_comment_or_pi(s: &str) -> bool {
    match s.strip_prefix("<!--") {
        Some(rest) => !rest.starts_with('>') && !rest.starts_with("->"),
        None => s
            .strip_prefix("<?")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic())),
    }
}

/// Returns the byte length of a comment, which ends at `-->`, or of a
/// processing instruction, which ends at the first `>`.
pub fn html_comment_or_pi_len(s: &str) -> Option<usize> {
    if !starts_comment_or_pi(s) {
        return None;
    }
    if s.starts_with("<!--") {
        s.get(4..)?.find("-->").map(|i| i + 7)
    } else {
        s.find('>').map(|i| i + 1)
    }
}

/// Tells whether `s` starts with the name of a block tag that ends a paragraph.
pub fn is_block_tag_name(s: &str) -> bool {
    html_tag_name(s).is_some_and(|(name, _)| {
        BLOCK_TAGS.contains(&name.as_str()) && !NON_INTERRUPTING_TAGS.contains(&name.as_str())
    })
}

/// Tells whether `s` starts with the name of a block tag that ends a
/// paragraph after text on the same line.
pub fn is_mid_line_block_tag_name(s: &str) -> bool {
    is_block_tag_name(s)
        && html_tag_name(s).is_some_and(|(name, closing)| {
            !MID_LINE_INLINE_TAGS.contains(&name.as_str()) && !(closing && name == "script")
        })
}
