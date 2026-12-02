//! Small helpers that the native engines share.

use std::io;

use weavon_ast::{Block, Inline, MetaValue};
use weavon_core::{Host, PathKind};

/// Returns the plain text of inlines. A space, a soft break and a line
/// break give one space. Notes give no text.
pub(crate) fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    push_inlines(&mut out, inlines);
    out
}

fn push_inlines(out: &mut String, inlines: &[Inline]) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Math(_, text) => {
                out.push_str(text);
            }
            Inline::Code(b) => {
                let (_, text) = &**b;
                out.push_str(text);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children) => push_inlines(out, children),
            Inline::Cite(b) => {
                let (_, children) = &**b;
                push_inlines(out, children)
            }
            Inline::Link(b) | Inline::Image(b) => {
                let (_, children, _) = &**b;
                push_inlines(out, children)
            }
            Inline::Span(b) => {
                let (_, children) = &**b;
                push_inlines(out, children)
            }
            Inline::Quoted(quote, children) => {
                let mark = match quote {
                    weavon_ast::QuoteType::SingleQuote => '\'',
                    weavon_ast::QuoteType::DoubleQuote => '"',
                };
                out.push(mark);
                push_inlines(out, children);
                out.push(mark);
            }
            Inline::RawInline(_) | Inline::Note(_) => {}
        }
    }
}

/// Returns the plain text of blocks, with one space between blocks.
pub(crate) fn stringify_blocks(blocks: &[Block]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        let text = match block {
            Block::Plain(inlines) | Block::Para(inlines) => stringify(inlines),
            Block::Header(b) => {
                let (_, _, inlines) = &**b;
                stringify(inlines)
            }
            Block::LineBlock(lines) => lines
                .iter()
                .map(|line| stringify(line))
                .collect::<Vec<_>>()
                .join(" "),
            Block::CodeBlock(b) => {
                let (_, text) = &**b;
                text.to_string()
            }
            Block::BlockQuote(children) => stringify_blocks(children),
            Block::Div(b) => {
                let (_, children) = &**b;
                stringify_blocks(children)
            }
            Block::Figure(b) => {
                let (_, _, children) = &**b;
                stringify_blocks(children)
            }
            Block::BulletList(items) => items
                .iter()
                .map(|item| stringify_blocks(item))
                .collect::<Vec<_>>()
                .join(" "),
            Block::OrderedList(b) => {
                let (_, items) = &**b;
                items
                    .iter()
                    .map(|item| stringify_blocks(item))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            Block::DefinitionList(items) => items
                .iter()
                .map(|(term, defs)| {
                    let mut text = stringify(term);
                    for def in defs {
                        text.push(' ');
                        text.push_str(&stringify_blocks(def));
                    }
                    text
                })
                .collect::<Vec<_>>()
                .join(" "),
            Block::Table(_) | Block::RawBlock(_) | Block::HorizontalRule => String::new(),
        };
        if !text.is_empty() {
            parts.push(text);
        }
    }
    parts.join(" ")
}

/// Returns the plain text of a metadata value, or `None` for a map.
pub(crate) fn meta_text(value: &MetaValue) -> Option<String> {
    match value {
        MetaValue::MetaString(text) => Some(text.to_string()),
        MetaValue::MetaBool(flag) => Some(flag.to_string()),
        MetaValue::MetaInlines(inlines) => Some(stringify(inlines)),
        MetaValue::MetaBlocks(blocks) => Some(stringify_blocks(blocks)),
        MetaValue::MetaList(items) => {
            let parts: Vec<String> = items.iter().filter_map(meta_text).collect();
            Some(parts.join("; "))
        }
        MetaValue::MetaMap(_) => None,
    }
}

/// Returns each list of blocks directly inside a block, for a change.
pub(crate) fn child_block_lists_mut(block: &mut Block) -> Vec<&mut Vec<Block>> {
    match block {
        Block::BlockQuote(children) => vec![children],
        Block::Div(b) => {
            let (_, children) = &mut **b;
            vec![children]
        }
        Block::Figure(b) => {
            let (_, caption, children) = &mut **b;
            vec![&mut caption.long, children]
        }
        Block::BulletList(items) => items.iter_mut().collect(),
        Block::OrderedList(b) => {
            let (_, items) = &mut **b;
            items.iter_mut().collect()
        }
        Block::DefinitionList(items) => items
            .iter_mut()
            .flat_map(|(_, defs)| defs.iter_mut())
            .collect(),
        Block::Table(table) => {
            let mut lists: Vec<&mut Vec<Block>> = vec![&mut table.caption.long];
            let rows = table
                .head
                .rows
                .iter_mut()
                .chain(
                    table
                        .bodies
                        .iter_mut()
                        .flat_map(|body| body.head.iter_mut().chain(body.body.iter_mut())),
                )
                .chain(table.foot.rows.iter_mut());
            for row in rows {
                for cell in &mut row.cells {
                    lists.push(&mut cell.content);
                }
            }
            lists
        }
        Block::Plain(_)
        | Block::Para(_)
        | Block::LineBlock(_)
        | Block::CodeBlock(_)
        | Block::RawBlock(_)
        | Block::Header(_)
        | Block::HorizontalRule => Vec::new(),
    }
}

