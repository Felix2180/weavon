//! Packs the bundled syntax definitions and their lookup index.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::PathBuf;

#[path = "src/xml.rs"]
mod xml;

use weavon_highlight_core::token;

mod syntax {
    pub(crate) use super::clean_defs::CleanSyntax as Syntax;
}

mod clean_defs;
mod xml_encode;

/// Frequently used languages placed at the front of the solid LZMA stream so
/// early-stop prefix decompression decodes them in <1 ms.
const HOT_LANGUAGES: &[&str] = &[
    "Alerts",
    "Comments",
    "Modelines",
    "Python",
    "Rust",
    "JSON",
    "YAML",
    "Bash",
    "SPDX-Comments",
    "Markdown",
    "HTML",
    "CSS",
    "JavaScript",
    "TypeScript",
    "C",
    "C++",
    "Go",
    "Java",
    "SQL",
    "XML",
    "Diff",
    "TOML",
    "Ruby",
    "PHP",
    "LaTeX",
    "Haskell",
    "Lua",
    "Doxygen",
];

/// Number of leading `HOT_LANGUAGES` entries kept decoded alongside the
/// syntax index so common highlight workloads decode the LZMA prefix only once.
const HOT_CACHE_COUNT: usize = 9;

fn short_name(path: &str) -> String {
    let filename = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = filename.rsplit_once('.').map_or(filename, |(stem, _)| stem);
    let chars: Vec<char> = stem.chars().collect();
    let mut camel = String::new();
    let mut i = 0;
    while let Some(&d) = chars.get(i) {
        match chars.get(i + 1) {
            Some(&c) if !d.is_alphanumeric() => {
                camel.extend(c.to_uppercase());
                i += 2;
            }
            _ => {
                camel.push(d);
                i += 1;
            }
        }
    }
    let mut it = camel.chars();
    match it.next() {
        Some(first) => first.to_uppercase().chain(it).collect(),
        None => String::new(),
    }
}

#[derive(Default)]
struct StringPool(String);

impl StringPool {
    fn intern(&mut self, text: &str) -> io::Result<(u16, u16)> {
        let start = self.0.find(text).unwrap_or_else(|| {
            let start = self.0.len();
            self.0.push_str(text);
            start
        });
        let end = start + text.len();
        Ok((
            u16::try_from(start).map_err(io::Error::other)?,
            u16::try_from(end).map_err(io::Error::other)?,
        ))
    }
}

struct OwnedDefinition {
    name: String,
    short_name: String,
    extensions: String,
    path: String,
    compact: Vec<u8>,
}

/// The indexes of `keys` sorted by the lower case of the key, then by index.
fn lower_case_order(keys: &[&str]) -> Vec<usize> {
    let mut order: Vec<(String, usize)> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| (key.to_lowercase(), i))
        .collect();
    order.sort();
    order.into_iter().map(|(_, i)| i).collect()
}

// ---------------------------------------------------------------------------
// Lossless per-syntax re-encoder:
//   - local context IDs and local keyword-list IDs (0 = external NUL string)
//   - NUL-terminated strings (zero length-varint overhead)
//   - front-coded simple keyword lists (preserving exact keyword order)
// ---------------------------------------------------------------------------

struct RawReader<'a>(&'a [u8]);

impl<'a> RawReader<'a> {
    fn u8(&mut self) -> io::Result<u8> {
        let (&first, rest) = self
            .0
            .split_first()
            .ok_or_else(|| io::Error::other("unexpected EOF in syntax"))?;
        self.0 = rest;
        Ok(first)
    }

