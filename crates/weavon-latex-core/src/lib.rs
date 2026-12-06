//! Hot LaTeX writer inner loops: plain inline fast path, LaTeX text escaping,
//! and streaming syntax-highlighted code emission.

#![forbid(unsafe_code)]

pub mod escape;
pub mod highlight;
pub mod sink;

use weavon_ast::{Block, Inline, MathType, Row};
use weavon_layout_core::{FastLine, Sink};

/// Lookup table of ASCII bytes that [`escape::StringContext::Text`] and
/// [`escape::escape_code_cow`] keep unchanged in every position.
const PLAIN_LATEX: [bool; 256] = {
    let mut table = [false; 256];
    let mut b = b'0';
    while b <= b'9' {
        table[b as usize] = true;
        b += 1;
    }
    let mut b = b'A';
    while b <= b'Z' {
        table[b as usize] = true;
        b += 1;
    }
    let mut b = b'a';
    while b <= b'z' {
        table[b as usize] = true;
        b += 1;
    }
    let extra = *b" .,;:()*+=/@";
    let mut i = 0;
    while i < extra.len() {
        table[extra[i] as usize] = true;
        i += 1;
    }
    table
};

/// Returns `true` when `text` contains only ASCII characters that LaTeX text
/// escaping keeps unchanged in every position.
#[inline]
pub fn is_plain_text(text: &str) -> bool {
    text.bytes().all(|byte| PLAIN_LATEX[usize::from(byte)])
}

/// Returns `true` when `text` contains only ASCII characters that LaTeX code
/// escaping keeps unchanged in every position (same as [`is_plain_text`]
/// without spaces, which code escaping turns into `\ `).
#[inline]
pub fn is_plain_code(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte != b' ' && PLAIN_LATEX[usize::from(byte)])
}

#[inline]
fn is_plain_url(url: &str) -> bool {
    !url.is_empty()
        && !url.starts_with('#')
        && !url.starts_with("mailto:")
        && url.bytes().all(|b| {
            b > b' '
                && b < 0x7f
                && !matches!(
                    b,
                    b'<' | b'>'
                        | b'|'
                        | b'"'
                        | b'{'
                        | b'}'
                        | b'['
                        | b']'
                        | b'^'
                        | b'`'
                        | b'%'
                        | b'#'
                        | b'\\'
                )
        })
}

#[inline]
fn is_plain_inline_math(math: &str) -> bool {
    !math.is_empty()
        && math
            .bytes()
            .all(|b| (0x20..=0x7e).contains(&b) && b != b'%' && b != b'\\')
}

#[inline]
fn is_plain_latex_slice(inlines: &[Inline], wraps: bool) -> bool {
    for inline in inlines {
        match inline {
            Inline::Str(text) => {
                if !is_plain_text(text) {
                    return false;
                }
            }
            Inline::Space => {}
            Inline::SoftBreak if wraps => {}
            _ => return false,
        }
    }
    true
}

#[inline]
fn write_plain_slice_on(fast: &mut FastLine<'_>, inlines: &[Inline], wraps: bool) -> bool {
    let len = inlines.len();
    let mut j = 0;
    while j < len {
        match &inlines[j] {
            Inline::Str(text) => {
                if !text.is_empty() {
                    if wraps {
                        let followed =
                            matches!(inlines.get(j + 1), Some(Inline::Space | Inline::SoftBreak));
                        if followed {
                            if !fast.write_word_space(text) {
                                return false;
                            }
                            j += 2;
                            continue;
                        }
                        if fast.is_pending_space() || !fast.write_word_no_space(text) {
                            return false;
                        }
                    } else if !fast.write_word_no_space(text) {
                        return false;
                    }
                }
                j += 1;
            }
            Inline::Space => {
                if wraps {
                    fast.push_space();
                } else if !fast.write_word_no_space(" ") {
                    return false;
                }
                j += 1;
            }
            Inline::SoftBreak if wraps => {
                fast.push_space();
                j += 1;
            }
            _ => return false,
        }
    }
    true
}

#[inline]
fn write_plain_slice_sink(sink: &mut Sink, inlines: &[Inline], wraps: bool) {
    let len = inlines.len();
    let mut j = 0;
    while j < len {
        match &inlines[j] {
            Inline::Str(text) => {
                if !text.is_empty() {
                    if let Some(next @ (Inline::Space | Inline::SoftBreak)) = inlines.get(j + 1)
                        && (matches!(next, Inline::Space) || wraps)
                    {
                        sink.text_sized_space(text, text.len());
                        j += 2;
                        continue;
                    }
                    sink.text_sized(text, text.len());
                }
                j += 1;
            }
            Inline::Space => {
                sink.space();
                j += 1;
            }
            Inline::SoftBreak if wraps => {
                sink.space();
                j += 1;
            }
            _ => break,
        }
    }
}

