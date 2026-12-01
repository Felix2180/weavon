//! The set of known syntax definitions and the language lookup.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use crate::clean;
use crate::syntax::{self, Syntax};
use crate::token::{SourceLine, TokenType};
use crate::tokenizer::HighlightError;
use crate::xml;

/// The embedded syntax definitions: one zlib stream for each definition,
/// made by `build.rs` from `data/syntax-definitions.txt`.
static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/syntax-definitions.zlib"));

#[derive(Debug)]
struct XmlMetadata {
    path: &'static str,
    name: &'static str,
    extensions: &'static str,
    /// The place of the stream in [`EMBEDDED`].
    range: std::ops::Range<usize>,
    /// The length of the definition text.
    len: usize,
}

const XML_INDEX: &[XmlMetadata] = &include!(concat!(env!("OUT_DIR"), "/syntax-index.rs"));

/// The result of [`Registry::highlight_classes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightedCode {
    /// The lower-case short name of the syntax, or empty for code without
    /// a syntax. Pass it to [`FormatOptions::from_attr`](crate::FormatOptions::from_attr).
    pub language: String,
    /// The highlighted lines.
    pub lines: Vec<SourceLine>,
}

/// A set of syntax definitions, keyed by the full syntax name.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    syntaxes: BTreeMap<String, Entry>,
}

/// A definition and its keyword lists as this registry resolves them.
#[derive(Debug, Clone)]
struct Entry {
    definition: Definition,
    /// The definition with its keyword lists resolved against the lists of
    /// the whole registry. Clones of a registry share the lock while they
    /// hold the same definitions. [`Registry::insert_all`] gives each entry
    /// a new lock, because a new definition can change the lists that an
    /// `include` reaches.
    resolved: Arc<OnceLock<Option<Syntax>>>,
}

/// A definition with its keyword lists not resolved.
#[derive(Debug, Clone)]
enum Definition {
    Owned(Arc<Syntax>),
    /// An embedded definition. Each registry shares it, because the parse
    /// depends only on the source.
    Embedded(Arc<EmbeddedDefinition>),
}

#[derive(Debug)]
struct EmbeddedDefinition {
    short_name: String,
    extensions: Vec<String>,
    source: Source,
    parsed: OnceLock<Option<Syntax>>,
}

#[derive(Debug, Clone, Copy)]
enum Source {
    Xml(&'static XmlMetadata),
    Clean(fn() -> Syntax),
}

impl Definition {
    fn embedded(short_name: String, extensions: Vec<String>, source: Source) -> Self {
        Self::Embedded(Arc::new(EmbeddedDefinition {
            short_name,
            extensions,
            source,
            parsed: OnceLock::new(),
        }))
    }

    fn short_name(&self) -> &str {
        match self {
            Self::Owned(syntax) => &syntax.short_name,
            Self::Embedded(definition) => &definition.short_name,
        }
    }

    fn extensions(&self) -> &[String] {
        match self {
            Self::Owned(syntax) => &syntax.extensions,
            Self::Embedded(definition) => &definition.extensions,
        }
    }

    fn parsed(&self) -> Option<&Syntax> {
        match self {
            Self::Owned(syntax) => Some(syntax),
            Self::Embedded(definition) => definition
                .parsed
                .get_or_init(|| match definition.source {
                    Source::Xml(metadata) => {
                        let stream = EMBEDDED.get(metadata.range.clone())?;
                        let text = crate::inflate(stream, metadata.len)?;
                        parse_definition(metadata.path, &text).ok()
                    }
                    Source::Clean(build) => Some(build()),
                })
                .as_ref(),
        }
    }
}

impl Entry {
    fn new(definition: Definition) -> Self {
        Self {
            definition,
            resolved: Arc::default(),
        }
    }

    /// The definition with its keyword lists resolved against the lists of
    /// `registry`, which must hold this entry.
    fn resolved(&self, registry: &Registry) -> Option<&Syntax> {
        self.resolved
            .get_or_init(|| {
                let mut budget = syntax::MAX_RESOLVED_BYTES;
                self.resolve(registry, &mut budget)
            })
            .as_ref()
    }

