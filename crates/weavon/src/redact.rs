//! Deterministic redaction of document content and image metadata.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::{Ipv4Addr, Ipv6Addr};

use weavon_ast::walk::{self, VisitorMut};
use weavon_ast::{Attr, Block, Inline, MetaValue, Pandoc, Text};

use crate::shared::{
    IdentifierSet, auto_identifier, commonmark_auto_identifier, stringify, stringify_blocks,
};
use crate::{Error, MediaBag, Result};

/// Selects the built-in detectors. Custom rules apply to each profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RedactProfile {
    /// Detect personal and financial information.
    Pii,
    /// Detect keys, tokens, and private keys.
    Secrets,
    /// Remove all metadata.
    Metadata,
    /// Apply all detectors and remove all metadata.
    #[default]
    All,
}

/// Rules and replacement text for a redaction pass.
#[derive(Debug, Clone, Default)]
pub struct RedactOptions {
    /// The built-in rules to apply.
    pub profile: RedactProfile,
    /// Remove all document metadata even with a narrow profile.
    pub scrub_metadata: bool,
    /// Literal terms to replace.
    pub terms: Vec<String>,
    /// Glob patterns to replace.
    pub patterns: Vec<String>,
    /// Match literal terms with single-character Unicode lowercase conversion.
    pub case_insensitive: bool,
    /// Use a placeholder with the category name.
    pub typed_placeholders: bool,
    /// Override the placeholder text, including typed placeholders.
    pub replacement: Option<String>,
}

/// Counts of removed content. The report contains no matched values or paths.
#[derive(Debug, Default)]
pub struct RedactReport {
    /// The number of replacements per category.
    pub counts: BTreeMap<&'static str, usize>,
    /// The removed metadata keys. Unknown keys are reported as `[custom]`.
    pub metadata_keys: Vec<&'static str>,
    /// The number of JPEG images from which metadata was removed.
    pub exif_images: usize,
    /// The number of PNG and GIF images from which metadata was removed.
    pub other_scrubbed_images: usize,
    /// The number of images omitted because their framing failed validation.
    pub skipped_images: usize,
    /// The number of removed collaboration markers and comments.
    pub comments: usize,
}

/// Result of redacting a document together with in-memory matched tokens
/// retained exclusively for independent post-write verification (`--verify`).
#[derive(Debug, Default)]
pub struct RedactOutcome {
    /// Privacy-safe counts report (contains no matched values or paths).
    pub report: RedactReport,
    /// Distinct sensitive spans replaced during redaction (never printed).
    pub redacted_tokens: Vec<String>,
    /// Distinct metadata values stripped during redaction (never printed).
    pub removed_metadata_values: Vec<String>,
}

/// One detected leak found by [`RedactionVerifier`]. Contains only location
/// and category details — never raw sensitive values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactionLeak {
    /// Where the leak was detected (for example `pdf:page-1:text` or `docx:word/comments.xml`).
    pub location: String,
    /// Category or rule that triggered the leak (for example `EMAIL`, `TERM`, `DOCX_REVISION`, `IMAGE_EXIF`).
    pub category: String,
    /// Human-readable explanation without echoing sensitive text.
    pub detail: String,
}

/// Scrubs a document and its images. Each original span is replaced once.
///
/// # Errors
///
/// Returns an option error for an invalid pattern or an error if the pattern
/// work limit is exceeded. The document can be partially changed on error.
pub fn redact_document(
    doc: &mut Pandoc,
    media: &mut MediaBag,
    options: &RedactOptions,
) -> Result<RedactReport> {
    redact_document_with_tokens(doc, media, options).map(|outcome| outcome.report)
}

/// Scrubs a document and its images, also returning matched tokens in memory
/// for independent post-write verification.
///
/// # Errors
///
/// Returns an option error for an invalid pattern or an error if the pattern
/// work limit is exceeded. The document can be partially changed on error.
pub fn redact_document_with_tokens(
    doc: &mut Pandoc,
    media: &mut MediaBag,
    options: &RedactOptions,
) -> Result<RedactOutcome> {
    let mut scrub = Scrubber {
        options,
        terms: Terms::new(&options.terms, options.case_insensitive),
        patterns: options
            .patterns
            .iter()
            .map(|s| pattern(s))
            .collect::<Result<_>>()?,
        steps: 100_000_000,
        exceeded: false,
        renamed: BTreeMap::new(),
        removed_media: BTreeSet::new(),
        slug_tokens: BTreeSet::new(),
        redacted_tokens: BTreeSet::new(),
        removed_metadata_values: BTreeSet::new(),
        counts: [0; CATEGORIES.len()],
        report: RedactReport::default(),
    };
    for term in &options.terms {
        if !term.is_empty() {
            scrub.redacted_tokens.insert(term.clone());
        }
    }
    let mut ids = IdentifierSet::new();
    let mut anchors = BTreeMap::new();
    visit_anchors(doc, |attr, label, heading| {
        if ids.register(&attr.id) && (heading || matches_slug(&attr.id, label)) {
            anchors.insert(attr.id.clone(), stringify(label));
        }
    });
    if scrub.scrubs_secrets() {
        walk::walk_mut(doc, &mut PrivateKeyContinuations);
    }
    scrub.media(media);
    scrub.metadata(&mut doc.meta.0);
    walk::walk_mut(&mut doc.blocks, &mut scrub);
    scrub.anchors(doc, &anchors, &mut ids);
    if scrub.exceeded {
        return Err(Error::App(
            "The redaction patterns exceed the work limit.".into(),
        ));
    }
    scrub.report.counts = CATEGORIES
        .into_iter()
        .zip(scrub.counts)
        .filter_map(|((name, _), count)| (count != 0).then_some((name, count)))
        .collect();
    Ok(RedactOutcome {
        report: scrub.report,
        redacted_tokens: scrub.redacted_tokens.into_iter().collect(),
        removed_metadata_values: scrub.removed_metadata_values.into_iter().collect(),
    })
}

struct Scrubber<'a> {
    options: &'a RedactOptions,
    terms: Terms,
    patterns: Vec<Vec<Atom>>,
    steps: usize,
    exceeded: bool,
    renamed: BTreeMap<Text, Text>,
    removed_media: BTreeSet<Text>,
    slug_tokens: BTreeSet<String>,
    redacted_tokens: BTreeSet<String>,
    removed_metadata_values: BTreeSet<String>,
    counts: [usize; CATEGORIES.len()],
    report: RedactReport,
}

const METADATA: &[&str] = &[
    "author",
    "creator",
    "date",
    "title",
    "keywords",
    "subject",
    "description",
    "email",
    "phone",
    "address",
    "contributor",
    "publisher",
    "lastmodifiedby",
    "created",
    "modified",
];

#[derive(Clone, Copy)]
enum Category {
    Email,
    Phone,
    Ssn,
    Iban,
    Card,
    Ip,
    Secret,
    Term,
    Pattern,
}

const CATEGORIES: [(&str, &str); 9] = [
    ("EMAIL", "[REDACTED:EMAIL]"),
    ("PHONE", "[REDACTED:PHONE]"),
    ("SSN", "[REDACTED:SSN]"),
    ("IBAN", "[REDACTED:IBAN]"),
    ("CARD", "[REDACTED:CARD]"),
    ("IP", "[REDACTED:IP]"),
    ("SECRET", "[REDACTED:SECRET]"),
    ("TERM", "[REDACTED:TERM]"),
    ("PATTERN", "[REDACTED:PATTERN]"),
];

type Hit = (usize, usize, Category);

