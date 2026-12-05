//! OOXML `numbering.xml` parsing for bullet, task, and ordered lists.

use std::collections::HashMap;

use weavon_ast::{ListNumberDelim, ListNumberStyle, Text};

use crate::ns::DocxNs;
use crate::symbol::decode_symbol;
use crate::xml::{CompactDoc, ElemRef};

/// Definition of a single numbering level (`w:lvl`).
#[derive(Debug, Clone)]
pub struct LevelDef {
    /// Starting number (`w:start/@w:val`, default `1`).
    pub start: i64,
    /// Number format (`w:numFmt/@w:val`, e.g. `bullet`, `decimal`, `lowerRoman`).
    pub num_fmt: Option<Text>,
    /// Level format text (`w:lvlText/@w:val`, e.g. `%1.`, `(%1)`, `%1)`).
    pub lvl_text: Text,
    /// Optional font on the level marker (`w:rPr/w:rFonts`).
    pub font: Option<Text>,
    /// Optional paragraph style linked to this level (`w:pStyle/@w:val`).
    pub p_style: Option<Text>,
    /// Left indent of the level (`w:pPr/w:ind/@w:left`), in twips.
    pub indent: Option<i64>,
}

/// Concrete list marker kind resolved from `numbering.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListKind {
    /// Unordered bullet list (with optional task-list checkbox prefix `☐` / `☒`).
    Bullet {
        /// Optional task-list checkbox string (`☐` or `☒`).
        checkbox: Option<&'static str>,
    },
    /// Ordered list with `(start, style, delim)`.
    Ordered {
        /// Starting number.
        start: i64,
        /// Numbering style.
        style: ListNumberStyle,
        /// Delimiter style.
        delim: ListNumberDelim,
    },
}

#[derive(Debug, Clone)]
struct NumOverride {
    start_override: Option<i64>,
    lvl_override: Option<LevelDef>,
}

#[derive(Debug, Clone)]
struct NumDef {
    abstract_num_id: Text,
    overrides: Vec<(i64, NumOverride)>,
}

impl NumDef {
    #[inline]
    fn get_override(&self, ilvl: i64) -> Option<&NumOverride> {
        self.overrides
            .iter()
            .find_map(|(k, v)| (*k == ilvl).then_some(v))
    }
}

/// Parsed `word/numbering.xml` definitions.
#[derive(Debug, Clone, Default)]
pub struct Numbering {
    abstract_nums: HashMap<Text, Vec<(i64, LevelDef)>>,
    nums: HashMap<Text, NumDef>,
    /// Reverse lookup from `w:pStyle` to `(numId, ilvl)` when a style is linked in numbering.
    style_to_num: HashMap<Text, (Text, i64)>,
}

