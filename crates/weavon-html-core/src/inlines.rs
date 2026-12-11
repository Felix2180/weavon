use super::*;

/// Configuration flags for [`fast_plain_inlines_loop`].
#[derive(Clone, Copy)]
pub struct FastInlineConfig {
    /// Whether `--wrap=auto` is active.
    pub wraps: bool,
    /// Whether nesting depth allows inline children (`depth + 2 < max_depth`).
    pub can_nest: bool,
    /// Whether HTML5 rules apply.
    pub html5: bool,
    /// Whether we are already inside an `<a>` element.
    pub in_link: bool,
    /// Whether we are inside a citation span.
    pub in_cite: bool,
    /// Whether `#fragment` URLs need no rewriting (`!revealjs && identifier_prefix.is_empty()`).
    pub plain_fragment_ok: bool,
}

enum InlineStep<'a> {
    Done,
    Escape(&'a str),
    Plain(&'a str, bool),
    SpaceOverflow,
    WrapOverflow(&'static str, &'static str, &'a [Inline]),
    CodeOverflow(&'a str),
    LinkOverflow(&'a str, Option<&'a str>, Option<&'a str>, &'a [Inline]),
    CiteOverflow(&'a str, &'a [Inline]),
}

#[cold]
#[inline(never)]
fn step_without_fast_line<'a>(
    inlines: &'a [Inline],
    i: &mut usize,
    cfg: FastInlineConfig,
) -> InlineStep<'a> {
    let wraps = cfg.wraps;
    let can_nest = cfg.can_nest;
    while *i < inlines.len() {
        return match &inlines[*i] {
            Inline::Str(text) => {
                if text.is_empty() {
                    *i += 1;
                    continue;
                }
                let flags = text_flags(text) & TEXT_ONLY_MASK;
                if flags != 0 && !(flags == 4 && !wraps) {
                    InlineStep::Escape(text.as_str())
                } else {
                    let followed_by_space = wraps
                        && matches!(inlines.get(*i + 1), Some(Inline::Space | Inline::SoftBreak));
                    InlineStep::Plain(text.as_str(), followed_by_space)
                }
            }
            Inline::Space => InlineStep::SpaceOverflow,
            Inline::SoftBreak if wraps => InlineStep::SpaceOverflow,
            Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Underline(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
                if can_nest && is_plain_ascii_slice(inner, wraps) =>
            {
                let (open, close) = match &inlines[*i] {
                    Inline::Emph(_) => ("<em>", "</em>"),
                    Inline::Strong(_) => ("<strong>", "</strong>"),
                    Inline::Underline(_) => ("<u>", "</u>"),
                    Inline::Strikeout(_) => ("<del>", "</del>"),
                    Inline::Superscript(_) => ("<sup>", "</sup>"),
                    _ => ("<sub>", "</sub>"),
                };
                InlineStep::WrapOverflow(open, close, inner)
            }
            Inline::Code(b)
                if can_nest
                    && b.0.is_empty()
                    && !b.1.is_empty()
                    && (text_flags(&b.1) & (TEXT_ONLY_MASK & !4)) == 0 =>
            {
                InlineStep::CodeOverflow(b.1.as_str())
            }
            Inline::Link(b)
                if can_nest
                    && !cfg.in_link
                    && cfg.html5
                    && b.0.id.is_empty()
                    && b.0.attributes.is_empty()
                    && b.0.classes.len() <= 1
                    && !b.2.url.starts_with("mailto:")
                    && (!cfg.in_cite || !b.2.url.starts_with("#ref-"))
                    && (!b.2.url.starts_with('#') || cfg.plain_fragment_ok)
                    && is_plain_attr_val(&b.2.url)
                    && is_plain_attr_val(&b.2.title)
                    && b.0.classes.first().is_none_or(|c| is_plain_attr_val(c))
                    && is_plain_ascii_slice(&b.1, wraps) =>
            {
                let class =
                    b.0.classes
                        .first()
                        .map(weavon_ast::Text::as_str)
                        .filter(|c| !c.is_empty());
                let title = (!b.2.title.is_empty()).then_some(b.2.title.as_str());
                InlineStep::LinkOverflow(b.2.url.as_str(), class, title, &b.1)
            }
            Inline::Cite(b)
                if can_nest
                    && cfg.html5
                    && b.0.len() == 1
                    && is_plain_attr_val(&b.0[0].id)
                    && is_plain_ascii_slice(&b.1, wraps) =>
            {
                InlineStep::CiteOverflow(b.0[0].id.as_str(), &b.1)
            }
            _ => InlineStep::Done,
        };
    }
    InlineStep::Done
}

/// Runs the hot inline fast loop over `inlines[*i..]`, advancing `*i` across
/// plain text, escaped text, spaces, soft breaks, line-wrap boundaries, and
/// simple `Emph`/`Strong`/`Underline`/`Strikeout`/`Superscript`/`Subscript`/
/// `Code`/`Link`/`Cite` nodes.
///
/// Returns `Some(text)` only if a `Str` contains an arrow that requires the
/// caller's version-specific hook (with `*i` still pointing at that `Str`).
pub fn fast_plain_inlines_loop<'a>(
    out: &mut Sink,
    inlines: &'a [Inline],
    i: &mut usize,
    cfg: FastInlineConfig,
) -> Option<&'a str> {
    fast_plain_inlines_loop_with_close(out, inlines, i, cfg, None).0
}

