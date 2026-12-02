//! A list of inlines that joins neighbours as the `Inlines` monoid of `pandoc-types` does.

use weavon_ast::Inline;

/// Inline content under construction.
#[derive(Debug, Default, Clone)]
pub(crate) struct Inlines(pub(crate) Vec<Inline>);

impl Inlines {
    pub(crate) fn new() -> Self {
        Inlines(Vec::new())
    }

    pub(crate) fn into_vec(self) -> Vec<Inline> {
        self.0
    }

    /// Appends one inline and joins it with the last inline when the monoid does.
    /// The join changes the last inline in place.
    pub(crate) fn push(&mut self, inline: Inline) {
        let inline = match (self.0.last_mut(), inline) {
            (None, inline) => inline,
            (Some(last), inline) => match (last, inline) {
                (Inline::Space, Inline::Space)
                | (Inline::SoftBreak, Inline::Space | Inline::SoftBreak)
                | (Inline::LineBreak, Inline::Space) => return,
                (last @ Inline::Space, Inline::SoftBreak) => {
                    *last = Inline::SoftBreak;
                    return;
                }
                (last @ (Inline::Space | Inline::SoftBreak), Inline::LineBreak) => {
                    *last = Inline::LineBreak;
                    return;
                }
                (Inline::Str(a), Inline::Str(b)) => {
                    a.push_str(&b);
                    return;
                }
                (Inline::Emph(a), Inline::Emph(b))
                | (Inline::Strong(a), Inline::Strong(b))
                | (Inline::Strikeout(a), Inline::Strikeout(b))
                | (Inline::Superscript(a), Inline::Superscript(b))
                | (Inline::Subscript(a), Inline::Subscript(b))
                | (Inline::SmallCaps(a), Inline::SmallCaps(b))
                | (Inline::Underline(a), Inline::Underline(b)) => {
                    a.extend(b);
                    return;
                }
                (_, inline) => inline,
            },
        };
        self.0.push(inline);
    }

    /// Appends each inline of a list. The first list goes in unchanged.
    pub(crate) fn extend(&mut self, mut inlines: Vec<Inline>) {
        if self.0.capacity() == 0 {
            self.0 = inlines;
            return;
        }
        if self.0.is_empty() {
            // Keep the capacity of a buffer.
            self.0.append(&mut inlines);
            return;
        }
        for inline in inlines {
            self.push(inline);
        }
    }

    /// Appends text as `Builder.text` does: runs of spaces and tabs become `Space`,
    /// runs with a line ending become `SoftBreak`, other runs become `Str`.
    pub(crate) fn text(&mut self, text: &str) {
        // The four white space characters are ASCII, so each run ends at a
        // character boundary. Only the first piece can join the inline before
        // it. After it, words and runs of white space alternate and do not join.
        let is_space = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r');
        let mut rest = text;
        let mut first_piece = true;
        while let Some(&first) = rest.as_bytes().first() {
            let (inline, n) = if is_space(&first) {
                let n = rest.bytes().take_while(is_space).count();
                let run = rest.get(..n).unwrap_or("");
                (break_inline(run.contains(['\n', '\r'])), n)
            } else {
                let n = rest
                    .bytes()
                    .position(|b| is_space(&b))
                    .unwrap_or(rest.len());
                (Inline::Str(rest.get(..n).unwrap_or("").into()), n)
            };
            if first_piece {
                self.push(inline);
                first_piece = false;
            } else {
                self.0.push(inline);
            }
            rest = rest.get(n..).unwrap_or("");
        }
    }
}

fn break_inline(has_newline: bool) -> Inline {
    if has_newline {
        Inline::SoftBreak
    } else {
        Inline::Space
    }
}

/// Splits text into inlines as `Builder.text` does.
pub(crate) fn text(text: &str) -> Vec<Inline> {
    let mut out = Inlines::new();
    out.text(text);
    out.into_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> Inline {
        Inline::Str(text.into())
    }

    #[test]
    fn text_splits_spaces_and_line_endings() {
        assert_eq!(
            text("a b\t\tc \n d "),
            vec![
                s("a"),
                Inline::Space,
                s("b"),
                Inline::Space,
                s("c"),
                Inline::SoftBreak,
                s("d"),
                Inline::Space
            ]
        );
        assert_eq!(text("\u{a0}x"), vec![s("\u{a0}x")]);
    }

    #[test]
    fn neighbours_join() {
        let mut out = Inlines::new();
        out.push(Inline::Emph(vec![s("a")]));
        out.push(Inline::Emph(vec![s("b")]));
        out.push(Inline::Space);
        out.push(Inline::SoftBreak);
        out.push(Inline::Space);
        out.push(Inline::LineBreak);
        out.text("x");
        out.text("y");
        out.text("");
        assert_eq!(
            out.into_vec(),
            vec![
                Inline::Emph(vec![s("a"), s("b")]),
                Inline::LineBreak,
                s("xy")
            ]
        );
    }
}
