//! The CFF subsetter: a subset of a `CFF ` or `CFF2` font as a CID-keyed
//! `CFF ` table without subroutines.
//!
//! All three kinds of CFF outlines give the same output form:
//!
//! - A name-keyed `CFF ` font becomes CID-keyed. Its Private DICT becomes
//!   the Private DICT of its only Font DICT.
//! - A CID-keyed `CFF ` font keeps the Font DICTs that the kept glyphs use.
//! - A `CFF2` font becomes a `CFF ` font at its default instance. Text
//!   layout uses the default advance widths of a variable font, so the
//!   outlines and the widths agree. PDF readers do not read `CFF2` font
//!   programs, so this form is also the one that a PDF needs.
//!
//! The glyph IDs of the output are the positions of the kept glyphs, and
//! the CID of each glyph is its glyph ID (`Adobe-Identity-0`).

mod charstring;
mod parse;
#[cfg(test)]
mod tests;
mod write;

use crate::error::FontError;
use crate::face::{Face, GlyphId, tag};
use crate::reader::{u8_at, u16_at};

use charstring::{Font, Subrs, Width};
use parse::{Entry, FdSelect, Index, Kind, Operand, op};

/// The Private DICT operators that a Type 2 font keeps. `Subrs` does not
/// stay, as the output has no subroutines.
const PRIVATE_KEEP: [parse::Op; 16] = [
    6, 7, 8, 9, 10, 11, 0x0C09, 0x0C0A, 0x0C0B, 0x0C0C, 0x0C0D, 0x0C0E, 0x0C11, 0x0C12, 20, 21,
];

