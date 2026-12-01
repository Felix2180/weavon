//! Clean-room Javadoc syntax.

use super::{Ctx, Lang, M, Switch::*};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    Lang::new(super::JAVADOC)
        .weak_delims("@")
        .list("tags", TAGS)
        .context("Normal", Normal, |c| {
            c.rule(M::Str("/**"), Comment, Push("Documentation"))
        })
        .context("Documentation", Normal, |c| {
            c.rule(M::Str("*/"), Comment, Pop(1))
                .rule(M::Re(r"[ \t]+(?=@[A-Za-z])"), Comment, Stay)
                .rule(M::Spaces, Normal, Stay)
                .rule(M::Char('*'), Comment, Push("After Star"))
                .rule(
                    M::Re(r"@(?:param|throws|exception|serialField)\b"),
                    Annotation,
                    Push("Argument"),
                )
                .rule(M::Word("@see"), Annotation, Push("See"))
                .rule(M::Kw("tags"), Annotation, Stay)
                .rule(
                    M::Re(r"\{@(?:code|literal|summary|systemProperty)\b"),
                    Annotation,
                    Push("Literal"),
                )
                .rule(M::Str("{@inheritDoc}"), Annotation, Stay)
                .rule(
                    M::Re(r"\{@(?:link|linkplain|value)\b"),
                    Annotation,
                    Push("Reference"),
                )
                .rule(M::Str("{@"), Comment, Stay)
                .rule(M::AnyOf("@{}"), Comment, Stay)
                .rule(M::Re(r"[0-9][^\s}<]*"), Comment, Stay)
                .include("##Comments")
                .include("FindHTML##HTML")
                .rule(M::AnyOf(".:=!#/?[](),;+-"), Comment, Stay)
                .rule(M::Ident, Normal, Stay)
        })
        .context("After Star", Normal, |c| {
            c.rule(M::Spaces, Normal, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Argument", Comment, |c| {
            c.rule(M::Spaces, Comment, Stay)
                .rule(
                    M::Re(r"<[A-Za-z_]\w*>|[A-Za-z_$][\w.$]*"),
                    Annotation,
                    PopPush(1, "After Argument"),
                )
                .line_end(Pop(1))
                .fallthrough(Pop(1))
        })
        .context("After Argument", Comment, |c| {
            c.rule(M::Spaces, Comment, Pop(1))
                .line_end(Pop(1))
                .fallthrough(Pop(1))
        })
        .context("Literal", Annotation, |c| {
            c.rule(M::Char('}'), Annotation, Pop(1)).line_end(Pop(1))
        })
        .context("Reference", Normal, |c| {
            reference(c.rule(M::Char('}'), Annotation, Pop(1))).line_end(Pop(1))
        })
        .context("See", Normal, |c| {
            reference(c.rule(M::Char('"'), Annotation, Push("Quoted Reference")))
                .rule(M::Str("*/"), Comment, Pop(2))
                .include("FindHTML##HTML")
                .line_end(Pop(1))
        })
        .context("Quoted Reference", Normal, |c| {
            c.rule(M::Char('"'), Annotation, Pop(1)).line_end(Pop(2))
        })
        .build()
}

#[cold]
fn reference(c: Ctx) -> Ctx {
    c.rule(M::AnyOf(".#(),"), Annotation, Stay)
}

const TAGS: &[&str] = &[
    "@author",
    "@deprecated",
    "@return",
    "@serial",
    "@serialData",
    "@since",
    "@version",
];