    fn resolve(&self, registry: &Registry, budget: &mut usize) -> Option<Syntax> {
        debug_assert!(
            registry
                .syntaxes
                .values()
                .any(|entry| Arc::ptr_eq(&entry.resolved, &self.resolved)),
            "an entry resolves only against its own registry"
        );
        let mut syntax = self.definition.parsed()?.clone();
        syntax::resolve_syntax_keywords(
            &mut syntax,
            |name, list| registry.keyword_list(name, list),
            budget,
        );
        Some(syntax)
    }
}

/// The most definition files that [`Registry::load_dir`] reads from one
/// directory. Skylighting has 200.
pub const MAX_DEFINITION_FILES: usize = 4096;

/// The largest definition file that [`Registry::load_dir`] reads. The
/// largest file of skylighting has about 300 KB.
pub const MAX_DEFINITION_BYTES: usize = 16 * 1024 * 1024;

/// The largest cumulative raw byte size across all syntax definition files
/// loaded into one registry (64 MiB).
pub const MAX_TOTAL_DEFINITION_BYTES: usize = 64 * 1024 * 1024;

/// The sorted paths in `dir` of the `.xml` names of `names`, without `._`
/// names.
fn definition_files(dir: &str, names: Vec<String>) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    for name in names {
        let wanted =
            Path::new(&name).extension().is_some_and(|x| x == "xml") && !name.starts_with("._");
        if wanted {
            if files.len() == MAX_DEFINITION_FILES {
                return Err(format!(
                    "{dir}: more than {MAX_DEFINITION_FILES} syntax definitions"
                ));
            }
            files.push(Path::new(dir).join(name).to_string_lossy().into_owned());
        }
    }
    files.sort();
    Ok(files)
}

impl Registry {
    /// An empty registry.
    ///
    /// ```
    /// let registry = weavon_highlight::Registry::new();
    /// assert!(registry.lookup("rust").is_none());
    /// ```
    pub fn new() -> Registry {
        Registry::default()
    }

