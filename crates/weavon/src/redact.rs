//! Deterministic redaction of document content and image metadata.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{Ipv4Addr, Ipv6Addr};

use weavon_ast::SortCold as _;

use weavon_ast::walk::{self, VisitorMut};
use weavon_ast::{Attr, Block, Inline, MetaValue, Pandoc, Text};

use crate::shared::{
    IdentifierSet, auto_identifier, commonmark_auto_identifier, nfc, nfc_with_spans, str_from,
    str_range, str_to, stringify, stringify_blocks, text_from,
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
    let mut patterns = Vec::with_capacity(options.patterns.len());
    for s in &options.patterns {
        patterns.push(pattern(s)?);
    }
    let mut scrub = Scrubber {
        options,
        terms: Terms::new(&options.terms, options.case_insensitive),
        patterns,
        steps: 100_000_000,
        exceeded: false,
        renamed: HashMap::new(),
        removed_media: HashSet::new(),
        pii_slug_tokens: HashSet::new(),
        term_slug_tokens: HashSet::new(),
        saw_aws_secret_context: false,
        redacted_tokens: HashSet::new(),
        removed_metadata_values: HashSet::new(),
        counts: [0; CATEGORY_COUNT],
        report: RedactReport::default(),
    };
    for term in &options.terms {
        if !term.is_empty() {
            scrub.redacted_tokens.insert(term.clone());
        }
    }
    let mut ids = IdentifierSet::new();
    let mut anchors = HashMap::new();
    visit_anchors(doc, |attr, label, heading| {
        if ids.register(&attr.id) && (heading || matches_slug(&attr.id, label)) {
            anchors.insert(attr.id.clone(), stringify(label));
        }
    });
    if scrub.scrubs_secrets() {
        walk::walk_mut(doc, &mut PrivateKeyContinuations);
        scrub.saw_aws_secret_context = doc_has_aws_secret_context(doc);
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
    let mut counts = BTreeMap::new();
    for (name, count) in CATEGORY_NAMES.split(' ').zip(scrub.counts) {
        if count != 0 {
            counts.insert(name, count);
        }
    }
    scrub.report.counts = counts;
    let mut redacted_tokens: Vec<String> = scrub.redacted_tokens.into_iter().collect();
    redacted_tokens.sort_cold();
    let mut removed_metadata_values: Vec<String> =
        scrub.removed_metadata_values.into_iter().collect();
    removed_metadata_values.sort_cold();
    Ok(RedactOutcome {
        report: scrub.report,
        redacted_tokens,
        removed_metadata_values,
    })
}

struct Scrubber<'a> {
    options: &'a RedactOptions,
    terms: Terms,
    patterns: Vec<Vec<Atom>>,
    steps: usize,
    exceeded: bool,
    renamed: HashMap<Text, Text>,
    removed_media: HashSet<Text>,
    pii_slug_tokens: HashSet<String>,
    term_slug_tokens: HashSet<String>,
    saw_aws_secret_context: bool,
    redacted_tokens: HashSet<String>,
    removed_metadata_values: HashSet<String>,
    counts: [usize; CATEGORY_COUNT],
    report: RedactReport,
}

const METADATA: &str = "author creator date title keywords subject description email phone address contributor publisher lastmodifiedby created modified";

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

const CATEGORY_COUNT: usize = 9;
const CATEGORY_NAMES: &str = "EMAIL PHONE SSN IBAN CARD IP SECRET TERM PATTERN";