/// Configuration flags for [`fast_plain_latex_run`].
#[derive(Clone, Copy)]
pub struct FastLatexConfig {
    /// Whether `--wrap=auto` is active.
    pub wraps: bool,
    /// Whether smart typography ligatures are active.
    pub smart: bool,
    /// Whether nesting depth allows inline children without bookmark skipping.
    pub can_nest: bool,
    /// Whether plain `\texttt{...}` code emission is valid in this context.
    pub plain_code_ok: bool,
    /// Whether plain `\(...\)` inline math emission is valid in this context.
    pub plain_math_ok: bool,
    /// Whether plain `\url{...}` / `\href{...}{...}` link emission is valid.
    pub plain_link_ok: bool,
}

/// Side-effect summary reported by [`fast_plain_latex_run`].
#[derive(Clone, Copy, Default)]
pub struct FastLatexResult {
    /// Whether any non-line-start-preserving inline (`Str` or `Math`) was emitted.
    pub saw_non_empty: bool,
    /// Whether any `Inline::Code` was emitted.
    pub saw_code: bool,
    /// Whether any `\url{...}` was emitted (requires `\usepackage{url}`).
    pub saw_url: bool,
}

/// Hot inline loop for contiguous plain/escaped `Str`, `Space`, `SoftBreak`,
/// and simple `Emph`/`Strong`/`Code`/`Math(InlineMath)` elements in a LaTeX
/// inline slice, avoiding repeated cross-crate calls per line wrap or span.
#[allow(clippy::too_many_arguments)]
pub fn fast_plain_latex_run<'a>(
    sink: &mut Sink,
    escape_buf: &mut String,
    inlines: &'a [Inline],
    i: &mut usize,
    cfg: FastLatexConfig,
    previous: &mut Option<&'a Inline>,
    after_break: &mut bool,
) -> FastLatexResult {
    let len = inlines.len();
    let wraps = cfg.wraps;
    let smart = cfg.smart;
    let mut res = FastLatexResult::default();
    while *i < len {
        if let Some(mut fast) = sink.try_fast_line() {
            while *i < len {
                match &inlines[*i] {
                    Inline::Str(text) => {
                        if text.is_empty() {
                            res.saw_non_empty = true;
                            *previous = Some(&inlines[*i]);
                            *after_break = false;
                            *i += 1;
                            continue;
                        }
                        if !is_plain_text(text) {
                            break;
                        }
                        if wraps {
                            let followed_by_space = matches!(
                                inlines.get(*i + 1),
                                Some(Inline::Space | Inline::SoftBreak)
                            );
                            if followed_by_space {
                                if fast.write_word_space(text) {
                                    res.saw_non_empty = true;
                                    *previous = inlines.get(*i + 1);
                                    *after_break = false;
                                    *i += 2;
                                    continue;
                                }
                                break;
                            }
                            if !fast.is_pending_space() && fast.write_word_no_space(text) {
                                res.saw_non_empty = true;
                                *previous = Some(&inlines[*i]);
                                *after_break = false;
                                *i += 1;
                                continue;
                            }
                            break;
                        }
                        if fast.write_word_no_space(text) {
                            res.saw_non_empty = true;
                            *previous = Some(&inlines[*i]);
                            *after_break = false;
                            *i += 1;
                            continue;
                        }
                        break;
                    }
                    Inline::Space => {
                        if wraps {
                            fast.push_space();
                            *previous = Some(&inlines[*i]);
                            *after_break = false;
                            *i += 1;
                            continue;
                        }
                        if fast.write_word_no_space(" ") {
                            *previous = Some(&inlines[*i]);
                            *after_break = false;
                            *i += 1;
                            continue;
                        }
                        break;
                    }
                    Inline::SoftBreak if wraps => {
                        fast.push_space();
                        *previous = Some(&inlines[*i]);
                        *after_break = false;
                        *i += 1;
                        continue;
                    }
                    Inline::Emph(inner) | Inline::Strong(inner)
                        if cfg.can_nest && is_plain_latex_slice(inner, wraps) =>
                    {
                        let open = if matches!(&inlines[*i], Inline::Emph(_)) {
                            "\\emph{"
                        } else {
                            "\\textbf{"
                        };
                        let cp = fast.checkpoint();
                        if !fast.write_word_no_space(open)
                            || !write_plain_slice_on(&mut fast, inner, wraps)
                            || !fast.write_word_no_space("}")
                        {
                            fast.rollback(cp);
                            break;
                        }
                        if inner.iter().any(|x| matches!(x, Inline::Str(_))) {
                            res.saw_non_empty = true;
                        }
                        *previous = Some(&inlines[*i]);
                        *after_break = false;
                        *i += 1;
                        continue;
                    }
                    Inline::Code(b)
                        if cfg.plain_code_ok
                            && b.0.is_empty()
                            && !b.1.is_empty()
                            && is_plain_code(&b.1) =>
                    {
                        let code = b.1.as_str();
                        if !fast.write_parts_no_space(&["\\texttt{", code, "}"], 9 + code.len()) {
                            break;
                        }
                        res.saw_code = true;
                        *previous = Some(&inlines[*i]);
                        *after_break = false;
                        *i += 1;
                        continue;
                    }
                    Inline::Math(MathType::InlineMath, math)
                        if cfg.plain_math_ok && is_plain_inline_math(math) =>
                    {
                        let m = math.as_str();
                        if !fast.write_parts_no_space(&["\\(", m, "\\)"], 4 + m.len()) {
                            break;
                        }
                        res.saw_non_empty = true;
                        *previous = Some(&inlines[*i]);
                        *after_break = false;
                        *i += 1;
                        continue;
                    }
                    Inline::Link(b)
                        if cfg.plain_link_ok
                            && b.0.id.is_empty()
                            && is_plain_url(&b.2.url)
                            && (matches!(b.1.as_slice(), [Inline::Str(t)] if t.as_str() == b.2.url.as_str())
                                || is_plain_latex_slice(&b.1, wraps)) =>
                    {
                        let url = b.2.url.as_str();
                        if matches!(b.1.as_slice(), [Inline::Str(t)] if t.as_str() == url) {
                            if !fast.write_parts_no_space(&["\\url{", url, "}"], 6 + url.len()) {
                                break;
                            }
                            res.saw_url = true;
                        } else {
                            let cp = fast.checkpoint();
                            if !fast.write_parts_no_space(&["\\href{", url, "}{"], 8 + url.len())
                                || !write_plain_slice_on(&mut fast, &b.1, wraps)
                                || !fast.write_word_no_space("}")
                            {
                                fast.rollback(cp);
                                break;
                            }
                            if b.1.iter().any(|x| matches!(x, Inline::Str(_))) {
                                res.saw_non_empty = true;
                            }
                        }
                        *previous = Some(&inlines[*i]);
                        *after_break = false;
                        *i += 1;
                        continue;
                    }
                    _ => break,
                }
            }
        }
        if *i >= len {
            break;
        }
        match &inlines[*i] {
            Inline::Str(text) => {
                if *after_break && text.starts_with('\u{a0}') {
                    break;
                }
                res.saw_non_empty = true;
                if is_plain_text(text) {
                    if let Some(next @ (Inline::Space | Inline::SoftBreak)) = inlines.get(*i + 1)
                        && (matches!(next, Inline::Space) || wraps)
                    {
                        sink.text_sized_space(text, text.len());
                        *previous = Some(next);
                        *after_break = false;
                        *i += 2;
                        continue;
                    }
                    sink.text_sized(text, text.len());
                } else {
                    escape_buf.clear();
                    escape::escape_into(
                        escape::StringContext::Text,
                        text,
                        smart,
                        false,
                        escape_buf,
                    );
                    if !escape_buf.is_empty() {
                        sink.text(escape_buf);
                    }
                }
                *previous = Some(&inlines[*i]);
                *after_break = false;
                *i += 1;
            }
            Inline::Space => {
                sink.space();
                *previous = Some(&inlines[*i]);
                *after_break = false;
                *i += 1;
            }
            Inline::SoftBreak if wraps => {
                sink.space();
                *previous = Some(&inlines[*i]);
                *after_break = false;
                *i += 1;
            }
            Inline::Emph(inner) | Inline::Strong(inner)
                if cfg.can_nest && is_plain_latex_slice(inner, wraps) =>
            {
                let open = if matches!(&inlines[*i], Inline::Emph(_)) {
                    "\\emph{"
                } else {
                    "\\textbf{"
                };
                sink.text_sized(open, open.len());
                write_plain_slice_sink(sink, inner, wraps);
                sink.text_sized("}", 1);
                if inner.iter().any(|x| matches!(x, Inline::Str(_))) {
                    res.saw_non_empty = true;
                }
                *previous = Some(&inlines[*i]);
                *after_break = false;
                *i += 1;
            }
            Inline::Code(b)
                if cfg.plain_code_ok
                    && b.0.is_empty()
                    && !b.1.is_empty()
                    && is_plain_code(&b.1) =>
            {
                sink.text_parts(&["\\texttt{", b.1.as_str(), "}"]);
                res.saw_code = true;
                *previous = Some(&inlines[*i]);
                *after_break = false;
                *i += 1;
            }
            Inline::Math(MathType::InlineMath, math)
                if cfg.plain_math_ok && is_plain_inline_math(math) =>
            {
                sink.text_parts(&["\\(", math.as_str(), "\\)"]);
                res.saw_non_empty = true;
                *previous = Some(&inlines[*i]);
                *after_break = false;
                *i += 1;
            }
            Inline::Link(b)
                if cfg.plain_link_ok
                    && b.0.id.is_empty()
                    && is_plain_url(&b.2.url)
                    && (matches!(b.1.as_slice(), [Inline::Str(t)] if t.as_str() == b.2.url.as_str())
                        || is_plain_latex_slice(&b.1, wraps)) =>
            {
                let url = b.2.url.as_str();
                if matches!(b.1.as_slice(), [Inline::Str(t)] if t.as_str() == url) {
                    sink.text_parts(&["\\url{", url, "}"]);
                    res.saw_url = true;
                } else {
                    sink.text_parts(&["\\href{", url, "}{"]);
                    write_plain_slice_sink(sink, &b.1, wraps);
                    sink.text_sized("}", 1);
                    if b.1.iter().any(|x| matches!(x, Inline::Str(_))) {
                        res.saw_non_empty = true;
                    }
                }
                *previous = Some(&inlines[*i]);
                *after_break = false;
                *i += 1;
            }
            _ => break,
        }
    }
    res
}