impl Scrubber<'_> {
    /// Returns the sensitive spans of `text`. The detectors also read the
    /// percent-decoded text, so `alice%40example.com` in a URL is found.
    fn hits(&mut self, text: &str) -> Vec<Hit> {
        self.hits_except(text, |_, _| false)
    }

    /// Returns the spans of [`Self::hits`] without each span of the decoded
    /// text for which `skip` gives `true`.
    fn hits_except(&mut self, text: &str, skip: impl Fn(usize, usize) -> bool) -> Vec<Hit> {
        let mut hits = self.plain_hits(text);
        let mut decoded = text.to_owned();
        let mut origin: Vec<usize> = (0..=text.len()).collect();
        // Two rounds also decode a double-encoded value such as `%2540`.
        for _ in 0..2 {
            let Some((next, next_origin)) = percent_decoded(&decoded) else {
                break;
            };
            origin = next_origin.into_iter().map(|at| origin[at]).collect();
            decoded = next;
            let found = self.plain_hits(&decoded);
            hits.extend(
                found
                    .into_iter()
                    .map(|(start, end, category)| (origin[start], origin[end], category))
                    .filter(|&(start, end, _)| !skip(start, end)),
            );
        }
        merge_hits(hits)
    }

    fn plain_hits(&mut self, text: &str) -> Vec<Hit> {
        if self.exceeded || text.is_empty() {
            return Vec::new();
        }
        let mut longest = Vec::new();
        self.terms.matches(text, &mut longest);
        if !self.patterns.is_empty() {
            let cost = self
                .patterns
                .iter()
                .flatten()
                .map(|atom| match atom {
                    Atom::Class(ranges) => ranges.len(),
                    _ => 1,
                })
                .sum::<usize>()
                .saturating_mul(text.len());
            let Some(remaining) = self.steps.checked_sub(cost) else {
                self.exceeded = true;
                return Vec::new();
            };
            self.steps = remaining;
            for pattern in &self.patterns {
                glob_matches(pattern, text, &mut longest);
            }
        }
        let pii = matches!(
            self.options.profile,
            RedactProfile::Pii | RedactProfile::All
        );
        let secrets = self.scrubs_secrets();
        let mut hits = Vec::new();
        let mut consumed = 0;
        for (start, ch) in text.char_indices() {
            if start < consumed {
                continue;
            }
            let custom = longest.get(start).copied().unwrap_or_default();
            let mut best = (
                custom >> 1,
                if custom & 1 == 0 {
                    Category::Term
                } else {
                    Category::Pattern
                },
            );
            let Some((prefix, tail)) = text.split_at_checked(start) else {
                continue;
            };
            let prev = prefix.chars().next_back().unwrap_or(' ');
            if (secrets || pii) && !word(prev) {
                // A URI user and password go before the e-mail rule, so that
                // `scheme://user:pass@host` is one secret and not an e-mail.
                best = best_match(best, uri_credentials(tail, prefix), start, Category::Secret);
            }
            if secrets && !word(prev) {
                best = best_match(best, secret(tail), start, Category::Secret);
            }
            if pii && ch.is_ascii() {
                if !word(prev)
                    && (!prev.is_ascii() || !email_local(prev as u8))
                    && email_local(ch as u8)
                {
                    best = best_match(best, email(tail), start, Category::Email);
                }
                if !word(prev) {
                    best = pii_matches(tail, prefix, prev, best);
                }
            }
            if best.0 > start {
                consumed = best.0;
                hits.push((start, consumed, best.1));
            }
        }
        hits
    }

    fn replacement(&mut self, category: Category) -> &str {
        self.counts[category as usize] += 1;
        if let Some(replacement) = &self.options.replacement {
            replacement
        } else if self.options.typed_placeholders {
            CATEGORIES[category as usize].1
        } else {
            "[REDACTED]"
        }
    }

    fn text(&mut self, text: &mut Text) {
        let hits = self.hits(text);
        self.replace_hits(text, hits);
    }

    fn replace_hits(&mut self, text: &mut Text, hits: Vec<Hit>) {
        if hits.is_empty() {
            return;
        }
        let mut out = String::new();
        let mut last = 0;
        for (start, end, category) in hits {
            out.push_str(&text[last..start]);
            self.remember_slug(&text[start..end]);
            out.push_str(self.replacement(category));
            last = end;
        }
        out.push_str(&text[last..]);
        *text = out.into();
    }

    fn remember_slug(&mut self, matched: &str) {
        if matched.trim().len() >= 3 {
            self.redacted_tokens.insert(matched.to_owned());
        }
        let label = [Inline::Str(format!("x {matched}").into())];
        for slug in [
            auto_identifier(&label, Default::default()),
            commonmark_auto_identifier(&label, Default::default()),
        ] {
            if let Some(token) = slug.strip_prefix("x-").filter(|token| !token.is_empty()) {
                self.slug_tokens.insert(format!("-{token}-"));
            }
        }
    }

    fn anchors(
        &mut self,
        doc: &mut Pandoc,
        original: &BTreeMap<Text, Text>,
        ids: &mut IdentifierSet,
    ) {
        let slugs = Terms::new(
            &std::mem::take(&mut self.slug_tokens)
                .into_iter()
                .collect::<Vec<_>>(),
            true,
        );
        let has_sensitive_slug = |id: &str| {
            let mut matches = Vec::new();
            slugs.matches(&format!("-{id}-"), &mut matches);
            !matches.is_empty()
        };
        let mut renamed = BTreeMap::new();
        visit_anchors(doc, |attr, label, _| {
            let old = attr.id.clone();
            let changed = original
                .get(&old)
                .is_some_and(|text| *text != stringify(label));
            if changed {
                attr.id = auto_identifier(label, Default::default());
            } else {
                self.text(&mut attr.id);
                if attr.id != old {
                    attr.id = auto_identifier(&[Inline::Str(attr.id.clone())], Default::default());
                }
            }
            if has_sensitive_slug(&attr.id) {
                attr.id = "redacted".into();
            }
            if attr.id != old {
                attr.id = ids.unique(&attr.id);
                renamed.entry(old).or_insert_with(|| attr.id.clone());
            }
        });
        let mut fragment = |fragment: &str| {
            let decoded = crate::util::percent_decode(fragment);
            if let Some(id) = renamed.get(decoded.as_str()) {
                return Some(id.clone());
            }
            if has_sensitive_slug(&decoded) {
                return Some("redacted".into());
            }
            let mut id: Text = decoded.as_str().into();
            self.text(&mut id);
            (id != decoded).then_some(id)
        };
        walk::walk_inlines_mut(doc, |inline| match inline {
            Inline::Link(link) => {
                if let Some(id) = link.2.url.strip_prefix('#').and_then(&mut fragment) {
                    link.2.url = format!("#{id}").into();
                }
            }
            Inline::RawInline(raw) if raw.0.0 == "html" => {
                rewrite_raw_fragments(&mut raw.1, &mut fragment);
            }
            _ => {}
        });
        walk::walk_blocks_mut(doc, |block| {
            if let Block::RawBlock(raw) = block
                && raw.0.0 == "html"
            {
                rewrite_raw_fragments(&mut raw.1, &mut fragment);
            }
        });
    }

    fn metadata(&mut self, map: &mut BTreeMap<Text, MetaValue>) {
        let all = self.scrubs_metadata();
        let mut keep = BTreeMap::new();
        for (key, mut value) in std::mem::take(map) {
            let known = METADATA
                .iter()
                .copied()
                .find(|k| key.eq_ignore_ascii_case(k));
            if all {
                self.report.metadata_keys.push(known.unwrap_or("[custom]"));
                let text = crate::shared::stringify_meta(&value);
                let trimmed = text.trim();
                if trimmed.len() >= 3 {
                    self.removed_metadata_values.insert(trimmed.to_owned());
                }
            } else {
                if self.scrubs_secrets() && credential_key(&key) {
                    self.credential_value(&mut value);
                } else {
                    self.meta_value(&mut value);
                }
                keep.insert(key, value);
            }
        }
        *map = keep;
    }

    fn scrubs_metadata(&self) -> bool {
        self.options.scrub_metadata
            || matches!(
                self.options.profile,
                RedactProfile::Metadata | RedactProfile::All
            )
    }

    fn scrubs_secrets(&self) -> bool {
        matches!(
            self.options.profile,
            RedactProfile::Secrets | RedactProfile::All
        )
    }

    fn credential_value(&mut self, value: &mut MetaValue) {
        let raw = crate::shared::stringify_meta(value);
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            if trimmed.len() >= 3 {
                self.redacted_tokens.insert(trimmed.to_owned());
            }
            *value = MetaValue::MetaString(self.replacement(Category::Secret).into());
        }
    }

    fn meta_value(&mut self, value: &mut MetaValue) {
        match value {
            MetaValue::MetaString(text) => self.text(text),
            MetaValue::MetaMap(map) => self.metadata(map),
            MetaValue::MetaList(list) => list.iter_mut().for_each(|v| self.meta_value(v)),
            MetaValue::MetaInlines(inlines) => {
                walk::walk_mut(inlines, self);
                self.scan_inlines(inlines);
            }
            MetaValue::MetaBlocks(blocks) => walk::walk_mut(blocks, self),
            MetaValue::MetaBool(_) => {}
        }
    }

    fn media(&mut self, media: &mut MediaBag) {
        let original = std::mem::take(media);
        // Reserve existing names so that a new name cannot replace another image.
        let names = original
            .iter()
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        let mut original = original;
        for (index, path) in names.iter().enumerate() {
            let Some(mut image) = original.remove(path) else {
                continue;
            };
            let bytes = &image.contents;
            let scrubber: Option<(&str, ImageScrubber)> = match image.mime_type.as_str() {
                "image/jpeg" | "image/jpg" | "image/pjpeg" => Some(("image/jpeg", strip_jpeg)),
                "image/png" => Some(("image/png", strip_png)),
                "image/gif" => Some(("image/gif", strip_gif)),
                _ if bytes.starts_with(b"\xff\xd8") => Some(("image/jpeg", strip_jpeg)),
                _ if bytes.starts_with(PNG_SIGNATURE) => Some(("image/png", strip_png)),
                _ if bytes.starts_with(b"GIF") => Some(("image/gif", strip_gif)),
                _ => {
                    let extension = path
                        .rsplit_once('.')
                        .map(|(_, ext)| ext.to_ascii_lowercase());
                    match extension.as_deref() {
                        Some("jpg" | "jpeg" | "jpe") => Some(("image/jpeg", strip_jpeg)),
                        Some("png") => Some(("image/png", strip_png)),
                        Some("gif") => Some(("image/gif", strip_gif)),
                        _ => None,
                    }
                }
            };
            if let Some((mime, scrub)) = scrubber {
                let Some(clean) = scrub(bytes) else {
                    self.removed_media.insert(path.clone());
                    self.report.skipped_images += 1;
                    continue;
                };
                image.mime_type = mime.into();
                if clean.len() != bytes.len() {
                    if mime == "image/jpeg" {
                        self.report.exif_images += 1;
                    } else {
                        self.report.other_scrubbed_images += 1;
                    }
                    image.contents = clean;
                }
            }
            let mut name = path.clone();
            self.text(&mut name);
            if name != *path {
                // A generated name preserves the file extension and cannot contain source text.
                let extension = match image.mime_type.as_str() {
                    "image/jpeg" => ".jpg",
                    "image/png" => ".png",
                    "image/gif" => ".gif",
                    "image/svg+xml" => ".svg",
                    _ => "",
                };
                let mut suffix = index;
                loop {
                    name = format!("redacted-media/{suffix}{extension}").into();
                    if original.get(&name).is_none() && media.get(&name).is_none() {
                        break;
                    }
                    suffix += 1;
                }
                self.renamed.insert(path.clone(), name.clone());
            } else {
                // Keep image targets intact even if a rule would match binary data in a URI.
                self.renamed.insert(path.clone(), path.clone());
            }
            media.insert(name, image);
        }
    }

    fn attr(&mut self, attr: &mut Attr) {
        for class in &mut attr.classes {
            self.text(class);
        }
        if self.scrubs_metadata() {
            attr.attributes
                .retain(|(key, _)| !METADATA.iter().any(|known| key.eq_ignore_ascii_case(known)));
        }
        for (key, value) in &mut attr.attributes {
            self.text(key);
            self.text(value);
        }
    }

    fn raw(&mut self, text: &mut Text) {
        let mut rest = text.as_str();
        if rest.contains("<!--") {
            let mut kept = String::new();
            while let Some((prefix, after)) = rest.split_once("<!--") {
                kept.push_str(prefix);
                self.report.comments += 1;
                rest = after.split_once("-->").map_or("", |(_, tail)| tail);
            }
            kept.push_str(rest);
            *text = kept.into();
        }
        // `anchors` rewrites each `#fragment` of a raw link, so the decoded
        // text of a fragment such as `#alice%40example.com` stays for it.
        let fragments = raw_fragments(text);
        let hits = self.hits_except(text, |start, end| {
            fragments
                .iter()
                .any(|&(first, last)| first <= start && end <= last)
        });
        self.replace_hits(text, hits);
    }

    fn scan_inlines(&mut self, inlines: &mut [Inline]) {
        let mut run = Vec::new();
        self.inline_runs(inlines, &mut run);
        self.inline_run(&mut run);
    }

    fn inline_runs<'a>(&mut self, inlines: &'a mut [Inline], run: &mut Vec<&'a mut Inline>) {
        for node in inlines {
            match node {
                Inline::Emph(children)
                | Inline::Strong(children)
                | Inline::Underline(children)
                | Inline::SmallCaps(children)
                | Inline::Strikeout(children)
                | Inline::Subscript(children)
                | Inline::Superscript(children) => self.inline_runs(children, run),
                Inline::Span(span) => self.inline_runs(&mut span.1, run),
                Inline::Link(link) => self.inline_runs(&mut link.1, run),
                Inline::Cite(cite) => self.inline_runs(&mut cite.1, run),
                node @ (Inline::Str(_) | Inline::Space | Inline::SoftBreak | Inline::LineBreak) => {
                    run.push(node)
                }
                node => {
                    self.inline_run(run);
                    run.clear();
                    if let Inline::Quoted(_, children) = node {
                        self.scan_inlines(children);
                    }
                }
            }
        }
    }

    fn inline_run(&mut self, run: &mut [&mut Inline]) {
        if let [node] = run
            && let Inline::Str(text) = node
        {
            self.text(text);
            return;
        }
        let mut text = String::new();
        for node in run.iter() {
            match **node {
                Inline::Str(ref s) => text.push_str(s),
                Inline::Space | Inline::SoftBreak => text.push(' '),
                _ => text.push('\n'),
            }
        }
        let hits = self.hits(&text);
        let mut hits = hits.into_iter().peekable();
        let mut offset = 0;
        let mut covered = 0;
        for node in run {
            let length = match node {
                Inline::Str(s) => s.len(),
                _ => 1,
            };
            let end = offset + length;
            if covered > offset || hits.peek().is_some_and(|hit| hit.0 < end) {
                let mut out = String::new();
                let mut cursor = covered.max(offset);
                while let Some((start, stop, category)) = hits.next_if(|hit| hit.0 < end) {
                    out.push_str(&text[cursor..start]);
                    self.remember_slug(&text[start..stop]);
                    out.push_str(self.replacement(category));
                    cursor = stop;
                }
                if cursor < end {
                    out.push_str(&text[cursor..end]);
                }
                covered = cursor;
                **node = Inline::Str(out.into());
            }
            offset = end;
        }
    }
}

/// Returns the span of each `#fragment` of an attribute value in raw markup,
/// from the `#` to the end of the fragment.
fn raw_fragments(text: &str) -> Vec<(usize, usize)> {
    text.match_indices('#')
        .filter_map(|(start, _)| {
            let (prefix, rest) = text.split_at_checked(start)?;
            if !prefix.trim_end().ends_with(['=', '"', '\'']) {
                return None;
            }
            let tail = rest.strip_prefix('#')?;
            let length = tail
                .find(|ch: char| ch.is_whitespace() || "#\"'<>".contains(ch))
                .unwrap_or(tail.len());
            Some((start, start + 1 + length))
        })
        .collect()
}

fn rewrite_raw_fragments(text: &mut Text, replace: &mut impl FnMut(&str) -> Option<Text>) {
    let mut clean = String::new();
    let mut last = 0;
    for (start, end) in raw_fragments(text) {
        if let Some(id) = replace(&text[start + 1..end]) {
            clean.push_str(&text[last..start + 1]);
            clean.push_str(&id);
            last = end;
        }
    }
    if last != 0 {
        clean.push_str(&text[last..]);
        *text = clean.into();
    }
}

fn matches_slug(id: &str, label: &[Inline]) -> bool {
    [
        auto_identifier(label, Default::default()),
        commonmark_auto_identifier(label, Default::default()),
    ]
    .iter()
    .any(|slug| {
        !slug.is_empty()
            && (id == slug.as_str()
                || id
                    .strip_prefix(slug.as_str())
                    .and_then(|tail| tail.strip_prefix('-'))
                    .is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
                    }))
    })
}