    fn varint(&mut self) -> io::Result<u64> {
        let mut value = 0u64;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            if shift >= 64 {
                return Err(io::Error::other("varint overflow"));
            }
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
        }
    }

    fn usize(&mut self) -> io::Result<usize> {
        usize::try_from(self.varint()?).map_err(io::Error::other)
    }

    fn str(&mut self) -> io::Result<&'a str> {
        let len = self.usize()?;
        let (head, tail) = self
            .0
            .split_at_checked(len)
            .ok_or_else(|| io::Error::other("truncated string"))?;
        self.0 = tail;
        std::str::from_utf8(head).map_err(io::Error::other)
    }
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(((value as u8) & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn put_nul(out: &mut Vec<u8>, s: &str) -> io::Result<()> {
    if s.as_bytes().contains(&0) {
        return Err(io::Error::other("embedded NUL byte in syntax string"));
    }
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    Ok(())
}

fn skip_switch(r: &mut RawReader<'_>) -> io::Result<()> {
    match r.u8()? {
        0 => {}
        1 => {
            let _ = r.u8()?;
        }
        2 => {
            let _ = r.str()?;
        }
        3 => {
            let _ = r.u8()?;
            let _ = r.str()?;
        }
        4 => {
            let count = r.usize()?;
            for _ in 0..count {
                match r.u8()? {
                    0 => {}
                    1 => {
                        let _ = r.str()?;
                    }
                    2 => {
                        let _ = r.str()?;
                        let _ = r.str()?;
                    }
                    _ => return Err(io::Error::other("invalid switch entry")),
                }
            }
        }
        _ => return Err(io::Error::other("invalid switch tag")),
    }
    Ok(())
}

fn skip_rule(r: &mut RawReader<'_>) -> io::Result<()> {
    let tag = r.u8()?;
    if tag == 13 {
        let _ = r.str()?;
        return Ok(());
    }
    match tag {
        0 | 8 => {
            let _ = r.varint()?;
        }
        1 | 14 => {
            let _ = r.varint()?;
            let _ = r.varint()?;
        }
        2..=7 | 19 => {
            let _ = r.str()?;
        }
        9..=12 | 15..=18 => {}
        20 => {
            let _ = r.str()?;
            let _ = r.str()?;
        }
        _ => return Err(io::Error::other("invalid rule tag")),
    }
    let _attr = r.u8()?;
    let flags = r.u8()?;
    if flags & 16 != 0 {
        let _ = r.varint()?;
    }
    if flags & 128 != 0 {
        let _ = r.str()?;
        let _ = r.str()?;
    }
    skip_switch(r)?;
    if flags & 64 != 0 {
        let count = r.usize()?;
        for _ in 0..count {
            skip_rule(r)?;
        }
    }
    Ok(())
}

fn put_ref(out: &mut Vec<u8>, map: &HashMap<&str, usize>, s: &str) -> io::Result<()> {
    if let Some(&idx) = map.get(s) {
        put_varint(out, (idx + 1) as u64);
    } else {
        out.push(0);
        put_nul(out, s)?;
    }
    Ok(())
}

fn recode_switch(
    r: &mut RawReader<'_>,
    out: &mut Vec<u8>,
    ctx_idx: &HashMap<&str, usize>,
) -> io::Result<()> {
    let tag = r.u8()?;
    out.push(tag);
    match tag {
        0 => {}
        1 => out.push(r.u8()?),
        2 => put_ref(out, ctx_idx, r.str()?)?,
        3 => {
            out.push(r.u8()?);
            put_ref(out, ctx_idx, r.str()?)?;
        }
        4 => {
            let count = r.usize()?;
            put_varint(out, count as u64);
            for _ in 0..count {
                let st = r.u8()?;
                out.push(st);
                match st {
                    0 => {}
                    1 => put_ref(out, ctx_idx, r.str()?)?,
                    2 => {
                        put_nul(out, r.str()?)?;
                        put_nul(out, r.str()?)?;
                    }
                    _ => return Err(io::Error::other("invalid switch entry")),
                }
            }
        }
        _ => return Err(io::Error::other("invalid switch tag")),
    }
    Ok(())
}

fn recode_rule(
    r: &mut RawReader<'_>,
    out: &mut Vec<u8>,
    ctx_idx: &HashMap<&str, usize>,
    list_idx: &HashMap<&str, usize>,
) -> io::Result<()> {
    let tag = r.u8()?;
    out.push(tag);
    if tag == 13 {
        put_ref(out, ctx_idx, r.str()?)?;
        return Ok(());
    }
    match tag {
        0 | 8 => put_varint(out, r.varint()?),
        1 | 14 => {
            put_varint(out, r.varint()?);
            put_varint(out, r.varint()?);
        }
        2..=5 | 19 => put_nul(out, r.str()?)?,
        6 | 7 => put_ref(out, list_idx, r.str()?)?,
        9..=12 | 15..=18 => {}
        20 => {
            let syn = r.str()?;
            let ctx = r.str()?;
            put_nul(out, syn)?;
            if syn.is_empty() {
                put_ref(out, ctx_idx, ctx)?;
            } else {
                put_nul(out, ctx)?;
            }
        }
        _ => return Err(io::Error::other("invalid rule tag")),
    }
    out.push(r.u8()?); // attribute
    let flags = r.u8()?;
    out.push(flags);
    if flags & 16 != 0 {
        put_varint(out, r.varint()?);
    }
    if flags & 128 != 0 {
        put_nul(out, r.str()?)?;
        put_nul(out, r.str()?)?;
    }
    recode_switch(r, out, ctx_idx)?;
    if flags & 64 != 0 {
        let count = r.usize()?;
        put_varint(out, count as u64);
        for _ in 0..count {
            recode_rule(r, out, ctx_idx, list_idx)?;
        }
    }
    Ok(())
}

fn compact_syntax(raw: &[u8]) -> io::Result<Vec<u8>> {
    let mut r = RawReader(raw);
    let mut out = Vec::with_capacity(raw.len());

    let hf = r.u8()?;
    out.push(hf);
    if hf & 1 != 0 {
        for _ in 0..3 {
            put_nul(&mut out, r.str()?)?;
        }
    }
    put_nul(&mut out, r.str()?)?; // added delims
    put_nul(&mut out, r.str()?)?; // removed delims

    let list_count = r.usize()?;
    put_varint(&mut out, list_count as u64);
    let mut list_idx = HashMap::with_capacity(list_count);
    for i in 0..list_count {
        let name = r.str()?;
        list_idx.insert(name, i);
        put_nul(&mut out, name)?;
        let kind = r.u8()?;
        out.push(kind);
        match kind {
            0 => {
                let joined = r.str()?;
                if joined.is_empty() {
                    put_varint(&mut out, 0);
                } else {
                    let words: Vec<&str> = joined.split('\0').collect();
                    put_varint(&mut out, words.len() as u64);
                    let mut prev: &[u8] = b"";
                    for word in words {
                        let wb = word.as_bytes();
                        let mut lcp = 0usize;
                        let lim = prev.len().min(wb.len()).min(255);
                        while lcp < lim && prev[lcp] == wb[lcp] {
                            lcp += 1;
                        }
                        out.push(lcp as u8);
                        out.extend_from_slice(&wb[lcp..]);
                        out.push(0);
                        prev = wb;
                    }
                }
            }
            1 => {
                let item_count = r.usize()?;
                put_varint(&mut out, item_count as u64);
                for _ in 0..item_count {
                    let it = r.u8()?;
                    out.push(it);
                    match it {
                        0 => put_nul(&mut out, r.str()?)?,
                        1 => {
                            put_nul(&mut out, r.str()?)?;
                            put_nul(&mut out, r.str()?)?;
                        }
                        _ => return Err(io::Error::other("invalid list item tag")),
                    }
                }
            }
            _ => return Err(io::Error::other("invalid list kind")),
        }
    }

    let ctx_count = r.usize()?;
    put_varint(&mut out, ctx_count as u64);
    let ctx_slice = r.0;

    // Pass 1: collect context names so all local switches and IncludeRules can
    // reference contexts by compact 1-based index.
    let mut ctx_idx = HashMap::with_capacity(ctx_count);
    for i in 0..ctx_count {
        let name = r.str()?;
        ctx_idx.insert(name, i);
        put_nul(&mut out, name)?;
        let _attr = r.u8()?;
        let cf = r.u8()?;
        skip_switch(&mut r)?;
        if cf & 4 != 0 {
            skip_switch(&mut r)?;
        }
        if cf & 8 != 0 {
            skip_switch(&mut r)?;
        }
        let rule_count = r.usize()?;
        for _ in 0..rule_count {
            skip_rule(&mut r)?;
        }
    }
    if !r.0.is_empty() {
        return Err(io::Error::other("trailing bytes in syntax"));
    }

    // Pass 2: recode context bodies with local context/list IDs.
    let mut r2 = RawReader(ctx_slice);
    for _ in 0..ctx_count {
        let _name = r2.str()?;
        out.push(r2.u8()?); // attribute
        let cf = r2.u8()?;
        out.push(cf);
        recode_switch(&mut r2, &mut out, &ctx_idx)?;
        if cf & 4 != 0 {
            recode_switch(&mut r2, &mut out, &ctx_idx)?;
        }
        if cf & 8 != 0 {
            recode_switch(&mut r2, &mut out, &ctx_idx)?;
        }
        let rule_count = r2.usize()?;
        put_varint(&mut out, rule_count as u64);
        for _ in 0..rule_count {
            recode_rule(&mut r2, &mut out, &ctx_idx, &list_idx)?;
        }
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// Deterministic hot-first + greedy similarity ordering for LZMA1 windowing.
// ---------------------------------------------------------------------------

fn order_definitions(defs: &[OwnedDefinition]) -> Vec<usize> {
    let hot_rank: HashMap<&str, usize> = HOT_LANGUAGES
        .iter()
        .enumerate()
        .map(|(i, &name)| (name, i))
        .collect();

    let mut hot: Vec<(usize, usize)> = Vec::new();
    let mut cold: Vec<usize> = Vec::new();
    for (i, d) in defs.iter().enumerate() {
        if let Some(&rank) = hot_rank.get(d.name.as_str()) {
            hot.push((rank, i));
        } else {
            cold.push(i);
        }
    }
    hot.sort_unstable();

    let mut order: Vec<usize> = hot.into_iter().map(|(_, i)| i).collect();
    if cold.is_empty() {
        return order;
    }

    let grams: Vec<HashSet<u64>> = cold
        .iter()
        .map(|&idx| {
            let b = &defs[idx].compact;
            let mut set = HashSet::new();
            let mut pos = 0;
            while pos + 6 <= b.len() {
                let mut h = 0u64;
                for &x in &b[pos..pos + 6] {
                    h = (h << 8) | u64::from(x);
                }
                set.insert(h);
                pos += 2;
            }
            set
        })
        .collect();

    let mut used = vec![false; cold.len()];
    // Start with the largest cold definition for deterministic seeding.
    let mut cur = (0..cold.len())
        .max_by_key(|&j| (defs[cold[j]].compact.len(), usize::MAX - j))
        .unwrap_or(0);
    used[cur] = true;
    order.push(cold[cur]);
    for _ in 1..cold.len() {
        let cg = &grams[cur];
        let mut best_j = 0;
        let mut best_score = 0usize;
        let mut found = false;
        for j in 0..cold.len() {
            if used[j] {
                continue;
            }
            let score = cg.intersection(&grams[j]).count();
            if !found || score > best_score {
                found = true;
                best_score = score;
                best_j = j;
            }
        }
        used[best_j] = true;
        order.push(cold[best_j]);
        cur = best_j;
    }
    order
}

// ---------------------------------------------------------------------------
// Clean-room LZMA1 encoder (fixed lc=2, lp=0, pb=0).
// Decoded by `lzma_decompress_prefix` in `src/registry.rs`.
// ---------------------------------------------------------------------------

const LC: usize = 2;
const NUM_STATES: usize = 12;
const LEN_LOW_SYMS: usize = 8;
const LEN_MID_SYMS: usize = 8;
const LEN_HIGH_SYMS: usize = 256;
const MAX_MATCH_LEN: usize = 273;
const MATCH_MIN_LEN: usize = 2;
const NUM_LEN_TO_POS_STATES: usize = 4;
const ALIGN_BITS: usize = 4;
const END_POS_MODEL_INDEX: usize = 14;
const NUM_FULL_DISTANCES: usize = 128;
const BIT_MODEL_BITS: u32 = 11;
const PROB_INIT: u16 = 1 << (BIT_MODEL_BITS - 1);
const MOVE_BITS: u32 = 5;

struct ProbModel {
    is_match: [u16; NUM_STATES],
    is_rep: [u16; NUM_STATES],
    is_rep_g0: [u16; NUM_STATES],
    is_rep_g1: [u16; NUM_STATES],
    is_rep_g2: [u16; NUM_STATES],
    is_rep0_long: [u16; NUM_STATES],
    pos_slot: [[u16; 64]; NUM_LEN_TO_POS_STATES],
    spec_pos: [u16; NUM_FULL_DISTANCES - END_POS_MODEL_INDEX + 1],
    align: [u16; 1 << ALIGN_BITS],
    len_choice: [u16; 2],
    len_low: [u16; LEN_LOW_SYMS],
    len_mid: [u16; LEN_MID_SYMS],
    len_high: [u16; LEN_HIGH_SYMS],
    rep_len_choice: [u16; 2],
    rep_len_low: [u16; LEN_LOW_SYMS],
    rep_len_mid: [u16; LEN_MID_SYMS],
    rep_len_high: [u16; LEN_HIGH_SYMS],
    lit: [u16; 0x300 << LC],
}

impl ProbModel {
    fn new() -> Box<Self> {
        Box::new(Self {
            is_match: [PROB_INIT; NUM_STATES],
            is_rep: [PROB_INIT; NUM_STATES],
            is_rep_g0: [PROB_INIT; NUM_STATES],
            is_rep_g1: [PROB_INIT; NUM_STATES],
            is_rep_g2: [PROB_INIT; NUM_STATES],
            is_rep0_long: [PROB_INIT; NUM_STATES],
            pos_slot: [[PROB_INIT; 64]; NUM_LEN_TO_POS_STATES],
            spec_pos: [PROB_INIT; NUM_FULL_DISTANCES - END_POS_MODEL_INDEX + 1],
            align: [PROB_INIT; 1 << ALIGN_BITS],
            len_choice: [PROB_INIT; 2],
            len_low: [PROB_INIT; LEN_LOW_SYMS],
            len_mid: [PROB_INIT; LEN_MID_SYMS],
            len_high: [PROB_INIT; LEN_HIGH_SYMS],
            rep_len_choice: [PROB_INIT; 2],
            rep_len_low: [PROB_INIT; LEN_LOW_SYMS],
            rep_len_mid: [PROB_INIT; LEN_MID_SYMS],
            rep_len_high: [PROB_INIT; LEN_HIGH_SYMS],
            lit: [PROB_INIT; 0x300 << LC],
        })
    }
}

fn pos_slot_of(dist: u32) -> u32 {
    if dist < 4 {
        return dist;
    }
    let bits = 31 - dist.leading_zeros();
    (bits << 1) + ((dist >> (bits - 1)) & 1)
}

struct RangeEnc {
    low: u64,
    range: u32,
    cache: u8,
    cache_size: u64,
    out: Vec<u8>,
}

impl RangeEnc {
    fn new(cap: usize) -> Self {
        Self {
            low: 0,
            range: 0xFFFF_FFFF,
            cache: 0,
            cache_size: 1,
            out: Vec::with_capacity(cap),
        }
    }

    fn shift_low(&mut self) {
        if (self.low as u32) < 0xFF00_0000 || (self.low >> 32) != 0 {
            let mut temp = self.cache;
            let carry = (self.low >> 32) as u8;
            loop {
                self.out.push(temp.wrapping_add(carry));
                temp = 0xFF;
                self.cache_size -= 1;
                if self.cache_size == 0 {
                    break;
                }
            }
            self.cache = ((self.low >> 24) & 0xFF) as u8;
        }
        self.cache_size += 1;
        self.low = ((self.low as u32) << 8) as u64;
    }

    fn norm(&mut self) {
        if self.range < (1 << 24) {
            self.range <<= 8;
            self.shift_low();
        }
    }

    fn bit(&mut self, prob: &mut u16, bit: u32) {
        let p = u32::from(*prob);
        let bound = (self.range >> BIT_MODEL_BITS) * p;
        if bit == 0 {
            self.range = bound;
            *prob += ((1 << BIT_MODEL_BITS) - p) as u16 >> MOVE_BITS;
        } else {
            self.low += u64::from(bound);
            self.range -= bound;
            *prob -= (p >> MOVE_BITS) as u16;
        }
        self.norm();
    }

    fn direct(&mut self, val: u32, mut bits: u32) {
        while bits > 0 {
            bits -= 1;
            self.range >>= 1;
            if ((val >> bits) & 1) != 0 {
                self.low += u64::from(self.range);
            }
            self.norm();
        }
    }

    fn tree(&mut self, probs: &mut [u16], bits: u32, sym: u32) {
        let mut m = 1usize;
        for i in (0..bits).rev() {
            let b = (sym >> i) & 1;
            self.bit(&mut probs[m], b);
            m = (m << 1) | (b as usize);
        }
    }

    fn rev_tree(&mut self, probs: &mut [u16], start: usize, bits: u32, mut sym: u32) {
        let mut m = 1usize;
        for _ in 0..bits {
            let b = sym & 1;
            self.bit(&mut probs[start + m], b);
            m = (m << 1) | (b as usize);
            sym >>= 1;
        }
    }

    fn encode_len(
        &mut self,
        choice: &mut [u16; 2],
        low: &mut [u16; 8],
        mid: &mut [u16; 8],
        high: &mut [u16; 256],
        len: usize,
    ) {
        let l = len - MATCH_MIN_LEN;
        if l < 8 {
            self.bit(&mut choice[0], 0);
            self.tree(low, 3, l as u32);
        } else if l < 16 {
            self.bit(&mut choice[0], 1);
            self.bit(&mut choice[1], 0);
            self.tree(mid, 3, (l - 8) as u32);
        } else {
            self.bit(&mut choice[0], 1);
            self.bit(&mut choice[1], 1);
            self.tree(high, 8, (l - 16) as u32);
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "takes the encoder state of one LZMA1 step"
    )]
    fn emit_op(
        &mut self,
        m: &mut ProbModel,
        raw: &[u8],
        cur_p: usize,
        state: &mut usize,
        reps: &mut [usize; 4],
        len: usize,
        dist: usize,
        rep: i8,
    ) {
        if rep == -1 {
            self.bit(&mut m.is_match[*state], 0);
            let prev_byte = if cur_p == 0 { 0u8 } else { raw[cur_p - 1] };
            let lit_ctx = (usize::from(prev_byte) >> (8 - LC)) * 0x300;
            let cur_byte = u32::from(raw[cur_p]);
            let mut sym = 1usize;
            if *state >= 7 {
                let mut mb = u32::from(raw[cur_p - reps[0] - 1]);
                for i in (0..8).rev() {
                    let mbit = (mb >> 7) & 1;
                    mb <<= 1;
                    let b = (cur_byte >> i) & 1;
                    self.bit(&mut m.lit[lit_ctx + ((1 + mbit as usize) << 8) + sym], b);
                    sym = (sym << 1) | (b as usize);
                    if mbit != b {
                        for j in (0..i).rev() {
                            let b2 = (cur_byte >> j) & 1;
                            self.bit(&mut m.lit[lit_ctx + sym], b2);
                            sym = (sym << 1) | (b2 as usize);
                        }
                        break;
                    }
                }
            } else {
                for i in (0..8).rev() {
                    let b = (cur_byte >> i) & 1;
                    self.bit(&mut m.lit[lit_ctx + sym], b);
                    sym = (sym << 1) | (b as usize);
                }
            }
            *state = match *state {
                0..=3 => 0,
                4..=9 => *state - 3,
                _ => *state - 6,
            };
        } else if rep == 0 && len == 1 {
            self.bit(&mut m.is_match[*state], 1);
            self.bit(&mut m.is_rep[*state], 1);
            self.bit(&mut m.is_rep_g0[*state], 0);
            self.bit(&mut m.is_rep0_long[*state], 0);
            *state = if *state < 7 { 9 } else { 11 };
        } else if rep < 4 {
            let ri = rep as usize;
            self.bit(&mut m.is_match[*state], 1);
            self.bit(&mut m.is_rep[*state], 1);
            if ri == 0 {
                self.bit(&mut m.is_rep_g0[*state], 0);
                self.bit(&mut m.is_rep0_long[*state], 1);
            } else {
                self.bit(&mut m.is_rep_g0[*state], 1);
                if ri == 1 {
                    self.bit(&mut m.is_rep_g1[*state], 0);
                    reps.swap(0, 1);
                } else {
                    self.bit(&mut m.is_rep_g1[*state], 1);
                    if ri == 2 {
                        self.bit(&mut m.is_rep_g2[*state], 0);
                        let d = reps[2];
                        reps[2] = reps[1];
                        reps[1] = reps[0];
                        reps[0] = d;
                    } else {
                        self.bit(&mut m.is_rep_g2[*state], 1);
                        let d = reps[3];
                        reps[3] = reps[2];
                        reps[2] = reps[1];
                        reps[1] = reps[0];
                        reps[0] = d;
                    }
                }
            }
            self.encode_len(
                &mut m.rep_len_choice,
                &mut m.rep_len_low,
                &mut m.rep_len_mid,
                &mut m.rep_len_high,
                len,
            );
            *state = if *state < 7 { 8 } else { 11 };
        } else {
            self.bit(&mut m.is_match[*state], 1);
            self.bit(&mut m.is_rep[*state], 0);
            reps[3] = reps[2];
            reps[2] = reps[1];
            reps[1] = reps[0];
            reps[0] = dist;
            self.encode_len(
                &mut m.len_choice,
                &mut m.len_low,
                &mut m.len_mid,
                &mut m.len_high,
                len,
            );
            *state = if *state < 7 { 7 } else { 10 };
            let lts = (len - MATCH_MIN_LEN).min(NUM_LEN_TO_POS_STATES - 1);
            let slot = pos_slot_of(dist as u32);
            self.tree(&mut m.pos_slot[lts], 6, slot);
            if slot >= 4 {
                let footer = (slot >> 1) - 1;
                let base = (2 | (slot & 1)) << footer;
                let rem = (dist as u32) - base;
                if slot < END_POS_MODEL_INDEX as u32 {
                    self.rev_tree(&mut m.spec_pos, (base - slot) as usize, footer, rem);
                } else {
                    self.direct(rem >> ALIGN_BITS, footer - ALIGN_BITS as u32);
                    self.rev_tree(&mut m.align, 0, ALIGN_BITS as u32, rem & 15);
                }
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift_low();
        }
        self.out
    }
}

struct PriceTable([u32; 512]);

impl PriceTable {
    fn new() -> Self {
        let mut t = [0u32; 512];
        for (i, slot) in t.iter_mut().enumerate() {
            let p = ((i as f64) * 4.0 + 2.0) / 2048.0;
            *slot = ((-p.log2()) * 16.0).round() as u32;
        }
        Self(t)
    }

    fn bit(&self, prob: u16, bit: u32) -> u32 {
        let p = if bit == 0 {
            usize::from(prob)
        } else {
            2048 - usize::from(prob)
        };
        self.0[(p >> 2).min(511)]
    }

    fn tree(&self, probs: &[u16], bits: u32, sym: u32) -> u32 {
        let mut price = 0u32;
        let mut m = 1usize;
        for i in (0..bits).rev() {
            let b = (sym >> i) & 1;
            price += self.bit(probs[m], b);
            m = (m << 1) | (b as usize);
        }
        price
    }

    fn rev_tree(&self, probs: &[u16], start: usize, bits: u32, mut sym: u32) -> u32 {
        let mut price = 0u32;
        let mut m = 1usize;
        for _ in 0..bits {
            let b = sym & 1;
            price += self.bit(probs[start + m], b);
            m = (m << 1) | (b as usize);
            sym >>= 1;
        }
        price
    }

    fn len(
        &self,
        choice: &[u16; 2],
        low: &[u16; 8],
        mid: &[u16; 8],
        high: &[u16; 256],
        len: usize,
    ) -> u32 {
        let l = len - MATCH_MIN_LEN;
        if l < 8 {
            self.bit(choice[0], 0) + self.tree(low, 3, l as u32)
        } else if l < 16 {
            self.bit(choice[0], 1) + self.bit(choice[1], 0) + self.tree(mid, 3, (l - 8) as u32)
        } else {
            self.bit(choice[0], 1) + self.bit(choice[1], 1) + self.tree(high, 8, (l - 16) as u32)
        }
    }

    fn lit(&self, m: &ProbModel, state: usize, prev_byte: u8, cur_byte: u8, match_byte: u8) -> u32 {
        let lit_ctx = (usize::from(prev_byte) >> (8 - LC)) * 0x300;
        let cur = u32::from(cur_byte);
        let mut price = self.bit(m.is_match[state], 0);
        let mut sym = 1usize;
        if state >= 7 {
            let mut mb = u32::from(match_byte);
            for i in (0..8).rev() {
                let mbit = (mb >> 7) & 1;
                mb <<= 1;
                let b = (cur >> i) & 1;
                price += self.bit(m.lit[lit_ctx + ((1 + mbit as usize) << 8) + sym], b);
                sym = (sym << 1) | (b as usize);
                if mbit != b {
                    for j in (0..i).rev() {
                        let b2 = (cur >> j) & 1;
                        price += self.bit(m.lit[lit_ctx + sym], b2);
                        sym = (sym << 1) | (b2 as usize);
                    }
                    return price;
                }
            }
        } else {
            for i in (0..8).rev() {
                let b = (cur >> i) & 1;
                price += self.bit(m.lit[lit_ctx + sym], b);
                sym = (sym << 1) | (b as usize);
            }
        }
        price
    }

    fn dist(&self, m: &ProbModel, len: usize, dist: usize) -> u32 {
        let lts = (len - MATCH_MIN_LEN).min(NUM_LEN_TO_POS_STATES - 1);
        let slot = pos_slot_of(dist as u32);
        let mut p = self.tree(&m.pos_slot[lts], 6, slot);
        if slot >= 4 {
            let footer = (slot >> 1) - 1;
            let base = (2 | (slot & 1)) << footer;
            let rem = (dist as u32) - base;
            if slot < END_POS_MODEL_INDEX as u32 {
                p += self.rev_tree(&m.spec_pos, (base - slot) as usize, footer, rem);
            } else {
                p += (footer - ALIGN_BITS as u32) * 16;
                p += self.rev_tree(&m.align, 0, ALIGN_BITS as u32, rem & 15);
            }
        }
        p
    }

    fn match_price(&self, m: &ProbModel, state: usize, len: usize, dist: usize) -> u32 {
        self.bit(m.is_match[state], 1)
            + self.bit(m.is_rep[state], 0)
            + self.len(&m.len_choice, &m.len_low, &m.len_mid, &m.len_high, len)
            + self.dist(m, len, dist)
    }

    fn rep_price(&self, m: &ProbModel, state: usize, ri: usize, len: usize) -> u32 {
        let mut p = self.bit(m.is_match[state], 1) + self.bit(m.is_rep[state], 1);
        if ri == 0 {
            p += self.bit(m.is_rep_g0[state], 0);
            if len == 1 {
                return p + self.bit(m.is_rep0_long[state], 0);
            }
            p += self.bit(m.is_rep0_long[state], 1);
        } else {
            p += self.bit(m.is_rep_g0[state], 1);
            if ri == 1 {
                p += self.bit(m.is_rep_g1[state], 0);
            } else {
                p += self.bit(m.is_rep_g1[state], 1)
                    + self.bit(m.is_rep_g2[state], u32::from(ri == 3));
            }
        }
        p + self.len(
            &m.rep_len_choice,
            &m.rep_len_low,
            &m.rep_len_mid,
            &m.rep_len_high,
            len,
        )
    }
}

fn lzma_compress(raw: &[u8], optimal: bool) -> io::Result<Vec<u8>> {
    let n = raw.len();
    let len_u32 = u32::try_from(n).map_err(io::Error::other)?;
    let mut out = Vec::with_capacity(n / 3 + 4);
    out.extend_from_slice(&len_u32.to_le_bytes());
    if n == 0 {
        return Ok(out);
    }

    let mut m = ProbModel::new();
    let mut rc = RangeEnc::new(n / 3);
    let mut state = 0usize;
    let mut reps = [0usize; 4];

    const HASH_BITS: usize = 17;
    const HASH_MASK: usize = (1 << HASH_BITS) - 1;
    let mut head3 = vec![u32::MAX; 1 << HASH_BITS];
    let mut prev3 = vec![u32::MAX; n];
    let mut head2 = [u32::MAX; 1 << 16];
    let hash3 = |i: usize| -> usize {
        if i + 2 >= n {
            return 0;
        }
        let v = u32::from(raw[i]) | (u32::from(raw[i + 1]) << 8) | (u32::from(raw[i + 2]) << 16);
        ((v.wrapping_mul(0x1E35_A7BD)) >> (32 - HASH_BITS)) as usize & HASH_MASK
    };
    let hash2 = |i: usize| -> usize { usize::from(raw[i]) | (usize::from(raw[i + 1]) << 8) };
    let insert = |i: usize, head3: &mut [u32], prev3: &mut [u32], head2: &mut [u32; 65536]| {
        if i + 1 < n {
            head2[hash2(i)] = i as u32;
        }
        if i + 2 < n {
            let h = hash3(i);
            prev3[i] = head3[h];
            head3[h] = i as u32;
        }
    };

    if !optimal {
        // Fast greedy encoder for unoptimized dev/test builds (~0.1s).
        let mut pos = 0usize;
        while pos < n {
            let max_len = (n - pos).min(MAX_MATCH_LEN);
            let mut best_len = 0usize;
            let mut best_dist = 0usize;
            let mut best_rep: i8 = -1;
            for (ri, &d) in reps.iter().enumerate() {
                let dist = d + 1;
                if dist <= pos {
                    let s = pos - dist;
                    let mut l = 0usize;
                    while l < max_len && raw[s + l] == raw[pos + l] {
                        l += 1;
                    }
                    if l >= 2 && l > best_len {
                        best_len = l;
                        best_dist = d;
                        best_rep = ri as i8;
                        if l == max_len {
                            break;
                        }
                    }
                }
            }
            if max_len >= 3 && best_len < max_len {
                let mut cur = head3[hash3(pos)];
                let mut steps = 0usize;
                while cur != u32::MAX && steps < 8 {
                    let c = cur as usize;
                    let dist = pos - c - 1;
                    if dist >= (1 << 20) {
                        break;
                    }
                    if raw[c] == raw[pos]
                        && raw[c + 1] == raw[pos + 1]
                        && raw[c + 2] == raw[pos + 2]
                    {
                        let mut l = 3usize;
                        while l < max_len && raw[c + l] == raw[pos + l] {
                            l += 1;
                        }
                        if l > best_len + usize::from(best_rep >= 0) {
                            best_len = l;
                            best_dist = dist;
                            best_rep = 4;
                            if l == max_len {
                                break;
                            }
                        }
                    }
                    cur = prev3[c];
                    steps += 1;
                }
            }
            insert(pos, &mut head3, &mut prev3, &mut head2);
            if best_len < 2 {
                let short_rep0 = pos > reps[0] && raw[pos - reps[0] - 1] == raw[pos];
                rc.emit_op(
                    &mut m,
                    raw,
                    pos,
                    &mut state,
                    &mut reps,
                    1,
                    0,
                    if short_rep0 { 0 } else { -1 },
                );
                pos += 1;
            } else {
                rc.emit_op(
                    &mut m, raw, pos, &mut state, &mut reps, best_len, best_dist, best_rep,
                );
                for k in 1..best_len {
                    if pos + k < n {
                        insert(pos + k, &mut head3, &mut prev3, &mut head2);
                    }
                }
                pos += best_len;
            }
        }
        let coded = rc.finish();
        if let Some(p) = coded.get(1..) {
            out.extend_from_slice(p);
        }
        return Ok(out);
    }

    // DP optimal parser over 128-byte windows for release/dist builds.
    let pt = PriceTable::new();
    #[derive(Clone, Copy)]
    struct Opt {
        price: u32,
        prev_idx: u16,
        len: u16,
        dist: u32,
        rep: i8,
        state: u8,
        reps: [usize; 4],
    }

    const WIN: usize = 128;
    const MAX_CHAIN: usize = 128;
    let mut opts = [Opt {
        price: u32::MAX,
        prev_idx: 0,
        len: 0,
        dist: 0,
        rep: -1,
        state: 0,
        reps: [0; 4],
    }; WIN + MAX_MATCH_LEN + 2];
    let mut pos = 0usize;
    let mut inserted_up_to = 0usize;
    let mut matches: Vec<(usize, usize)> = Vec::with_capacity(64);
    let mut ops: Vec<(u16, u32, i8)> = Vec::with_capacity(WIN);

    while pos < n {
        let win_end = (pos + WIN).min(n);
        let win_len = win_end - pos;
        let reset_end = (win_len + MAX_MATCH_LEN.min(n - pos)).min(opts.len() - 1);
        for slot in &mut opts[..=reset_end] {
            slot.price = u32::MAX;
        }
        opts[0].price = 0;
        opts[0].state = state as u8;
        opts[0].reps = reps;
        let mut furthest = 0usize;

        for cur in 0..win_len {
            let p = pos + cur;
            let base_price = opts[cur].price;
            if base_price == u32::MAX {
                if p >= inserted_up_to {
                    insert(p, &mut head3, &mut prev3, &mut head2);
                    inserted_up_to = p + 1;
                }
                continue;
            }
            let st = usize::from(opts[cur].state);
            let rp = opts[cur].reps;
            let max_len = (n - p).min(MAX_MATCH_LEN);

            // 1. Literal
            let prev_b = if p == 0 { 0 } else { raw[p - 1] };
            let match_b = if p > rp[0] { raw[p - rp[0] - 1] } else { 0 };
            let lit_p = base_price + pt.lit(&m, st, prev_b, raw[p], match_b);
            if lit_p < opts[cur + 1].price {
                opts[cur + 1] = Opt {
                    price: lit_p,
                    prev_idx: cur as u16,
                    len: 1,
                    dist: 0,
                    rep: -1,
                    state: match st {
                        0..=3 => 0,
                        4..=9 => (st - 3) as u8,
                        _ => (st - 6) as u8,
                    },
                    reps: rp,
                };
                furthest = furthest.max(cur + 1);
            }

            // 2. Short rep0 & full rep matches
            let mut max_rep_len = 0usize;
            for (ri, &d) in rp.iter().enumerate() {
                let dist = d + 1;
                if dist <= p {
                    let s = p - dist;
                    let mut l = 0usize;
                    while l < max_len && raw[s + l] == raw[p + l] {
                        l += 1;
                    }
                    if l >= 1 {
                        if ri == 0 {
                            let sp = base_price + pt.rep_price(&m, st, 0, 1);
                            if sp < opts[cur + 1].price {
                                opts[cur + 1] = Opt {
                                    price: sp,
                                    prev_idx: cur as u16,
                                    len: 1,
                                    dist: 0,
                                    rep: 0,
                                    state: if st < 7 { 9 } else { 11 },
                                    reps: rp,
                                };
                                furthest = furthest.max(cur + 1);
                            }
                        }
                        if l >= 2 {
                            max_rep_len = max_rep_len.max(l);
                            let mut nr = rp;
                            if ri == 1 {
                                nr.swap(0, 1);
                            } else if ri == 2 {
                                nr[2] = rp[1];
                                nr[1] = rp[0];
                                nr[0] = d;
                            } else if ri == 3 {
                                nr[3] = rp[2];
                                nr[2] = rp[1];
                                nr[1] = rp[0];
                                nr[0] = d;
                            }
                            let nst = if st < 7 { 8 } else { 11 };
                            let mut try_rep = |try_l: usize| {
                                let pr = base_price + pt.rep_price(&m, st, ri, try_l);
                                if pr < opts[cur + try_l].price {
                                    opts[cur + try_l] = Opt {
                                        price: pr,
                                        prev_idx: cur as u16,
                                        len: try_l as u16,
                                        dist: d as u32,
                                        rep: ri as i8,
                                        state: nst,
                                        reps: nr,
                                    };
                                    furthest = furthest.max(cur + try_l);
                                }
                            };
                            for try_l in 2..=l.min(8) {
                                try_rep(try_l);
                            }
                            if l > 8 {
                                try_rep(l);
                            }
                        }
                    }
                }
            }

            // 3. Normal matches via hash2 + hash3
            matches.clear();
            let mut best_ml = 1usize;
            if max_len >= 2 {
                let c2 = head2[hash2(p)];
                if c2 != u32::MAX {
                    let c = c2 as usize;
                    let dist = p - c - 1;
                    if dist < 256 && raw[c] == raw[p] && raw[c + 1] == raw[p + 1] {
                        matches.push((2, dist));
                        best_ml = 2;
                    }
                }
            }
            if max_len >= 3 {
                let mut c_idx = head3[hash3(p)];
                let mut steps = 0usize;
                while c_idx != u32::MAX && steps < MAX_CHAIN {
                    let c = c_idx as usize;
                    let dist = p - c - 1;
                    if dist >= (1 << 20) {
                        break;
                    }
                    if raw[c + best_ml] == raw[p + best_ml]
                        && raw[c] == raw[p]
                        && raw[c + 1] == raw[p + 1]
                        && raw[c + 2] == raw[p + 2]
                    {
                        let mut l = 3usize;
                        while l < max_len && raw[c + l] == raw[p + l] {
                            l += 1;
                        }
                        if l > best_ml {
                            matches.push((l, dist));
                            best_ml = l;
                            if l == max_len {
                                break;
                            }
                        }
                    }
                    c_idx = prev3[c];
                    steps += 1;
                }
            }
            if p >= inserted_up_to {
                insert(p, &mut head3, &mut prev3, &mut head2);
                inserted_up_to = p + 1;
            }

            let nst = if st < 7 { 7 } else { 10 };
            for &(ml, dist) in &matches {
                let nr = [dist, rp[0], rp[1], rp[2]];
                let start_l = if ml >= 4 { ml - 1 } else { ml };
                for try_l in start_l..=ml {
                    let pr = base_price + pt.match_price(&m, st, try_l, dist);
                    if pr < opts[cur + try_l].price {
                        opts[cur + try_l] = Opt {
                            price: pr,
                            prev_idx: cur as u16,
                            len: try_l as u16,
                            dist: dist as u32,
                            rep: 4,
                            state: nst,
                            reps: nr,
                        };
                        furthest = furthest.max(cur + try_l);
                    }
                }
            }

            if cur == 0 && (best_ml >= 64 || max_rep_len >= 64) {
                break;
            }
        }

        let mut end = furthest;
        if end > win_len {
            let mut best_end = win_len;
            let mut best_ratio = u64::MAX;
            for (e, opt) in opts.iter().enumerate().take(furthest + 1).skip(win_len) {
                if opt.price != u32::MAX {
                    let ratio = (u64::from(opt.price) << 16) / (e as u64);
                    if ratio < best_ratio {
                        best_ratio = ratio;
                        best_end = e;
                    }
                }
            }
            end = best_end;
        }

        ops.clear();
        let mut k = end;
        while k > 0 {
            let o = opts[k];
            ops.push((o.len, o.dist, o.rep));
            k = usize::from(o.prev_idx);
        }
        ops.reverse();

        let mut cur_p = pos;
        for &(len, dist, rep) in &ops {
            rc.emit_op(
                &mut m,
                raw,
                cur_p,
                &mut state,
                &mut reps,
                usize::from(len),
                dist as usize,
                rep,
            );
            cur_p += usize::from(len);
        }
        while inserted_up_to < cur_p {
            insert(inserted_up_to, &mut head3, &mut prev3, &mut head2);
            inserted_up_to += 1;
        }
        pos = cur_p;
    }

    let coded = rc.finish();
    if let Some(p) = coded.get(1..) {
        out.extend_from_slice(p);
    }
    Ok(out)
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=data/syntax-definitions.txt");
    println!("cargo:rerun-if-changed=clean_defs/java_classes.txt");
    println!("cargo:rerun-if-changed=src/xml.rs");
    println!("cargo:rerun-if-changed=../weavon-highlight-core/src/token.rs");
    println!("cargo:rerun-if-changed=xml_encode.rs");
    let manifest = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?,
    );
    let out_dir = PathBuf::from(
        env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );

    let mut defs: Vec<OwnedDefinition> = Vec::new();
    let source =
        fs::read_to_string(manifest.join("data/syntax-definitions.txt"))?.replace("\r\n", "\n");
    for part in source.split('\u{c}') {
        let Some((path, text)) = part.split_once('\n') else {
            continue;
        };
        let root = xml::parse_definition(text)
            .map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        if root.name != "language" {
            return Err(io::Error::other(format!(
                "{path}: expected a language element"
            )));
        }
        let extensions = root
            .attr("extensions")
            .split(|c: char| c == ';' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\0");
        let encoded = xml_encode::encode_xml_language(&root)
            .map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        defs.push(OwnedDefinition {
            name: root.attr("name").to_owned(),
            short_name: short_name(path),
            extensions,
            path: path.to_owned(),
            compact: compact_syntax(&encoded)?,
        });
    }

    for &(language, build) in clean_defs::DEFINITIONS {
        let encoded = build().encode();
        defs.push(OwnedDefinition {
            name: language.name.to_owned(),
            short_name: language.short_name.to_owned(),
            extensions: language.extensions.join("\0"),
            path: String::new(),
            compact: compact_syntax(&encoded)?,
        });
    }

    let order = order_definitions(&defs);
    let mut syntax_stream = Vec::new();
    let mut spans: Vec<(u32, u16)> = vec![(0, 0); defs.len()];
    let mut hot_syntax_len = 0usize;
    for (pos, idx) in order.into_iter().enumerate() {
        let start = u32::try_from(syntax_stream.len()).map_err(io::Error::other)?;
        let len = u16::try_from(defs[idx].compact.len()).map_err(io::Error::other)?;
        syntax_stream.extend_from_slice(&defs[idx].compact);
        spans[idx] = (start, len);
        if pos < HOT_CACHE_COUNT {
            hot_syntax_len = syntax_stream.len();
        }
    }

    let mut strings = StringPool::default();
    let mut builtins = BTreeMap::new();
    for (def, &(start, len)) in defs.iter().zip(&spans) {
        let name = strings.intern(&def.name)?;
        let short_name = strings.intern(&def.short_name)?;
        let extensions = strings.intern(&def.extensions)?;
        let path = strings.intern(&def.path)?;
        builtins.insert(
            def.name.clone(),
            (
                name,
                short_name,
                extensions,
                path,
                start,
                len,
                def.short_name.clone(),
            ),
        );
    }

    let names: Vec<&str> = builtins.keys().map(String::as_str).collect();
    let short_names: Vec<&str> = builtins
        .values()
        .map(|(_, _, _, _, _, _, short)| short.as_str())
        .collect();
    let by_name = lower_case_order(&names);
    let by_short_name = lower_case_order(&short_names);

    let mut index_bytes = Vec::new();
    put_varint(&mut index_bytes, strings.0.len() as u64);
    index_bytes.extend_from_slice(strings.0.as_bytes());
    for &(name, short, ext, path, start, len, _) in builtins.values() {
        for (s, e) in [name, short, ext, path] {
            put_varint(&mut index_bytes, u64::from(s));
            put_varint(&mut index_bytes, u64::from(e - s));
        }
        put_varint(&mut index_bytes, u64::from(start));
        put_varint(&mut index_bytes, u64::from(len));
    }
    for &i in &by_name {
        index_bytes.push(u8::try_from(i).map_err(io::Error::other)?);
    }
    for &i in &by_short_name {
        index_bytes.push(u8::try_from(i).map_err(io::Error::other)?);
    }

    let index_raw_len = index_bytes.len();
    let mut raw_stream = index_bytes;
    raw_stream.extend_from_slice(&syntax_stream);

    let optimal = env::var("OPT_LEVEL").is_ok_and(|level| level != "0");
    let compressed = lzma_compress(&raw_stream, optimal)?;
    fs::write(out_dir.join("syntaxes.lzma"), compressed)?;

    let hot_prefix_len = index_raw_len + hot_syntax_len;
    let mut index = String::new();
    writeln!(index, "const BUILTIN_COUNT: usize = {};", builtins.len())
        .map_err(io::Error::other)?;
    writeln!(index, "const INDEX_RAW_LEN: usize = {index_raw_len};").map_err(io::Error::other)?;
    writeln!(index, "const HOT_PREFIX_LEN: usize = {hot_prefix_len};").map_err(io::Error::other)?;
    fs::write(out_dir.join("syntax-index.rs"), index)
}
