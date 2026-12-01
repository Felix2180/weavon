use weavon_archive::xml::XmlElement;
use weavon_ast::{Attr, Block, Inline, MathType, Text};
use weavon_core::{Error, Result, TrackChanges};

use super::parts::{NoteKind, RelsMap, choose_alternate_content};
use super::{ChangeInfo, Converter};
use crate::ns::{DocxNs, is_mc, is_w14};
use crate::omml::omml_to_tex;
use crate::styles::RunProps;
use crate::symbol::decode_symbol;

#[derive(Debug, Clone)]
pub(super) enum RawInline {
    Run {
        props: RunProps,
        items: Vec<RunAtom>,
    },
    Inline(Inline),
    Tracked {
        class: &'static str,
        info: ChangeInfo,
        items: Vec<RawInline>,
    },
    Link {
        target: Text,
        title: Text,
        items: Vec<RawInline>,
    },
    FldBegin,
    FldSeparate,
    FldEnd,
    FldInstr(Text),
    FormatBarrier,
}

#[derive(Debug, Clone)]
pub(super) enum RunAtom {
    Text(Text),
    Tab,
    LineBreak,
    Inline(Inline),
}

impl<'a, 'b> Converter<'a, 'b> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn parse_inline_element(
        &mut self,
        el: &XmlElement,
        ns: &DocxNs,
        part_path: &str,
        rels: &RelsMap,
        in_deleted: bool,
        in_link: bool,
        out: &mut Vec<RawInline>,
        extra_blocks: &mut Vec<Block>,
        caption_blocks: &mut Vec<Block>,
    ) -> Result<()> {
        if self.depth > self.context.limits.max_nesting_depth {
            return Err(Error::Parse(format!(
                "DOCX nesting exceeded limit of {} levels",
                self.context.limits.max_nesting_depth
            )));
        }
        if self.in_expanded_note_or_comment() {
            self.charge_expanded_node()?;
        }

        if ns.is_w(el, "r") {
            self.parse_run(
                el,
                ns,
                part_path,
                rels,
                in_deleted,
                in_link,
                out,
                extra_blocks,
                caption_blocks,
            )?;
        } else if ns.is_w(el, "hyperlink") {
            let base_url = ns
                .r_attr(el, "id")
                .and_then(|rid| rels.get(rid))
                .map(|r| r.target.as_str());
            let anchor = ns.w_attr(el, "anchor");
            let target = match (base_url, anchor) {
                (Some(u), Some(a)) if !a.is_empty() => format!("{u}#{a}"),
                (Some(u), _) => u.to_owned(),
                (None, Some(a)) if !a.is_empty() => format!("#{a}"),
                _ => String::new(),
            };
            let title = ns.w_attr(el, "tooltip").unwrap_or("").to_owned();
            let mut inner = Vec::new();
            self.depth += 1;
            for c in el.elements() {
                self.parse_inline_element(
                    c,
                    ns,
                    part_path,
                    rels,
                    in_deleted,
                    true,
                    &mut inner,
                    extra_blocks,
                    caption_blocks,
                )?;
            }
            self.depth -= 1;
            if target.is_empty() {
                out.extend(inner);
            } else {
                out.push(RawInline::Link {
                    target,
                    title,
                    items: inner,
                });
            }
        } else if ns.is_w(el, "fldSimple") {
            let instr = ns.w_attr(el, "instr").unwrap_or("").to_owned();
            let is_hl = instr.trim().to_ascii_uppercase().starts_with("HYPERLINK ");
            out.push(RawInline::FldBegin);
            out.push(RawInline::FldInstr(instr));
            out.push(RawInline::FldSeparate);
            self.depth += 1;
            for c in el.elements() {
                self.parse_inline_element(
                    c,
                    ns,
                    part_path,
                    rels,
                    in_deleted,
                    in_link || is_hl,
                    out,
                    extra_blocks,
                    caption_blocks,
                )?;
            }
            self.depth -= 1;
            out.push(RawInline::FldEnd);
        } else if ns.is_w(el, "bookmarkStart") {
            if let Some(name) = ns.w_attr(el, "name")
                && !name.is_empty()
            {
                if name.eq_ignore_ascii_case("_GoBack") {
                    out.push(RawInline::FormatBarrier);
                } else {
                    out.push(RawInline::Inline(Inline::Span(
                        Attr::new(name, vec!["anchor".into()], vec![]),
                        Vec::new(),
                    )));
                }
            }
        } else if ns.is_w(el, "ins") || ns.is_w(el, "moveTo") {
            match self.options.track_changes {
                TrackChanges::RejectChanges => {}
                TrackChanges::AcceptChanges => {
                    let mut inner = Vec::new();
                    self.depth += 1;
                    for c in el.elements() {
                        self.parse_inline_element(
                            c,
                            ns,
                            part_path,
                            rels,
                            false,
                            in_link,
                            &mut inner,
                            extra_blocks,
                            caption_blocks,
                        )?;
                    }
                    self.depth -= 1;
                    // Do not let standalone `w:instrText` inside a tracked change
                    // hijack an enclosing paragraph-level field instruction.
                    let has_fld_begin = inner.iter().any(|r| matches!(r, RawInline::FldBegin));
                    if has_fld_begin {
                        out.extend(inner);
                    } else {
                        out.extend(
                            inner
                                .into_iter()
                                .filter(|r| !matches!(r, RawInline::FldInstr(_))),
                        );
                    }
                }
                TrackChanges::AllChanges => {
                    let info = parse_change_info(el, ns);
                    let mut inner = Vec::new();
                    self.depth += 1;
                    for c in el.elements() {
                        self.parse_inline_element(
                            c,
                            ns,
                            part_path,
                            rels,
                            false,
                            in_link,
                            &mut inner,
                            extra_blocks,
                            caption_blocks,
                        )?;
                    }
                    self.depth -= 1;
                    out.push(RawInline::Tracked {
                        class: "insertion",
                        info,
                        items: inner,
                    });
                }
            }
        } else if ns.is_w(el, "del") || ns.is_w(el, "moveFrom") {
            match self.options.track_changes {
                TrackChanges::AcceptChanges => {}
                TrackChanges::RejectChanges => {
                    self.depth += 1;
                    for c in el.elements() {
                        self.parse_inline_element(
                            c,
                            ns,
                            part_path,
                            rels,
                            true,
                            in_link,
                            out,
                            extra_blocks,
                            caption_blocks,
                        )?;
                    }
                    self.depth -= 1;
                }
                TrackChanges::AllChanges => {
                    let info = parse_change_info(el, ns);
                    let mut inner = Vec::new();
                    self.depth += 1;
                    for c in el.elements() {
                        self.parse_inline_element(
                            c,
                            ns,
                            part_path,
                            rels,
                            true,
                            in_link,
                            &mut inner,
                            extra_blocks,
                            caption_blocks,
                        )?;
                    }
                    self.depth -= 1;
                    out.push(RawInline::Tracked {
                        class: "deletion",
                        info,
                        items: inner,
                    });
                }
            }
        } else if ns.is_w(el, "commentRangeStart") {
            if let Some(span) = self.comment_start(el, ns)? {
                out.push(RawInline::Inline(span));
            }
        } else if ns.is_w(el, "commentRangeEnd") {
            if let Some(span) = self.comment_end(el, ns) {
                out.push(RawInline::Inline(span));
            }
        } else if ns.is_w(el, "sdt") {
            let checkbox = ns
                .w_child(el, "sdtPr")
                .and_then(|pr| pr.elements().find(|c| is_w14(c, "checkbox")))
                .and_then(|cb| cb.elements().find(|c| is_w14(c, "checked")))
                .and_then(|ch| ch.attr_local("val"));
            if let Some(val) = checkbox {
                let sym = if val == "1" { "\u{2612}" } else { "\u{2610}" };
                out.push(RawInline::Run {
                    props: RunProps::default(),
                    items: vec![RunAtom::Text(sym.into())],
                });
                return Ok(());
            }
            if let Some(content) = ns.w_child(el, "sdtContent") {
                self.depth += 1;
                for c in content.elements() {
                    self.parse_inline_element(
                        c,
                        ns,
                        part_path,
                        rels,
                        in_deleted,
                        in_link,
                        out,
                        extra_blocks,
                        caption_blocks,
                    )?;
                }
                self.depth -= 1;
            }
        } else if ns.is_w(el, "smartTag") || ns.is_w(el, "customXml") {
            self.depth += 1;
            for c in el.elements() {
                self.parse_inline_element(
                    c,
                    ns,
                    part_path,
                    rels,
                    in_deleted,
                    in_link,
                    out,
                    extra_blocks,
                    caption_blocks,
                )?;
            }
            self.depth -= 1;
        } else if ns.is_m(el, "oMath") {
            let tex = omml_to_tex(el, ns, self.context.limits.max_nesting_depth);
            out.push(RawInline::Inline(Inline::Math(MathType::InlineMath, tex)));
        } else if ns.is_m(el, "oMathPara") {
            for sub in el.elements() {
                if ns.is_m(sub, "oMath") {
                    let tex = omml_to_tex(sub, ns, self.context.limits.max_nesting_depth);
                    out.push(RawInline::Inline(Inline::Math(MathType::DisplayMath, tex)));
                }
            }
        } else if is_mc(el, "AlternateContent")
            && let Some(chosen) = choose_alternate_content(el)
        {
            self.depth += 1;
            for c in chosen.elements() {
                self.parse_inline_element(
                    c,
                    ns,
                    part_path,
                    rels,
                    in_deleted,
                    in_link,
                    out,
                    extra_blocks,
                    caption_blocks,
                )?;
            }
            self.depth -= 1;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_run(
        &mut self,
        el: &XmlElement,
        ns: &DocxNs,
        part_path: &str,
        rels: &RelsMap,
        in_deleted: bool,
        in_link: bool,
        out: &mut Vec<RawInline>,
        extra_blocks: &mut Vec<Block>,
        caption_blocks: &mut Vec<Block>,
    ) -> Result<()> {
        // Pandoc reads a run that holds `mc:AlternateContent` as the
        // `mc:Fallback` of the first such element, one time: the other
        // children of the run and its properties do not count. Without that
        // fallback, the run is an ordinary run.
        let el = el
            .elements()
            .find(|child| is_mc(child, "AlternateContent"))
            .and_then(|alternate| {
                alternate
                    .elements()
                    .find(|branch| is_mc(branch, "Fallback"))
            })
            .unwrap_or(el);
        let direct_r = ns
            .w_child(el, "rPr")
            .map(|p| RunProps::parse(p, ns))
            .unwrap_or_default();
        let props = self
            .styles
            .resolve_run(&direct_r, self.keep_styles(), in_link);

        let mut atoms = Vec::new();
        for child in el.elements() {
            if ns.is_w(child, "rPr") {
                continue;
            }
            if self.in_expanded_note_or_comment() {
                self.charge_expanded_node()?;
            }
            if ns.is_w(child, "t") || (in_deleted && ns.is_w(child, "delText")) {
                let raw_text = self.run_text(child)?;
                if !raw_text.is_empty() {
                    let decoded = decode_pua_text(&raw_text, props.font.as_deref());
                    atoms.push(RunAtom::Text(decoded));
                }
            } else if ns.is_w(child, "tab") {
                atoms.push(RunAtom::Tab);
            } else if ns.is_w(child, "br") || ns.is_w(child, "cr") {
                atoms.push(RunAtom::LineBreak);
            } else if ns.is_w(child, "softHyphen") {
                atoms.push(RunAtom::Text("\u{00AD}".into()));
            } else if ns.is_w(child, "noBreakHyphen") {
                atoms.push(RunAtom::Text("\u{2011}".into()));
            } else if ns.is_w(child, "sym") {
                let font = ns.w_attr(child, "font");
                if let Some(hex) = ns.w_attr(child, "char")
                    && let Some(decoded) = decode_symbol(font, hex)
                {
                    atoms.push(RunAtom::Text(decoded));
                }
            } else if ns.is_w(child, "fldChar") {
                flush_atoms(&props, &mut atoms, out);
                match ns.w_attr(child, "fldCharType") {
                    Some("begin") => out.push(RawInline::FldBegin),
                    Some("separate") => out.push(RawInline::FldSeparate),
                    Some("end") => out.push(RawInline::FldEnd),
                    _ => {}
                }
            } else if ns.is_w(child, "instrText")
                || (in_deleted
                    && self.options.track_changes == TrackChanges::RejectChanges
                    && ns.is_w(child, "delInstrText"))
            {
                flush_atoms(&props, &mut atoms, out);
                out.push(RawInline::FldInstr(self.run_text(child)?));
            } else if ns.is_w(child, "footnoteReference") {
                if let Some(id) = ns.w_attr(child, "id") {
                    flush_atoms(&props, &mut atoms, out);
                    let note = self.expand_note(NoteKind::Footnote, id)?;
                    out.push(RawInline::Inline(note));
                }
            } else if ns.is_w(child, "endnoteReference") {
                if let Some(id) = ns.w_attr(child, "id") {
                    flush_atoms(&props, &mut atoms, out);
                    let note = self.expand_note(NoteKind::Endnote, id)?;
                    out.push(RawInline::Inline(note));
                }
            } else if ns.is_w(child, "drawing") {
                self.parse_drawing(
                    child,
                    ns,
                    part_path,
                    rels,
                    &mut atoms,
                    extra_blocks,
                    caption_blocks,
                )?;
            } else if ns.is_w(child, "pict") || ns.is_w(child, "object") {
                self.parse_vml_pict(
                    child,
                    ns,
                    part_path,
                    rels,
                    &mut atoms,
                    extra_blocks,
                    caption_blocks,
                )?;
            }
        }
        flush_atoms(&props, &mut atoms, out);
        Ok(())
    }
}

fn flush_atoms(props: &RunProps, atoms: &mut Vec<RunAtom>, out: &mut Vec<RawInline>) {
    if !atoms.is_empty() {
        out.push(RawInline::Run {
            props: props.clone(),
            items: std::mem::take(atoms),
        });
    }
}

pub(super) fn strip_hyperlink_underline(items: Vec<RawInline>) -> Vec<RawInline> {
    items
        .into_iter()
        .map(|item| match item {
            RawInline::Run { mut props, items } => {
                if props.style_names.iter().any(|n| {
                    n.eq_ignore_ascii_case("Hyperlink")
                        || n.eq_ignore_ascii_case("FollowedHyperlink")
                }) {
                    props.underline = None;
                }
                RawInline::Run { props, items }
            }
            other => other,
        })
        .collect()
}

fn decode_pua_text(text: &str, font: Option<&str>) -> Text {
    if !text
        .chars()
        .any(|c| (0xF000..=0xF0FF).contains(&u32::from(c)))
    {
        return Text::from(text);
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let cp = u32::from(ch);
        if (0xF000..=0xF0FF).contains(&cp) {
            let f = font.or(Some("Symbol"));
            if let Some(s) = decode_symbol(f, &format!("{cp:X}")) {
                out.push_str(&s);
            } else if let Some(s) = decode_symbol(Some("Symbol"), &format!("{cp:X}")) {
                out.push_str(&s);
            } else {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub(super) fn parse_change_info(el: &XmlElement, ns: &DocxNs) -> ChangeInfo {
    ChangeInfo {
        author: ns.w_attr(el, "author").unwrap_or("").to_owned(),
        date: ns.w_attr(el, "date").unwrap_or("").to_owned(),
    }
}

pub(super) fn make_change_span(class: &str, info: &ChangeInfo, inner: Vec<Inline>) -> Inline {
    let mut kvs = Vec::new();
    if !info.author.is_empty() {
        kvs.push(("author".into(), info.author.clone()));
    }
    if !info.date.is_empty() {
        kvs.push(("date".into(), info.date.clone()));
    }
    Inline::Span(Attr::new("", vec![class.into()], kvs), inner)
}