/// Checks whether `inlines` can be fully rendered by [`fast_plain_latex_run`]
/// without falling back to `weavon-latex` (and with no `LineBreak` or leading
/// NBSP).
fn is_fully_fast_latex_inlines(inlines: &[Inline], cfg: FastLatexConfig) -> bool {
    for inline in inlines {
        match inline {
            Inline::Str(text) if !text.is_empty() => {}
            Inline::Space => {}
            Inline::SoftBreak if cfg.wraps => {}
            Inline::Emph(inner) | Inline::Strong(inner)
                if cfg.can_nest && is_plain_latex_slice(inner, cfg.wraps) => {}
            Inline::Code(b)
                if cfg.plain_code_ok
                    && b.0.is_empty()
                    && !b.1.is_empty()
                    && is_plain_code(&b.1) => {}
            Inline::Math(MathType::InlineMath, math)
                if cfg.plain_math_ok && is_plain_inline_math(math) => {}
            Inline::Link(b)
                if cfg.plain_link_ok
                    && b.0.id.is_empty()
                    && is_plain_url(&b.2.url)
                    && (matches!(b.1.as_slice(), [Inline::Str(t)] if t.as_str() == b.2.url.as_str())
                        || is_plain_latex_slice(&b.1, cfg.wraps)) => {}
            _ => return false,
        }
    }
    true
}