fn visit_anchors(doc: &mut Pandoc, visit: impl FnMut(&mut Attr, &[Inline], bool)) {
    struct Anchors<F>(F);
    impl<F: FnMut(&mut Attr, &[Inline], bool)> Anchors<F> {
        fn attr(&mut self, attr: &mut Attr, label: &[Inline], heading: bool) {
            if !attr.id.is_empty() {
                (self.0)(attr, label, heading);
            }
        }

        fn caption(&mut self, attr: &mut Attr, caption: &weavon_ast::Caption) {
            if let Some(label) = &caption.short {
                self.attr(attr, label, false);
            } else if !attr.id.is_empty() {
                self.attr(attr, &[Inline::Str(stringify_blocks(&caption.long))], false);
            }
        }
    }
    impl<F: FnMut(&mut Attr, &[Inline], bool)> VisitorMut for Anchors<F> {
        fn inline(&mut self, inline: &mut Inline) {
            match inline {
                Inline::Code(b) => self.attr(&mut b.0, &[Inline::Str(b.1.clone())], false),
                Inline::Span(b) => self.attr(&mut b.0, &b.1, false),
                Inline::Link(b) | Inline::Image(b) => self.attr(&mut b.0, &b.1, false),
                _ => {}
            }
        }

        fn block(&mut self, block: &mut Block) {
            match block {
                Block::Header(b) => self.attr(&mut b.1, &b.2, true),
                Block::CodeBlock(b) => self.attr(&mut b.0, &[Inline::Str(b.1.clone())], false),
                Block::Div(b) if !b.0.id.is_empty() => {
                    self.attr(&mut b.0, &[Inline::Str(stringify_blocks(&b.1))], false);
                }
                Block::Figure(b) => self.caption(&mut b.0, &b.1),
                Block::Table(table) => {
                    self.caption(&mut table.attr, &table.caption);
                    self.attr(&mut table.head.attr, &[], false);
                    self.attr(&mut table.foot.attr, &[], false);
                    for body in &mut table.bodies {
                        self.attr(&mut body.attr, &[], false);
                    }
                    for row in table_rows(table) {
                        self.attr(&mut row.attr, &[], false);
                        for cell in &mut row.cells {
                            self.attr(&mut cell.attr, &[], false);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    walk::walk_mut(doc, &mut Anchors(visit));
}

fn table_rows(table: &mut weavon_ast::Table) -> impl Iterator<Item = &mut weavon_ast::Row> {
    table
        .head
        .rows
        .iter_mut()
        .chain(
            table
                .bodies
                .iter_mut()
                .flat_map(|body| body.head.iter_mut().chain(&mut body.body)),
        )
        .chain(&mut table.foot.rows)
}

fn collaboration(attr: &Attr) -> bool {
    [
        "comment-start",
        "comment-end",
        "comment",
        "insertion",
        "deletion",
        "paragraph-insertion",
        "paragraph-deletion",
    ]
    .iter()
    .any(|class| attr.has_class(class))
}

impl VisitorMut for Scrubber<'_> {
    fn inline(&mut self, inline: &mut Inline) {
        match inline {
            Inline::Code(b) => {
                self.attr(&mut b.0);
                self.text(&mut b.1);
            }
            Inline::Span(b) if !collaboration(&b.0) => self.attr(&mut b.0),
            Inline::RawInline(b) => self.raw(&mut b.1),
            Inline::Math(_, text) => self.text(text),
            Inline::Link(b) => {
                self.attr(&mut b.0);
                if !b.2.url.starts_with('#') {
                    self.text(&mut b.2.url);
                }
                self.text(&mut b.2.title);
            }
            Inline::Image(b) => {
                self.attr(&mut b.0);
                let removed = self.removed_media.contains(&b.2.url);
                if let Some(name) = self.renamed.get(&b.2.url) {
                    b.2.url = name.clone();
                } else {
                    self.text(&mut b.2.url);
                }
                self.text(&mut b.2.title);
                self.scan_inlines(&mut b.1);
                if removed {
                    *inline = Inline::span(std::mem::take(&mut b.0), std::mem::take(&mut b.1));
                }
            }
            Inline::Cite(b) => {
                for cite in &mut b.0 {
                    self.text(&mut cite.id);
                    self.scan_inlines(&mut cite.prefix);
                    self.scan_inlines(&mut cite.suffix);
                }
            }
            _ => {}
        }
    }

    fn inlines(&mut self, inlines: &mut Vec<Inline>) {
        if !inlines.iter().any(|node| match node {
            Inline::Span(b) => collaboration(&b.0),
            Inline::RawInline(b) => b.1.is_empty(),
            _ => false,
        }) {
            return;
        }
        for inline in std::mem::take(inlines) {
            match inline {
                Inline::Span(b) if collaboration(&b.0) => {
                    self.report.comments += 1;
                    if b.0.has_class("insertion") {
                        inlines.extend(b.1);
                    }
                }
                Inline::RawInline(b) if b.1.is_empty() => {}
                inline => inlines.push(inline),
            }
        }
    }

    fn block(&mut self, block: &mut Block) {
        match block {
            Block::Para(inlines) | Block::Plain(inlines) => self.scan_inlines(inlines),
            Block::LineBlock(lines) => lines.iter_mut().for_each(|line| self.scan_inlines(line)),
            Block::DefinitionList(items) => items
                .iter_mut()
                .for_each(|(term, _)| self.scan_inlines(term)),
            Block::CodeBlock(b) => {
                self.attr(&mut b.0);
                self.text(&mut b.1);
            }
            Block::RawBlock(b) => self.raw(&mut b.1),
            Block::Header(b) => {
                self.attr(&mut b.1);
                self.scan_inlines(&mut b.2);
            }
            Block::Figure(b) => {
                self.attr(&mut b.0);
                if let Some(short) = &mut b.1.short {
                    self.scan_inlines(short);
                }
            }
            Block::Div(b) if !collaboration(&b.0) => self.attr(&mut b.0),
            Block::Table(table) => {
                self.attr(&mut table.attr);
                if let Some(short) = &mut table.caption.short {
                    self.scan_inlines(short);
                }
                self.attr(&mut table.head.attr);
                self.attr(&mut table.foot.attr);
                for body in &mut table.bodies {
                    self.attr(&mut body.attr);
                }
                for row in table_rows(table) {
                    self.attr(&mut row.attr);
                    for cell in &mut row.cells {
                        self.attr(&mut cell.attr);
                    }
                }
            }
            _ => {}
        }
    }

    fn blocks(&mut self, blocks: &mut Vec<Block>) {
        let mut kept = Vec::with_capacity(blocks.len());
        for block in std::mem::take(blocks) {
            match block {
                Block::Div(b) if collaboration(&b.0) => {
                    self.report.comments += 1;
                    if b.0.has_class("insertion") {
                        kept.extend(b.1);
                    }
                }
                Block::RawBlock(b) if b.1.is_empty() => {}
                block => kept.push(block),
            }
        }
        *blocks = kept;
    }
}

/// Sorts the spans and joins the spans that overlap. A joined span keeps
/// the category of its first span.
fn merge_hits(mut hits: Vec<Hit>) -> Vec<Hit> {
    use weavon_ast::SortCold as _;
    hits.sort_cold_by_key(|&(start, end, _)| (start, std::cmp::Reverse(end)));
    let mut merged: Vec<Hit> = Vec::with_capacity(hits.len());
    for hit in hits {
        match merged.last_mut() {
            Some(last) if hit.0 < last.1 => last.1 = last.1.max(hit.1),
            _ => merged.push(hit),
        }
    }
    merged
}

/// Decodes each `%XX` escape of `text`. The second value gives, for each
/// byte of the decoded text and for its end, the offset in `text`.
/// Returns `None` when `text` has no escape. An escape that does not give
/// UTF-8 text stays encoded unless it is ASCII.
fn percent_decoded(text: &str) -> Option<(String, Vec<usize>)> {
    if !text.contains('%') {
        return None;
    }
    let decode = |ascii_only: bool| {
        let bytes = text.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut origin = Vec::with_capacity(bytes.len() + 1);
        let mut at = 0;
        while at < bytes.len() {
            let escaped = (bytes[at] == b'%')
                .then(|| bytes.get(at + 1..at + 3))
                .flatten()
                .filter(|pair| pair.iter().all(u8::is_ascii_hexdigit))
                .and_then(|pair| std::str::from_utf8(pair).ok())
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .filter(|byte| !ascii_only || byte.is_ascii());
            origin.push(at);
            match escaped {
                Some(byte) => {
                    out.push(byte);
                    at += 3;
                }
                None => {
                    out.push(bytes[at]);
                    at += 1;
                }
            }
        }
        origin.push(bytes.len());
        (out, origin)
    };
    let (bytes, origin) = decode(false);
    let (decoded, origin) = match String::from_utf8(bytes) {
        Ok(decoded) => (decoded, origin),
        Err(_) => {
            let (bytes, origin) = decode(true);
            (String::from_utf8(bytes).ok()?, origin)
        }
    };
    (decoded.len() != text.len()).then_some((decoded, origin))
}

/// Returns the length of the user and the password of a URI such as
/// `postgres://user:pass@host`, from the start of the user name. `prefix`
/// is the text before `s`. A URI with no password gives 0.
fn uri_credentials(s: &str, prefix: &str) -> usize {
    let Some(before) = prefix.strip_suffix("://") else {
        return 0;
    };
    let scheme = before
        .rsplit(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '-' | '.'))
        .next()
        .unwrap_or_default()
        .trim_start_matches(|c: char| !c.is_ascii_alphabetic());
    if scheme.is_empty() {
        return 0;
    }
    let length = s
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b"-._~%!$&'()*+,;=:".contains(b))
        .count();
    if s.as_bytes().get(length) != Some(&b'@') {
        return 0;
    }
    match s.get(..length).and_then(|value| value.split_once(':')) {
        Some((_, password)) if !password.is_empty() => length,
        _ => 0,
    }
}

fn best_match(
    best: (usize, Category),
    len: usize,
    start: usize,
    kind: Category,
) -> (usize, Category) {
    if len != 0 && start + len >= best.0 {
        (start + len, kind)
    } else {
        best
    }
}

fn record(longest: &mut Vec<usize>, size: usize, start: usize, end: usize, is_pattern: bool) {
    if start < end {
        if longest.is_empty() {
            longest.resize(size, 0);
        }
        if end > longest[start] >> 1 {
            longest[start] = (end << 1) | usize::from(is_pattern);
        }
    }
}

fn word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn word_end(s: &str, end: usize) -> bool {
    !s[end..].starts_with(word)
}

fn email_local(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b)
}

fn email(text: &str) -> usize {
    let s = text.as_bytes();
    let local = s.iter().take(65).take_while(|&&b| email_local(b)).count();
    if local == 0
        || local > 64
        || s.get(local) != Some(&b'@')
        || s[0] == b'.'
        || s[local - 1] == b'.'
        || s[..local].windows(2).any(|w| w == b"..")
    {
        return 0;
    }
    let domain = &s[local + 1..];
    let count = domain
        .iter()
        .take(255)
        .take_while(|b| b.is_ascii_alphanumeric() || **b == b'-' || **b == b'.')
        .count();
    let end = count - usize::from(count > 0 && domain[count - 1] == b'.');
    if end > 253 || !word_end(text, local + 1 + count) {
        return 0;
    }
    let mut labels = domain[..end].split(|b| *b == b'.');
    let valid_label = |label: &[u8]| {
        (1..=63).contains(&label.len()) && label[0] != b'-' && label[label.len() - 1] != b'-'
    };
    if !labels.next().is_some_and(valid_label) {
        return 0;
    }
    let mut tld: &[u8] = &[];
    for label in labels {
        if !valid_label(label) {
            return 0;
        }
        tld = label;
    }
    if tld.len() >= 2 && (tld.iter().all(u8::is_ascii_alphabetic) || tld.starts_with(b"xn--")) {
        local + 1 + end
    } else {
        0
    }
}

fn pii_matches(
    s: &str,
    prefix: &str,
    prev: char,
    mut best: (usize, Category),
) -> (usize, Category) {
    let start = prefix.len();
    let first = s.as_bytes()[0];
    if first.is_ascii_alphabetic() {
        best = best_match(best, iban(s), start, Category::Iban);
    }
    if (first.is_ascii_hexdigit() || first == b':') && prev != '.' {
        best = best_match(best, ip(s, prefix, prev), start, Category::Ip);
    }
    if (first.is_ascii_digit() || matches!(first, b'+' | b'(')) && !matches!(prev, '-' | '.' | '+')
    {
        best = best_match(best, phone(s), start, Category::Phone);
        best = best_match(best, card(s), start, Category::Card);
        best = best_match(best, ssn(s), start, Category::Ssn);
    }
    best
}

fn ssn(text: &str) -> usize {
    let s = text.as_bytes();
    let [a, b, c, b'-', d, e, b'-', f, g, h, i, ..] = s else {
        return 0;
    };
    if [a, b, c, d, e, f, g, h, i]
        .into_iter()
        .all(u8::is_ascii_digit)
        && *a != b'9'
        && &s[..3] != b"000"
        && &s[..3] != b"666"
        && &s[4..6] != b"00"
        && &s[7..11] != b"0000"
        && word_end(text, 11)
        && s.get(11) != Some(&b'-')
    {
        11
    } else {
        0
    }
}

fn ip(s: &str, prefix: &str, prev: char) -> usize {
    let bytes = s.as_bytes();
    let n = bytes
        .iter()
        .take(47)
        .take_while(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        .count();
    let end = n - usize::from(n > 0 && bytes[n - 1] == b'.');
    if end == 0 || end > 45 || !word_end(s, n) {
        return 0;
    }
    let candidate = &s[..end];
    if prev != ':'
        && (!candidate.starts_with(':') || !word(prev))
        && candidate.parse::<Ipv6Addr>().is_ok()
    {
        let groups = candidate
            .split(':')
            .filter(|group| !group.is_empty())
            .count();
        let has_digit = candidate.bytes().any(|b| b.is_ascii_digit());
        let valid_v6 = candidate == "::1"
            || groups >= 4
            || (groups == 3 && has_digit)
            || (candidate.starts_with("::") && candidate.contains('.'))
            || (groups == 2
                && candidate
                    .split("::")
                    .next()
                    .is_some_and(|g| g.len() == 4 && g.bytes().any(|b| b.is_ascii_digit())));
        if valid_v6 {
            return end;
        }
    }
    // An IPv4 address can have a port.
    let host = candidate
        .split_once(':')
        .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(candidate, |(host, _)| host);
    if host.parse::<Ipv4Addr>().is_err() {
        return 0;
    }
    let previous_word = prefix
        .trim_end_matches(|ch: char| {
            ch.is_whitespace() || matches!(ch, ':' | '\u{FF1A}' | '=' | '-' | '#' | '(' | '[' | '.')
        })
        .rsplit(|ch| !word(ch))
        .next()
        .unwrap_or_default();
    if ["v", "version", "release"]
        .iter()
        .any(|name| previous_word.eq_ignore_ascii_case(name))
    {
        return 0;
    }
    host.len()
}

fn phone(text: &str) -> usize {
    let s = text.as_bytes();
    let mut pos = usize::from(s[0] == b'+');
    let international = pos == 1;
    let mut digits = [0; 15];
    let mut count = 0;
    let mut grouped = false;
    let mut paren = false;
    let mut groups = [0; 8];
    let mut group = 0;
    let mut best = 0;
    while pos < s.len() && pos < 32 {
        let b = s[pos];
        if b.is_ascii_digit() {
            if count == digits.len() {
                break;
            }
            digits[count] = b;
            count += 1;
            groups[group] += 1;
        } else if b == b'(' && !paren && (pos <= 1 || s[pos - 1] == b' ') {
            paren = true;
        } else if b == b')' && paren && pos > 0 && s[pos - 1].is_ascii_digit() {
            paren = false;
        } else if !matches!(b, b' ' | b'-' | b'.')
            || !s
                .get(pos + 1)
                .is_some_and(|b| b.is_ascii_digit() || *b == b'(')
        {
            break;
        }
        if !b.is_ascii_digit() && groups[group] != 0 {
            grouped = true;
            group += 1;
            if group == groups.len() {
                break;
            }
        }
        pos += 1;
        if !b.is_ascii_digit()
            || paren
            || !word_end(text, pos)
            || s.get(pos..pos + 2)
                .is_some_and(|pair| matches!(pair[0], b'-' | b'.') && pair[1].is_ascii_digit())
        {
            continue;
        }
        let nanp = match (count, &groups[..=group]) {
            (10, [3, 3, 4]) => digits[0] >= b'2' && digits[3] >= b'2',
            (11, [1, 3, 3, 4]) => digits[0] == b'1' && digits[1] >= b'2' && digits[4] >= b'2',
            _ => false,
        };
        if (international && (8..=15).contains(&count) && digits[0] >= b'1') || (grouped && nanp) {
            best = pos;
        }
    }
    best
}

fn card(text: &str) -> usize {
    let s = text.as_bytes();
    if !s[0].is_ascii_digit() {
        return 0;
    }
    let mut digits = [0; 19];
    let (mut count, mut pos, mut best) = (0, 0, 0);
    while let Some(&b) = s.get(pos) {
        if b.is_ascii_digit() {
            if count == digits.len() {
                break;
            }
            digits[count] = b - b'0';
            count += 1;
            if count >= 13
                && word_end(text, pos + 1)
                && !s
                    .get(pos + 1..pos + 3)
                    .is_some_and(|p| p[0] == b'-' && p[1].is_ascii_digit())
                && card_prefix(&digits[..count])
            {
                let sum: u32 = digits[..count]
                    .iter()
                    .rev()
                    .enumerate()
                    .map(|(i, d)| {
                        let d = u32::from(*d);
                        if i % 2 == 0 {
                            d
                        } else {
                            d * 2 - 9 * u32::from(d > 4)
                        }
                    })
                    .sum();
                if sum.is_multiple_of(10) {
                    best = pos + 1;
                }
            }
        } else if !matches!(b, b' ' | b'-') || !s.get(pos + 1).is_some_and(u8::is_ascii_digit) {
            break;
        }
        pos += 1;
    }
    best
}

fn card_prefix(s: &[u8]) -> bool {
    let head = (u16::from(s[0]) * 1000)
        + (u16::from(s[1]) * 100)
        + (u16::from(s[2]) * 10)
        + u16::from(s[3]);
    match head {
        4000..=4999 => matches!(s.len(), 13 | 16 | 19),
        2221..=2720 | 5100..=5599 => s.len() == 16,
        3400..=3499 | 3700..=3799 => s.len() == 15,
        3000..=3059 | 3600..=3699 | 3800..=3999 => s.len() == 14,
        3528..=3589 | 6200..=6299 => (16..=19).contains(&s.len()),
        6011 | 6440..=6599 => matches!(s.len(), 16 | 19),
        _ => false,
    }
}

fn iban(text: &str) -> usize {
    let s = text.as_bytes();
    if !s
        .get(2..4)
        .is_some_and(|b| b.iter().all(u8::is_ascii_digit))
    {
        return 0;
    }
    let country = [s[0].to_ascii_uppercase(), s[1].to_ascii_uppercase()];
    // National BBAN formats from the Swift IBAN Registry, release 101.
    // Each letter denotes a digit (n), a letter (a), or either (c).
    let shape: &[u8] = match &country {
        b"AD" => b"nnnnnnnncccccccccccc",
        b"AE" | b"IL" | b"SO" | b"TL" => b"nnnnnnnnnnnnnnnnnnn",
        b"AL" | b"CY" => b"nnnnnnnncccccccccccccccc",
        b"AT" | b"BA" | b"EE" | b"LT" | b"MN" | b"XK" => b"nnnnnnnnnnnnnnnn",
        b"AZ" => b"aaaacccccccccccccccccccc",
        b"BE" => b"nnnnnnnnnnnn",
        b"BG" => b"aaaannnnnncccccccc",
        b"BH" => b"aaaacccccccccccccc",
        b"BI" | b"DJ" | b"MR" => b"nnnnnnnnnnnnnnnnnnnnnnn",
        b"BR" => b"nnnnnnnnnnnnnnnnnnnnnnnac",
        b"BY" => b"ccccnnnncccccccccccccccc",
        b"CH" | b"LI" => b"nnnnncccccccccccc",
        b"CR" | b"DE" | b"ME" | b"RS" | b"VA" => b"nnnnnnnnnnnnnnnnnn",
        b"CZ" | b"ES" | b"SE" | b"SK" | b"TN" => b"nnnnnnnnnnnnnnnnnnnn",
        b"DK" | b"FI" | b"FO" | b"GL" | b"SD" => b"nnnnnnnnnnnnnn",
        b"DO" => b"ccccnnnnnnnnnnnnnnnnnnnn",
        b"EG" => b"nnnnnnnnnnnnnnnnnnnnnnnnn",
        b"FK" => b"aannnnnnnnnnnn",
        b"FR" | b"MC" => b"nnnnnnnnnncccccccccccnn",
        b"GB" | b"IE" => b"aaaannnnnnnnnnnnnn",
        b"GE" => b"aannnnnnnnnnnnnnnn",
        b"GI" => b"aaaaccccccccccccccc",
        b"GR" => b"nnnnnnncccccccccccccccc",
        b"GT" => b"cccccccccccccccccccccccc",
        b"HN" | b"NI" | b"SV" => b"aaaannnnnnnnnnnnnnnnnnnn",
        b"HR" => b"nnnnnnnnnnnnnnnnn",
        b"HU" | b"PL" => b"nnnnnnnnnnnnnnnnnnnnnnnn",
        b"IQ" => b"aaaannnnnnnnnnnnnnn",
        b"IS" => b"nnnnnnnnnnnnnnnnnnnnnn",
        b"IT" | b"SM" => b"annnnnnnnnncccccccccccc",
        b"JO" | b"YE" => b"aaaannnncccccccccccccccccc",
        b"KW" => b"aaaacccccccccccccccccccccc",
        b"KZ" | b"LU" => b"nnnccccccccccccc",
        b"LB" => b"nnnncccccccccccccccccccc",
        b"LC" => b"aaaacccccccccccccccccccccccc",
        b"LV" => b"aaaaccccccccccccc",
        b"LY" | b"PT" | b"ST" => b"nnnnnnnnnnnnnnnnnnnnn",
        b"MD" => b"cccccccccccccccccccc",
        b"MK" => b"nnnccccccccccnn",
        b"MT" => b"aaaannnnncccccccccccccccccc",
        b"MU" => b"aaaannnnnnnnnnnnnnnnnnnaaa",
        b"NL" => b"aaaannnnnnnnnn",
        b"NO" => b"nnnnnnnnnnn",
        b"OM" => b"nnncccccccccccccccc",
        b"PK" | b"RO" => b"aaaacccccccccccccccc",
        b"PS" | b"QA" => b"aaaaccccccccccccccccccccc",
        b"RU" => b"nnnnnnnnnnnnnnccccccccccccccc",
        b"SA" => b"nncccccccccccccccccc",
        b"SC" => b"aaaannnnnnnnnnnnnnnnnnnnaaa",
        b"SI" => b"nnnnnnnnnnnnnnn",
        b"TR" => b"nnnnnncccccccccccccccc",
        b"UA" => b"nnnnnnccccccccccccccccccc",
        b"VG" => b"aaaannnnnnnnnnnnnnnn",
        _ => return 0,
    };
    let check = (s[2] - b'0') * 10 + s[3] - b'0';
    if !(2..=98).contains(&check) {
        return 0;
    }
    let mut end = 4;
    let mut rem = 0_u32;
    for (index, &kind) in shape.iter().enumerate() {
        if index % 4 == 0 && s.get(end) == Some(&b' ') {
            end += 1;
        }
        let Some(&b) = s.get(end) else { return 0 };
        let valid = match kind {
            b'n' => b.is_ascii_digit(),
            b'a' => b.is_ascii_alphabetic(),
            _ => b.is_ascii_alphanumeric(),
        };
        if !valid {
            return 0;
        }
        rem = iban_digit(rem, b);
        end += 1;
    }
    for &b in &s[..4] {
        rem = iban_digit(rem, b);
    }
    if rem == 1 && word_end(text, end) {
        end
    } else {
        0
    }
}

fn iban_digit(rem: u32, b: u8) -> u32 {
    if b.is_ascii_digit() {
        (rem * 10 + u32::from(b - b'0')) % 97
    } else {
        (rem * 100 + u32::from(b.to_ascii_uppercase() - b'A' + 10)) % 97
    }
}

fn token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')
}

fn secret(s: &str) -> usize {
    if let Some((label, body)) = pem_start(s) {
        let header = s.len() - body.len();
        let next = body
            .match_indices("BEGIN ")
            .find_map(|(start, _)| {
                ARMOR_FENCES
                    .iter()
                    .find_map(|fence| body[..start].ends_with(fence).then(|| start - fence.len()))
            })
            .unwrap_or(body.len());
        let block = &body[..next];
        return header + pem_end(block, label).unwrap_or(block.len());
    }
    if let Some(token) = s.get(6..).filter(|rest| {
        s[..6].eq_ignore_ascii_case("Bearer") && rest.starts_with(char::is_whitespace)
    }) {
        let exact_case = &s[..6] == "Bearer";
        let token = token.trim_start_matches(char::is_whitespace);
        let length = token
            .bytes()
            .take_while(|&b| token_byte(b) || b"./+~=".contains(&b))
            .count();
        let bytes = token[..length].trim_end_matches('.').as_bytes();
        let min_len = if exact_case { 11 } else { 16 };
        let has_token_signal = bytes
            .iter()
            .any(|&b| b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'+' | b'/' | b'='));
        if bytes.len() >= min_len && bytes[0] != b'=' && has_token_signal && word_end(token, length)
        {
            return s.len() - token.len() + bytes.len();
        }
    }
    if s.starts_with("eyJ")
        && let Some(length) = jwt(s)
    {
        return length;
    }
    if let Some(rest) = s.strip_prefix("https://hooks.slack.com/services/") {
        let length = rest
            .bytes()
            .take_while(|&b| token_byte(b) || b == b'/')
            .count();
        let mut segments = rest[..length].split('/');
        if (0..3).all(|_| segments.next().is_some_and(|part| !part.is_empty()))
            && word_end(rest, length)
        {
            return s.len() - rest.len() + length;
        }
    }
    for (prefix, len, exact) in [
        ("sk-proj-", 8, false),
        ("sk-ant-", 8, false),
        ("sk-", 8, false),
        ("sk_live_", 8, false),
        ("rk_live_", 8, false),
        ("sk_test_", 8, false),
        ("rk_test_", 8, false),
        ("pk_live_", 8, false),
        ("pk_test_", 8, false),
        ("whsec_", 8, false),
        ("ghp_", 20, false),
        ("gho_", 20, false),
        ("ghu_", 20, false),
        ("ghs_", 20, false),
        ("ghr_", 20, false),
        ("github_pat_", 20, false),
        ("glpat-", 8, false),
        ("npm_", 8, false),
        ("AKIA", 16, true),
        ("ASIA", 16, true),
        ("AIza", 35, true),
        ("xoxb-", 8, false),
        ("xoxa-", 8, false),
        ("xoxp-", 8, false),
        ("xoxr-", 8, false),
        ("xoxe-", 8, false),
        ("xoxs-", 8, false),
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let allowed = |b: u8| {
                if matches!(prefix, "AKIA" | "ASIA") {
                    b.is_ascii_digit() || b.is_ascii_uppercase()
                } else {
                    token_byte(b)
                }
            };
            let count = rest.bytes().take_while(|&b| allowed(b)).count();
            if (if exact { count == len } else { count >= len })
                && word_end(s, prefix.len() + count)
            {
                return prefix.len() + count;
            }
            return 0;
        }
    }
    assignment(s).unwrap_or(0)
}