impl Numbering {
    /// Parses `numbering.xml`.
    pub fn parse(doc: &CompactDoc) -> Self {
        let ns = DocxNs::from_doc(doc);
        let root = doc.root();
        let mut out = Self::default();

        for abs in ns.w_children(root, "abstractNum") {
            let Some(abs_id) = ns.w_attr(abs, "abstractNumId") else {
                continue;
            };
            let mut levels: Vec<(i64, LevelDef)> = Vec::new();
            for lvl in ns.w_children(abs, "lvl") {
                if let Some((ilvl, def)) = parse_lvl(lvl, &ns) {
                    if let Some((_, existing)) = levels.iter_mut().find(|(k, _)| *k == ilvl) {
                        *existing = def;
                    } else {
                        levels.push((ilvl, def));
                    }
                }
            }
            out.abstract_nums.insert(Text::from(abs_id), levels);
        }

        for num in ns.w_children(root, "num") {
            let Some(num_id) = ns.w_attr(num, "numId") else {
                continue;
            };
            let mut abs_id: Option<&str> = None;
            let mut overrides: Vec<(i64, NumOverride)> = Vec::new();
            for child in num.elements() {
                if !ns.in_w(child) {
                    continue;
                }
                match child.local() {
                    "abstractNumId" if abs_id.is_none() => {
                        abs_id = ns.w_attr(child, "val");
                    }
                    "lvlOverride" => {
                        let Some(ilvl) =
                            ns.w_attr(child, "ilvl").and_then(|s| s.parse::<i64>().ok())
                        else {
                            continue;
                        };
                        let mut start_override = None;
                        let mut lvl_override = None;
                        for oc in child.elements() {
                            if !ns.in_w(oc) {
                                continue;
                            }
                            match oc.local() {
                                "startOverride" if start_override.is_none() => {
                                    start_override =
                                        ns.w_attr(oc, "val").and_then(|s| s.parse::<i64>().ok());
                                }
                                "lvl" if lvl_override.is_none() => {
                                    lvl_override = parse_lvl(oc, &ns).map(|(_, d)| d);
                                }
                                _ => {}
                            }
                        }
                        let entry = NumOverride {
                            start_override,
                            lvl_override,
                        };
                        if let Some((_, existing)) = overrides.iter_mut().find(|(k, _)| *k == ilvl)
                        {
                            *existing = entry;
                        } else {
                            overrides.push((ilvl, entry));
                        }
                    }
                    _ => {}
                }
            }
            let Some(abs_id) = abs_id else {
                continue;
            };
            if let Some(levels) = out.abstract_nums.get(abs_id) {
                for (ilvl, lvl) in levels {
                    if let Some(ps) = &lvl.p_style {
                        out.style_to_num
                            .entry(ps.clone())
                            .or_insert_with(|| (Text::from(num_id), *ilvl));
                    }
                }
            }
            out.nums.insert(
                Text::from(num_id),
                NumDef {
                    abstract_num_id: Text::from(abs_id),
                    overrides,
                },
            );
        }
        out
    }

    /// Looks up a `(numId, ilvl)` linked to a paragraph style via `w:lvl/w:pStyle`.
    #[inline]
    pub fn by_style_id(&self, style_id: &str) -> Option<(&str, i64)> {
        if self.style_to_num.is_empty() {
            return None;
        }
        self.style_to_num
            .get(style_id)
            .map(|(n, i)| (n.as_str(), *i))
    }

    fn level(&self, num_id: &str, ilvl: i64) -> Option<(&LevelDef, Option<&NumOverride>)> {
        if num_id == "0" {
            return None;
        }
        let num = self.nums.get(num_id)?;
        let abs = self.abstract_nums.get(&num.abstract_num_id)?;
        let ov = num.get_override(ilvl);
        let lvl = ov
            .and_then(|o| o.lvl_override.as_ref())
            .or_else(|| abs.iter().find_map(|(k, v)| (*k == ilvl).then_some(v)))
            .or_else(|| {
                (0..=8)
                    .contains(&ilvl)
                    .then(|| abs.iter().find_map(|(k, v)| (*k == 0).then_some(v)))
                    .flatten()
            })?;
        Some((lvl, ov))
    }

    /// Returns the left indent of the level `(num_id, ilvl)`, in twips.
    pub fn indent(&self, num_id: &str, ilvl: i64) -> Option<i64> {
        self.level(num_id, ilvl)?.0.indent
    }

    /// Resolves `(num_id, ilvl)` to a [`ListKind`]. Returns `None` if `num_id`
    /// is `"0"` (explicitly no list), unknown, or has `numFmt="none"`.
    pub fn resolve(&self, num_id: &str, ilvl: i64) -> Option<ListKind> {
        let (lvl, ov) = self.level(num_id, ilvl)?;
        let start = ov.and_then(|o| o.start_override).unwrap_or(lvl.start);
        match lvl.num_fmt.as_deref()? {
            "none" => None,
            "bullet" => {
                // Whitespace-only bullet markers (e.g. `lvlText=" "`) represent
                // dummy/continuation items inside a list rather than new bullets.
                if lvl.lvl_text.trim().is_empty() {
                    return None;
                }
                let checkbox = detect_checkbox(&lvl.lvl_text, lvl.font.as_deref());
                Some(ListKind::Bullet { checkbox })
            }
            fmt => {
                let style = match fmt {
                    "decimal" | "decimalZero" => ListNumberStyle::Decimal,
                    "lowerLetter" => ListNumberStyle::LowerAlpha,
                    "upperLetter" => ListNumberStyle::UpperAlpha,
                    "lowerRoman" => ListNumberStyle::LowerRoman,
                    "upperRoman" => ListNumberStyle::UpperRoman,
                    _ => ListNumberStyle::DefaultStyle,
                };
                let delim = parse_delimiter(&lvl.lvl_text);
                Some(ListKind::Ordered {
                    start,
                    style,
                    delim,
                })
            }
        }
    }