    /// The registry of the embedded definitions and the clean-room
    /// languages of the crate. Definitions load on demand.
    ///
    /// ```
    /// let registry = weavon_highlight::Registry::embedded();
    /// assert_eq!(registry.lookup("rs").map(|s| s.name()), Some("Rust"));
    /// assert_eq!(registry.lookup("js").map(|s| s.name()), Some("JavaScript"));
    /// ```
    pub fn embedded() -> &'static Registry {
        static EMBEDDED_REGISTRY: OnceLock<Registry> = OnceLock::new();
        EMBEDDED_REGISTRY.get_or_init(Self::index_embedded)
    }

    fn index_embedded() -> Self {
        let xml = XML_INDEX.iter().map(|metadata| {
            let definition = Definition::embedded(
                syntax::short_name(metadata.path),
                syntax::extensions(metadata.extensions),
                Source::Xml(metadata),
            );
            (metadata.name, definition)
        });
        let clean = clean::DEFINITIONS.iter().map(|&(language, build)| {
            let extensions = language.extensions.iter().map(|word| (*word).to_string());
            let definition = Definition::embedded(
                language.short_name.to_string(),
                extensions.collect(),
                Source::Clean(build),
            );
            (language.name, definition)
        });
        // A clean-room definition replaces an XML definition of the same name.
        let syntaxes = xml
            .chain(clean)
            .map(|(name, definition)| (name.to_string(), Entry::new(definition)))
            .collect();
        Registry { syntaxes }
    }

    fn keyword_list(&self, name: &str, list: &str) -> Option<&[syntax::ListItem]> {
        self.syntaxes
            .get(name)
            .and_then(|entry| entry.definition.parsed())
            .and_then(|syntax| syntax.lists.get(list))
            .map(Vec::as_slice)
    }

    /// Adds one definition from the text of its XML file. A definition with
    /// the same full name replaces the earlier one.
    ///
    /// ```
    /// let mut registry = weavon_highlight::Registry::new();
    /// let xml = r#"<language name="Tiny" extensions="*.tiny"><highlighting>
    ///   <contexts><context name="Normal" attribute="Normal Text"/></contexts>
    ///   <itemDatas><itemData name="Normal Text" defStyleNum="dsNormal"/></itemDatas>
    ///   </highlighting></language>"#;
    /// registry.add_definition("tiny.xml", xml).unwrap();
    /// assert_eq!(registry.lookup("x.tiny").map(|s| s.name()), Some("Tiny"));
    /// assert_eq!(registry.lookup("tiny").map(|s| s.name()), Some("Tiny"));
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the parse error of the file, with the path, as skylighting
    /// gives it.
    pub fn add_definition(&mut self, path: &str, text: &str) -> Result<(), String> {
        let s = parse_definition(path, text)
            .map_err(|e| format!("Error parsing file {}: {e}", haskell_show(path)))?;
        self.insert_all(vec![s]);
        Ok(())
    }

    /// Adds each `.xml` file of the directory `dir`. `names` are the names
    /// of the entries of `dir`, and `read` reads one file. A writer passes
    /// the result of `Host::list_directory` (via `Context`) and the file read of its
    /// `Context`, so that the sandbox rules apply. Names that start with
    /// `._` are skipped. The files are added in name order.
    ///
    /// ```
    /// use weavon_highlight::Registry;
    /// let mut registry = Registry::new();
    /// let loaded = registry.load_dir("defs", vec!["notes.txt".to_string()], |_| Ok(Vec::new()));
    /// assert_eq!(loaded, Ok(()));
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the first read or parse error. A directory with more than
    /// [`MAX_DEFINITION_FILES`] definition files, or a file larger than
    /// [`MAX_DEFINITION_BYTES`], is an error.
    pub fn load_dir(
        &mut self,
        dir: &str,
        names: Vec<String>,
        mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        let files = definition_files(dir, names)?;
        let mut parsed = Vec::with_capacity(files.len());
        let mut total_bytes: usize = 0;
        for path in &files {
            let bytes = read(path)?;
            total_bytes = total_bytes.saturating_add(bytes.len());
            if total_bytes > MAX_TOTAL_DEFINITION_BYTES {
                return Err(format!(
                    "{dir}: syntax definitions exceed {MAX_TOTAL_DEFINITION_BYTES} bytes"
                ));
            }
            let syntax = parse_bytes(path, &bytes)
                .map_err(|e| format!("Error parsing file {}: {e}", haskell_show(path)))?;
            parsed.push(syntax);
        }
        self.insert_all(parsed);
        Ok(())
    }

    /// Adds definition files that the caller has read: each one is a path
    /// and the bytes of the file, in the order of the command line. A
    /// definition with the same full name as an earlier one replaces it.
    ///
    /// ```
    /// use weavon_highlight::Registry;
    /// let mut registry = Registry::new();
    /// let xml = r#"<language name="Tiny" extensions="*.tiny"><highlighting>
    ///   <contexts><context name="Normal" attribute="Normal Text"/></contexts>
    ///   <itemDatas><itemData name="Normal Text" defStyleNum="dsNormal"/></itemDatas>
    ///   </highlighting></language>"#;
    /// assert_eq!(registry.add_definitions([("tiny.xml", xml.as_bytes())]), Ok(()));
    /// assert_eq!(registry.lookup("tiny").map(|s| s.name()), Some("Tiny"));
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the first parse error without the path, as Pandoc reports it
    /// for `--syntax-definition`, or an error for more than
    /// [`MAX_DEFINITION_FILES`] files, a file larger than
    /// [`MAX_DEFINITION_BYTES`] or a file that is not UTF-8. On an error,
    /// the registry does not change.
    pub fn add_definitions<'a>(
        &mut self,
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Result<(), String> {
        let mut parsed = Vec::new();
        let mut total_bytes: usize = 0;
        for (path, bytes) in files {
            if parsed.len() == MAX_DEFINITION_FILES {
                return Err(format!(
                    "more than {MAX_DEFINITION_FILES} syntax definitions"
                ));
            }
            total_bytes = total_bytes.saturating_add(bytes.len());
            if total_bytes > MAX_TOTAL_DEFINITION_BYTES {
                return Err(format!(
                    "syntax definitions exceed {MAX_TOTAL_DEFINITION_BYTES} bytes"
                ));
            }
            parsed.push(parse_bytes(path, bytes)?);
        }
        self.insert_all(parsed);
        Ok(())
    }

    /// Adds `parsed` and resolves the keyword lists of each added
    /// definition, with one byte budget for all of them. The other
    /// definitions resolve again on demand, because an added definition can
    /// change the lists that their `include` items reach.
    fn insert_all(&mut self, parsed: Vec<Syntax>) {
        for syntax in parsed {
            let name = syntax.name.clone();
            let entry = Entry::new(Definition::Owned(Arc::new(syntax)));
            self.syntaxes.insert(name, entry);
        }
        for entry in self.syntaxes.values_mut() {
            entry.resolved = Arc::default();
        }
        let mut budget = syntax::MAX_RESOLVED_BYTES;
        for entry in self.syntaxes.values() {
            if let Definition::Owned(_) = entry.definition {
                let syntax = entry.resolve(self, &mut budget);
                let _ = entry.resolved.set(syntax);
            }
        }
    }

    /// Finds a syntax by its full name, by its short name (both without
    /// case) or by a file extension, in this order, as skylighting's
    /// `lookupSyntax` does.
    ///
    /// ```
    /// let registry = weavon_highlight::Registry::embedded();
    /// assert_eq!(registry.lookup("RUST").map(|s| s.name()), Some("Rust"));
    /// assert_eq!(registry.lookup("javascriptreact").map(|s| s.name()), Some("JavaScript React (JSX)"));
    /// assert_eq!(registry.lookup("RS"), None);
    /// ```
    pub fn lookup(&self, lang: &str) -> Option<&Syntax> {
        match lang {
            "csharp" => return self.lookup("cs"),
            "fortran" => return self.lookup("for"),
            _ => {}
        }
        let lower = lang.to_lowercase();
        let same = |name: &str| {
            if name.is_ascii() && lang.is_ascii() {
                name.eq_ignore_ascii_case(lang)
            } else {
                name.to_lowercase() == lower
            }
        };
        self.get(lang)
            .or_else(|| {
                self.syntaxes
                    .iter()
                    .filter(|(name, _)| same(name))
                    .find_map(|(_, entry)| entry.resolved(self))
            })
            .or_else(|| {
                self.syntaxes
                    .values()
                    .filter(|entry| same(entry.definition.short_name()))
                    .find_map(|entry| entry.resolved(self))
            })
            .or_else(|| {
                let file = format!("*.{lang}");
                self.syntaxes
                    .values()
                    .filter(|entry| {
                        entry
                            .definition
                            .extensions()
                            .iter()
                            .any(|glob| match_glob(glob, &file))
                    })
                    .find_map(|entry| entry.resolved(self))
            })
    }

    /// Finds the syntax of the first class that names a language, as
    /// Pandoc chooses the language of a code element.
    ///
    /// ```
    /// let registry = weavon_highlight::Registry::embedded();
    /// let classes = ["numberLines".to_string(), "zig".to_string()];
    /// assert_eq!(registry.lookup_classes(&classes).map(|s| s.name()), Some("Zig"));
    /// ```
    pub fn lookup_classes(&self, classes: &[String]) -> Option<&Syntax> {
        classes.iter().find_map(|c| self.lookup(c))
    }

    /// Highlights the code of a `CodeBlock` or `Code` element with the
    /// classes `classes`, as Pandoc 3.13 does. `max_depth` is the largest
    /// size of the context stack.
    ///
    /// - The first class that names a language selects the syntax. The
    ///   language of the result is its lower-case short name.
    /// - Without a syntax, the class `numberLines` or `number-lines` gives
    ///   each line as one `Normal` token, with an empty language.
    /// - Otherwise the result is `None`: the writer gives plain code.
    ///
    /// ```
    /// use weavon_highlight::{Registry, TokenType};
    /// let registry = Registry::embedded();
    /// let classes = ["rs".to_string()];
    /// let code = registry.highlight_classes(&classes, "let x;", 64);
    /// assert_eq!(code.and_then(Result::ok).map(|c| c.language), Some("rust".to_string()));
    /// let classes = ["nosuch".to_string(), "numberLines".to_string()];
    /// let code = registry.highlight_classes(&classes, "a\nb", 64).and_then(Result::ok);
    /// let lines = code.map(|c| c.lines);
    /// assert_eq!(lines, Some(vec![
    ///     vec![(TokenType::Normal, "a".to_string())],
    ///     vec![(TokenType::Normal, "b".to_string())],
    /// ]));
    /// assert!(registry.highlight_classes(&["nosuch".to_string()], "a", 64).is_none());
    /// ```
    ///
    /// # Errors
    ///
    /// The inner result is the error of [`highlight`](crate::highlight).
    /// Pandoc then reports `Could not highlight code block` and gives plain
    /// code.
    pub fn highlight_classes(
        &self,
        classes: &[String],
        code: &str,
        max_depth: usize,
    ) -> Option<Result<HighlightedCode, String>> {
        self.highlight_classes_with_deadline(classes, code, max_depth, None)
            .map(|result| result.map_err(|error| error.to_string()))
    }

    /// Highlights code as [`highlight_classes`](Self::highlight_classes)
    /// does, and stops when `deadline` passes, as
    /// [`highlight_with_deadline`](crate::highlight_with_deadline) does.
    ///
    /// ```
    /// use std::time::Instant;
    /// use weavon_highlight::{HighlightError, Registry};
    /// let registry = Registry::embedded();
    /// let classes = ["rs".to_string()];
    /// let code = registry.highlight_classes_with_deadline(&classes, "let x;", 64, Some(Instant::now()));
    /// assert_eq!(code, Some(Err(HighlightError::DeadlinePassed)));
    /// ```
    ///
    /// # Errors
    ///
    /// The inner result is the error of
    /// [`highlight_with_deadline`](crate::highlight_with_deadline).
    pub fn highlight_classes_with_deadline(
        &self,
        classes: &[String],
        code: &str,
        max_depth: usize,
        deadline: Option<Instant>,
    ) -> Option<Result<HighlightedCode, HighlightError>> {
        match self.lookup_classes(classes) {
            Some(syntax) => Some(
                crate::highlight_with_deadline(self, syntax, code, max_depth, deadline).map(
                    |lines| HighlightedCode {
                        language: syntax.short_name.to_lowercase(),
                        lines,
                    },
                ),
            ),
            None if classes
                .iter()
                .any(|class| class == "numberLines" || class == "number-lines") =>
            {
                Some(Ok(HighlightedCode {
                    language: String::new(),
                    lines: code
                        .split_terminator('\n')
                        .map(|line| vec![(TokenType::Normal, line.to_string())])
                        .collect(),
                }))
            }
            None => None,
        }
    }

    /// The names that `--list-highlight-languages` prints: the lower-case
    /// short names, sorted. Pandoc 3.13 leaves out `alert` (the `Alerts`
    /// syntax), although a code block with the class `alert` highlights;
    /// the list does the same.
    ///
    /// ```
    /// let names = weavon_highlight::Registry::embedded().language_names();
    /// assert!(names.contains(&"rust".to_string()));
    /// assert!(!names.contains(&"alert".to_string()));
    /// ```
    pub fn language_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .syntaxes
            .values()
            .map(|entry| entry.definition.short_name().to_lowercase())
            .filter(|name| name != "alert")
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Each syntax, in the order of the full names.
    pub fn syntaxes(&self) -> impl Iterator<Item = &Syntax> {
        self.syntaxes
            .values()
            .filter_map(|entry| entry.resolved(self))
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Syntax> {
        self.syntaxes.get(name)?.resolved(self)
    }
}

