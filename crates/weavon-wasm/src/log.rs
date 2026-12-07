//! Pandoc-compatible JSON serialization for [`weavon_core::LogMessage`] entries.
//!
//! Matches the schema and key order of `weavon --log` / Pandoc's
//! `encodeLogMessages`: each entry has `type`, `verbosity`, the variant's
//! structured fields (`contents`, `message`, `path`, `source`, `line`,
//! `column`, then remaining keys in code-point order), and `pretty`.

#![forbid(unsafe_code)]

use weavon_ast::Text;
use weavon_ast::json::JsonWriter;
use weavon_core::{LogMessage, SourcePos};

enum LogVal<'a> {
    Str(&'a str),
    Owned(String),
    I64(i64),
    U64(u64),
    Strs(&'a [Text]),
    Pos(&'a SourcePos),
}

fn pos_fields<'a>(
    contents: Option<&'a str>,
    pos: &'a SourcePos,
) -> Vec<(&'static str, LogVal<'a>)> {
    let mut fields = Vec::with_capacity(4);
    if let Some(contents) = contents {
        fields.push(("contents", LogVal::Str(contents)));
    }
    fields.push(("source", LogVal::Str(&pos.source)));
    fields.push(("line", LogVal::U64(u64::from(pos.line))));
    fields.push(("column", LogVal::U64(u64::from(pos.column))));
    fields
}

/// Writes `messages` as a Pandoc-compatible JSON array into `writer`.
pub(crate) fn write_log_array(writer: &mut JsonWriter, messages: &[LogMessage]) {
    writer.array(|w| {
        for message in messages {
            write_log_entry(w, message);
        }
    });
}

fn write_log_entry(w: &mut JsonWriter, message: &LogMessage) {
    let (kind, mut fields): (&str, Vec<(&str, LogVal<'_>)>) = match message {
        LogMessage::NotUtf8Encoded(source) => {
            ("NotUTF8Encoded", vec![("source", LogVal::Str(source))])
        }
        LogMessage::CouldNotDeduceFormat(extensions, format) => (
            "CouldNotDeduceFormat",
            vec![
                ("extensions", LogVal::Strs(extensions)),
                ("format", LogVal::Str(format)),
            ],
        ),
        LogMessage::LoadedResource(original, found) => (
            "LoadedResource",
            vec![("for", LogVal::Str(original)), ("from", LogVal::Str(found))],
        ),
        LogMessage::NoTitleElement(fallback) => {
            ("NoTitleElement", vec![("fallback", LogVal::Str(fallback))])
        }
        LogMessage::NoLangSpecified => ("NoLangSpecified", Vec::new()),
        LogMessage::InvalidLang(lang) => ("InvalidLang", vec![("lang", LogVal::Str(lang))]),
        LogMessage::RunningFilter(path) => ("RunningFilter", vec![("path", LogVal::Str(path))]),
        LogMessage::FilterCompleted(path, ms) => (
            "FilterCompleted",
            vec![
                ("path", LogVal::Str(path)),
                ("milliseconds", LogVal::Owned(ms.to_string())),
            ],
        ),
        LogMessage::Deprecated(thing, detail) => (
            "Deprecated",
            vec![
                ("message", LogVal::Str(detail)),
                ("thing", LogVal::Str(thing)),
            ],
        ),
        LogMessage::NoTranslation(term) => ("NoTranslation", vec![("term", LogVal::Str(term))]),
        LogMessage::CouldNotLoadTranslations(lang, detail) => (
            "CouldNotLoadTranslations",
            vec![
                ("message", LogVal::Str(detail)),
                ("lang", LogVal::Str(lang)),
            ],
        ),
        LogMessage::CiteprocWarning(detail) => {
            ("CiteprocWarning", vec![("message", LogVal::Str(detail))])
        }
        LogMessage::CouldNotFetchResource(path, detail) => (
            "CouldNotFetchResource",
            vec![
                ("message", LogVal::Str(detail)),
                ("path", LogVal::Str(path)),
            ],
        ),
        LogMessage::CouldNotDetermineImageSize(path, detail) => (
            "CouldNotDetermineImageSize",
            vec![
                ("message", LogVal::Str(detail)),
                ("path", LogVal::Str(path)),
            ],
        ),
        LogMessage::CouldNotConvertImage(path, detail) => (
            "CouldNotConvertImage",
            vec![
                ("message", LogVal::Str(detail)),
                ("path", LogVal::Str(path)),
            ],
        ),
        LogMessage::Fetching(path) => ("Fetching", vec![("path", LogVal::Str(path))]),
        LogMessage::Extracting(path) => ("Extracting", vec![("path", LogVal::Str(path))]),
        LogMessage::CouldNotDetermineMimeType(path) => (
            "CouldNotDetermineMimeType",
            vec![("path", LogVal::Str(path))],
        ),
        LogMessage::NoteDefinedButNotUsed(key, pos) => {
            let mut fields = pos_fields(None, pos);
            fields.push(("key", LogVal::Str(key)));
            ("NoteDefinedButNotUsed", fields)
        }
        LogMessage::SkippedContent(contents, pos) => {
            ("SkippedContent", pos_fields(Some(contents), pos))
        }
        LogMessage::DuplicateLinkReference(contents, pos) => {
            ("DuplicateLinkReference", pos_fields(Some(contents), pos))
        }
        LogMessage::DuplicateNoteReference(contents, pos) => {
            ("DuplicateNoteReference", pos_fields(Some(contents), pos))
        }
        LogMessage::DuplicateIdentifier(contents, pos) => {
            ("DuplicateIdentifier", pos_fields(Some(contents), pos))
        }
        LogMessage::ReferenceNotFound(contents, pos) => {
            ("ReferenceNotFound", pos_fields(Some(contents), pos))
        }
        LogMessage::CircularReference(contents, pos) => {
            ("CircularReference", pos_fields(Some(contents), pos))
        }
        LogMessage::UndefinedToggle(contents, pos) => {
            ("UndefinedToggle", pos_fields(Some(contents), pos))
        }
        LogMessage::ParsingUnescaped(contents, pos) => {
            ("ParsingUnescaped", pos_fields(Some(contents), pos))
        }
        LogMessage::CouldNotLoadIncludeFile(path, pos) => {
            let mut fields = vec![("path", LogVal::Str(path))];
            fields.extend(pos_fields(None, pos));
            ("CouldNotLoadIncludeFile", fields)
        }
        LogMessage::CouldNotParseIncludeFile(path, pos) => {
            let mut fields = vec![("path", LogVal::Str(path))];
            fields.extend(pos_fields(None, pos));
            ("CouldNotParseIncludeFile", fields)
        }
        LogMessage::MacroAlreadyDefined(name, pos) => {
            let mut fields = vec![("name", LogVal::Str(name))];
            fields.extend(pos_fields(None, pos));
            ("MacroAlreadyDefined", fields)
        }
        LogMessage::ScriptingInfo(detail, pos) => {
            let mut fields = vec![("message", LogVal::Str(detail))];
            if let Some(pos) = pos {
                fields.extend(pos_fields(None, pos));
            }
            ("ScriptingInfo", fields)
        }
        LogMessage::ScriptingWarning(detail, pos) => {
            let mut fields = vec![("message", LogVal::Str(detail))];
            if let Some(pos) = pos {
                fields.extend(pos_fields(None, pos));
            }
            ("ScriptingWarning", fields)
        }
        LogMessage::YamlWarning(pos, detail) => {
            let mut fields = vec![("message", LogVal::Str(detail))];
            fields.extend(pos_fields(None, pos));
            ("YamlWarning", fields)
        }
        LogMessage::CouldNotConvertTexMath(input, detail) => (
            "CouldNotConvertTeXMath",
            vec![
                ("contents", LogVal::Str(input)),
                ("message", LogVal::Str(detail)),
            ],
        ),
        LogMessage::IgnoredElement(element) => {
            ("IgnoredElement", vec![("contents", LogVal::Str(element))])
        }
        LogMessage::InlineNotRendered(shown) => {
            ("InlineNotRendered", vec![("contents", LogVal::Str(shown))])
        }
        LogMessage::BlockNotRendered(shown) => {
            ("BlockNotRendered", vec![("contents", LogVal::Str(shown))])
        }
        LogMessage::DocxParserWarning(detail) => {
            ("DocxParserWarning", vec![("contents", LogVal::Str(detail))])
        }
        LogMessage::PowerpointTemplateWarning(detail) => (
            "PowerpointTemplateWarning",
            vec![("contents", LogVal::Str(detail))],
        ),
        LogMessage::IgnoredIoError(detail) => {
            ("IgnoredIOError", vec![("contents", LogVal::Str(detail))])
        }
        LogMessage::CouldNotParseCss(detail) => {
            ("CouldNotParseCSS", vec![("message", LogVal::Str(detail))])
        }
        LogMessage::CouldNotHighlight(detail) => {
            ("CouldNotHighlight", vec![("message", LogVal::Str(detail))])
        }
        LogMessage::MissingCharacter(character) => (
            "MissingCharacter",
            vec![("message", LogVal::Str(character))],
        ),
        LogMessage::UnusualConversion(detail) => {
            ("UnusualConversion", vec![("message", LogVal::Str(detail))])
        }
        LogMessage::UnexpectedXmlElement(element, parent) => (
            "UnexpectedXmlElement",
            vec![
                ("element", LogVal::Str(element)),
                ("parent", LogVal::Str(parent)),
            ],
        ),
        LogMessage::UnknownOrgExportOption(option) => (
            "UnknownOrgExportOption",
            vec![("option", LogVal::Str(option))],
        ),
        LogMessage::AtxHeadingInLhs(level, text) => (
            "ATXHeadingInLHS",
            vec![
                ("level", LogVal::I64(*level)),
                ("contents", LogVal::Str(text)),
            ],
        ),
        LogMessage::EnvironmentVariableUndefined(name) => (
            "EnvironmentVariableUndefined",
            vec![("variable", LogVal::Str(name))],
        ),
        LogMessage::DuplicateAttribute(attribute, value) => (
            "DuplicateAttribute",
            vec![
                ("attribute", LogVal::Str(attribute)),
                ("value", LogVal::Str(value)),
            ],
        ),
        LogMessage::MakePdfInfo(description, detail) => (
            "MakePDFInfo",
            vec![
                ("description", LogVal::Str(description)),
                ("contents", LogVal::Str(detail)),
            ],
        ),
        LogMessage::MakePdfWarning(detail) => {
            ("MakePDFWarning", vec![("message", LogVal::Str(detail))])
        }
        LogMessage::UnclosedDiv(open, close) => (
            "UnclosedDiv",
            vec![
                ("openpos", LogVal::Pos(open)),
                ("closepos", LogVal::Pos(close)),
            ],
        ),
        LogMessage::UnsupportedCodePage(codepage) => (
            "UnsupportedCodePage",
            vec![("codepage", LogVal::I64(*codepage))],
        ),
    };
    fields.push(("pretty", LogVal::Owned(message.text().into())));
    // Pandoc's `encodeLogMessages` puts these keys first, then the rest in
    // code-point order.
    const KEY_ORDER: [&str; 6] = ["contents", "message", "path", "source", "line", "column"];
    fields.sort_by_key(|&(name, _)| {
        (
            KEY_ORDER
                .iter()
                .position(|key| *key == name)
                .unwrap_or(KEY_ORDER.len()),
            name,
        )
    });
    w.item(|w| {
        w.object(|w| {
            w.field_str("type", kind)
                .field_str("verbosity", message.level().label());
            for (name, value) in &fields {
                match value {
                    LogVal::Str(text) => {
                        w.field_str(name, text);
                    }
                    LogVal::Owned(text) => {
                        w.field_str(name, text);
                    }
                    LogVal::I64(n) => {
                        w.field_i64(name, *n);
                    }
                    LogVal::U64(n) => {
                        w.field_u64(name, *n);
                    }
                    LogVal::Pos(pos) => {
                        w.field(name, |w| {
                            w.object(|w| {
                                w.field_str("source", &pos.source)
                                    .field_u64("line", u64::from(pos.line))
                                    .field_u64("column", u64::from(pos.column));
                            });
                        });
                    }
                    LogVal::Strs(items) => {
                        w.field(name, |w| {
                            w.array(|w| {
                                for item in *items {
                                    w.item_str(item);
                                }
                            });
                        });
                    }
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn serializes_empty_and_structured_log_entries() {
        let mut empty = JsonWriter::new();
        write_log_array(&mut empty, &[]);
        assert_eq!(empty.into_string(), "[]");

        let mut writer = JsonWriter::new();
        write_log_array(
            &mut writer,
            &[
                LogMessage::DuplicateLinkReference("[x]".into(), SourcePos::new("", 2, 1)),
                LogMessage::CouldNotConvertTexMath("\\bad{".into(), "unexpected EOF".into()),
                LogMessage::NoTitleElement("-".into()),
            ],
        );
        let parsed: serde_json::Value = serde_json::from_str(&writer.into_string()).unwrap();
        let arr = parsed.as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0]["type"], "DuplicateLinkReference");
        assert_eq!(arr[0]["verbosity"], "WARNING");
        assert_eq!(arr[0]["contents"], "[x]");
        assert_eq!(arr[0]["line"], 2);
        assert_eq!(arr[0]["column"], 1);
        assert_eq!(
            arr[0]["pretty"],
            "Duplicate link reference '[x]' at line 2 column 1"
        );
        assert_eq!(arr[1]["type"], "CouldNotConvertTeXMath");
        assert_eq!(arr[1]["verbosity"], "WARNING");
        assert_eq!(arr[1]["contents"], "\\bad{");
        assert_eq!(arr[1]["message"], "unexpected EOF");
        assert_eq!(arr[2]["type"], "NoTitleElement");
        assert_eq!(arr[2]["verbosity"], "INFO");
        assert_eq!(arr[2]["fallback"], "-");
    }
}