impl Category {
    fn name(self) -> &'static str {
        CATEGORY_NAMES
            .split(' ')
            .nth(self as usize)
            .unwrap_or("SECRET")
    }

    fn placeholder(self) -> &'static str {
        match self {
            Self::Email => "[REDACTED:EMAIL]",
            Self::Phone => "[REDACTED:PHONE]",
            Self::Ssn => "[REDACTED:SSN]",
            Self::Iban => "[REDACTED:IBAN]",
            Self::Card => "[REDACTED:CARD]",
            Self::Ip => "[REDACTED:IP]",
            Self::Secret => "[REDACTED:SECRET]",
            Self::Term => "[REDACTED:TERM]",
            Self::Pattern => "[REDACTED:PATTERN]",
        }
    }
}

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
        if let Some((normalized, starts, ends)) = normalize_obfuscated(text) {
            for (start, end, category) in self.plain_hits(&normalized) {
                if start < end
                    && let (Some(&orig_start), Some(&orig_end)) =
                        (starts.get(start), ends.get(end - 1))
                    && !skip(orig_start, orig_end)
                {
                    hits.push((orig_start, orig_end, category));
                }
            }
        }
        let mut decoded = text.to_owned();
        let mut origin: Vec<usize> = (0..=text.len()).collect();
        // Two rounds also decode a double-encoded value such as `%2540`.
        for _ in 0..2 {
            let Some((next, next_origin)) = percent_decoded(&decoded) else {
                break;
            };
            origin = next_origin
                .into_iter()
                .map(|at| origin.get(at).copied().unwrap_or(0))
                .collect();
            decoded = next;
            let mut found = self.plain_hits(&decoded);
            if let Some((normalized, starts, ends)) = normalize_obfuscated(&decoded) {
                for (start, end, category) in self.plain_hits(&normalized) {
                    if start < end
                        && let (Some(&orig_start), Some(&orig_end)) =
                            (starts.get(start), ends.get(end - 1))
                    {
                        found.push((orig_start, orig_end, category));
                    }
                }
            }
            hits.extend(
                found
                    .into_iter()
                    .map(|(start, end, category)| {
                        (
                            origin.get(start).copied().unwrap_or(0),
                            origin.get(end).copied().unwrap_or(0),
                            category,
                        )
                    })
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
        let text_has_aws_context = secrets && has_doc_aws_context(text);
        if text_has_aws_context {
            self.saw_aws_secret_context = true;
        }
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
                best = best_match(
                    best,
                    secret(tail, prefix, self.saw_aws_secret_context),
                    start,
                    Category::Secret,
                );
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
        if let Some(slot) = self.counts.get_mut(category as usize) {
            *slot += 1;
        }
        if let Some(replacement) = &self.options.replacement {
            replacement
        } else if self.options.typed_placeholders {
            category.placeholder()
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
            out.push_str(str_range(text, last, start));
            self.remember_slug(str_range(text, start, end), category);
            out.push_str(self.replacement(category));
            last = end;
        }
        out.push_str(str_from(text, last));
        *text = out.into();
    }

    fn remember_slug(&mut self, matched: &str, category: Category) {
        if matched.trim().len() >= 3 {
            self.redacted_tokens.insert(matched.to_owned());
        }
        if !matches!(category, Category::Term | Category::Pattern) || self.options.case_insensitive
        {
            let label = [Inline::Str(format!("x {matched}").into())];
            for slug in [
                auto_identifier(&label, Default::default()),
                commonmark_auto_identifier(&label, Default::default()),
            ] {
                if let Some(token) = slug.strip_prefix("x-").filter(|token| !token.is_empty()) {
                    self.pii_slug_tokens.insert(format!("-{token}-"));
                }
            }
        } else if matched.chars().any(char::is_whitespace) {
            let hyphenated = matched.split_whitespace().collect::<Vec<_>>().join("-");
            if !hyphenated.is_empty() {
                self.term_slug_tokens.insert(format!("-{hyphenated}-"));
            }
        }
    }

    fn anchors(
        &mut self,
        doc: &mut Pandoc,
        original: &HashMap<Text, Text>,
        ids: &mut IdentifierSet,
    ) {
        let pii_slugs = Terms::new(
            &std::mem::take(&mut self.pii_slug_tokens)
                .into_iter()
                .collect::<Vec<_>>(),
            true,
        );
        let term_slugs = Terms::new(
            &std::mem::take(&mut self.term_slug_tokens)
                .into_iter()
                .collect::<Vec<_>>(),
            false,
        );
        let has_sensitive_slug = |id: &str| {
            let wrapped = format!("-{id}-");
            let mut matches = Vec::new();
            pii_slugs.matches(&wrapped, &mut matches);
            if !matches.is_empty() {
                return true;
            }
            term_slugs.matches(&wrapped, &mut matches);
            !matches.is_empty()
        };
        let mut renamed = HashMap::new();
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
                attr.id = text_from("redacted");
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
                return Some(text_from("redacted"));
            }
            let mut id: Text = text_from(decoded.as_str());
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
            let known = METADATA.split(' ').find(|k| key.eq_ignore_ascii_case(k));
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
            *value = MetaValue::MetaString(text_from(self.replacement(Category::Secret)));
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
                image.mime_type = text_from(mime);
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
            attr.attributes.retain(|(key, _)| {
                !METADATA
                    .split(' ')
                    .any(|known| key.eq_ignore_ascii_case(known))
            });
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

    fn scan_inlines(&mut self, inlines: &mut Vec<Inline>) {
        let mut run = Vec::new();
        let mut cite_touched = Vec::new();
        let mut matched_texts = Vec::new();
        let mut did_redact = false;
        self.inline_runs(
            inlines,
            &mut run,
            None,
            &mut cite_touched,
            &mut matched_texts,
            &mut did_redact,
        );
        if self.inline_run(&mut run, &mut cite_touched, &mut matched_texts) {
            did_redact = true;
        }
        drop(run);
        if did_redact {
            let mut cite_cursor = 0;
            cleanup_after_inline_redaction(
                inlines,
                &cite_touched,
                &matched_texts,
                &mut cite_cursor,
            );
        }
    }

    fn inline_runs<'a>(
        &mut self,
        inlines: &'a mut [Inline],
        run: &mut Vec<(&'a mut Inline, Option<usize>)>,
        cite_idx: Option<usize>,
        cite_touched: &mut Vec<bool>,
        matched_texts: &mut Vec<String>,
        did_redact: &mut bool,
    ) {
        for node in inlines {
            match node {
                Inline::Emph(children)
                | Inline::Strong(children)
                | Inline::Underline(children)
                | Inline::SmallCaps(children)
                | Inline::Strikeout(children)
                | Inline::Subscript(children)
                | Inline::Superscript(children) => self.inline_runs(
                    children,
                    run,
                    cite_idx,
                    cite_touched,
                    matched_texts,
                    did_redact,
                ),
                Inline::Span(span) => self.inline_runs(
                    &mut span.1,
                    run,
                    cite_idx,
                    cite_touched,
                    matched_texts,
                    did_redact,
                ),
                Inline::Link(link) => self.inline_runs(
                    &mut link.1,
                    run,
                    cite_idx,
                    cite_touched,
                    matched_texts,
                    did_redact,
                ),
                Inline::Cite(cite) => {
                    let idx = cite_touched.len();
                    cite_touched.push(false);
                    self.inline_runs(
                        &mut cite.1,
                        run,
                        Some(idx),
                        cite_touched,
                        matched_texts,
                        did_redact,
                    );
                }
                node @ (Inline::Str(_) | Inline::Space | Inline::SoftBreak | Inline::LineBreak) => {
                    run.push((node, cite_idx))
                }
                node => {
                    if self.inline_run(run, cite_touched, matched_texts) {
                        *did_redact = true;
                    }
                    run.clear();
                    if let Inline::Quoted(_, children) = node {
                        self.scan_inlines(children);
                    }
                }
            }
        }
    }

    fn inline_run(
        &mut self,
        run: &mut [(&mut Inline, Option<usize>)],
        cite_touched: &mut [bool],
        matched_texts: &mut Vec<String>,
    ) -> bool {
        if let [(node, cite_idx)] = run
            && let Inline::Str(text) = node
        {
            let hits = self.hits(text);
            if hits.is_empty() {
                return false;
            }
            for &(start, end, _) in &hits {
                matched_texts.push(str_range(text, start, end).to_owned());
            }
            if let Some(idx) = *cite_idx
                && let Some(flag) = cite_touched.get_mut(idx)
            {
                *flag = true;
            }
            self.replace_hits(text, hits);
            return true;
        }
        let mut text = String::new();
        for (node, _) in run.iter() {
            match **node {
                Inline::Str(ref s) => text.push_str(s),
                Inline::Space | Inline::SoftBreak => text.push(' '),
                _ => text.push('\n'),
            }
        }
        let hits = self.hits(&text);
        if hits.is_empty() {
            return false;
        }
        for &(start, end, _) in &hits {
            matched_texts.push(str_range(&text, start, end).to_owned());
        }
        let mut hits = hits.into_iter().peekable();
        let mut offset = 0;
        let mut covered = 0;
        for (node, cite_idx) in run {
            let length = match node {
                Inline::Str(s) => s.len(),
                _ => 1,
            };
            let end = offset + length;
            if covered > offset || hits.peek().is_some_and(|hit| hit.0 < end) {
                if let Some(idx) = *cite_idx
                    && let Some(flag) = cite_touched.get_mut(idx)
                {
                    *flag = true;
                }
                let mut out = String::new();
                let mut cursor = covered.max(offset);
                while let Some((start, stop, category)) = hits.next_if(|hit| hit.0 < end) {
                    out.push_str(str_range(&text, cursor, start));
                    self.remember_slug(str_range(&text, start, stop), category);
                    out.push_str(self.replacement(category));
                    cursor = stop;
                }
                if cursor < end {
                    out.push_str(str_range(&text, cursor, end));
                }
                covered = cursor;
                **node = Inline::Str(out.into());
            }
            offset = end;
        }
        true
    }
}

