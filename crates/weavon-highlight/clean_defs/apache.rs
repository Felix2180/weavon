//! Clean-room Apache Configuration syntax.

use super::{Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

const DIRECTIVES: &[&str] = &[
    "AllowOverride",
    "AuthType",
    "ExpiresActive",
    "LogLevel",
    "Options",
    "RewriteEngine",
    "SSLEngine",
    "Timeout",
    "UseCanonicalName",
];
const OPTIONS: &[&str] = &[
    "All",
    "AuthConfig",
    "Digest",
    "ETag",
    "ExecCGI",
    "FileInfo",
    "FollowSymLinks",
    "Full",
    "Includes",
    "IncludesNOEXEC",
    "Indexes",
    "Limit",
    "MultiViews",
    "None",
    "OS",
    "Off",
    "On",
    "Options",
    "Prod",
    "ProductOnly",
    "Script",
    "SymLinksIfOwnerMatch",
];

#[cold]
pub(crate) fn syntax() -> Syntax {
    let start = opts().first_non_space();
    let lang = Lang::new(super::APACHE)
        .list("directives", DIRECTIVES)
        .list("options", OPTIONS)
        .context("Normal", Normal, |c| {
            c.rule_with(M::Char('#'), Comment, Push("Hash Comment"), start)
                .rule_with(M::Re(r"</[\w-]+>"), Function, Push("After Tag"), start)
                .rule_with(M::Re(r"<[\w-]+"), Function, Push("Tag"), start)
                .rule_with(M::KwI("directives"), Extension, Push("Options"), start)
                .rule_with(
                    M::Re(r"[A-Za-z][\w-]*(?=\s)"),
                    Normal,
                    Push("Arguments"),
                    start,
                )
        })
        .context("Tag", Attribute, |c| {
            c.rule(M::Char('>'), Function, PopPush(1, "After Tag"))
                .line_end(Pop(1))
        })
        .context("After Tag", Error, |c| {
            c.rule(M::Spaces, Normal, Stay).line_end(Pop(1))
        })
        .context("Arguments", String, |c| {
            c.rule(M::Re(r"#.*"), Error, Stay).line_end(Pop(1))
        })
        .context("Options", Char, |c| {
            c.rule(M::KwI("options"), Keyword, Stay)
                .rule_with(
                    M::Re(r"[+-](?=[a-z])"),
                    Keyword,
                    Push("Signed Option"),
                    opts().insensitive(),
                )
                .rule(M::Re(r"[0-9]+(?:\.[0-9]+)?"), Float, Stay)
                .rule(M::Re(r"#.*"), Error, Stay)
                .line_end(Pop(1))
        })
        .context("Signed Option", Char, |c| {
            c.rule(M::KwI("options"), Keyword, Pop(1))
                .fallthrough(Pop(1))
        });
    common::hash_comment_context(lang).build()
}
