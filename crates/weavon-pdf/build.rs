//! Builds the hyphenation and font coverage data.

use std::fmt::Write as _;
use std::io::{self, Read};
use std::{env, fs, path::PathBuf};

use flate2::read::ZlibDecoder;
use weavon_buildutil::{bwt_compress, zlib};

const PATTERNS: &str = "src/embedded/hyphen_data/patterns.bin";
const COVERAGE: &str = "data/pack_coverage.tsv";

fn pack_patterns(input: &[u8]) -> io::Result<Vec<u8>> {
    let invalid = || io::Error::other("Invalid hyphenation data");
    let [b'W', b'V', b'H', b'Y', 1, count, _, _, ..] = input else {
        return Err(invalid());
    };
    let header_len = 8 + usize::from(*count) * 20;
    let header = input.get(..header_len).ok_or_else(invalid)?;
    if env::var("OPT_LEVEL").as_deref() == Ok("0") {
        return Ok(input.to_vec());
    }

    let mut header_out = header.to_vec();
    header_out[4] = 3;
    let mut joined_raw = Vec::new();
    let (entries, _) = header[8..].as_chunks::<20>();
    let (entries_out, _) = header_out[8..].as_chunks_mut::<20>();
    for (entry, entry_out) in entries.iter().zip(entries_out) {
        let offset =
            u32::from_le_bytes(entry[12..16].try_into().map_err(io::Error::other)?) as usize;
        let len = u32::from_le_bytes(entry[16..20].try_into().map_err(io::Error::other)?) as usize;
        let end = offset.checked_add(len).ok_or_else(invalid)?;
        let stream = input.get(offset..end).ok_or_else(invalid)?;
        let raw_start = joined_raw.len();
        ZlibDecoder::new(stream).read_to_end(&mut joined_raw)?;
        let raw_len = joined_raw.len() - raw_start;
        let new_offset = u32::try_from(raw_start).map_err(io::Error::other)?;
        let new_len = u32::try_from(raw_len).map_err(io::Error::other)?;
        entry_out[12..16].copy_from_slice(&new_offset.to_le_bytes());
        entry_out[16..20].copy_from_slice(&new_len.to_le_bytes());
    }
    let packed = bwt_compress(&joined_raw)?;
    header_out.extend_from_slice(&packed);
    Ok(header_out)
}

fn write_varint(bytes: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        bytes.push((value as u8) | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
}

fn pack_coverage(input: &str) -> io::Result<(Vec<u8>, String)> {
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    let mut previous_end = [0; 3];
    for line in input.lines().filter(|line| !line.starts_with('#')) {
        let invalid = || io::Error::other(format!("Invalid font coverage row {line}"));
        let mut columns = line.split('\t');
        let (Some(pack), Some(start), Some(end), None) = (
            columns.next(),
            columns.next(),
            columns.next(),
            columns.next(),
        ) else {
            return Err(invalid());
        };
        let index = match pack {
            "cjk" => 0,
            "arabic" => 1,
            "math" => 2,
            _ => return Err(invalid()),
        };
        let start = u32::from_str_radix(start, 16).map_err(io::Error::other)?;
        let end = u32::from_str_radix(end, 16).map_err(io::Error::other)?;
        let gap = start.checked_sub(previous_end[index]).ok_or_else(invalid)?;
        let span = end.checked_sub(start).ok_or_else(invalid)?;
        write_varint(&mut groups[index], gap);
        write_varint(&mut groups[index], span);
        previous_end[index] = end;
    }
    let mut raw = Vec::new();
    let mut ranges = String::new();
    for (name, group) in ["CJK", "ARABIC", "MATH"].into_iter().zip(groups) {
        let start = raw.len();
        raw.extend(group);
        writeln!(
            ranges,
            "const {name}: std::ops::Range<usize> = {start}..{};",
            raw.len()
        )
        .map_err(io::Error::other)?;
    }
    Ok((zlib(&raw)?, ranges))
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed={PATTERNS}");
    println!("cargo:rerun-if-changed={COVERAGE}");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("Missing OUT_DIR"))?);
    fs::write(
        out.join("patterns.bin"),
        pack_patterns(&fs::read(PATTERNS)?)?,
    )?;
    let (data, ranges) = pack_coverage(&fs::read_to_string(COVERAGE)?)?;
    fs::write(out.join("pack_coverage.zlib"), data)?;
    fs::write(out.join("pack_coverage.rs"), ranges)
}