fn jwt(s: &str) -> Option<usize> {
    let token_len = |token: &str| token.bytes().take_while(|&b| token_byte(b)).count();
    let (header, rest) = s.split_at(token_len(s));
    let rest = rest.strip_prefix(".eyJ")?;
    let (payload, signature) = rest.split_at(token_len(rest));
    let signature = signature.strip_prefix('.')?;
    let length = token_len(signature);
    let end = s.len() - signature.len() + length;
    (header.len() >= 11 && payload.len() >= 8 && length >= 8 && word_end(s, end)).then_some(end)
}

fn assignment(s: &str) -> Option<usize> {
    assignment_parts(s).map(|(_, end)| end)
}

/// Returns the start of the value and the end of a credential assignment
/// such as `password = value`.
fn assignment_parts(s: &str) -> Option<(usize, usize)> {
    let quote = s.chars().next().and_then(quote_pair);
    let key_start = quote.map_or(0, |(open, _)| open.len_utf8());
    let key_end = key_start
        + s[key_start..]
            .bytes()
            .take_while(|b| b.is_ascii_alphabetic() || *b == b'_')
            .count();
    if !credential_key(&s[key_start..key_end]) {
        return None;
    }
    let mut rest = &s[key_end..];
    if let Some((_, close)) = quote {
        rest = rest.strip_prefix(close)?;
    }
    rest = rest
        .trim_start_matches(|ch: char| ch.is_whitespace() && !matches!(ch, '\r' | '\n'))
        .strip_prefix(['=', ':', '\u{FF1A}'])?
        .trim_start_matches(|ch: char| ch.is_whitespace() && !matches!(ch, '\r' | '\n'));
    let end = if let Some((open, close)) = rest.chars().next().and_then(quote_pair) {
        let value = &rest[open.len_utf8()..];
        if value.is_empty() || value.starts_with(close) {
            return None;
        }
        let mut escaped = false;
        let mut end = rest.len();
        for (offset, ch) in value.char_indices() {
            if !escaped && ch == close {
                end = offset + open.len_utf8() + close.len_utf8();
                break;
            }
            escaped = !escaped && ch == '\\';
        }
        end
    } else {
        rest.find(|ch: char| ch.is_whitespace() || ",;)}]".contains(ch))
            .unwrap_or(rest.len())
    };
    let value = s.len() - rest.len();
    (end != 0).then_some((value, value + end))
}