/// Parses one definition file. The size limit applies first, then the
/// UTF-8 check: Pandoc stops for a byte that is not UTF-8 also in a comment.
fn parse_bytes(path: &str, bytes: &[u8]) -> Result<Syntax, String> {
    if bytes.len() > MAX_DEFINITION_BYTES {
        return Err(format!(
            "{path}: a syntax definition is larger than {MAX_DEFINITION_BYTES} bytes"
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|error| utf8_message(bytes, &error))?;
    parse_definition(path, text)
}

/// The message of Pandoc 3.13 for a definition file that is not UTF-8.
///
/// ```text
/// Cannot decode byte '\xff': Data.Text.Internal.Encoding: Invalid UTF-8 stream
/// ```
pub fn utf8_message(bytes: &[u8], error: &std::str::Utf8Error) -> String {
    let byte = bytes.get(error.valid_up_to()).copied().unwrap_or(0);
    format!("Cannot decode byte '\\x{byte:x}': Data.Text.Internal.Encoding: Invalid UTF-8 stream")
}

fn parse_definition(path: &str, text: &str) -> Result<Syntax, String> {
    let root = xml::parse_definition(text)?;
    syntax::document_to_syntax(path, &root)
}

/// Matches a file name with a glob that has `*` wildcards.
fn match_glob(glob: &str, name: &str) -> bool {
    let parts: Vec<&str> = glob.split('*').collect();
    let Some((first, rest)) = parts.split_first() else {
        return name.is_empty();
    };
    let Some(mut remaining) = name.strip_prefix(first) else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return remaining.is_empty();
    };
    for part in middle {
        match remaining.find(part) {
            Some(i) => remaining = &remaining[i + part.len()..],
            None => return false,
        }
    }
    remaining.len() >= last.len() && remaining.ends_with(last)
}

/// The text of a string as Haskell's `show` gives it, for error messages.
fn haskell_show(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                out.push_str(&format!("\\{}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY: &str = r#"<language name="Tiny" extensions="*.tiny"><highlighting>
        <contexts><context name="Normal" attribute="Normal Text"/></contexts>
        <itemDatas><itemData name="Normal Text" defStyleNum="dsNormal"/></itemDatas>
        </highlighting></language>"#;

    fn names(list: &str) -> Vec<String> {
        list.split(' ').map(String::from).collect()
    }

    /// `load_dir` reads only the `.xml` names that the caller lists, with
    /// the function of the caller, and rejects a file above the size limit.
    #[test]
    fn load_dir_reads_through_the_caller() {
        let mut read_paths = Vec::new();
        let mut registry = Registry::new();
        let listed = names("tiny.xml ._tiny.xml notes.txt xml");
        let loaded = registry.load_dir("defs", listed, |p| {
            read_paths.push(p.to_string());
            Ok(TINY.as_bytes().to_vec())
        });
        assert_eq!(loaded, Ok(()));
        assert_eq!(read_paths, ["defs/tiny.xml"]);
        assert!(registry.lookup("tiny").is_some());
        let too_large = Registry::new().load_dir("defs", names("tiny.xml"), |_| {
            Ok(vec![b' '; MAX_DEFINITION_BYTES + 1])
        });
        assert!(too_large.is_err_and(|e| e.contains("larger than")));
    }

    /// Pandoc 3.13 stops for a byte that is not UTF-8, also in a comment.
    #[test]
    fn a_definition_must_be_utf8() {
        let mut bad = b"<!-- \xff -->\n".to_vec();
        bad.extend_from_slice(TINY.as_bytes());
        let mut registry = Registry::new();
        assert_eq!(
            registry.add_definitions([("bad.xml", bad.as_slice())]),
            Err(
                "Cannot decode byte '\\xff': Data.Text.Internal.Encoding: Invalid UTF-8 stream"
                    .into()
            )
        );
        assert!(registry.lookup("tiny").is_none());
        let good = format!("\u{feff}<?xml version=\"1.0\"?>\n<!-- é -->\n{TINY}");
        assert_eq!(
            registry.add_definitions([("ok.xml", good.as_bytes())]),
            Ok(())
        );
        assert!(registry.lookup("tiny").is_some());
    }

    #[test]
    fn load_dir_rejects_too_many_definition_files() {
        let listed = (0..=MAX_DEFINITION_FILES)
            .map(|i| format!("{i}.xml"))
            .collect();
        let loaded = Registry::new().load_dir("defs", listed, |_| Ok(Vec::new()));
        assert!(loaded.is_err_and(|e| e.contains("more than")));
    }

    /// The full names of the XML definitions that `registry` has parsed.
    fn parsed_xml(registry: &Registry) -> Vec<&str> {
        registry
            .syntaxes
            .iter()
            .filter_map(|(name, entry)| match &entry.definition {
                Definition::Embedded(definition)
                    if matches!(definition.source, Source::Xml(_))
                        && definition.parsed.get().is_some() =>
                {
                    Some(name.as_str())
                }
                _ => None,
            })
            .collect()
    }

    /// The token type of the first token `word` when `classes` highlights
    /// `code`.
    fn kind_of(registry: &Registry, classes: &str, code: &str, word: &str) -> Option<TokenType> {
        let code = registry
            .highlight_classes(&names(classes), code, 64)?
            .ok()?;
        code.lines
            .into_iter()
            .flatten()
            .find_map(|(kind, text)| (text == word).then_some(kind))
    }

    #[test]
    fn cold_highlight_loads_only_one_xml_definition() {
        let registry = Registry::index_embedded();
        assert!(registry.language_names().contains(&"cabal".to_string()));
        assert!(parsed_xml(&registry).is_empty());
        let result = registry.highlight_classes(&names("cabal"), "name: test", 64);
        assert!(
            matches!(result, Some(Ok(code)) if code.language == "cabal" && !code.lines.is_empty())
        );
        assert_eq!(parsed_xml(&registry), ["Cabal"]);
    }

    #[test]
    fn adding_a_definition_parses_no_embedded_xml_definition() {
        let mut registry = Registry::index_embedded();
        registry.add_definition("tiny.xml", TINY).unwrap();
        assert!(registry.lookup("tiny").is_some());
        assert!(parsed_xml(&registry).is_empty());
    }

    /// `SASS` includes keyword lists of `SCSS`. An added `SCSS` changes
    /// them in that registry only.
    #[test]
    fn an_added_scss_changes_the_lists_of_sass_in_one_registry() {
        const SCSS: &str = r#"<language name="SCSS" extensions="*.scss"><highlighting>
            <list name="properties"><item>probe</item></list>
            <contexts><context name="Normal" attribute="Normal Text"/></contexts>
            <itemDatas><itemData name="Normal Text" defStyleNum="dsNormal"/></itemDatas>
            </highlighting></language>"#;
        let code = "a\n  margin: 1px\n  probe: 1px";
        let embedded = Registry::embedded();
        assert_eq!(
            kind_of(embedded, "sass", code, "margin"),
            Some(TokenType::Keyword)
        );
        let mut custom = embedded.clone();
        custom.add_definition("scss.xml", SCSS).unwrap();
        assert_eq!(
            kind_of(&custom, "sass", code, "probe"),
            Some(TokenType::Keyword)
        );
        assert_ne!(
            kind_of(&custom, "sass", code, "margin"),
            Some(TokenType::Keyword)
        );
        assert_eq!(
            kind_of(embedded, "sass", code, "margin"),
            Some(TokenType::Keyword)
        );
        assert_ne!(
            kind_of(embedded, "sass", code, "probe"),
            Some(TokenType::Keyword)
        );
    }

    /// A definition that the caller adds later changes the lists that an
    /// earlier added definition includes.
    #[test]
    fn a_later_definition_changes_the_lists_of_an_earlier_one() {
        const A: &str = r#"<language name="A" extensions="*.a"><highlighting>
            <list name="kw"><include>words##B</include></list>
            <contexts><context name="N" attribute="Normal"><keyword String="kw" attribute="K"/></context></contexts>
            <itemDatas><itemData name="Normal" defStyleNum="dsNormal"/>
            <itemData name="K" defStyleNum="dsKeyword"/></itemDatas>
            </highlighting></language>"#;
        const B: &str = r#"<language name="B" extensions="*.b"><highlighting>
            <list name="words"><item>late</item></list>
            <contexts><context name="N" attribute="Normal"/></contexts>
            <itemDatas><itemData name="Normal" defStyleNum="dsNormal"/></itemDatas>
            </highlighting></language>"#;
        let mut registry = Registry::new();
        registry.add_definition("a.xml", A).unwrap();
        assert_eq!(
            kind_of(&registry, "a", "late", "late"),
            Some(TokenType::Normal)
        );
        registry.add_definition("b.xml", B).unwrap();
        assert_eq!(
            kind_of(&registry, "a", "late", "late"),
            Some(TokenType::Keyword)
        );
    }

    #[test]
    fn clean_and_xml_definitions_have_different_names() {
        let xml: std::collections::BTreeSet<&str> = XML_INDEX.iter().map(|m| m.name).collect();
        let both: Vec<&str> = clean::DEFINITIONS
            .iter()
            .map(|(language, _)| language.name)
            .filter(|name| xml.contains(name))
            .collect();
        assert_eq!(both, Vec::<&str>::new());
    }

    #[test]
    fn embedded_definitions_match_eager_resolution() {
        let registry = Registry::embedded();
        assert_eq!(
            registry.syntaxes.len(),
            XML_INDEX.len() + clean::DEFINITIONS.len()
        );
        let mut parsed: Vec<_> = registry
            .syntaxes
            .values()
            .filter_map(|entry| entry.definition.parsed())
            .cloned()
            .collect();
        assert_eq!(parsed.len(), registry.syntaxes.len());
        syntax::resolve_keywords(&mut parsed);
        for (lazy, eager) in registry.syntaxes().zip(&parsed) {
            assert!(
                lazy == eager,
                "keyword resolution differs for {}",
                lazy.name()
            );
        }
        for (name, entry) in &registry.syntaxes {
            let syntax = entry.definition.parsed().unwrap();
            assert_eq!(name, syntax.name());
            assert_eq!(entry.definition.short_name(), syntax.short_name());
            assert_eq!(entry.definition.extensions(), syntax.extensions());
        }
    }

    #[test]
    fn embeds_context_dependencies_only_when_used() {
        let registry = Registry::index_embedded();
        let registry = &registry;
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    let code = registry
                        .highlight_classes(&names("literatehaskell"), "> import Data.List", 64)
                        .unwrap()
                        .unwrap();
                    assert!(
                        code.lines.iter().flatten().any(|(kind, text)| {
                            *kind == TokenType::Keyword && text == "import"
                        }),
                        "{:?}",
                        code.lines
                    );
                });
            }
        });
        assert!(registry.syntaxes["Haskell"].resolved.get().is_some());
        assert!(!parsed_xml(registry).contains(&"Cabal"));
    }

    #[test]
    fn embedded_regexes_all_compile() {
        let mut failures = Vec::new();
        for s in Registry::embedded().syntaxes() {
            for c in s.contexts.values() {
                let mut stack: Vec<&syntax::Rule> = c.rules.iter().collect();
                while let Some(r) = stack.pop() {
                    if let syntax::Matcher::RegExpr(re) = &r.matcher
                        && let Err(e) = &re.compiled
                    {
                        failures.push(format!("{} {}: {}: {e}", s.name, c.name, re.source));
                    }
                    stack.extend(r.children.iter());
                }
            }
        }
        assert_eq!(failures, Vec::<String>::new());
    }

    #[test]
    fn globs() {
        assert!(match_glob("*.rs", "*.rs"));
        assert!(match_glob("*", "*.x"));
        assert!(!match_glob("Dockerfile*", "*.Dockerfile"));
        assert!(match_glob("*.a*b", "*.axxb"));
        assert!(!match_glob("*.ab", "*.a"));
        assert!(match_glob("x", "x"));
        assert!(!match_glob("x", "xy"));
    }

    #[test]
    fn lookups() {
        let r = Registry::embedded();
        let name = |l: &str| r.lookup(l).map(|s| s.name().to_string());
        assert_eq!(name("Rust").as_deref(), Some("Rust"));
        assert_eq!(name("zig").as_deref(), Some("Zig"));
        assert_eq!(name("jsx").as_deref(), Some("JavaScript React (JSX)"));
        assert_eq!(name("JavaScript-React"), None);
        assert_eq!(name("RS"), None);
        assert_eq!(name("nope"), None);
        assert_eq!(name("csharp").as_deref(), Some("C#"));
        assert_eq!(
            r.lookup("fortran")
                .map(|syntax| syntax.short_name().to_lowercase())
                .as_deref(),
            Some("fortranfixed")
        );
        assert_eq!(name("c#").as_deref(), Some("C#"));
        assert_eq!(name("ddl").as_deref(), Some("SQL"));
        assert_eq!(name("pm").as_deref(), Some("Perl"));
        assert_eq!(name("golang"), None);
    }

    #[test]
    fn show_escapes() {
        assert_eq!(haskell_show("a\"b\\c\né"), "\"a\\\"b\\\\c\\n\\233\"");
    }

    #[test]
    fn add_definitions_enforces_cumulative_byte_limit() {
        let mut registry = Registry::new();
        let pad = "a".repeat(10 * 1024 * 1024);
        let doc = format!(
            r#"<language name="Tiny" extensions="*.tiny"><!--{pad}--><highlighting><contexts><context name="N" attribute="N"/></contexts><itemDatas><itemData name="N" defStyleNum="dsNormal"/></itemDatas></highlighting></language>"#
        );
        let files: Vec<(&str, &[u8])> = (0..8).map(|_| ("big.xml", doc.as_bytes())).collect();
        let err = registry.add_definitions(files).unwrap_err();
        assert!(err.contains("exceed"), "unexpected error: {err}");
    }
}