/// Runs the hot inline fast loop over `inlines[*i..]`, optionally emitting
/// `close_tag` directly on the active `FastLine` when all inlines finish.
/// Returns `(arrow_text, closed_in_fast_line)`.
pub(super) fn fast_plain_inlines_loop_with_close<'a>(
    out: &mut Sink,
    inlines: &'a [Inline],
    i: &mut usize,
    cfg: FastInlineConfig,
    close_tag: Option<&str>,
) -> (Option<&'a str>, bool) {
    let len = inlines.len();
    let wraps = cfg.wraps;
    let mut closed = false;

    while *i < len {
        let step = if let Some(mut fast) = out.try_fast_line() {
            fast_line_steps(&mut fast, inlines, i, cfg, close_tag, &mut closed)
        } else {
            step_without_fast_line(inlines, i, cfg)
        };
        match step {
            InlineStep::Done => return (None, closed),
            InlineStep::Escape(text) => {
                if !write_text_fast(out, text, wraps) {
                    return (Some(text), false);
                }
                *i += 1;
            }
            InlineStep::Plain(text, followed_by_space) => {
                *i += emit_plain_str(out, text, followed_by_space, wraps);
            }
            InlineStep::SpaceOverflow => {
                if wraps {
                    out.space();
                } else {
                    out.text_sized(" ", 1);
                }
                *i += 1;
            }
            InlineStep::WrapOverflow(open, close, inner) => {
                out.text_sized(open, open.len());
                let mut j = 0;
                let (_, inner_closed) =
                    fast_plain_inlines_loop_with_close(out, inner, &mut j, cfg, Some(close));
                if !inner_closed {
                    out.text_sized(close, close.len());
                }
                *i += 1;
            }
            InlineStep::CodeOverflow(code) => {
                out.text_sized("<code>", 6);
                out.text(code);
                out.text_sized("</code>", 7);
                *i += 1;
            }
            InlineStep::LinkOverflow(url, class, title, inner) => {
                match (class, title) {
                    (None, None) => write_tag_attrs_str(out, "a", &[("href", url)], "\">"),
                    (None, Some(t)) => {
                        write_tag_attrs_str(out, "a", &[("href", url), ("title", t)], "\">")
                    }
                    (Some(c), None) => {
                        write_tag_attrs_str(out, "a", &[("href", url), ("class", c)], "\">")
                    }
                    (Some(c), Some(t)) => write_tag_attrs_str(
                        out,
                        "a",
                        &[("href", url), ("class", c), ("title", t)],
                        "\">",
                    ),
                }
                let mut j = 0;
                let (_, inner_closed) =
                    fast_plain_inlines_loop_with_close(out, inner, &mut j, cfg, Some("</a>"));
                if !inner_closed {
                    out.text_sized("</a>", 4);
                }
                *i += 1;
            }
            InlineStep::CiteOverflow(id, inner) => {
                write_tag_attrs_str(
                    out,
                    "span",
                    &[("class", "citation"), ("data-cites", id)],
                    "\">",
                );
                let mut j = 0;
                let (_, inner_closed) =
                    fast_plain_inlines_loop_with_close(out, inner, &mut j, cfg, Some("</span>"));
                if !inner_closed {
                    out.text_sized("</span>", 7);
                }
                *i += 1;
            }
        }
    }
    (None, closed)
}

