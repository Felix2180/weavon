//! Shared clean-room syntax builder helpers for common comment, string, and
//! keyword-list patterns.

use super::{Ctx, Lang, M, Switch::*};
use crate::token::TokenType::{self, *};

/// Adds `//` and `/*` comment entry rules pointing to `"Line Comment"` and
/// `"Block Comment"`. Pair with [`slash_comment_contexts`].
#[cold]
pub(crate) fn slash_comments(c: Ctx) -> Ctx {
    c.rule(M::Str("//"), Comment, Push("Line Comment")).rule(
        M::Str("/*"),
        Comment,
        Push("Block Comment"),
    )
}

/// Adds `"Line Comment"` and `"Block Comment"` contexts with `##Comments`
/// alert highlighting.
#[cold]
pub(crate) fn slash_comment_contexts(lang: Lang) -> Lang {
    line_comment_context(lang, "Line Comment").context("Block Comment", Comment, |c| {
        c.rule(M::Spaces, Comment, Stay)
            .rule(M::Str("*/"), Comment, Pop(1))
            .include("##Comments")
    })
}

/// Adds a `#` line comment rule pointing to `"Hash Comment"`. Pair with
/// [`hash_comment_context`].
#[cold]
pub(crate) fn hash_comment(c: Ctx) -> Ctx {
    c.rule(M::Char('#'), Comment, Push("Hash Comment"))
}

/// Adds the `"Hash Comment"` line-comment context with `##Comments`.
#[cold]
pub(crate) fn hash_comment_context(lang: Lang) -> Lang {
    line_comment_context(lang, "Hash Comment")
}

/// Adds a rule matching `marker` and pushing the line-comment context `target`.
#[cold]
pub(crate) fn line_comment(c: Ctx, marker: &'static str, target: &'static str) -> Ctx {
    c.rule(M::Str(marker), Comment, Push(target))
}

/// Adds a line-comment context named `name` with `##Comments` alert words.
#[cold]
pub(crate) fn line_comment_context(lang: Lang, name: &str) -> Lang {
    lang.context(name, Comment, |c| {
        c.rule(M::Spaces, Comment, Stay)
            .include("##Comments")
            .line_end(Pop(1))
    })
}

/// Adds a nestable block-comment context `name` delimited by `open` and `close`.
#[cold]
pub(crate) fn nested_comment(
    lang: Lang,
    name: &'static str,
    open: &'static str,
    close: &'static str,
) -> Lang {
    lang.context(name, Comment, |c| {
        c.rule(M::Spaces, Comment, Stay)
            .rule(M::Str(open), Comment, Push(name))
            .rule(M::Str(close), Comment, Pop(1))
            .include("##Comments")
    })
}

/// Adds a single-line quoted string context with an optional escape regex.
#[cold]
pub(crate) fn quoted(
    lang: Lang,
    name: &str,
    quote: char,
    attr: TokenType,
    escape: Option<(&'static str, TokenType)>,
) -> Lang {
    lang.context(name, attr, |c| {
        let c = match escape {
            Some((pattern, esc_attr)) => c.rule(M::Re(pattern), esc_attr, Stay),
            None => c,
        };
        c.rule(M::Char(quote), attr, Pop(1)).line_end(Pop(1))
    })
}

/// Adds a multi-line quoted string context with an optional escape regex.
#[cold]
pub(crate) fn quoted_multiline(
    lang: Lang,
    name: &str,
    quote: char,
    attr: TokenType,
    escape: Option<(&'static str, TokenType)>,
) -> Lang {
    lang.context(name, attr, |c| {
        let c = match escape {
            Some((pattern, esc_attr)) => c.rule(M::Re(pattern), esc_attr, Stay),
            None => c,
        };
        c.rule(M::Char(quote), attr, Pop(1))
    })
}

/// Adds case-sensitive `M::Kw` rules for each `(list_name, token_type)` pair
/// in order.
#[cold]
pub(crate) fn word_list_rules(mut c: Ctx, lists: &[(&'static str, TokenType)]) -> Ctx {
    for &(list, attr) in lists {
        c = c.rule(M::Kw(list), attr, Stay);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::Language;

    const SAMPLE: Language = Language {
        name: "CommonHelperSample",
        short_name: "commonhelpersample",
        extensions: &[],
    };

    #[test]
    fn helpers_build_valid_contexts_and_rules() {
        let mut lang = Lang::new(SAMPLE)
            .list("kw", &["let"])
            .list("ty", &["int"])
            .context("Normal", Normal, |c| {
                let c = slash_comments(c);
                let c = hash_comment(c);
                let c = line_comment(c, "--", "Dash Comment");
                let c = word_list_rules(c, &[("kw", Keyword), ("ty", DataType)]);
                c.rule(M::Str("(*"), Comment, Push("Nested"))
                    .rule(M::Char('"'), String, Push("Str"))
                    .rule(M::Char('\''), Char, Push("Multi"))
            });
        lang = slash_comment_contexts(lang);
        lang = hash_comment_context(lang);
        lang = line_comment_context(lang, "Dash Comment");
        lang = nested_comment(lang, "Nested", "(*", "*)");
        lang = quoted(lang, "Str", '"', String, Some((r"\\.", SpecialChar)));
        lang = quoted_multiline(lang, "Multi", '\'', Char, None);
        let syntax = lang.build();
        for ctx in [
            "Normal",
            "Line Comment",
            "Block Comment",
            "Hash Comment",
            "Dash Comment",
            "Nested",
            "Str",
            "Multi",
        ] {
            assert!(syntax.context(ctx).is_some(), "missing context {ctx}");
        }
    }
}