fn quote_pair(open: char) -> Option<(char, char)> {
    let close = match open {
        '\'' | '"' => open,
        '‘' => '’',
        '“' => '”',
        _ => return None,
    };
    Some((open, close))
}

fn credential_key(key: &str) -> bool {
    [
        "api_key",
        "apikey",
        "password",
        "passwd",
        "secret",
        "access_token",
        "auth_token",
        "client_secret",
        "aws_secret_access_key",
    ]
    .iter()
    .any(|name| key.eq_ignore_ascii_case(name))
}

const ARMOR_FENCES: &[&str] = &["-----", "—–", "–—"];

fn pem_start(s: &str) -> Option<(&str, &str)> {
    let rest = ARMOR_FENCES
        .iter()
        .find_map(|fence| s.strip_prefix(fence))?
        .strip_prefix("BEGIN ")?;
    let prefix = &rest[..rest.floor_char_boundary(rest.len().min(78))];
    let (label_length, fence_length) = ARMOR_FENCES
        .iter()
        .filter_map(|fence| prefix.find(fence).map(|start| (start, fence.len())))
        .min()?;
    let label = &rest[..label_length];
    if label_length > 72
        || !label.contains("PRIVATE KEY")
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" -_.".contains(&b))
    {
        return None;
    }
    let body = &rest[label_length + fence_length..];
    Some((label, body))
}

fn pem_end(body: &str, label: &str) -> Option<usize> {
    body.match_indices("END ")
        .filter(|&(start, _)| {
            ARMOR_FENCES.iter().any(|fence| {
                body.get(..start)
                    .is_some_and(|prefix| prefix.ends_with(fence))
            })
        })
        .find_map(|(start, _)| {
            let tail = body.get(start + 4..)?.strip_prefix(label)?;
            let rest = ARMOR_FENCES
                .iter()
                .find_map(|fence| tail.strip_prefix(fence))?;
            Some(body.len() - rest.len())
        })
}

struct PrivateKeyContinuations;

impl VisitorMut for PrivateKeyContinuations {
    fn blocks(&mut self, blocks: &mut Vec<Block>) {
        let mut open: Option<String> = None;
        blocks.retain_mut(|block| {
            let text = match block {
                Block::Plain(line) | Block::Para(line) => stringify(line),
                Block::Header(head) => stringify(&head.2),
                Block::CodeBlock(code) => code.1.clone(),
                _ => {
                    open = None;
                    return true;
                }
            };
            if let Some(label) = open.take() {
                if let Some(end) = pem_end(&text, &label) {
                    let trailing = text[end..].trim_start();
                    if !trailing.is_empty() {
                        *block = Block::Para(vec![Inline::Str(trailing.into())]);
                        return true;
                    }
                    return false;
                }
                if armor_continuation(&text) {
                    open = Some(label);
                    return false;
                }
            }
            for (start, _) in text.match_indices(['-', '—', '–']) {
                if let Some((label, body)) = pem_start(&text[start..])
                    && pem_end(body, label).is_none()
                {
                    open = Some(String::from(label));
                    break;
                }
            }
            true
        });
    }
}

fn armor_continuation(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with("Version:")
        || text.starts_with("Comment:")
        || text.split_whitespace().next().is_some_and(|token| {
            (token.len() >= 16
                || token.contains('=')
                || (token.len().is_multiple_of(4) && token == text.trim_end()))
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
        })
}

// Scan the reversed trie to get the longest term at each start in one pass.
// A state needs only its longest output, even if many terms share a suffix.
#[derive(Default)]
struct State {
    edges: Vec<(u8, usize)>,
    failure: usize,
    longest: usize,
}

struct Terms {
    nodes: Vec<State>,
    insensitive: bool,
}

impl Terms {
    fn new(terms: &[String], insensitive: bool) -> Self {
        let mut trie = Self {
            nodes: vec![State::default()],
            insensitive,
        };
        for term in terms {
            let folded;
            let term = if insensitive {
                folded = term.chars().map(lowercase).collect::<String>();
                &folded
            } else {
                term
            };
            let mut node = 0;
            for byte in term.bytes().rev() {
                node = match trie.nodes[node]
                    .edges
                    .binary_search_by_key(&byte, |&(b, _)| b)
                {
                    Ok(i) => trie.nodes[node].edges[i].1,
                    Err(i) => {
                        let next = trie.nodes.len();
                        trie.nodes.push(State::default());
                        trie.nodes[node].edges.insert(i, (byte, next));
                        next
                    }
                };
            }
            let len = term.len();
            trie.nodes[node].longest = len;
        }
        let mut queue = trie.nodes[0]
            .edges
            .iter()
            .map(|&(_, n)| n)
            .collect::<VecDeque<_>>();
        while let Some(node) = queue.pop_front() {
            for index in 0..trie.nodes[node].edges.len() {
                let (ch, next) = trie.nodes[node].edges[index];
                let fail = trie.advance(trie.nodes[node].failure, ch);
                trie.nodes[next].failure = fail;
                trie.nodes[next].longest = trie.nodes[next].longest.max(trie.nodes[fail].longest);
                queue.push_back(next);
            }
        }
        trie
    }

    fn edge(&self, node: usize, ch: u8) -> Option<usize> {
        let edges = &self.nodes[node].edges;
        edges
            .binary_search_by_key(&ch, |&(ch, _)| ch)
            .ok()
            .map(|i| edges[i].1)
    }

    fn advance(&self, mut node: usize, ch: u8) -> usize {
        loop {
            if let Some(next) = self.edge(node, ch) {
                return next;
            }
            if node == 0 {
                return 0;
            }
            node = self.nodes[node].failure;
        }
    }

    fn matches(&self, text: &str, longest: &mut Vec<usize>) {
        if self.nodes.len() == 1 {
            return;
        }
        let mut state = 0;
        if !self.insensitive {
            for (start, byte) in text.bytes().enumerate().rev() {
                state = self.advance(state, byte);
                let len = self.nodes[state].longest;
                record(longest, text.len(), start, start + len, false);
            }
            return;
        }
        let mut ends = Vec::new();
        for (start, ch) in text.char_indices().rev() {
            let mut buffer = [0; 4];
            let folded = lowercase(ch).encode_utf8(&mut buffer);
            for byte in folded.bytes().rev() {
                state = self.advance(state, byte);
                ends.push(start + ch.len_utf8());
            }
            let len = self.nodes[state].longest;
            if len != 0 {
                record(longest, text.len(), start, ends[ends.len() - len], false);
            }
        }
    }
}

fn lowercase(ch: char) -> char {
    let mut lower = ch.to_lowercase();
    let first = lower.next().unwrap_or(ch);
    if lower.next().is_none() { first } else { ch }
}

enum Atom {
    Star,
    Any,
    Digit,
    Word,
    Literal(char),
    Class(Vec<(char, char)>),
}

fn pattern(pattern: &str) -> Result<Vec<Atom>> {
    let invalid = || Error::Option("Invalid redaction pattern.".into());
    let mut chars = pattern.chars().peekable();
    let mut atoms = Vec::new();
    while let Some(ch) = chars.next() {
        atoms.push(match ch {
            '*' => Atom::Star,
            '?' => Atom::Any,
            '\\' => match chars.next().ok_or_else(invalid)? {
                'd' => Atom::Digit,
                'w' => Atom::Word,
                ch => Atom::Literal(ch),
            },
            '[' => {
                let mut ranges = Vec::new();
                while chars.peek().is_some_and(|&ch| ch != ']') {
                    let start = chars.next().ok_or_else(invalid)?;
                    let mut end = start;
                    if chars.peek() == Some(&'-') {
                        chars.next();
                        end = chars
                            .next()
                            .filter(|&ch| ch != ']' && ch >= start)
                            .ok_or_else(invalid)?;
                    }
                    ranges.push((start, end));
                }
                if chars.next() != Some(']') || ranges.is_empty() {
                    return Err(invalid());
                }
                Atom::Class(ranges)
            }
            ch => Atom::Literal(ch),
        });
    }
    if atoms.is_empty() {
        return Err(invalid());
    }
    Ok(atoms)
}

fn glob_matches(atoms: &[Atom], text: &str, longest: &mut Vec<usize>) {
    // Each entry is the farthest end for the suffix of the pattern at that
    // position. Visit right to left so a star can also use the next entry.
    let mut ends = (0..=text.len()).map(|i| i + 1).collect::<Vec<_>>();
    for atom in atoms.iter().rev() {
        let mut after = ends[text.len()];
        if !matches!(atom, Atom::Star) {
            ends[text.len()] = 0;
        }
        let mut current = ends[text.len()];
        for (start, ch) in text.char_indices().rev() {
            let skip = ends[start];
            let matches = match atom {
                Atom::Star => {
                    current = current.max(skip);
                    ends[start] = current;
                    continue;
                }
                Atom::Any => true,
                Atom::Digit => ch.is_ascii_digit(),
                Atom::Word => ch.is_ascii_alphanumeric() || ch == '_',
                Atom::Literal(want) => ch == *want,
                Atom::Class(ranges) => ranges.iter().any(|&(low, high)| (low..=high).contains(&ch)),
            };
            ends[start] = if matches { after } else { 0 };
            after = skip;
        }
    }
    for (start, _) in text.char_indices() {
        record(
            longest,
            text.len(),
            start,
            ends[start].saturating_sub(1),
            true,
        );
    }
}

type ImageScrubber = fn(&[u8]) -> Option<Vec<u8>>;