/// Writes `inlines[*i..]` on the active `FastLine` until an inline does not fit
/// or needs the slow path, and returns that step.
#[inline(always)]
fn fast_line_steps<'a>(
    fast: &mut FastLine<'_>,
    inlines: &'a [Inline],
    i: &mut usize,
    cfg: FastInlineConfig,
    close_tag: Option<&str>,
    closed: &mut bool,
) -> InlineStep<'a> {
    let len = inlines.len();
    let wraps = cfg.wraps;
    let can_nest = cfg.can_nest;
    let html5 = cfg.html5;
    let in_link = cfg.in_link;
    let in_cite = cfg.in_cite;
    let plain_fragment_ok = cfg.plain_fragment_ok;
    let text_mask = if wraps {
        TEXT_ONLY_MASK
    } else {
        TEXT_ONLY_MASK & !4
    };

    loop {
        if *i >= len {
            if let Some(tag) = close_tag
                && fast.write_word_no_space(tag)
            {
                *closed = true;
            }
            break InlineStep::Done;
        }
        match &inlines[*i] {
            Inline::Str(text) => {
                if text.is_empty() {
                    *i += 1;
                    continue;
                }
                if (text_flags(text) & text_mask) != 0 {
                    break InlineStep::Escape(text.as_str());
                }
                let followed_by_space =
                    wraps && matches!(inlines.get(*i + 1), Some(Inline::Space | Inline::SoftBreak));
                let wrote = if followed_by_space {
                    fast.write_word_space(text)
                } else {
                    fast.write_word_no_space(text)
                };
                if wrote {
                    *i += 1 + usize::from(followed_by_space);
                    continue;
                }
                break InlineStep::Plain(text.as_str(), followed_by_space);
            }
            Inline::Space => {
                if wraps {
                    fast.push_space();
                    *i += 1;
                    continue;
                }
                if fast.write_word_no_space(" ") {
                    *i += 1;
                    continue;
                }
                break InlineStep::SpaceOverflow;
            }
            Inline::SoftBreak if wraps => {
                fast.push_space();
                *i += 1;
                continue;
            }
            Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Underline(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
                if can_nest =>
            {
                let (open, close) = match &inlines[*i] {
                    Inline::Emph(_) => ("<em>", "</em>"),
                    Inline::Strong(_) => ("<strong>", "</strong>"),
                    Inline::Underline(_) => ("<u>", "</u>"),
                    Inline::Strikeout(_) => ("<del>", "</del>"),
                    Inline::Superscript(_) => ("<sup>", "</sup>"),
                    _ => ("<sub>", "</sub>"),
                };
                let cp = fast.checkpoint();
                if !fast.write_word_no_space(open)
                    || !write_plain_slice_checked(fast, inner, wraps)
                    || !fast.write_word_no_space(close)
                {
                    fast.rollback(cp);
                    if is_plain_ascii_slice(inner, wraps) {
                        break InlineStep::WrapOverflow(open, close, inner);
                    }
                    break InlineStep::Done;
                }
                *i += 1;
                continue;
            }
            Inline::Code(b)
                if can_nest
                    && b.0.is_empty()
                    && !b.1.is_empty()
                    && (text_flags(&b.1) & (TEXT_ONLY_MASK & !4)) == 0 =>
            {
                let code = b.1.as_str();
                if !fast.write_parts_no_space(&["<code>", code, "</code>"], 13 + code.len()) {
                    break InlineStep::CodeOverflow(code);
                }
                *i += 1;
                continue;
            }
            Inline::Link(b)
                if can_nest
                    && !in_link
                    && html5
                    && b.0.id.is_empty()
                    && b.0.attributes.is_empty()
                    && b.0.classes.len() <= 1
                    && !b.2.url.starts_with("mailto:")
                    && (!in_cite || !b.2.url.starts_with("#ref-"))
                    && (!b.2.url.starts_with('#') || plain_fragment_ok)
                    && is_plain_attr_val(&b.2.url)
                    && is_plain_attr_val(&b.2.title)
                    && b.0.classes.first().is_none_or(|c| is_plain_attr_val(c)) =>
            {
                if let Some(step) = fast_line_link(fast, b, wraps) {
                    break step;
                }
                *i += 1;
                continue;
            }
            Inline::Cite(b)
                if can_nest && html5 && b.0.len() == 1 && is_plain_attr_val(&b.0[0].id) =>
            {
                let cp = fast.checkpoint();
                let id = b.0[0].id.as_str();
                let ok = fast.write_word_space("<span")
                    && fast.write_word_space("class=\"citation\"")
                    && fast.write_parts_no_space(&["data-cites=\"", id, "\">"], 14 + id.len())
                    && write_plain_slice_checked(fast, &b.1, wraps)
                    && fast.write_word_no_space("</span>");
                if !ok {
                    fast.rollback(cp);
                    if is_plain_ascii_slice(&b.1, wraps) {
                        break InlineStep::CiteOverflow(id, &b.1);
                    }
                    break InlineStep::Done;
                }
                *i += 1;
                continue;
            }
            _ => break InlineStep::Done,
        }
    }
}