    /// Returns `true` if `(num_id, ilvl)` has an explicit `startOverride`.
    pub fn has_start_override(&self, num_id: &str, ilvl: i64) -> bool {
        self.nums
            .get(num_id)
            .and_then(|n| n.get_override(ilvl))
            .is_some_and(|o| o.start_override.is_some())
    }

    /// Returns the shared numbering definition for a numbering instance.
    pub fn abstract_id(&self, num_id: &str) -> Option<&str> {
        self.nums
            .get(num_id)
            .map(|num| num.abstract_num_id.as_str())
    }
}

fn parse_lvl(el: ElemRef<'_>, ns: &DocxNs) -> Option<(i64, LevelDef)> {
    let ilvl = ns.w_attr(el, "ilvl")?.parse::<i64>().ok()?;
    let mut start: Option<i64> = None;
    let mut num_fmt: Option<Text> = None;
    let mut lvl_text: Option<&str> = None;
    let mut font: Option<Text> = None;
    let mut p_style: Option<Text> = None;
    let mut indent: Option<i64> = None;
    for child in el.elements() {
        if !ns.in_w(child) {
            continue;
        }
        match child.local() {
            "start" if start.is_none() => {
                start = ns.w_attr(child, "val").and_then(|s| s.parse::<i64>().ok());
            }
            "numFmt" if num_fmt.is_none() => {
                num_fmt = ns.w_attr(child, "val").map(Text::from);
            }
            "lvlText" if lvl_text.is_none() => {
                lvl_text = ns.w_attr(child, "val");
            }
            "rPr" if font.is_none() => {
                font = ns
                    .w_child(child, "rFonts")
                    .and_then(|f| {
                        ns.w_attr(f, "ascii")
                            .or_else(|| ns.w_attr(f, "hAnsi"))
                            .or_else(|| ns.w_attr(f, "cs"))
                    })
                    .map(Text::from);
            }
            "pStyle" if p_style.is_none() => {
                p_style = ns.w_attr(child, "val").map(Text::from);
            }
            "pPr" if indent.is_none() => {
                indent = ns
                    .w_child(child, "ind")
                    .and_then(|ind| ns.w_attr(ind, "left").or_else(|| ns.w_attr(ind, "start")))
                    .and_then(|s| s.parse::<i64>().ok());
            }
            _ => {}
        }
    }
    Some((
        ilvl,
        LevelDef {
            start: start.unwrap_or(1),
            num_fmt,
            lvl_text: Text::from(lvl_text.unwrap_or("")),
            font,
            p_style,
            indent,
        },
    ))
}

fn detect_checkbox(lvl_text: &str, font: Option<&str>) -> Option<&'static str> {
    let ch = lvl_text.chars().next()?;
    let decoded = if (0xF000..=0xF0FF).contains(&u32::from(ch)) {
        decode_symbol(font, &format!("{:X}", u32::from(ch)))
            .and_then(|s| s.chars().next())
            .unwrap_or(ch)
    } else {
        ch
    };
    match decoded {
        '\u{2610}' | '\u{25A1}' => Some("\u{2610}"), // ☐
        '\u{2611}' | '\u{2612}' | '\u{2713}' | '\u{2714}' => Some("\u{2612}"), // ☒
        _ => None,
    }
}

fn parse_delimiter(lvl_text: &str) -> ListNumberDelim {
    let trimmed = lvl_text.trim();
    if trimmed.matches('%').count() > 1 {
        return ListNumberDelim::DefaultDelim;
    }
    if trimmed.starts_with('(') && trimmed.ends_with(')') {
        ListNumberDelim::TwoParens
    } else if trimmed.ends_with(')') {
        ListNumberDelim::OneParen
    } else if trimmed.ends_with('.') {
        ListNumberDelim::Period
    } else {
        ListNumberDelim::DefaultDelim
    }
}