// Check marker framing up to the end of the primary JPEG image.
fn strip_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"\xff\xd8") {
        return None;
    }
    let mut pos = 2;
    let mut scanned = false;
    let mut frame_components = 0;
    let mut entropy = false;
    let mut removed = Vec::new();
    while pos < bytes.len() {
        if entropy {
            pos += bytes[pos..].iter().position(|&b| b == 0xff)?;
        }
        let start = pos;
        if bytes[pos] != 0xff {
            return None;
        }
        while bytes.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let marker = *bytes.get(pos)?;
        pos += 1;
        if entropy && matches!(marker, 0x00 | 0x01 | 0xd0..=0xd7) {
            continue;
        }
        if marker == 0xd9 {
            if !scanned {
                return None;
            }
            let mut clean = Vec::new();
            let mut previous = 0;
            for (start, end) in removed {
                clean.extend_from_slice(&bytes[previous..start]);
                previous = end;
            }
            clean.extend_from_slice(&bytes[previous..pos]);
            return Some(clean);
        }
        if marker == 0x01 {
            entropy = false;
            continue;
        }
        if !(0xc0..=0xfe).contains(&marker) || matches!(marker, 0xd0..=0xd8) {
            return None;
        }
        let size = usize::from(u16::from_be_bytes(
            bytes.get(pos..pos + 2)?.try_into().ok()?,
        ));
        let segment = bytes.get(pos..pos + size)?;
        if size < 2 {
            return None;
        }
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            frame_components = usize::from(*segment.get(7)?);
            if frame_components == 0 || size != 8 + 3 * frame_components {
                return None;
            }
        }
        entropy = marker == 0xda;
        if entropy {
            let components = usize::from(*segment.get(2)?);
            if !(1..=frame_components.min(4)).contains(&components) || size != 6 + 2 * components {
                return None;
            }
            scanned = true;
        }
        pos += size;
        if matches!(marker, 0xe1 | 0xe3..=0xef | 0xfe)
            || (marker == 0xe2 && !segment[2..].starts_with(b"ICC_PROFILE\0"))
        {
            removed.push((start, pos));
        }
    }
    None
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn strip_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut remaining = bytes.strip_prefix(PNG_SIGNATURE)?;
    let mut clean = PNG_SIGNATURE.to_vec();
    let mut first = true;
    let mut has_image = false;
    loop {
        let size = u32::from_be_bytes(remaining.get(..4)?.try_into().ok()?);
        if size > i32::MAX as u32 {
            return None;
        }
        let end = (size as usize).checked_add(8)?;
        let kind = remaining.get(4..8)?;
        let crc = u32::from_be_bytes(remaining.get(end..end + 4)?.try_into().ok()?);
        if crc != png_crc(&remaining[4..end]) || !kind.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        if first != (kind == b"IHDR") || (first && size != 13) {
            return None;
        }
        first = false;
        has_image |= kind == b"IDAT";
        let (chunk, rest) = remaining.split_at(end + 4);
        if !matches!(kind, b"tEXt" | b"iTXt" | b"zTXt" | b"eXIf" | b"tIME") {
            clean.extend_from_slice(chunk);
        }
        if kind == b"IEND" {
            return (has_image && size == 0).then_some(clean);
        }
        remaining = rest;
    }
}

fn png_crc(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < table.len() {
            let mut crc = index as u32;
            let mut bit = 0;
            while bit < 8 {
                crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
                bit += 1;
            }
            table[index] = crc;
            index += 1;
        }
        table
    };
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc = (crc >> 8) ^ TABLE[((crc as u8) ^ byte) as usize];
    }
    !crc
}

fn strip_gif(bytes: &[u8]) -> Option<Vec<u8>> {
    if !matches!(bytes.get(..6)?, b"GIF87a" | b"GIF89a") {
        return None;
    }
    let table_size = |packed: u8| {
        if packed & 0x80 == 0 {
            0
        } else {
            3 << ((packed & 7) + 1)
        }
    };
    let mut pos = 13 + table_size(*bytes.get(10)?);
    let mut clean = bytes.get(..pos)?.to_vec();
    while let Some(&kind) = bytes.get(pos) {
        let start = pos;
        let comment = match kind {
            0x3b => {
                clean.push(kind);
                return Some(clean);
            }
            0x2c => {
                pos += 11 + table_size(*bytes.get(pos + 9)?);
                false
            }
            0x21 => {
                let label = *bytes.get(pos + 1)?;
                pos += 2;
                label == 0xfe
            }
            _ => return None,
        };
        loop {
            let size = usize::from(*bytes.get(pos)?);
            pos += 1 + size;
            if size == 0 {
                break;
            }
        }
        if !comment {
            clean.extend_from_slice(&bytes[start..pos]);
        }
    }
    None
}

/// Strips EXIF/XMP/comment metadata chunks from JPEG, PNG, or GIF bytes.
///
/// Returns `Some(clean_bytes)` when the input is a valid JPEG, PNG, or GIF
/// (even if no metadata chunks were present), or `None` for unrecognized or
/// malformed image bytes.
pub fn scrub_image_metadata(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"\xff\xd8") {
        strip_jpeg(bytes)
    } else if bytes.starts_with(PNG_SIGNATURE) {
        strip_png(bytes)
    } else if bytes.starts_with(b"GIF") {
        strip_gif(bytes)
    } else {
        None
    }
}

/// Inspects raw JPEG, PNG, or GIF bytes and returns descriptions of any
/// surviving metadata segments/chunks (EXIF, XMP, APP3-APP15, COM, PNG
/// `tEXt`/`iTXt`/`zTXt`/`eXIf`/`tIME`, GIF comments).
pub fn image_metadata_leaks(bytes: &[u8]) -> Vec<String> {
    if bytes.starts_with(b"\xff\xd8") {
        jpeg_metadata_leaks(bytes)
    } else if bytes.starts_with(PNG_SIGNATURE) {
        png_metadata_leaks(bytes)
    } else if bytes.starts_with(b"GIF") {
        gif_metadata_leaks(bytes)
    } else {
        Vec::new()
    }
}

fn jpeg_metadata_leaks(bytes: &[u8]) -> Vec<String> {
    let mut leaks = Vec::new();
    let mut pos = 2;
    let mut entropy = false;
    while pos < bytes.len() {
        if entropy {
            let Some(rel) = bytes[pos..].iter().position(|&b| b == 0xff) else {
                break;
            };
            pos += rel;
        }
        if bytes.get(pos) != Some(&0xff) {
            break;
        }
        while bytes.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else {
            break;
        };
        pos += 1;
        if entropy && matches!(marker, 0x00 | 0x01 | 0xd0..=0xd7) {
            continue;
        }
        if marker == 0xd9 {
            break;
        }
        if marker == 0x01 {
            entropy = false;
            continue;
        }
        if !(0xc0..=0xfe).contains(&marker) || matches!(marker, 0xd0..=0xd8) {
            break;
        }
        let Some(len_bytes) = bytes.get(pos..pos + 2) else {
            break;
        };
        let size = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
        if size < 2 || pos + size > bytes.len() {
            break;
        }
        let segment = &bytes[pos..pos + size];
        entropy = marker == 0xda;
        pos += size;
        if marker == 0xe1 {
            if segment[2..].starts_with(b"Exif\0") {
                leaks.push("JPEG APP1 EXIF segment".to_owned());
            } else if segment[2..].starts_with(b"http://ns.adobe.com/xap/") {
                leaks.push("JPEG APP1 XMP segment".to_owned());
            } else {
                leaks.push("JPEG APP1 metadata segment".to_owned());
            }
        } else if marker == 0xfe {
            leaks.push("JPEG COM comment segment".to_owned());
        } else if matches!(marker, 0xe3..=0xef)
            || (marker == 0xe2 && !segment[2..].starts_with(b"ICC_PROFILE\0"))
        {
            leaks.push(format!("JPEG APP{} metadata segment", marker - 0xe0));
        }
    }
    leaks
}

fn png_metadata_leaks(bytes: &[u8]) -> Vec<String> {
    let mut leaks = Vec::new();
    let Some(mut remaining) = bytes.strip_prefix(PNG_SIGNATURE) else {
        return leaks;
    };
    while remaining.len() >= 12 {
        let size = u32::from_be_bytes([remaining[0], remaining[1], remaining[2], remaining[3]]);
        let Some(end) = (size as usize).checked_add(8) else {
            break;
        };
        if end + 4 > remaining.len() {
            break;
        }
        let kind = &remaining[4..8];
        if matches!(kind, b"tEXt" | b"iTXt" | b"zTXt" | b"eXIf" | b"tIME") {
            let name = std::str::from_utf8(kind).unwrap_or("meta");
            leaks.push(format!("PNG {name} metadata chunk"));
        }
        if kind == b"IEND" {
            break;
        }
        remaining = &remaining[end + 4..];
    }
    leaks
}

fn gif_metadata_leaks(bytes: &[u8]) -> Vec<String> {
    let mut leaks = Vec::new();
    if !matches!(bytes.get(..6), Some(b"GIF87a" | b"GIF89a")) {
        return leaks;
    }
    let Some(&packed) = bytes.get(10) else {
        return leaks;
    };
    let table_size = |p: u8| {
        if p & 0x80 == 0 { 0 } else { 3 << ((p & 7) + 1) }
    };
    let mut pos = 13 + table_size(packed);
    while let Some(&kind) = bytes.get(pos) {
        match kind {
            0x3b => break,
            0x2c => {
                let Some(&local) = bytes.get(pos + 9) else {
                    break;
                };
                pos += 11 + table_size(local);
            }
            0x21 => {
                let Some(&label) = bytes.get(pos + 1) else {
                    break;
                };
                pos += 2;
                if label == 0xfe {
                    leaks.push("GIF comment extension".to_owned());
                }
            }
            _ => break,
        }
        loop {
            let Some(&size) = bytes.get(pos) else {
                return leaks;
            };
            pos += 1 + usize::from(size);
            if size == 0 {
                break;
            }
        }
    }
    leaks
}

/// Independent post-write verifier that scans written output text and metadata
/// against the active [`RedactOptions`] and previously redacted literal tokens.
pub struct RedactionVerifier {
    options: RedactOptions,
    terms: Terms,
    patterns: Vec<Vec<Atom>>,
    redacted_tokens: Terms,
    removed_metadata: Terms,
    steps: usize,
    exceeded: bool,
}

impl RedactionVerifier {
    /// Compiles detectors and token tries for verifying redacted outputs.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Option`] if any pattern in `options.patterns` is invalid.
    pub fn new(
        options: &RedactOptions,
        redacted_tokens: &[String],
        removed_metadata_values: &[String],
    ) -> Result<Self> {
        let patterns = options
            .patterns
            .iter()
            .map(|s| pattern(s))
            .collect::<Result<_>>()?;
        let filtered_tokens: Vec<String> = redacted_tokens
            .iter()
            .filter(|t| !is_placeholder(t))
            .cloned()
            .collect();
        let filtered_meta: Vec<String> = removed_metadata_values
            .iter()
            .filter(|t| !is_placeholder(t))
            .cloned()
            .collect();
        Ok(Self {
            options: options.clone(),
            terms: Terms::new(&options.terms, options.case_insensitive),
            patterns,
            redacted_tokens: Terms::new(&filtered_tokens, options.case_insensitive),
            removed_metadata: Terms::new(&filtered_meta, true),
            steps: 100_000_000,
            exceeded: false,
        })
    }

    /// Returns `true` when metadata scrubbing is active for these options.
    pub fn scrubs_metadata(&self) -> bool {
        self.options.scrub_metadata
            || matches!(
                self.options.profile,
                RedactProfile::Metadata | RedactProfile::All
            )
    }

    /// Returns `true` if pattern verification exhausted its work budget.
    pub fn budget_exceeded(&self) -> bool {
        self.exceeded
    }

    /// Scans `text` from `location` for any surviving sensitive patterns or
    /// previously redacted tokens, appending findings to `leaks`.
    pub fn scan_text(&mut self, location: &str, text: &str, leaks: &mut Vec<RedactionLeak>) {
        if text.is_empty() {
            return;
        }
        if self.exceeded {
            leaks.push(RedactionLeak {
                location: location.to_owned(),
                category: "VERIFIER_INCOMPLETE".to_owned(),
                detail:
                    "Redaction verification pattern work budget was exceeded; audit is incomplete."
                        .to_owned(),
            });
            return;
        }
        let mut detector = Scrubber {
            options: &self.options,
            terms: Terms::new(&[], false),
            patterns: Vec::new(),
            steps: self.steps,
            exceeded: false,
            renamed: BTreeMap::new(),
            removed_media: BTreeSet::new(),
            slug_tokens: BTreeSet::new(),
            redacted_tokens: BTreeSet::new(),
            removed_metadata_values: BTreeSet::new(),
            counts: [0; CATEGORIES.len()],
            report: RedactReport::default(),
        };
        std::mem::swap(&mut detector.terms, &mut self.terms);
        std::mem::swap(&mut detector.patterns, &mut self.patterns);
        let mut pending = detector.hits(text);
        let mut hits = Vec::new();
        while let Some((start, end, category)) = pending.pop() {
            // In written markup, a key and the next element can look like
            // one assignment, for example `secret: ![logo](u?token=x)` or
            // `secret: <img src="u">`. The redactor reads the key and the
            // element as different nodes. An assignment value that starts
            // with markup or holds a placeholder is thus not a secret, and
            // only the value is checked again.
            let value = matches!(category, Category::Secret)
                .then(|| assignment_parts(&text[start..end]))
                .flatten()
                .filter(|&(value, length)| {
                    let value = &text[start + value..end];
                    length == end - start
                        && (value.starts_with(['<', '[', '!']) || self.has_placeholder(value))
                });
            match value {
                Some((value, _)) => {
                    let inner = start + value;
                    pending.extend(
                        detector
                            .hits(&text[inner..end])
                            .into_iter()
                            .map(|(s, e, c)| (inner + s, inner + e, c)),
                    );
                }
                None => hits.push((start, end, category)),
            }
        }
        weavon_ast::SortCold::sort_cold_by_key(hits.as_mut_slice(), |hit| hit.0);
        self.steps = detector.steps;
        let hit_limit = detector.exceeded;
        std::mem::swap(&mut detector.terms, &mut self.terms);
        std::mem::swap(&mut detector.patterns, &mut self.patterns);

        if hit_limit {
            self.exceeded = true;
            leaks.push(RedactionLeak {
                location: location.to_owned(),
                category: "VERIFIER_INCOMPLETE".to_owned(),
                detail:
                    "Redaction verification pattern work budget was exceeded; audit is incomplete."
                        .to_owned(),
            });
        }

        let mut reported_categories: BTreeSet<&'static str> = BTreeSet::new();
        for (start, end, category) in hits {
            let matched = &text[start..end];
            if is_placeholder(matched) {
                continue;
            }
            let cat_name = CATEGORIES[category as usize].0;
            if reported_categories.insert(cat_name) {
                leaks.push(RedactionLeak {
                    location: location.to_owned(),
                    category: cat_name.to_owned(),
                    detail: format!("Detected unredacted {cat_name} match in output."),
                });
            }
        }

        let mut token_hits = Vec::new();
        self.redacted_tokens.matches(text, &mut token_hits);
        if let Some((decoded, _)) = percent_decoded(text) {
            let mut decoded_hits = Vec::new();
            self.redacted_tokens.matches(&decoded, &mut decoded_hits);
            token_hits.extend(decoded_hits);
        }
        if token_hits.iter().any(|&end| end != 0) && !reported_categories.contains("TERM") {
            leaks.push(RedactionLeak {
                location: location.to_owned(),
                category: "REDACTED_TOKEN".to_owned(),
                detail: "Previously redacted token survived in output.".to_owned(),
            });
        }
    }