/// Writes a plain link on the active `FastLine`. Returns `None` when it fits.
#[inline(always)]
fn fast_line_link<'a>(
    fast: &mut FastLine<'_>,
    b: &'a (weavon_ast::Attr, Vec<Inline>, weavon_ast::Target),
    wraps: bool,
) -> Option<InlineStep<'a>> {
    let cp = fast.checkpoint();
    let class =
        b.0.classes
            .first()
            .map(weavon_ast::Text::as_str)
            .filter(|c| !c.is_empty());
    let title = (!b.2.title.is_empty()).then_some(b.2.title.as_str());
    let url = b.2.url.as_str();
    let open_ok = if !fast.write_word_space("<a") {
        false
    } else {
        match (class, title) {
            (None, None) => fast.write_parts_no_space(&["href=\"", url, "\">"], 8 + url.len()),
            (None, Some(t)) => {
                fast.write_parts_no_space(&["href=\"", url, "\""], 7 + url.len()) && {
                    fast.push_space();
                    fast.write_parts_no_space(&["title=\"", t, "\">"], 9 + t.len())
                }
            }
            (Some(c), None) => {
                fast.write_parts_no_space(&["href=\"", url, "\""], 7 + url.len()) && {
                    fast.push_space();
                    fast.write_parts_no_space(&["class=\"", c, "\">"], 9 + c.len())
                }
            }
            (Some(c), Some(t)) => {
                fast.write_parts_no_space(&["href=\"", url, "\""], 7 + url.len())
                    && {
                        fast.push_space();
                        fast.write_parts_no_space(&["class=\"", c, "\""], 8 + c.len())
                    }
                    && {
                        fast.push_space();
                        fast.write_parts_no_space(&["title=\"", t, "\">"], 9 + t.len())
                    }
            }
        }
    };
    if !open_ok
        || !write_plain_slice_checked(fast, &b.1, wraps)
        || !fast.write_word_no_space("</a>")
    {
        fast.rollback(cp);
        if is_plain_ascii_slice(&b.1, wraps) {
            return Some(InlineStep::LinkOverflow(url, class, title, &b.1));
        }
        return Some(InlineStep::Done);
    }
    None
}