fn cleanup_after_inline_redaction(
    inlines: &mut Vec<Inline>,
    cite_touched: &[bool],
    matched_texts: &[String],
    cite_cursor: &mut usize,
) {
    let mut out = Vec::with_capacity(inlines.len());
    for mut node in std::mem::take(inlines) {
        match &mut node {
            Inline::Emph(children)
            | Inline::Strong(children)
            | Inline::Underline(children)
            | Inline::SmallCaps(children)
            | Inline::Strikeout(children)
            | Inline::Subscript(children)
            | Inline::Superscript(children) => {
                cleanup_after_inline_redaction(children, cite_touched, matched_texts, cite_cursor);
                if !children.is_empty() {
                    out.push(node);
                }
            }
            Inline::Span(span) => {
                cleanup_after_inline_redaction(
                    &mut span.1,
                    cite_touched,
                    matched_texts,
                    cite_cursor,
                );
                out.push(node);
            }
            Inline::Link(link) => {
                cleanup_after_inline_redaction(
                    &mut link.1,
                    cite_touched,
                    matched_texts,
                    cite_cursor,
                );
                out.push(node);
            }
            Inline::Cite(cite) => {
                let idx = *cite_cursor;
                *cite_cursor += 1;
                cleanup_after_inline_redaction(
                    &mut cite.1,
                    cite_touched,
                    matched_texts,
                    cite_cursor,
                );
                let touched = cite_touched.get(idx).copied().unwrap_or(false);
                if touched {
                    let rendered_empty = cite.1.is_empty();
                    cite.0.retain(|c| {
                        !rendered_empty
                            && !c.id.is_empty()
                            && !matched_texts.iter().any(|m| m.contains(c.id.as_str()))
                    });
                    if cite.0.is_empty() {
                        out.extend(std::mem::take(&mut cite.1));
                        continue;
                    }
                }
                out.push(node);
            }
            Inline::Str(s) if s.is_empty() => {}
            _ => out.push(node),
        }
    }
    *inlines = out;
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
        if let Some(id) = replace(str_range(text, start + 1, end)) {
            clean.push_str(str_range(text, last, start + 1));
            clean.push_str(&id);
            last = end;
        }
    }
    if last != 0 {
        clean.push_str(str_from(text, last));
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
    "comment-start comment-end comment insertion deletion paragraph-insertion paragraph-deletion"
        .split(' ')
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
        while let Some(&b) = bytes.get(at) {
            let escaped = (b == b'%')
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
                    out.push(b);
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

/// Maps fullwidth ASCII (`U+FF01..=U+FF5E`) to ASCII (`!`..=`~`) and strips
/// zero-width obfuscation characters (`U+200B`, `U+200C`, `U+200D`, `U+FEFF`).
/// Returns `None` when `text` contains none of those characters. The second
/// and third vectors give, for each byte of the normalized string, the
/// inclusive start and exclusive end byte offsets in `text`.
fn normalize_obfuscated(text: &str) -> Option<(String, Vec<usize>, Vec<usize>)> {
    let needs_norm = text.chars().any(|ch| {
        matches!(
            ch,
            '\u{FF01}'..='\u{FF5E}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}'
        )
    });
    if !needs_norm {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut starts = Vec::with_capacity(text.len());
    let mut ends = Vec::with_capacity(text.len());
    for (idx, ch) in text.char_indices() {
        let end = idx + ch.len_utf8();
        match ch {
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' => {}
            '\u{FF01}'..='\u{FF5E}' => {
                if let Some(ascii) = char::from_u32(u32::from(ch) - 0xFEE0) {
                    out.push(ascii);
                    starts.push(idx);
                    ends.push(end);
                }
            }
            other => {
                let before = out.len();
                out.push(other);
                for _ in before..out.len() {
                    starts.push(idx);
                    ends.push(end);
                }
            }
        }
    }
    Some((out, starts, ends))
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
        if let Some(slot) = longest.get_mut(start)
            && end > *slot >> 1
        {
            *slot = (end << 1) | usize::from(is_pattern);
        }
    }
}

fn is_latin_letter(ch: char) -> bool {
    matches!(
        ch,
        '\u{00C0}'..='\u{02AF}'
            | '\u{1D00}'..='\u{1DBF}'
            | '\u{1E00}'..='\u{1EFF}'
            | '\u{2C60}'..='\u{2C7F}'
            | '\u{A720}'..='\u{A7FF}'
            | '\u{AB30}'..='\u{AB6F}'
            | '\u{FF21}'..='\u{FF3A}'
            | '\u{FF41}'..='\u{FF5A}'
            | '\u{10780}'..='\u{107BF}'
            | '\u{1DF00}'..='\u{1DFFF}'
    )
}

fn word(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || ch == '_'
        || ch.is_numeric()
        || (is_latin_letter(ch) && ch.is_alphabetic())
}

fn word_end(s: &str, end: usize) -> bool {
    !str_from(s, end).starts_with(word)
}

fn email_local(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b".!$%'*+^_`{|}~-".contains(&b)
}

fn email(text: &str) -> usize {
    let s = text.as_bytes();
    let local = s.iter().take(65).take_while(|&&b| email_local(b)).count();
    let Some(local_bytes) = s.get(..local) else {
        return 0;
    };
    if local == 0
        || local > 64
        || s.get(local) != Some(&b'@')
        || local_bytes.first() == Some(&b'.')
        || local_bytes.last() == Some(&b'.')
        || local_bytes.windows(2).any(|w| w == b"..")
    {
        return 0;
    }
    let domain = s.get(local + 1..).unwrap_or(&[]);
    let count = domain
        .iter()
        .take(255)
        .take_while(|b| b.is_ascii_alphanumeric() || **b == b'-' || **b == b'.')
        .count();
    let end = count - usize::from(count > 0 && domain.get(count.wrapping_sub(1)) == Some(&b'.'));
    if end > 253 || !word_end(text, local + 1 + count) {
        return 0;
    }
    let mut labels = domain.get(..end).unwrap_or(&[]).split(|b| *b == b'.');
    let valid_label = |label: &[u8]| {
        (1..=63).contains(&label.len())
            && label.first() != Some(&b'-')
            && label.last() != Some(&b'-')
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
    let Some(&first) = s.as_bytes().first() else {
        return best;
    };
    if first.is_ascii_alphabetic() {
        best = best_match(best, iban(s), start, Category::Iban);
    }
    if (first.is_ascii_hexdigit() || first == b':') && prev != '.' {
        best = best_match(best, ip(s, prefix, prev), start, Category::Ip);
    }
    let prev_before = prefix
        .strip_suffix(prev)
        .and_then(|rest| rest.chars().next_back());
    let numeric_sep = matches!(prev, '-' | '.') && prev_before.is_some_and(|c| c.is_ascii_digit());
    if (first.is_ascii_digit() || matches!(first, b'+' | b'(')) && !numeric_sep && prev != '+' {
        let phone_len = phone(s);
        let dotted_version =
            phone_len > 0 && is_dotted_numeric(str_to(s, phone_len)) && is_version_context(prefix);
        if !dotted_version {
            best = best_match(best, phone_len, start, Category::Phone);
        }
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
    if [*a, *b, *c, *d, *e, *f, *g, *h, *i]
        .iter()
        .all(u8::is_ascii_digit)
        && *a != b'9'
        && !matches!([*a, *b, *c], [b'0', b'0', b'0'] | [b'6', b'6', b'6'])
        && [*d, *e] != *b"00"
        && [*f, *g, *h, *i] != *b"0000"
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
    let end = n - usize::from(n > 0 && bytes.get(n.wrapping_sub(1)) == Some(&b'.'));
    if end == 0 || end > 45 || !word_end(s, n) {
        return 0;
    }
    let candidate = str_to(s, end);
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
    if is_version_context(prefix) {
        return 0;
    }
    host.len()
}

fn is_version_context(prefix: &str) -> bool {
    let previous_word = prefix
        .trim_end_matches(|ch: char| {
            ch.is_whitespace() || matches!(ch, ':' | '\u{FF1A}' | '=' | '-' | '#' | '(' | '[' | '.')
        })
        .rsplit(|ch| !word(ch))
        .next()
        .unwrap_or_default();
    "v version release"
        .split(' ')
        .any(|name| previous_word.eq_ignore_ascii_case(name))
}

fn is_dotted_numeric(text: &str) -> bool {
    text.contains('.') && text.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

fn phone(text: &str) -> usize {
    let s = text.as_bytes();
    let mut pos = usize::from(s.first() == Some(&b'+'));
    let international = pos == 1;
    let mut digits = [0u8; 15];
    let mut count = 0;
    let mut grouped = false;
    let mut paren = false;
    let mut groups = [0usize; 8];
    let mut group = 0;
    let mut best = 0;
    while pos < 32
        && let Some(&b) = s.get(pos)
    {
        if b.is_ascii_digit() {
            let Some(dslot) = digits.get_mut(count) else {
                break;
            };
            *dslot = b;
            count += 1;
            if let Some(g) = groups.get_mut(group) {
                *g += 1;
            }
        } else if b == b'(' && !paren && (pos <= 1 || s.get(pos.wrapping_sub(1)) == Some(&b' ')) {
            paren = true;
        } else if b == b')' && paren && pos > 0 && s.get(pos - 1).is_some_and(u8::is_ascii_digit) {
            paren = false;
        } else if !matches!(b, b' ' | b'-' | b'.')
            || !s
                .get(pos + 1)
                .is_some_and(|b| b.is_ascii_digit() || *b == b'(')
        {
            break;
        }
        if !b.is_ascii_digit() && groups.get(group).copied().unwrap_or(0) != 0 {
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
                .is_some_and(|pair| matches!(pair, [b'-' | b'.', d] if d.is_ascii_digit()))
        {
            continue;
        }
        let nanp = match (count, groups.get(..=group).unwrap_or(&[])) {
            (10, [3, 3, 4]) => digits[0] >= b'2' && (digits[3] >= b'2' || &digits[..3] == b"555"),
            (11, [1, 3, 3, 4]) => {
                digits[0] == b'1'
                    && digits[1] >= b'2'
                    && (digits[4] >= b'2' || &digits[1..4] == b"555")
            }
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
    if !s.first().is_some_and(u8::is_ascii_digit) {
        return 0;
    }
    let mut digits = [0u8; 19];
    let (mut count, mut pos, mut best) = (0, 0, 0);
    while let Some(&b) = s.get(pos) {
        if b.is_ascii_digit() {
            let Some(dslot) = digits.get_mut(count) else {
                break;
            };
            *dslot = b - b'0';
            count += 1;
            let cur = digits.get(..count).unwrap_or(&[]);
            if count >= 13
                && word_end(text, pos + 1)
                && !s
                    .get(pos + 1..pos + 3)
                    .is_some_and(|p| matches!(p, [b'-', d] if d.is_ascii_digit()))
                && card_prefix(cur)
            {
                let sum: u32 = cur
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
    let [a, b, c, d, ..] = s else {
        return false;
    };
    let head =
        (u16::from(*a) * 1000) + (u16::from(*b) * 100) + (u16::from(*c) * 10) + u16::from(*d);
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
    let [c0, c1, d0, d1, ..] = text.as_bytes() else {
        return 0;
    };
    if !d0.is_ascii_digit() || !d1.is_ascii_digit() {
        return 0;
    }
    let s = text.as_bytes();
    let country = [c0.to_ascii_uppercase(), c1.to_ascii_uppercase()];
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
    let check = (d0 - b'0') * 10 + d1 - b'0';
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
    for b in [*c0, *c1, *d0, *d1] {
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

const SECRET_PREFIXES: &str = "sk-proj-:8 sk-ant-:8 sk-:8 sk_live_:8 rk_live_:8 sk_test_:8 \
rk_test_:8 pk_live_:8 pk_test_:8 whsec_:8 ghp_:20 gho_:20 ghu_:20 ghs_:20 ghr_:20 \
github_pat_:20 glpat-:8 npm_:8 AKIA:=16 ASIA:=16 AIza:=35 xoxb-:8 xoxa-:8 xoxp-:8 xoxr-:8 \
xoxe-:8 xoxs-:8";

fn secret(s: &str, prefix: &str, doc_aws_context: bool) -> usize {
    if let Some((label, body)) = pem_start(s) {
        let header = s.len() - body.len();
        let next = body
            .match_indices("BEGIN ")
            .find_map(|(start, _)| {
                ARMOR_FENCES.split(' ').find_map(|fence| {
                    str_to(body, start)
                        .ends_with(fence)
                        .then(|| start - fence.len())
                })
            })
            .unwrap_or(body.len());
        let block = str_to(body, next);
        return header + pem_end(block, label).unwrap_or(block.len());
    }
    if let Some((head, token)) = s.split_at_checked(6)
        && head.eq_ignore_ascii_case("Bearer")
        && token.starts_with(char::is_whitespace)
    {
        let exact_case = head == "Bearer";
        let token = token.trim_start_matches(char::is_whitespace);
        let length = token
            .bytes()
            .take_while(|&b| token_byte(b) || b"./+~=".contains(&b))
            .count();
        let bytes = str_to(token, length).trim_end_matches('.').as_bytes();
        let min_len = if exact_case { 11 } else { 16 };
        let has_token_signal = bytes
            .iter()
            .any(|&b| b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'+' | b'/' | b'='));
        if bytes.len() >= min_len
            && bytes.first() != Some(&b'=')
            && has_token_signal
            && word_end(token, length)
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
        let mut segments = str_to(rest, length).split('/');
        if (0..3).all(|_| segments.next().is_some_and(|part| !part.is_empty()))
            && word_end(rest, length)
        {
            return s.len() - rest.len() + length;
        }
    }
    for spec in SECRET_PREFIXES.split(' ') {
        let Some((prefix, len_spec)) = spec.split_once(':') else {
            continue;
        };
        if let Some(rest) = s.strip_prefix(prefix) {
            let (exact, len_str) = match len_spec.strip_prefix('=') {
                Some(n) => (true, n),
                None => (false, len_spec),
            };
            let len: usize = len_str.parse().unwrap_or(0);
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
    assignment(s)
        .or_else(|| aws_secret_access_key(s, prefix, doc_aws_context))
        .unwrap_or(0)
}

fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    let bytes = haystack.as_bytes();
    if needle.is_empty() || bytes.len() < needle.len() {
        return false;
    }
    bytes
        .windows(needle.len())
        .any(|win| win.eq_ignore_ascii_case(needle))
}

fn has_doc_aws_context(text: &str) -> bool {
    const CI_MARKERS: &[&[u8]] = &[
        b"aws",
        b"secret_access_key",
        b"secret access key",
        b"secret_key",
        b"secret key",
    ];
    CI_MARKERS.iter().any(|m| contains_ascii_ci(text, m))
        || text.contains("AKIA")
        || text.contains("ASIA")
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

fn has_local_aws_context(prefix: &str, suffix: &str) -> bool {
    const CI_MARKERS: &[&[u8]] = &[b"aws", b"secret"];
    let pre_start = ceil_char_boundary(prefix, prefix.len().saturating_sub(200));
    let pre_win = str_from(prefix, pre_start);
    let suf_end = floor_char_boundary(suffix, 120);
    let suf_win = str_to(suffix, suf_end);
    CI_MARKERS
        .iter()
        .any(|m| contains_ascii_ci(pre_win, m) || contains_ascii_ci(suf_win, m))
        || pre_win.contains("AKIA")
        || pre_win.contains("ASIA")
        || suf_win.contains("AKIA")
        || suf_win.contains("ASIA")
}

fn doc_has_aws_secret_context(doc: &Pandoc) -> bool {
    struct AwsContextScanner(bool);
    impl AwsContextScanner {
        fn check(&mut self, text: &str) {
            if !self.0 && has_doc_aws_context(text) {
                self.0 = true;
            }
        }
    }
    impl walk::Visitor for AwsContextScanner {
        fn inline(&mut self, inline: &Inline) {
            if self.0 {
                return;
            }
            match inline {
                Inline::Str(s) => self.check(s),
                Inline::Code(b) => self.check(&b.1),
                Inline::RawInline(b) => self.check(&b.1),
                _ => {}
            }
        }

        fn block(&mut self, block: &Block) {
            if self.0 {
                return;
            }
            match block {
                Block::CodeBlock(b) => self.check(&b.1),
                Block::RawBlock(b) => self.check(&b.1),
                _ => {}
            }
        }
    }
    let mut scanner = AwsContextScanner(false);
    for (k, v) in &doc.meta.0 {
        scanner.check(k);
        if !scanner.0 {
            scanner.check(&crate::shared::stringify_meta(v));
        }
    }
    if !scanner.0 {
        walk::query(doc, &mut scanner);
    }
    scanner.0
}

fn aws_secret_access_key(s: &str, prefix: &str, doc_aws_context: bool) -> Option<usize> {
    if prefix.ends_with("base64,") {
        return None;
    }
    if prefix
        .as_bytes()
        .last()
        .is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+'))
    {
        return None;
    }
    let bytes = s.as_bytes();
    let len = bytes
        .iter()
        .take(41)
        .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+' | b'='))
        .count();
    if len != 40 || !bytes.first().is_some_and(u8::is_ascii_alphanumeric) {
        return None;
    }
    if !word_end(s, 40)
        || bytes
            .get(40)
            .is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+' | b'='))
    {
        return None;
    }
    let cand = bytes.get(..40)?;
    let has_upper = cand.iter().any(u8::is_ascii_uppercase);
    let has_lower = cand.iter().any(u8::is_ascii_lowercase);
    let has_digit_or_sym = cand
        .iter()
        .any(|&b| b.is_ascii_digit() || matches!(b, b'/' | b'+'));
    if !(has_upper && has_lower && has_digit_or_sym) {
        return None;
    }
    if doc_aws_context || has_local_aws_context(prefix, str_from(s, 40)) {
        Some(40)
    } else {
        None
    }
}

fn jwt(s: &str) -> Option<usize> {
    let token_len = |token: &str| token.bytes().take_while(|&b| token_byte(b)).count();
    let (header, rest) = s.split_at_checked(token_len(s))?;
    let rest = rest.strip_prefix(".eyJ")?;
    let (payload, signature) = rest.split_at_checked(token_len(rest))?;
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
        + str_from(s, key_start)
            .bytes()
            .take_while(|b| b.is_ascii_alphabetic() || *b == b'_')
            .count();
    if !credential_key(str_range(s, key_start, key_end)) {
        return None;
    }
    let mut rest = str_from(s, key_end);
    if let Some((_, close)) = quote {
        rest = rest.strip_prefix(close)?;
    }
    rest = rest
        .trim_start_matches(|ch: char| ch.is_whitespace() && !matches!(ch, '\r' | '\n'))
        .strip_prefix(['=', ':', '\u{FF1A}'])?
        .trim_start_matches(|ch: char| ch.is_whitespace() && !matches!(ch, '\r' | '\n'));
    let end = if let Some((open, close)) = rest.chars().next().and_then(quote_pair) {
        let value = str_from(rest, open.len_utf8());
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
    "api_key apikey password passwd secret secret_key secret_access_key access_token auth_token client_secret aws_secret_access_key aws_secret_key"
        .split(' ')
        .any(|name| key.eq_ignore_ascii_case(name))
}

const ARMOR_FENCES: &str = "----- —– –—";

fn pem_start(s: &str) -> Option<(&str, &str)> {
    let rest = ARMOR_FENCES
        .split(' ')
        .find_map(|fence| s.strip_prefix(fence))?
        .strip_prefix("BEGIN ")?;
    let prefix = str_to(rest, floor_char_boundary(rest, 78));
    let (label_length, fence_length) = ARMOR_FENCES
        .split(' ')
        .filter_map(|fence| prefix.find(fence).map(|start| (start, fence.len())))
        .min()?;
    let label = str_to(rest, label_length);
    if label_length > 72
        || !label.contains("PRIVATE KEY")
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" -_.".contains(&b))
    {
        return None;
    }
    let body = str_from(rest, label_length + fence_length);
    Some((label, body))
}

fn pem_end(body: &str, label: &str) -> Option<usize> {
    body.match_indices("END ")
        .filter(|&(start, _)| {
            ARMOR_FENCES.split(' ').any(|fence| {
                body.get(..start)
                    .is_some_and(|prefix| prefix.ends_with(fence))
            })
        })
        .find_map(|(start, _)| {
            let tail = body.get(start + 4..)?.strip_prefix(label)?;
            let rest = ARMOR_FENCES
                .split(' ')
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
                    let trailing = str_from(&text, end).trim_start();
                    if !trailing.is_empty() {
                        *block = Block::Para(vec![Inline::Str(text_from(trailing))]);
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
                if let Some((label, body)) = pem_start(str_from(&text, start))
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
            let normalized = nfc(term);
            let folded;
            let term = if insensitive {
                folded = normalized.chars().map(lowercase).collect::<String>();
                &folded
            } else {
                normalized.as_ref()
            };
            let mut node = 0;
            for byte in term.bytes().rev() {
                let search = trie
                    .nodes
                    .get(node)
                    .map(|n| n.edges.binary_search_by_key(&byte, |&(b, _)| b));
                node = match search {
                    Some(Ok(i)) => trie
                        .nodes
                        .get(node)
                        .and_then(|n| n.edges.get(i))
                        .map_or(0, |e| e.1),
                    Some(Err(i)) => {
                        let next = trie.nodes.len();
                        trie.nodes.push(State::default());
                        if let Some(st) = trie.nodes.get_mut(node) {
                            st.edges.insert(i, (byte, next));
                        }
                        next
                    }
                    None => 0,
                };
            }
            let len = term.len();
            if let Some(st) = trie.nodes.get_mut(node) {
                st.longest = len;
            }
        }
        let mut queue = trie
            .nodes
            .first()
            .map(|n| n.edges.iter().map(|&(_, id)| id).collect::<VecDeque<_>>())
            .unwrap_or_default();
        while let Some(node) = queue.pop_front() {
            let (failure, edge_count) = trie
                .nodes
                .get(node)
                .map_or((0, 0), |n| (n.failure, n.edges.len()));
            for index in 0..edge_count {
                let Some(&(ch, next)) = trie.nodes.get(node).and_then(|n| n.edges.get(index))
                else {
                    continue;
                };
                let fail = trie.advance(failure, ch);
                let fail_longest = trie.nodes.get(fail).map_or(0, |n| n.longest);
                if let Some(st) = trie.nodes.get_mut(next) {
                    st.failure = fail;
                    st.longest = st.longest.max(fail_longest);
                }
                queue.push_back(next);
            }
        }
        trie
    }

    fn edge(&self, node: usize, ch: u8) -> Option<usize> {
        let edges = &self.nodes.get(node)?.edges;
        let i = edges.binary_search_by_key(&ch, |&(ch, _)| ch).ok()?;
        edges.get(i).map(|e| e.1)
    }

    fn advance(&self, mut node: usize, ch: u8) -> usize {
        loop {
            if let Some(next) = self.edge(node, ch) {
                return next;
            }
            if node == 0 {
                return 0;
            }
            node = self.nodes.get(node).map_or(0, |n| n.failure);
        }
    }

    fn matches(&self, text: &str, longest: &mut Vec<usize>) {
        if self.nodes.len() == 1 {
            return;
        }
        if let Some((normalized, spans)) = nfc_with_spans(text) {
            let mut nfc_longest = Vec::new();
            self.matches_normalized(&normalized, &mut nfc_longest);
            for (nfc_start, &slot) in nfc_longest.iter().enumerate() {
                let nfc_end = slot >> 1;
                if nfc_end > nfc_start {
                    let orig_start = spans.source_start(nfc_start);
                    let orig_end = spans.source_end(nfc_end);
                    record(longest, text.len(), orig_start, orig_end, false);
                }
            }
            return;
        }
        self.matches_normalized(text, longest);
    }

    fn matches_normalized(&self, text: &str, longest: &mut Vec<usize>) {
        let mut state = 0;
        if !self.insensitive {
            for (start, byte) in text.bytes().enumerate().rev() {
                state = self.advance(state, byte);
                let len = self.nodes.get(state).map_or(0, |n| n.longest);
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
            let len = self.nodes.get(state).map_or(0, |n| n.longest);
            if len != 0
                && let Some(&end) = ends.get(ends.len().wrapping_sub(len))
            {
                record(longest, text.len(), start, end, false);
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
        let Some(last_slot) = ends.last_mut() else {
            continue;
        };
        let mut after = *last_slot;
        if !matches!(atom, Atom::Star) {
            *last_slot = 0;
        }
        let mut current = *last_slot;
        for (start, ch) in text.char_indices().rev() {
            let Some(slot) = ends.get_mut(start) else {
                continue;
            };
            let skip = *slot;
            let matches = match atom {
                Atom::Star => {
                    current = current.max(skip);
                    *slot = current;
                    continue;
                }
                Atom::Any => true,
                Atom::Digit => ch.is_ascii_digit(),
                Atom::Word => ch.is_ascii_alphanumeric() || ch == '_',
                Atom::Literal(want) => ch == *want,
                Atom::Class(ranges) => ranges.iter().any(|&(low, high)| (low..=high).contains(&ch)),
            };
            *slot = if matches { after } else { 0 };
            after = skip;
        }
    }
    for (start, _) in text.char_indices() {
        record(
            longest,
            text.len(),
            start,
            ends.get(start).copied().unwrap_or(0).saturating_sub(1),
            true,
        );
    }
}

type ImageScrubber = fn(&[u8]) -> Option<Vec<u8>>;

// Check marker framing up to the end of the primary JPEG image.
// When `leaks` is `Some`, collects surviving metadata segment descriptions;
// when `None`, validates framing and returns the stripped JPEG bytes.
#[inline(never)]
fn scan_jpeg(bytes: &[u8], mut leaks: Option<&mut Vec<String>>) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"\xff\xd8") {
        return None;
    }
    let strict = leaks.is_none();
    let mut pos = 2;
    let mut scanned = false;
    let mut frame_components = 0;
    let mut entropy = false;
    let mut removed = Vec::new();
    while pos < bytes.len() {
        if entropy {
            pos += bytes.get(pos..)?.iter().position(|&b| b == 0xff)?;
        }
        let start = pos;
        if bytes.get(pos) != Some(&0xff) {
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
            if !strict || !scanned {
                return None;
            }
            let mut clean = Vec::new();
            let mut previous = 0;
            for (start, end) in removed {
                clean.extend_from_slice(bytes.get(previous..start)?);
                previous = end;
            }
            clean.extend_from_slice(bytes.get(previous..pos)?);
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
        if strict {
            if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                frame_components = usize::from(*segment.get(7)?);
                if frame_components == 0 || size != 8 + 3 * frame_components {
                    return None;
                }
            }
            entropy = marker == 0xda;
            if entropy {
                let components = usize::from(*segment.get(2)?);
                if !(1..=frame_components.min(4)).contains(&components)
                    || size != 6 + 2 * components
                {
                    return None;
                }
                scanned = true;
            }
        } else {
            entropy = marker == 0xda;
        }
        pos += size;
        let payload = segment.get(2..).unwrap_or(&[]);
        let is_meta = matches!(marker, 0xe1 | 0xe3..=0xef | 0xfe)
            || (marker == 0xe2 && !payload.starts_with(b"ICC_PROFILE\0"));
        if is_meta {
            if let Some(out) = leaks.as_deref_mut() {
                if marker == 0xe1 {
                    let kind = if payload.starts_with(b"Exif\0") {
                        "JPEG APP1 EXIF segment"
                    } else if payload.starts_with(b"http://ns.adobe.com/xap/") {
                        "JPEG APP1 XMP segment"
                    } else {
                        "JPEG APP1 metadata segment"
                    };
                    out.push(kind.to_owned());
                } else if marker == 0xfe {
                    out.push("JPEG COM comment segment".to_owned());
                } else {
                    out.push(format!("JPEG APP{} metadata segment", marker - 0xe0));
                }
            } else {
                removed.push((start, pos));
            }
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
        if crc != png_crc(remaining.get(4..end)?) || !kind.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        if first != (kind == b"IHDR") || (first && size != 13) {
            return None;
        }
        first = false;
        has_image |= kind == b"IDAT";
        let (chunk, rest) = remaining.split_at_checked(end + 4)?;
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
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
        }
    }
    !crc
}

#[inline(never)]
fn scan_gif(bytes: &[u8], mut leaks: Option<&mut Vec<String>>) -> Option<Vec<u8>> {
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
    let mut clean = if leaks.is_none() {
        bytes.get(..pos)?.to_vec()
    } else {
        Vec::new()
    };
    while let Some(&kind) = bytes.get(pos) {
        let start = pos;
        let comment = match kind {
            0x3b => {
                if leaks.is_none() {
                    clean.push(kind);
                    return Some(clean);
                }
                return None;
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
        if comment && let Some(out) = leaks.as_deref_mut() {
            out.push("GIF comment extension".to_owned());
        }
        loop {
            let size = usize::from(*bytes.get(pos)?);
            pos += 1 + size;
            if size == 0 {
                break;
            }
        }
        if !comment && leaks.is_none() {
            clean.extend_from_slice(bytes.get(start..pos)?);
        }
    }
    None
}

fn strip_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    scan_jpeg(bytes, None)
}

fn strip_gif(bytes: &[u8]) -> Option<Vec<u8>> {
    scan_gif(bytes, None)
}

/// Strips EXIF/XMP/comment metadata chunks from JPEG, PNG, or GIF bytes.
///
/// Returns `Some(clean_bytes)` when the input is a valid JPEG, PNG, or GIF
/// (even if no metadata chunks were present), or `None` for unrecognized or
/// malformed image bytes.
pub fn scrub_image_metadata(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"\xff\xd8") {
        scan_jpeg(bytes, None)
    } else if bytes.starts_with(PNG_SIGNATURE) {
        strip_png(bytes)
    } else if bytes.starts_with(b"GIF") {
        scan_gif(bytes, None)
    } else {
        None
    }
}

/// Inspects raw JPEG, PNG, or GIF bytes and returns descriptions of any
/// surviving metadata segments/chunks (EXIF, XMP, APP3-APP15, COM, PNG
/// `tEXt`/`iTXt`/`zTXt`/`eXIf`/`tIME`, GIF comments).
pub fn image_metadata_leaks(bytes: &[u8]) -> Vec<String> {
    let mut leaks = Vec::new();
    if bytes.starts_with(b"\xff\xd8") {
        let _ = scan_jpeg(bytes, Some(&mut leaks));
    } else if bytes.starts_with(PNG_SIGNATURE) {
        png_metadata_leaks(bytes, &mut leaks);
    } else if bytes.starts_with(b"GIF") {
        let _ = scan_gif(bytes, Some(&mut leaks));
    }
    leaks
}

fn png_metadata_leaks(bytes: &[u8], leaks: &mut Vec<String>) {
    let Some(mut remaining) = bytes.strip_prefix(PNG_SIGNATURE) else {
        return;
    };
    while let Some([a, b, c, d, k0, k1, k2, k3, ..]) = remaining.get(..12) {
        let size = u32::from_be_bytes([*a, *b, *c, *d]);
        let Some(end) = (size as usize).checked_add(8) else {
            break;
        };
        let Some(rest) = remaining.get(end + 4..) else {
            break;
        };
        let kind = &[*k0, *k1, *k2, *k3];
        if matches!(kind, b"tEXt" | b"iTXt" | b"zTXt" | b"eXIf" | b"tIME") {
            let name = std::str::from_utf8(kind).unwrap_or("meta");
            leaks.push(format!("PNG {name} metadata chunk"));
        }
        if kind == b"IEND" {
            break;
        }
        remaining = rest;
    }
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
        let mut patterns = Vec::with_capacity(options.patterns.len());
        for s in &options.patterns {
            patterns.push(pattern(s)?);
        }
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
            renamed: HashMap::new(),
            removed_media: HashSet::new(),
            pii_slug_tokens: HashSet::new(),
            term_slug_tokens: HashSet::new(),
            saw_aws_secret_context: false,
            redacted_tokens: HashSet::new(),
            removed_metadata_values: HashSet::new(),
            counts: [0; CATEGORY_COUNT],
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
                .then(|| assignment_parts(str_range(text, start, end)))
                .flatten()
                .filter(|&(value, length)| {
                    let value = str_range(text, start + value, end);
                    length == end - start
                        && (value.starts_with(['<', '[', '!']) || self.has_placeholder(value))
                });
            match value {
                Some((value, _)) => {
                    let inner = start + value;
                    pending.extend(
                        detector
                            .hits(str_range(text, inner, end))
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

        let mut reported_categories: Vec<&'static str> = Vec::new();
        for (start, end, category) in hits {
            let matched = str_range(text, start, end);
            if is_placeholder(matched) {
                continue;
            }
            let cat_name = category.name();
            if !reported_categories.contains(&cat_name) {
                reported_categories.push(cat_name);
                leaks.push(RedactionLeak {
                    location: location.to_owned(),
                    category: cat_name.to_owned(),
                    detail: format!("Detected unredacted {cat_name} match in output."),
                });
            }
        }

        let mut token_hits = Vec::new();
        self.redacted_tokens.matches(text, &mut token_hits);
        if let Some((normalized, _, _)) = normalize_obfuscated(text) {
            let mut normalized_hits = Vec::new();
            self.redacted_tokens
                .matches(&normalized, &mut normalized_hits);
            token_hits.extend(normalized_hits);
        }
        if let Some((decoded, _)) = percent_decoded(text) {
            let mut decoded_hits = Vec::new();
            self.redacted_tokens.matches(&decoded, &mut decoded_hits);
            token_hits.extend(decoded_hits);
            if let Some((normalized, _, _)) = normalize_obfuscated(&decoded) {
                let mut normalized_hits = Vec::new();
                self.redacted_tokens
                    .matches(&normalized, &mut normalized_hits);
                token_hits.extend(normalized_hits);
            }
        }
        if token_hits.iter().any(|&end| end != 0) && !reported_categories.contains(&"TERM") {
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
    text == "[REDACTED]"
        || text
            .strip_prefix("[REDACTED:")
            .and_then(|rest| rest.strip_suffix(']'))
            .is_some_and(|name| CATEGORY_NAMES.split(' ').any(|c| c == name))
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
                "文[REDACTED:SECRET] [REDACTED:SECRET]文 é123-45-6789",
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

    #[test]
    fn us_phones_and_aws_secret_access_keys() {
        let pii = RedactOptions {
            profile: RedactProfile::Pii,
            ..typed()
        };
        assert_eq!(
            engine("(555) 123-4567 / 555-123-4567 / 555.123.4567", &pii).0,
            "[REDACTED:PHONE] / [REDACTED:PHONE] / [REDACTED:PHONE]"
        );
        // Version numbers with invalid NANP exchange digits must not match as phones.
        assert_eq!(
            engine("release 202.101.2026", &pii).0,
            "release 202.101.2026"
        );

        let secrets = RedactOptions {
            profile: RedactProfile::Secrets,
            ..typed()
        };
        let aws_line = "AWS Access Key: AKIAIOSFODNN7EXAMPLE\nAWS Secret Access Key: wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
        let redacted = engine(aws_line, &secrets).0;
        assert!(!redacted.contains("AKIAIOSFODNN7EXAMPLE"), "{redacted}");
        assert!(
            !redacted.contains("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"),
            "{redacted}"
        );
        assert_eq!(
            redacted,
            "AWS Access Key: [REDACTED:SECRET]\nAWS Secret Access Key: [REDACTED:SECRET]"
        );

        // Prose mentioning "Asia" must not trigger case-insensitive ASIA AWS key context.
        let asia_prose = "Notes from Asia: wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
        assert_eq!(engine(asia_prose, &secrets).0, asia_prose);

        let sha1 = "commit 0123456789abcdef0123456789abcdef01234567 in aws repo";
        assert_eq!(engine(sha1, &secrets).0, sha1);
    }

    #[test]
    fn email_does_not_eat_url_prefixes() {
        let pii = RedactOptions {
            profile: RedactProfile::Pii,
            ..typed()
        };
        assert_eq!(
            engine("https://example.com/alice@secret.com/pic.png", &pii).0,
            "https://example.com/[REDACTED:EMAIL]/pic.png"
        );
        assert_eq!(
            engine("https://example.org/?email=alice%40example.com", &pii).0,
            "https://example.org/?email=[REDACTED:EMAIL]"
        );
        assert_eq!(
            engine("mail a!b@example.com or mailto:a!b@example.com", &pii).0,
            "mail [REDACTED:EMAIL] or mailto:[REDACTED:EMAIL]"
        );
    }

    #[test]
    fn span_div_ids_and_classes_redact_ssn_and_respect_ignore_case() -> Result<()> {
        let mut doc = Pandoc {
            blocks: vec![
                Block::Para(vec![Inline::span(
                    Attr::new("ssn-123-45-6789", vec!["ssn-123-45-6789".into()], vec![]),
                    vec![Inline::Str("Hello".into())],
                )]),
                Block::div(
                    Attr::new("ssn-123-45-6789", vec!["cls-123-45-6789".into()], vec![]),
                    vec![Block::Para(vec![Inline::Str("World".into())])],
                ),
            ],
            ..Pandoc::default()
        };
        redact_document(&mut doc, &mut MediaBag::default(), &typed())?;
        let [Block::Para(inlines), Block::Div(div)] = doc.blocks.as_slice() else {
            unreachable!();
        };
        let [Inline::Span(span)] = inlines.as_slice() else {
            unreachable!();
        };
        assert!(!span.0.id.contains("123-45-6789"), "{}", span.0.id);
        assert!(
            !span.0.classes[0].contains("123-45-6789"),
            "{}",
            span.0.classes[0]
        );
        assert!(!div.0.id.contains("123-45-6789"), "{}", div.0.id);
        assert!(
            !div.0.classes[0].contains("123-45-6789"),
            "{}",
            div.0.classes[0]
        );

        let mut verifier = RedactionVerifier::new(&RedactOptions::default(), &[], &[])?;
        let mut leaks = Vec::new();
        verifier.scan_text(
            "html:output",
            r#"<span id="ssn-123-45-6789">Hello</span>"#,
            &mut leaks,
        );
        assert!(
            leaks.iter().any(|l| l.category == "SSN"),
            "verifier must catch SSN inside HTML id attribute: {leaks:?}"
        );

        let mut case_doc = Pandoc {
            blocks: vec![
                Block::Para(vec![Inline::Str("SecretCode".into())]),
                Block::Para(vec![
                    Inline::span(
                        Attr::new("secretcode", vec![], vec![]),
                        vec![Inline::Str("Lower".into())],
                    ),
                    Inline::span(
                        Attr::new("SecretCode", vec![], vec![]),
                        vec![Inline::Str("Exact".into())],
                    ),
                ]),
            ],
            ..Pandoc::default()
        };
        let sensitive = RedactOptions {
            profile: RedactProfile::Metadata,
            terms: vec!["SecretCode".into()],
            case_insensitive: false,
            ..RedactOptions::default()
        };
        redact_document(&mut case_doc, &mut MediaBag::default(), &sensitive)?;
        let Block::Para(spans) = &case_doc.blocks[1] else {
            unreachable!();
        };
        let [Inline::Span(lower), Inline::Span(exact)] = spans.as_slice() else {
            unreachable!();
        };
        assert_eq!(lower.0.id.as_str(), "secretcode");
        assert_ne!(exact.0.id.as_str(), "SecretCode");

        let mut insensitive_doc = Pandoc {
            blocks: vec![Block::Para(vec![Inline::span(
                Attr::new("secretcode", vec![], vec![]),
                vec![Inline::Str("Lower".into())],
            )])],
            ..Pandoc::default()
        };
        let insensitive = RedactOptions {
            case_insensitive: true,
            ..sensitive
        };
        redact_document(&mut insensitive_doc, &mut MediaBag::default(), &insensitive)?;
        let Block::Para(spans) = &insensitive_doc.blocks[0] else {
            unreachable!();
        };
        let [Inline::Span(lower)] = spans.as_slice() else {
            unreachable!();
        };
        assert_ne!(lower.0.id.as_str(), "secretcode");
        Ok(())
    }

    #[test]
    fn split_email_citation_and_cross_run_emphasis_do_not_leak_or_corrupt() -> Result<()> {
        let cite = weavon_ast::Citation {
            id: "secretcorp.com".into(),
            prefix: vec![],
            suffix: vec![],
            mode: weavon_ast::CitationMode::AuthorInText,
            note_num: 0,
            hash: 0,
        };
        let mut doc = Pandoc {
            blocks: vec![
                Block::Para(vec![
                    Inline::Strong(vec![Inline::Str("alice".into())]),
                    Inline::cite(vec![cite], vec![Inline::Str("@secretcorp.com".into())]),
                ]),
                Block::Para(vec![
                    Inline::Strong(vec![Inline::Str("Project".into())]),
                    Inline::Space,
                    Inline::Emph(vec![Inline::Str("Nightingale".into())]),
                ]),
                Block::Para(vec![
                    Inline::Str("john@exa".into()),
                    Inline::Emph(vec![Inline::Str("mple".into())]),
                    Inline::Str(".com".into()),
                ]),
            ],
            ..Pandoc::default()
        };
        let options = RedactOptions {
            terms: vec!["Project Nightingale".into()],
            ..RedactOptions::default()
        };
        redact_document(&mut doc, &mut MediaBag::default(), &options)?;

        let [Block::Para(p0), Block::Para(p1), Block::Para(p2)] = doc.blocks.as_slice() else {
            unreachable!();
        };
        assert!(
            !p0.iter().any(|i| matches!(i, Inline::Cite(_))),
            "split email Cite must be unwrapped so citationId cannot leak: {p0:?}"
        );
        assert_eq!(
            p1,
            &[Inline::Strong(vec![Inline::Str("[REDACTED]".into())])]
        );
        assert_eq!(p2, &[Inline::Str("[REDACTED]".into())]);
        Ok(())
    }

    #[test]
    fn dotted_version_numbers_are_not_redacted_as_phone_numbers() {
        let pii = RedactOptions {
            profile: RedactProfile::Pii,
            ..typed()
        };
        for sample in [
            "release 202.234.2026",
            "version 202.234.2026",
            "v 202.234.2026",
            "release: 202.234.2026",
            "version 1.202.234.2026",
        ] {
            assert_eq!(
                engine(sample, &pii).0,
                sample,
                "dotted version should not match phone: {sample}"
            );
        }
        assert_eq!(
            engine("call 202.234.2026 now", &pii).0,
            "call [REDACTED:PHONE] now"
        );
        assert_eq!(
            engine("release 202-234-2026 now", &pii).0,
            "release [REDACTED:PHONE] now"
        );
        assert_eq!(
            engine("version +1 202.234.2026 now", &pii).0,
            "version [REDACTED:PHONE] now"
        );
    }

    #[test]
    fn multilingual_adjacent_pii_and_secrets_are_redacted_and_verified() -> Result<()> {
        let cases = [
            (
                "请联系alice@example.com获取资料。",
                "请联系[REDACTED:EMAIL]获取资料。",
                "EMAIL",
            ),
            (
                "alice@example.com으로 연락하고 전화202-555-0199확인하세요.",
                "[REDACTED:EMAIL]으로 연락하고 전화[REDACTED:PHONE]확인하세요.",
                "EMAIL",
            ),
            (
                "マイナンバーは123-45-6789です。APIキーsk-proj-abcdefgh12345678を使用。",
                "マイナンバーは[REDACTED:SSN]です。APIキー[REDACTED:SECRET]を使用。",
                "SSN",
            ),
            (
                "ติดต่อalice@example.comหรือโทร202-555-0199ด่วน",
                "ติดต่อ[REDACTED:EMAIL]หรือโทร[REDACTED:PHONE]ด่วน",
                "EMAIL",
            ),
            (
                "تواصل معalice@example.comبخصوص المفتاحghp_abcdefghijklmnopqrstuvwxyz0123456789هنا.",
                "تواصل مع[REDACTED:EMAIL]بخصوص المفتاح[REDACTED:SECRET]هنا.",
                "SECRET",
            ),
            (
                "कृपयाalice@example.comपर संपर्क करें और123-45-6789भेजें।",
                "कृपया[REDACTED:EMAIL]पर संपर्क करें और[REDACTED:SSN]भेजें।",
                "SSN",
            ),
            (
                "服务器192.0.2.100和卡号4111 1111 1111 1111确认",
                "服务器[REDACTED:IP]和卡号[REDACTED:CARD]确认",
                "IP",
            ),
            (
                "キーAKIAABCDEFGHIJKLMNOP確認",
                "キー[REDACTED:SECRET]確認",
                "SECRET",
            ),
        ];

        let options = typed();
        for (source, expected, expected_leak_cat) in cases {
            assert_eq!(
                engine(source, &options).0,
                expected,
                "failed to redact adjacent non-Latin PII/secret: {source}"
            );

            // Unredacted source must be flagged by RedactionVerifier.
            let mut verifier = RedactionVerifier::new(&options, &[], &[])?;
            let mut leaks = Vec::new();
            verifier.scan_text("doc", source, &mut leaks);
            assert!(
                leaks.iter().any(|leak| leak.category == expected_leak_cat),
                "verifier missed {expected_leak_cat} in {source}: {leaks:?}"
            );

            // Redacted output must pass verification with zero leaks.
            let mut clean_leaks = Vec::new();
            verifier.scan_text("doc", expected, &mut clean_leaks);
            assert!(
                clean_leaks.is_empty(),
                "verifier reported false leak on {expected}: {clean_leaks:?}"
            );
        }

        // Normal Latin words, identifiers, non-ASCII digits, and version numbers stay unredacted.
        for safe in [
            "SKU123-45-6789",
            "é123-45-6789",
            "ə123-45-6789",
            "９123-45-6789",
            "٩123-45-6789",
            "123-45-6789０",
            "x1.2.3.4",
            "v1.2.3.4",
            "version 1.2.3.4",
            "userAKIAABCDEFGHIJKLMNOP",
        ] {
            assert_eq!(engine(safe, &options).0, safe, "false positive on {safe}");
        }
        Ok(())
    }

    #[test]
    fn custom_terms_match_nfc_nfd_and_spaceless_scripts() -> Result<()> {
        // NFD macOS Korean Hangul Jamo for "한국어 비밀프로젝트입니다"
        let nfd_korean = "\u{1112}\u{1161}\u{11AB}\u{1100}\u{116E}\u{11A8}\u{110B}\u{1165} \u{1107}\u{1175}\u{1106}\u{1175}\u{11AF}\u{1111}\u{1173}\u{1105}\u{1169}\u{110C}\u{1166}\u{11A8}\u{1110}\u{1173}\u{110B}\u{1175}\u{11B8}\u{1102}\u{1175}\u{1103}\u{1161}";
        let expected_nfd_korean = "\u{1112}\u{1161}\u{11AB}\u{1100}\u{116E}\u{11A8}\u{110B}\u{1165} [REDACTED:TERM]\u{110B}\u{1175}\u{11B8}\u{1102}\u{1175}\u{1103}\u{1161}";

        // NFD Vietnamese for "Tài liệu mật quan trọng" (including reversed mark order on mật)
        let nfd_vietnamese =
            "Ta\u{0300}i lie\u{0323}\u{0302}u ma\u{0302}\u{0323}t quan tro\u{0323}ng";
        let expected_nfd_vietnamese =
            "Ta\u{0300}i lie\u{0323}\u{0302}u [REDACTED:TERM] quan tro\u{0323}ng";

        let options = RedactOptions {
            terms: vec![
                "비밀프로젝트".into(),
                "mật".into(),
                "秘密项目".into(),
                "極秘計画".into(),
                "سري".into(),
                "गोपनीय".into(),
            ],
            profile: RedactProfile::Metadata,
            ..typed()
        };

        assert_eq!(engine(nfd_korean, &options).0, expected_nfd_korean);
        assert_eq!(
            engine("한국어 비밀프로젝트입니다", &options).0,
            "한국어 [REDACTED:TERM]입니다"
        );
        assert_eq!(engine(nfd_vietnamese, &options).0, expected_nfd_vietnamese);
        assert_eq!(
            engine("Tài liệu mật quan trọng", &options).0,
            "Tài liệu [REDACTED:TERM] quan trọng"
        );
        assert_eq!(
            engine("请查看秘密项目文档和極秘計画資料", &options).0,
            "请查看[REDACTED:TERM]文档和[REDACTED:TERM]資料"
        );
        assert_eq!(
            engine("هذا ملف سري وهذا दस्तावेज़ गोपनीय है", &options).0,
            "هذا ملف [REDACTED:TERM] وهذا दस्तावेज़ [REDACTED:TERM] है"
        );

        // NFD CLI term must also match NFC document text.
        let nfd_term_options = RedactOptions {
            terms: vec![
                "\u{1107}\u{1175}\u{1106}\u{1175}\u{11AF}\u{1111}\u{1173}\u{1105}\u{1169}\u{110C}\u{1166}\u{11A8}\u{1110}\u{1173}".into(),
                "ma\u{0323}\u{0302}t".into(),
            ],
            case_insensitive: true,
            profile: RedactProfile::Metadata,
            ..typed()
        };
        assert_eq!(
            engine("비밀프로젝트와 MẬT", &nfd_term_options).0,
            "[REDACTED:TERM]와 [REDACTED:TERM]"
        );

        // Verifier must catch both NFD and NFC leaks.
        let mut verifier = RedactionVerifier::new(&options, &[], &[])?;
        for leaked in [
            nfd_korean,
            "비밀프로젝트",
            nfd_vietnamese,
            "mật",
            "请查看秘密项目文档",
        ] {
            let mut leaks = Vec::new();
            verifier.scan_text("doc", leaked, &mut leaks);
            assert!(
                leaks.iter().any(|l| l.category == "TERM"),
                "verifier failed to catch term leak in {leaked:?}: {leaks:?}"
            );
        }
        let mut clean_leaks = Vec::new();
        verifier.scan_text("doc", expected_nfd_korean, &mut clean_leaks);
        verifier.scan_text("doc", expected_nfd_vietnamese, &mut clean_leaks);
        assert!(clean_leaks.is_empty(), "unexpected leak: {clean_leaks:?}");
        Ok(())
    }

    #[test]
    fn fullwidth_and_zero_width_obfuscated_pii_are_redacted_and_verified() -> Result<()> {
        let options = RedactOptions {
            profile: RedactProfile::Pii,
            ..typed()
        };
        assert_eq!(
            engine(
                "SSN １２３-４５-６７８９ and １２３－４５－６７８９.",
                &options
            )
            .0,
            "SSN [REDACTED:SSN] and [REDACTED:SSN]."
        );
        assert_eq!(
            engine("Mail ｈｅｉｄｉ＠ｅｘａｍｐｌｅ．ｃｏｍ today.", &options).0,
            "Mail [REDACTED:EMAIL] today."
        );
        assert_eq!(
            engine(
                "Split h\u{200B}e\u{200C}i\u{200D}di@\u{FEFF}example.com end.",
                &options
            )
            .0,
            "Split [REDACTED:EMAIL] end."
        );
        assert_eq!(
            engine("Keep \u{200B}heidi@example.com\u{200B}!", &options).0,
            "Keep \u{200B}[REDACTED:EMAIL]\u{200B}!"
        );

        let mut verifier = RedactionVerifier::new(&options, &[], &[])?;
        for (sample, expected_cat) in [
            ("１２３-４５-６７８９", "SSN"),
            ("ｈｅｉｄｉ＠ｅｘａｍｐｌｅ．ｃｏｍ", "EMAIL"),
            ("h\u{200B}eidi@example.com", "EMAIL"),
        ] {
            let mut leaks = Vec::new();
            verifier.scan_text("doc", sample, &mut leaks);
            assert!(
                leaks.iter().any(|l| l.category == expected_cat),
                "verifier failed to catch {expected_cat} in {sample:?}: {leaks:?}"
            );
        }
        Ok(())
    }
}