/// Joins a directory and a relative path with `/`, and removes `.` and
/// `..` parts where possible. An absolute `path` stays as it is.
pub(crate) fn join_path(dir: &str, path: &str) -> String {
    if is_absolute_path(path) || dir.is_empty() || dir == "." {
        return normalize_path(path);
    }
    normalize_path(&format!("{}/{path}", dir.trim_end_matches('/')))
}

/// Returns `true` for a path that starts at a root: `/x`, `\x` or `C:\x`.
pub(crate) fn is_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with('\\')
        || (bytes.len() > 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
}

/// Removes `.` parts, empty parts and each `..` that follows a normal part.
pub(crate) fn normalize_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.last() {
                Some(&last) if last != ".." => {
                    parts.pop();
                }
                _ if absolute => {}
                _ => parts.push(".."),
            },
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    match (absolute, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_owned(),
        (false, false) => joined,
    }
}

/// Returns the directory part of a path: `a/b.md` gives `a`, `b.md` gives
/// the empty string, and `/b.md` gives `/`.
pub(crate) fn parent_dir(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        Some(0) => "/".to_owned(),
        Some(index) => path[..index].to_owned(),
        None => String::new(),
    }
}

/// Writes `contents` to `path` through a new file in the same folder and a
/// rename, so a reader never sees a part of the file. A symbolic link, a
/// folder or another object that is not a regular file at `path` gives an
/// error of the kind [`io::ErrorKind::InvalidInput`].
///
/// With `confined`, [`Host::write_media_file`] writes the new file, so a
/// symbolic link at the folder also gives an error. A host that cannot
/// tell the kind of a path or cannot rename (for example a host in memory)
/// gets a direct write.
pub(crate) fn replace_file(
    host: &mut dyn Host,
    path: &str,
    contents: &[u8],
    confined: bool,
) -> io::Result<()> {
    match host.path_kind(path, false) {
        Ok(PathKind::Missing | PathKind::File) => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{path}: the path is not a regular file"),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {
            return host.write_file(path, contents);
        }
        Err(error) => return Err(error),
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let dir = match parent_dir(path) {
        dir if dir.is_empty() => ".".to_owned(),
        dir => dir,
    };
    let suffix: String = host
        .random_bytes(8)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let temp_name = format!(".{name}.{suffix}.tmp");
    let temp = if dir.ends_with(['/', '\\']) {
        format!("{dir}{temp_name}")
    } else {
        format!("{dir}/{temp_name}")
    };
    if confined {
        host.write_media_file(&dir, &temp_name, contents)?;
    } else {
        host.write_file(&temp, contents)?;
    }
    match host.rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = host.remove_file(&temp);
            if error.kind() == io::ErrorKind::Unsupported {
                host.write_file(path, contents)
            } else {
                Err(error)
            }
        }
    }
}

/// Returns `true` when a URL starts with a scheme, for example `https:` or
/// `mailto:`. A Windows drive letter such as `C:` is not a scheme.
pub(crate) fn has_scheme(url: &str) -> bool {
    let Some(colon) = url.find(':') else {
        return false;
    };
    let scheme = &url[..colon];
    scheme.len() > 1
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Decodes `%XX` escapes. A bad escape stays as it is.
pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(hex) = text.get(index + 1..index + 3)
            && let Ok(value) = u8::from_str_radix(hex, 16)
        {
            out.push(value);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// The cross-reference kinds and their identifier prefixes.
pub(crate) const CROSSREF_PREFIXES: &[&str] = &["fig", "tbl", "eq", "lst", "sec"];

/// Splits a cross-reference identifier into its lowercase prefix and its
/// full identifier with a lowercase prefix: `Fig:a` gives `("fig", "fig:a")`.
/// Returns `None` for an identifier without a known prefix.
pub(crate) fn crossref_target(id: &str) -> Option<(&'static str, String)> {
    let (prefix, rest) = id.split_once(':')?;
    let lower = prefix.to_ascii_lowercase();
    let known = CROSSREF_PREFIXES.iter().find(|&&p| p == lower)?;
    Some((known, format!("{known}:{rest}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_join_and_normalize() {
        assert_eq!(join_path("docs", "a.md"), "docs/a.md");
        assert_eq!(join_path("docs/sub", "../a.md"), "docs/a.md");
        assert_eq!(join_path("", "./a.md"), "a.md");
        assert_eq!(join_path("docs", "/abs/a.md"), "/abs/a.md");
        assert_eq!(join_path("/", "a.md"), "/a.md");
        assert_eq!(normalize_path("../x/./y"), "../x/y");
        assert_eq!(parent_dir("a/b/c.md"), "a/b");
        assert_eq!(parent_dir("c.md"), "");
        assert_eq!(parent_dir("/c.md"), "/");
    }

    #[test]
    fn schemes_and_escapes() {
        assert!(has_scheme("https://x"));
        assert!(has_scheme("mailto:a@b"));
        assert!(!has_scheme("C:/x"));
        assert!(!has_scheme("a/b:c"));
        assert_eq!(percent_decode("a%20b%zz"), "a b%zz");
    }

    #[test]
    fn crossref_targets_lowercase_the_prefix() {
        assert_eq!(crossref_target("Fig:a"), Some(("fig", "fig:a".into())));
        assert_eq!(crossref_target("smith2020"), None);
        assert_eq!(crossref_target("foo:bar"), None);
    }
}