#[inline]
pub(super) fn is_fast_renderable_slice(inlines: &[Inline], cfg: FastInlineConfig) -> bool {
    if inlines.is_empty() {
        return false;
    }
    if let Some(Inline::Str(first)) = inlines.first()
        && matches!(first.as_str(), "\u{2610}" | "\u{2612}")
    {
        return false;
    }
    for inline in inlines {
        match inline {
            Inline::Str(text) => {
                if (text_flags(text) & 2) != 0 && text.contains(TEXT_PRESENTATION_ARROWS) {
                    return false;
                }
            }
            Inline::Space => {}
            Inline::SoftBreak if cfg.wraps => {}
            Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Underline(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
                if cfg.can_nest && is_plain_ascii_slice(inner, cfg.wraps) => {}
            Inline::Code(b)
                if cfg.can_nest
                    && b.0.is_empty()
                    && !b.1.is_empty()
                    && (text_flags(&b.1) & (TEXT_ONLY_MASK & !4)) == 0 => {}
            Inline::Link(b)
                if cfg.can_nest
                    && !cfg.in_link
                    && cfg.html5
                    && b.0.id.is_empty()
                    && b.0.attributes.is_empty()
                    && b.0.classes.len() <= 1
                    && !b.2.url.starts_with("mailto:")
                    && (!cfg.in_cite || !b.2.url.starts_with("#ref-"))
                    && (!b.2.url.starts_with('#') || cfg.plain_fragment_ok)
                    && is_plain_attr_val(&b.2.url)
                    && is_plain_attr_val(&b.2.title)
                    && b.0.classes.first().is_none_or(|c| is_plain_attr_val(c))
                    && is_plain_ascii_slice(&b.1, cfg.wraps) => {}
            Inline::Cite(b)
                if cfg.can_nest
                    && cfg.html5
                    && b.0.len() == 1
                    && is_plain_attr_val(&b.0[0].id)
                    && is_plain_ascii_slice(&b.1, cfg.wraps) => {}
            _ => return false,
        }
    }
    true
}

/// Appends a single-line plain ASCII inline slice (plain `Str`, `Space`,
/// `SoftBreak`, simple `Code`/`Emph`/`Strong`) onto `buf`, enforcing
/// `line_len <= limit` when `wraps` is true and rejecting task markers.
#[inline]
pub(super) fn append_single_line_inlines(
    buf: &mut String,
    inlines: &[Inline],
    line_start: usize,
    wraps: bool,
    limit: usize,
    reject_task: bool,
) -> bool {
    if inlines.is_empty() {
        return false;
    }
    if reject_task
        && let Some(Inline::Str(first)) = inlines.first()
        && matches!(first.as_str(), "\u{2610}" | "\u{2612}")
    {
        return false;
    }
    let mask = if wraps {
        TEXT_ONLY_MASK
    } else {
        TEXT_ONLY_MASK & !4
    };
    let mut prev_space = true;
    for inline in inlines {
        match inline {
            Inline::Str(text) => {
                if text.is_empty() {
                    continue;
                }
                if (text_flags(text) & mask) != 0 {
                    return false;
                }
                buf.push_str(text);
                prev_space = false;
            }
            Inline::Space => {
                if wraps && prev_space {
                    return false;
                }
                buf.push(' ');
                prev_space = true;
            }
            Inline::SoftBreak if wraps => {
                if prev_space {
                    return false;
                }
                buf.push(' ');
                prev_space = true;
            }
            Inline::Code(b)
                if b.0.is_empty()
                    && !b.1.is_empty()
                    && (text_flags(&b.1) & (TEXT_ONLY_MASK & !4)) == 0 =>
            {
                buf.push_str("<code>");
                buf.push_str(&b.1);
                buf.push_str("</code>");
                prev_space = false;
            }
            Inline::Emph(inner) | Inline::Strong(inner) => {
                let (open, close) = match inline {
                    Inline::Emph(_) => ("<em>", "</em>"),
                    _ => ("<strong>", "</strong>"),
                };
                buf.push_str(open);
                for sub in inner {
                    match sub {
                        Inline::Str(text) if !text.is_empty() => {
                            if (text_flags(text) & mask) != 0 {
                                return false;
                            }
                            buf.push_str(text);
                            prev_space = false;
                        }
                        Inline::Space if !wraps || !prev_space => {
                            buf.push(' ');
                            prev_space = true;
                        }
                        Inline::SoftBreak if wraps && !prev_space => {
                            buf.push(' ');
                            prev_space = true;
                        }
                        _ => return false,
                    }
                }
                buf.push_str(close);
                prev_space = false;
            }
            _ => return false,
        }
        if wraps && buf.len() - line_start > limit {
            return false;
        }
    }
    !(wraps && prev_space)
}