    /// Returns `true` when `text` holds a placeholder: `[REDACTED`, also
    /// with a Markdown escape or a category, or the `--replacement` text.
    fn has_placeholder(&self, text: &str) -> bool {
        text.contains("[REDACTED")
            || self
                .options
                .replacement
                .as_deref()
                .is_some_and(|replacement| !replacement.is_empty() && text.contains(replacement))
    }

    /// Scans metadata text (such as PDF `/Info`, XMP, or DOCX `docProps/*.xml`)
    /// for both general sensitive patterns and stripped metadata values.
    pub fn scan_metadata_text(
        &mut self,
        location: &str,
        text: &str,
        leaks: &mut Vec<RedactionLeak>,
    ) {
        self.scan_text(location, text, leaks);
        if self.scrubs_metadata() && !text.is_empty() {
            let mut meta_hits = Vec::new();
            self.removed_metadata.matches(text, &mut meta_hits);
            if meta_hits.iter().any(|&end| end != 0) {
                leaks.push(RedactionLeak {
                    location: location.to_owned(),
                    category: "METADATA".to_owned(),
                    detail: "Stripped metadata value survived in output metadata.".to_owned(),
                });
            }
        }
    }
}

fn is_placeholder(text: &str) -> bool {
    text == "[REDACTED]" || CATEGORIES.iter().any(|(_, typed)| text == *typed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use weavon_ast::Format;

    fn engine(input: &str, options: &RedactOptions) -> (String, RedactReport) {
        let mut doc = Pandoc {
            blocks: vec![Block::code_block(Attr::default(), input.into())],
            ..Pandoc::default()
        };
        let report = redact_document(&mut doc, &mut MediaBag::default(), options)
            .unwrap_or_else(|e| unreachable!("{e}"));
        let [Block::CodeBlock(block)] = doc.blocks.as_slice() else {
            unreachable!("expected a code block");
        };
        (block.1.to_string(), report)
    }

    fn typed() -> RedactOptions {
        RedactOptions {
            typed_placeholders: true,
            ..RedactOptions::default()
        }
    }

    #[test]
    fn people() {
        let cases = [
            ("first.last+tag@sub.example.com.", "[REDACTED:EMAIL]."),
            (
                "a..b@example.com and a@-example.com",
                "a..b@example.com and a@-example.com",
            ),
            (
                "(415) 555-2671 / +44 20 7946 0958 / 1-415-555-2671",
                "[REDACTED:PHONE] / [REDACTED:PHONE] / [REDACTED:PHONE]",
            ),
            (
                "2025-11-25 / SKU123-45-6789 / 0123456789",
                "2025-11-25 / SKU123-45-6789 / 0123456789",
            ),
            ("123-45-6789", "[REDACTED:SSN]"),
            (
                "666-45-6789 / 900-45-6789 / 100-00-5678 / 100-21-0000",
                "666-45-6789 / 900-45-6789 / 100-00-5678 / 100-21-0000",
            ),
        ];
        for (source, expected) in cases {
            assert_eq!(engine(source, &typed()).0, expected);
        }
    }

    #[test]
    fn checksums() {
        let cases = [
            ("GB82 WEST 1234 5698 7654 32", "[REDACTED:IBAN]"),
            ("DE89370400440532013000", "[REDACTED:IBAN]"),
            ("gb82 west 1234 5698 7654 32", "[REDACTED:IBAN]"),
            ("DE30AAAA00000000000000", "DE30AAAA00000000000000"),
            ("GB83 WEST 1234 5698 7654 32", "GB83 WEST 1234 5698 7654 32"),
            ("4111 1111 1111 1111", "[REDACTED:CARD]"),
            ("3782-822463-10005", "[REDACTED:CARD]"),
            ("4111 1111 1111 1112", "4111 1111 1111 1112"),
            ("0000000000000000", "0000000000000000"),
        ];
        for (source, expected) in cases {
            assert_eq!(engine(source, &typed()).0, expected);
        }
    }

    #[test]
    fn addresses() {
        let (result, report) = engine(
            "192.0.2.100. [2001:db8::8] ::ffff:192.0.2.1 300.1.2.3 1.2.3.4.5 2001:::1 x1.2.3.4 192.0.2.1:80",
            &typed(),
        );
        assert_eq!(
            result,
            "[REDACTED:IP]. [[REDACTED:IP]] [REDACTED:IP] 300.1.2.3 1.2.3.4.5 2001:::1 x1.2.3.4 [REDACTED:IP]:80"
        );
        assert_eq!(report.counts.get("IP"), Some(&4));
    }

    #[test]
    fn secrets_and_report() {
        let keys = [
            "sk-abcdefghij",
            "sk-proj-abcdefghij",
            "sk-ant-abcdefghij",
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "gho_abcdefghijklmnopqrstuvwxyz0123456789",
            "github_pat_abcdefghijklmnopqrstuvwxyz0123456789",
            "AKIAABCDEFGHIJKLMNOP",
            "xoxb-1234567890-abcd",
            "AIza01234567890123456789012345678901234",
            "Bearer abc.def_123",
            "-----BEGIN RSA PRIVATE KEY-----\naGVsbG8=\n-----END RSA PRIVATE KEY-----",
        ];
        let (result, report) = engine(&keys.join("; "), &typed());
        assert_eq!(result, vec!["[REDACTED:SECRET]"; keys.len()].join("; "));
        assert_eq!(report.counts.get("SECRET"), Some(&keys.len()));
        let report = format!("{report:?}");
        for key in keys {
            assert!(!report.contains(key));
        }
    }

    #[test]
    fn longest_terms_and_globs() {
        let options = RedactOptions {
            terms: ["aba", "ba", "abacus", "café", "aba"]
                .map(String::from)
                .to_vec(),
            patterns: vec![r"key-[a-z][0-9]\d\w?".into(), "foo*bar".into()],
            case_insensitive: true,
            profile: RedactProfile::Metadata,
            ..typed()
        };
        assert_eq!(
            engine("ABACUS Ababa CAFÉ key-a42_X foo z bar bar!", &options).0,
            "[REDACTED:TERM] [REDACTED:TERM][REDACTED:TERM] [REDACTED:TERM] [REDACTED:PATTERN] [REDACTED:PATTERN]!"
        );
        assert_eq!(
            engine(
                "aa",
                &RedactOptions {
                    terms: vec!["a".into(), "aa".into()],
                    ..options.clone()
                }
            )
            .0,
            "[REDACTED:TERM]"
        );
        let mut doc = Pandoc::default();
        let mut bag = MediaBag::default();
        let invalid = RedactOptions {
            patterns: vec!["[z-a]".into()],
            ..options
        };
        assert!(redact_document(&mut doc, &mut bag, &invalid).is_err());
        doc.blocks.push(Block::code_block(
            Attr::default(),
            "a".repeat(10_001).into(),
        ));
        let expensive = RedactOptions {
            patterns: vec!["?".repeat(10_001)],
            ..RedactOptions::default()
        };
        assert!(redact_document(&mut doc, &mut bag, &expensive).is_err());
    }

    #[test]
    fn metadata_and_collaboration() -> Result<()> {
        let span = |class: &str, text: &str| {
            Inline::span(
                Attr::new(
                    "",
                    vec![class.into()],
                    vec![("author".into(), "Alice".into())],
                ),
                vec![Inline::Str(text.into())],
            )
        };
        let mut doc = Pandoc {
            blocks: vec![
                Block::raw_block(Format("html".into()), "<!-- secret -->".into()),
                Block::Para(vec![
                    span("comment-start", "secret"),
                    span("insertion", "keep me"),
                    span("deletion", "secret"),
                    span("comment-end", ""),
                    Inline::Space,
                    Inline::Strong(vec![Inline::Str("Bearer".into())]),
                    Inline::Space,
                    Inline::Str("private.value".into()),
                ]),
            ],
            ..Pandoc::default()
        };
        doc.meta
            .0
            .insert("author".into(), MetaValue::MetaString("Alice".into()));
        doc.meta.0.insert(
            "raw-secret-key".into(),
            MetaValue::MetaString("secret".into()),
        );
        let report = redact_document(&mut doc, &mut MediaBag::default(), &typed())?;
        assert!(doc.meta.0.is_empty());
        assert_eq!(report.metadata_keys, vec!["author", "[custom]"]);
        assert_eq!(report.comments, 5);
        assert_eq!(
            crate::shared::stringify_blocks(&doc.blocks),
            "keep me [REDACTED:SECRET]"
        );
        Ok(())
    }

    #[test]
    fn unicode_delimiters_and_identifier_boundaries() {
        let cases = [
            ("SSN:\u{00a0}123-45-6789", "SSN:\u{00a0}[REDACTED:SSN]"),
            (
                "Card\u{00a0}4111 1111 1111 1111",
                "Card\u{00a0}[REDACTED:CARD]",
            ),
            ("“AKIAABCDEFGHIJKLMNOP”", "“[REDACTED:SECRET]”"),
            ("Tel：+44 20 7946 0958", "Tel：[REDACTED:PHONE]"),
            ("IP—192.168.1.10", "IP—[REDACTED:IP]"),
            (
                "IBAN\u{00a0}DE89370400440532013000",
                "IBAN\u{00a0}[REDACTED:IBAN]",
            ),
            (
                "「alice@example.com」–‘123-45-6789’",
                "「[REDACTED:EMAIL]」–‘[REDACTED:SSN]’",
            ),
            (
                "文AKIAABCDEFGHIJKLMNOP AKIAABCDEFGHIJKLMNOP文 é123-45-6789",
                "文AKIAABCDEFGHIJKLMNOP AKIAABCDEFGHIJKLMNOP文 é123-45-6789",
            ),
        ];
        for (source, expected) in cases {
            assert_eq!(engine(source, &typed()).0, expected);
        }
    }

    #[test]
    fn credentials_and_address_precision() {
        let suffix = "Abcdefghijklmnopqrstuvwxyz1234";
        for prefix in [
            "sk_live_", "rk_live_", "sk_test_", "pk_live_", "whsec_", "ghu_", "ghs_", "ghr_",
            "glpat-", "npm_", "xoxa-", "xoxp-", "xoxr-", "xoxe-",
        ] {
            assert_eq!(
                engine(&format!("{prefix}{suffix}"), &typed()).0,
                "[REDACTED:SECRET]"
            );
        }
        for source in [
            "ASIAABCDEFGHIJKLMNOP",
            "eyJxxxxxxxx.eyJyyyyyyyy.zzzzzzzz",
            "https://hooks.slack.com/services/T123/B456/fakeExample123",
            "api_key=fake",
            "apikey: fake",
            "password = 'fake word'",
            "password = ‘fake word’",
            "password = \"x",
            "passwd=fake",
            "secret=fake",
            "access_token=fake",
            "auth_token=fake",
            "\"client_secret\": \"fake\u{00a0}value\"",
            "aws_secret_access_key = fake",
            "-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: test\n\nYWJjZA==\n=abcd\n-----END PGP PRIVATE KEY BLOCK-----",
            "-----BEGIN ENCRYPTED PRIVATE KEY-----\naGVsbG8=",
            "-----BEGIN PGP PRIVATE KEY BLOCK-----\n\nYWJjZA==\n=abcd",
        ] {
            assert_eq!(engine(source, &typed()).0, "[REDACTED:SECRET]");
        }
        let valid = "main :: IO (); use a::b; Abc::Def std::fmt v1.2.3.4 v.1.2.3.4 VERSION 1.2.3.4 Release 1.2.3.4. The bearer of bad news.";
        assert_eq!(engine(valid, &typed()).0, valid);
        assert_eq!(
            engine("::1 and fe80::1", &typed()).0,
            "[REDACTED:IP] and [REDACTED:IP]"
        );
    }

    #[test]
    fn rewrites_attribute_ids_and_fragment_targets() -> Result<()> {
        let id = "alice@example.com";
        let mut doc = Pandoc {
            blocks: vec![
                Block::Para(vec![
                    Inline::link(
                        Attr::default(),
                        vec![Inline::Str("Jump".into())],
                        weavon_ast::Target::new("#alice%40example.com", ""),
                    ),
                    Inline::raw_inline(
                        Format("html".into()),
                        r##"<a href="#alice%40example.com">Raw</a>"##.into(),
                    ),
                ]),
                Block::header(
                    1,
                    Attr::new(id, vec![id.into()], vec![("data-owner".into(), id.into())]),
                    vec![Inline::Str("Heading".into())],
                ),
            ],
            ..Pandoc::default()
        };
        redact_document(&mut doc, &mut MediaBag::default(), &typed())?;
        let [Block::Para(line), Block::Header(head)] = doc.blocks.as_slice() else {
            unreachable!("expected a link and a heading");
        };
        let [Inline::Link(link), Inline::RawInline(raw)] = line.as_slice() else {
            unreachable!("expected two links");
        };
        assert_eq!(raw.1, r##"<a href="#redactedemail">Raw</a>"##);
        assert_eq!(head.1.id, "redactedemail");
        assert_eq!(link.2.url, "#redactedemail");
        assert_eq!(head.1.classes, vec![Text::from("[REDACTED:EMAIL]")]);
        assert_eq!(head.1.attributes[0].1, "[REDACTED:EMAIL]");
        Ok(())
    }

    #[test]
    fn narrow_profiles_scrub_metadata_values() -> Result<()> {
        let mut doc = Pandoc::default();
        for (key, value) in [
            ("title", "Report"),
            ("author", "alice@example.com"),
            ("password", "example"),
        ] {
            doc.meta
                .0
                .insert(key.into(), MetaValue::MetaString(value.into()));
        }
        let expected = doc.meta.0.keys().cloned().collect::<Vec<_>>();
        let report = redact_document(
            &mut doc,
            &mut MediaBag::default(),
            &RedactOptions {
                profile: RedactProfile::Secrets,
                ..typed()
            },
        )?;
        assert_eq!(doc.meta.0.keys().cloned().collect::<Vec<_>>(), expected);
        assert!(report.metadata_keys.is_empty());
        assert_eq!(
            crate::shared::stringify_meta(&doc.meta.0["password"]),
            "[REDACTED:SECRET]"
        );
        assert_eq!(
            crate::shared::stringify_meta(&doc.meta.0["author"]),
            "alice@example.com"
        );
        Ok(())
    }

    #[test]
    fn jpeg_metadata_and_trailing_bytes_are_removed_and_bad_images_are_omitted() -> Result<()> {
        let original = include_bytes!("../../weavon-pdf/tests/fixtures/rgb.jpg");
        let metadata = b"\xff\xe1\x00\x0fExif\0\0private\xff\xfe\x00\x06note\xff\xe2\x00\x06MPF\0\xff\xec\x00\x06appc\xff\xed\x00\x06IPTC\xff\xee\x00\x06appe";
        let jpeg = [
            &original[..2],
            metadata,
            &original[2..],
            b"\xff\xd8private thumbnail",
        ]
        .concat();
        let mut bag = MediaBag::default();
        let item = |contents| crate::MediaItem {
            mime_type: "image/jpeg".into(),
            contents,
        };
        bag.insert("test.jpg", item(jpeg));
        bag.insert(
            "broken.jpg",
            item([&original[..original.len() - 1], metadata].concat()),
        );
        bag.insert(
            "plain.jpg",
            crate::MediaItem {
                mime_type: "application/octet-stream".into(),
                contents: b"not a JPEG".to_vec(),
            },
        );
        let report = redact_document(&mut Pandoc::default(), &mut bag, &typed())?;
        assert_eq!(report.exif_images, 1);
        assert_eq!(report.skipped_images, 2);
        let clean = &bag
            .get("test.jpg")
            .ok_or_else(|| Error::App("Missing JPEG".into()))?
            .contents;
        assert_eq!(Some(clean.clone()), strip_jpeg(original));
        assert!(bag.get("broken.jpg").is_none());
        assert!(bag.get("plain.jpg").is_none());
        Ok(())
    }

    #[test]
    fn png_checks_chunk_lengths_and_crc_and_gif_keeps_image_data() {
        fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let body = [kind.as_slice(), data].concat();
            [
                &(data.len() as u32).to_be_bytes(),
                body.as_slice(),
                &png_crc(&body).to_be_bytes(),
            ]
            .concat()
        }
        assert_eq!(png_crc(b"IEND"), 0xae42_6082);
        let header = png_chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
        let image = png_chunk(b"IDAT", b"image data");
        let end = png_chunk(b"IEND", b"");
        let mut png = [PNG_SIGNATURE, header.as_slice()].concat();
        for kind in [b"tEXt", b"iTXt", b"zTXt", b"eXIf", b"tIME"] {
            png.extend(png_chunk(kind, b"private"));
        }
        png.extend(&image);
        png.extend(&end);
        let clean = [PNG_SIGNATURE, &header, &image, &end].concat();
        assert_eq!(strip_png(&png), Some(clean));
        assert!(strip_png(&png[..png.len() - 1]).is_none());
        png[PNG_SIGNATURE.len() + 8] ^= 1;
        assert!(strip_png(&png).is_none());

        let header = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff";
        let comment = b"\x21\xfe\x07private\x03abc\0";
        let image = b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\x3b";
        let gif = [header.as_slice(), comment, image].concat();
        assert_eq!(strip_gif(&gif), Some([header.as_slice(), image].concat()));
        assert!(strip_gif(&gif[..gif.len() - 1]).is_none());
    }

    #[test]
    fn fullwidth_colon_and_false_positive_guards() -> Result<()> {
        let mut doc = Pandoc {
            blocks: vec![Block::Para(vec![Inline::Str(
                "password\u{FF1A}s3cr3tVal! use std::a1::b2; foo::1 The bearer of-something Release: 1.2.3.4"
                    .into(),
            )])],
            ..Pandoc::default()
        };
        let options = RedactOptions {
            typed_placeholders: true,
            ..RedactOptions::default()
        };
        let _ = redact_document(&mut doc, &mut MediaBag::default(), &options)?;
        let text = match &doc.blocks[0] {
            Block::Para(inlines) => inlines
                .iter()
                .map(|i| match i {
                    Inline::Str(s) => s.as_str(),
                    _ => "",
                })
                .collect::<String>(),
            _ => String::new(),
        };
        assert!(!text.contains("s3cr3tVal!"), "{text}");
        assert!(text.contains("[REDACTED:SECRET]"), "{text}");
        assert!(text.contains("std::a1::b2"), "{text}");
        assert!(text.contains("foo::1"), "{text}");
        assert!(text.contains("The bearer of-something"), "{text}");
        assert!(text.contains("Release: 1.2.3.4"), "{text}");
        Ok(())
    }

    #[test]
    fn literal_term_preserves_whitespace_boundaries_in_verifier() -> Result<()> {
        let mut doc = Pandoc {
            blocks: vec![Block::code_block(
                Attr::default(),
                "alphabet and alpha end".into(),
            )],
            ..Pandoc::default()
        };
        let options = RedactOptions {
            terms: vec![" alpha ".into()],
            profile: RedactProfile::Metadata,
            ..RedactOptions::default()
        };
        let outcome = redact_document_with_tokens(&mut doc, &mut MediaBag::default(), &options)?;
        assert_eq!(outcome.redacted_tokens, vec![" alpha ".to_owned()]);
        let [Block::CodeBlock(block)] = doc.blocks.as_slice() else {
            unreachable!("expected a code block");
        };
        assert_eq!(block.1.as_str(), "alphabet and[REDACTED]end");
        let mut verifier = RedactionVerifier::new(
            &options,
            &outcome.redacted_tokens,
            &outcome.removed_metadata_values,
        )?;
        let mut leaks = Vec::new();
        verifier.scan_text("doc", block.1.as_str(), &mut leaks);
        assert!(
            leaks.is_empty(),
            "exact boundary term ' alpha ' must not falsely match 'alphabet': {leaks:?}"
        );
        Ok(())
    }

    #[test]
    fn verifier_fails_closed_when_pattern_budget_exceeded() -> Result<()> {
        let options = RedactOptions {
            patterns: vec!["?".repeat(10_001)],
            profile: RedactProfile::Metadata,
            ..RedactOptions::default()
        };
        let mut verifier = RedactionVerifier::new(&options, &[], &[])?;
        let mut leaks = Vec::new();
        verifier.scan_text("doc", &"a".repeat(10_001), &mut leaks);
        assert!(verifier.budget_exceeded());
        assert!(
            leaks.iter().any(|l| l.category == "VERIFIER_INCOMPLETE"),
            "expected VERIFIER_INCOMPLETE leak, got {leaks:?}"
        );
        Ok(())
    }

    #[test]
    fn percent_encoded_values_are_redacted_and_verified() -> Result<()> {
        let pii = RedactOptions {
            profile: RedactProfile::Pii,
            ..typed()
        };
        assert_eq!(
            engine("mailto:alice%40example.com", &pii).0,
            "mailto:[REDACTED:EMAIL]"
        );
        assert_eq!(
            engine("see bob%2540example.org now", &pii).0,
            "see [REDACTED:EMAIL] now"
        );
        assert_eq!(
            engine("100%25 sure, caf%C3%A9", &pii).0,
            "100%25 sure, caf%C3%A9"
        );
        assert_eq!(percent_decoded("a%+1b%4"), None);
        assert_eq!(
            percent_decoded("x%41%C3%A9"),
            Some(("xAé".to_owned(), vec![0, 1, 4, 7, 10]))
        );

        let mut doc = Pandoc {
            blocks: vec![Block::Para(vec![Inline::link(
                Attr::default(),
                vec![Inline::Str("alice@example.com".into())],
                weavon_ast::Target::new("https://example.org/?email=alice%40example.com", ""),
            )])],
            ..Pandoc::default()
        };
        let outcome = redact_document_with_tokens(&mut doc, &mut MediaBag::default(), &pii)?;
        let mut url = String::new();
        walk::walk_inlines_mut(&mut doc, |inline| {
            if let Inline::Link(link) = inline {
                url = link.2.url.to_string();
            }
        });
        assert!(!url.contains("alice"), "{url}");
        let mut verifier = RedactionVerifier::new(&pii, &outcome.redacted_tokens, &[])?;
        let mut leaks = Vec::new();
        verifier.scan_text("out", &url, &mut leaks);
        assert!(leaks.is_empty(), "{leaks:?}");
        verifier.scan_text(
            "out",
            "https://example.org/?email=alice%40example.com",
            &mut leaks,
        );
        assert!(
            leaks.iter().any(|leak| leak.category == "EMAIL"),
            "{leaks:?}"
        );
        Ok(())
    }

    #[test]
    fn uri_credentials_are_one_secret_before_the_email_rule() {
        for profile in [
            RedactProfile::Pii,
            RedactProfile::Secrets,
            RedactProfile::All,
        ] {
            let options = RedactOptions { profile, ..typed() };
            for (source, expected) in [
                (
                    "postgres://admin:SuperSecretPass123@db.internal:5432/prod",
                    "postgres://[REDACTED:SECRET]@db.internal:5432/prod",
                ),
                (
                    "(redis://:hunter2@cache:6379)",
                    "(redis://[REDACTED:SECRET]@cache:6379)",
                ),
            ] {
                assert_eq!(engine(source, &options).0, expected, "{profile:?}");
            }
            let user_only = "https://alice@example.org/x";
            assert!(
                !engine(user_only, &options).0.contains("SECRET"),
                "{profile:?}"
            );
        }
        let metadata = RedactOptions {
            profile: RedactProfile::Metadata,
            ..typed()
        };
        let source = "postgres://admin:pw@db/prod";
        assert_eq!(engine(source, &metadata).0, source);
    }

    #[test]
    fn verifier_accepts_assignments_whose_value_was_redacted() -> Result<()> {
        let mut verifier = RedactionVerifier::new(&RedactOptions::default(), &[], &[])?;
        for clean in [
            "Image URL secret: ![logo](https://corp.com/img?token=\\[REDACTED\\] \"secret title\").",
            "<p>Image URL secret: <img src=\"https://corp.com/img?token=[REDACTED]\" /></p>",
            "secret: [REDACTED:SECRET]",
            "password: https://x.org/?k=[REDACTED]",
        ] {
            let mut leaks = Vec::new();
            verifier.scan_text("out", clean, &mut leaks);
            assert!(leaks.is_empty(), "{clean}: {leaks:?}");
        }
        for leaked in [
            "secret: hunter2",
            "secret: ![x](u?t=[REDACTED]) ghp_1234567890abcdef1234567890abcdef1234",
            "secret: [REDACTED] alice@example.com",
        ] {
            let mut leaks = Vec::new();
            verifier.scan_text("out", leaked, &mut leaks);
            assert!(!leaks.is_empty(), "{leaked}");
        }
        Ok(())
    }
}