/// Attempts to render all `rows` of a simple-grid, unsized LaTeX table section
/// directly in `weavon-latex-core` (`"s"`). Returns `Some(res)` if all rows
/// were rendered, or `None` (emitting nothing) if any cell needs the cold path.
pub fn try_write_simple_table_rows_fast(
    out: &mut sink::LatexSink,
    escape_buf: &mut String,
    rows: &[Row],
    col_count: usize,
    cfg: FastLatexConfig,
) -> Option<FastLatexResult> {
    for row in rows {
        for cell in row.cells.iter().take(col_count) {
            if cell.row_span > 1 || cell.col_span > 1 {
                return None;
            }
            match cell.content.as_slice() {
                [] => {}
                [Block::Plain(inlines)] | [Block::Para(inlines)]
                    if is_fully_fast_latex_inlines(inlines, cfg) => {}
                _ => return None,
            }
        }
    }
    let mut total = FastLatexResult::default();
    for (row_index, row) in rows.iter().enumerate() {
        if row_index > 0 {
            out.cr();
        }
        let mut wrote_part = false;
        for index in 0..col_count {
            if index > 0 {
                if wrote_part {
                    out.space();
                }
                out.text_sized("&", 1);
                wrote_part = true;
            }
            if let Some(cell) = row.cells.get(index)
                && let [Block::Plain(inlines)] | [Block::Para(inlines)] = cell.content.as_slice()
                && !inlines.is_empty()
            {
                if wrote_part {
                    out.space();
                }
                let sink = out.flush_and_sink_mut();
                let mut i = 0;
                let mut prev = None;
                let mut after_break = false;
                let r = fast_plain_latex_run(
                    sink,
                    escape_buf,
                    inlines,
                    &mut i,
                    cfg,
                    &mut prev,
                    &mut after_break,
                );
                total.saw_non_empty |= r.saw_non_empty;
                total.saw_code |= r.saw_code;
                total.saw_url |= r.saw_url;
                wrote_part = true;
            }
        }
        out.text_sized(" \\\\", 3);
    }
    Some(total)
}