/// Returns the `CFF ` table of a subset of `face` with the glyphs `keep`,
/// in that order. `keep` starts with glyph 0.
pub(crate) fn subset(face: &Face<'_>, keep: &[u16]) -> Result<Vec<u8>, FontError> {
    let (table, kind) = match (face.idx.cff, face.idx.cff2) {
        (Some(span), _) => (
            face.table(span),
            Kind {
                tag: tag::CFF,
                cff2: false,
            },
        ),
        (None, Some(span)) => (
            face.table(span),
            Kind {
                tag: tag::CFF2,
                cff2: true,
            },
        ),
        (None, None) => return Err(FontError::UnsupportedOutline),
    };
    let header = usize::from(u8_at(table, 2).ok_or(kind.truncated())?);
    let major = u8_at(table, 0).ok_or(kind.truncated())?;
    if major != if kind.cff2 { 2 } else { 1 } {
        return Err(kind.bad("the table has an unknown major version"));
    }

    // The header, the Name INDEX (`CFF ` only), the Top DICT and the
    // Global Subr INDEX.
    let (name, top, global_at) = if kind.cff2 {
        let len = usize::from(u16_at(table, 3).ok_or(kind.truncated())?);
        let top = table.get(header..header + len).ok_or(kind.truncated())?;
        (None, top, header + len)
    } else {
        let names = Index::parse(table, header, kind)?;
        let tops = Index::parse(table, names.end, kind)?;
        let strings = Index::parse(table, tops.end, kind)?;
        (Some(names.get(0, kind)?), tops.get(0, kind)?, strings.end)
    };
    let global = Subrs::new(non_empty(Index::parse(table, global_at, kind)?));
    let top = parse::dict(top, kind, &[])?;
    if parse::find_usize(&top, op::CHARSTRING_TYPE).is_some_and(|t| t != 2) {
        return Err(kind.bad("the charstrings are not Type 2"));
    }
    let char_strings_at = parse::find_usize(&top, op::CHAR_STRINGS)
        .ok_or(kind.bad("the Top DICT has no CharStrings"))?;
    let char_strings = Index::parse(table, char_strings_at, kind)?;
    if let Some(&g) = keep.iter().find(|&&g| usize::from(g) >= char_strings.len()) {
        return Err(FontError::GlyphOutOfRange(g));
    }
    let regions = match parse::find_usize(&top, op::VSTORE) {
        Some(at) if kind.cff2 => parse::region_counts(table, at, kind)?,
        _ => Vec::new(),
    };

    // The Font DICTs: from the FDArray of a CID-keyed or `CFF2` font, or
    // one from the Top DICT of a name-keyed font.
    let fd_array = parse::find_usize(&top, op::FD_ARRAY)
        .map(|at| Index::parse(table, at, kind))
        .transpose()?;
    let num_glyphs = u16::try_from(char_strings.len()).unwrap_or(u16::MAX);
    let (fd_select, fd_count) = match fd_array {
        Some(fds) => {
            let select = match parse::find_usize(&top, op::FD_SELECT) {
                Some(at) => FdSelect::parse(table, at, num_glyphs, kind)?,
                None if fds.len() == 1 => FdSelect::Single,
                None => return Err(kind.bad("the font has several Font DICTs and no FDSelect")),
            };
            (select, fds.len())
        }
        None if kind.cff2 => return Err(kind.bad("the Top DICT has no FDArray")),
        None => (FdSelect::Single, 1),
    };
    let mut fd_of = Vec::with_capacity(keep.len());
    for &g in keep {
        fd_of.push(fd_select.fd(g, fd_count, kind)?);
    }
    let mut used: Vec<usize> = fd_of.clone();
    used.sort_unstable();
    used.dedup();
    if used.len() > 256 {
        return Err(FontError::Overflow(tag::CFF));
    }

    // Read each used Font DICT and its Private DICT.
    let top_matrix = parse::find(&top, op::FONT_MATRIX);
    let mut locals = Vec::with_capacity(used.len());
    let mut fds = Vec::with_capacity(used.len());
    // The (defaultWidthX, nominalWidthX) of each used Font DICT, when both
    // are integers.
    let mut width_bases = Vec::with_capacity(used.len());
    for &fd in &used {
        let dict = match fd_array {
            Some(fds) => parse::dict(fds.get(fd, kind)?, kind, &regions)?,
            None => top.clone(),
        };
        let (size, at) = parse::private_range(&dict, kind)?;
        let bytes = table
            .get(at..at.checked_add(size).ok_or(kind.truncated())?)
            .ok_or(kind.truncated())?;
        let private = parse::dict(bytes, kind, &regions)?;
        let subrs = parse::find_usize(&private, op::SUBRS)
            .map(|rel| {
                let pos = at.checked_add(rel).ok_or(kind.truncated())?;
                Index::parse(table, pos, kind)
            })
            .transpose()?;
        locals.push((fd, Subrs::new(subrs.and_then(non_empty))));
        let int_of = |o: parse::Op| match parse::find(&private, o) {
            None => Some(0),
            Some(v) => v.last().and_then(|v| v.int()),
        };
        width_bases.push(int_of(20).zip(int_of(21)));
        let matrix = if fd_array.is_some() {
            parse::find(&dict, op::FONT_MATRIX).map(|m| encode_entry(m, op::FONT_MATRIX))
        } else if top_matrix.is_some() {
            // A name-keyed font with its own matrix: the Top DICT keeps
            // it, and the Font DICT states the identity, so that the
            // product of the two is the matrix of the font.
            let identity = [1, 0, 0, 1, 0, 0].map(Operand::Int);
            Some(encode_entry(&identity, op::FONT_MATRIX))
        } else {
            None
        };
        fds.push(write::FontDict {
            matrix,
            private: encode_private(&private),
        });
    }

    let font = Font {
        kind,
        table,
        char_strings,
        global,
        locals,
        fd_count,
        fd_select,
        regions,
        charset: if fd_array.is_none() {
            Some(parse::find_usize(&top, op::CHARSET).unwrap_or(0))
        } else {
            None
        },
        num_glyphs,
    };
    // Each charstring states the `hmtx` advance, which is also the width
    // that a PDF gives in `/W`. A PDF/A file needs the two to agree, and
    // some fonts have charstring widths that differ from `hmtx`.
    let mut char_strings = Vec::with_capacity(keep.len());
    for (&g, fd) in keep.iter().zip(&fd_of) {
        let base = used
            .binary_search(fd)
            .ok()
            .and_then(|k| width_bases.get(k).copied().flatten());
        let width = match base {
            Some((default, nominal)) => {
                let advance = i32::from(face.advance(GlyphId(g)));
                Width::Set((advance != default).then_some(advance - nominal))
            }
            None => Width::Keep,
        };
        char_strings.push(font.rewrite(g, width)?);
    }

    let mut top_out = Vec::new();
    if let Some(m) = top_matrix {
        top_out.extend_from_slice(&encode_entry(m, op::FONT_MATRIX));
    }
    if let Some(b) = parse::find(&top, op::FONT_BBOX) {
        top_out.extend_from_slice(&encode_entry(b, op::FONT_BBOX));
    }
    let fallback_name = face.postscript_name();
    let name = name
        .or(fallback_name.as_deref().map(str::as_bytes))
        .unwrap_or(b"Font");
    write::Table {
        name,
        top: top_out,
        fds,
        fd_of: fd_of
            .iter()
            .map(|fd| used.binary_search(fd).map_or(0, |k| k as u8))
            .collect(),
        char_strings,
    }
    .write()
}

fn non_empty(index: Index<'_>) -> Option<Index<'_>> {
    (index.len() > 0).then_some(index)
}

/// Encodes one DICT entry.
fn encode_entry(operands: &[Operand<'_>], operator: parse::Op) -> Vec<u8> {
    let mut out = Vec::new();
    for o in operands {
        o.encode(&mut out);
    }
    parse::encode_op(&mut out, operator);
    out
}

/// Encodes the Private DICT entries that a Type 2 font without
/// subroutines keeps.
fn encode_private(entries: &[Entry<'_>]) -> Vec<u8> {
    entries
        .iter()
        .filter(|e| PRIVATE_KEEP.contains(&e.op))
        .flat_map(|e| encode_entry(&e.operands, e.op))
        .collect()
}
