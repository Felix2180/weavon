//! Packs the source collation table into columns and compresses them with zlib.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::ZlibEncoder;

#[path = "src/collate/legacy.rs"]
mod legacy;

fn varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 128 {
        out.push(value as u8 | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

fn signed_delta(out: &mut Vec<u8>, prev: &mut u32, value: u32, offset: u32) {
    let delta = i64::from(value) - i64::from(*prev);
    varint(out, ((delta << 1) ^ (delta >> 63)) as u32 + offset);
    *prev = value;
}

fn pack(mut source: legacy::Legacy) -> Option<Vec<u8>> {
    // Sorting by sequence and element counts makes both columns more regular.
    source.entries.sort_by(|a, b| {
        (a.code_points.len(), a.weights.len(), &a.code_points).cmp(&(
            b.code_points.len(),
            b.weights.len(),
            &b.code_points,
        ))
    });
    let mut lengths = Vec::new();
    let mut starts = Vec::new();
    let mut tails = Vec::new();
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    let mut tertiary = Vec::new();
    let (mut prev_start, mut prev_primary) = (0, 0);
    for entry in source.entries {
        let (&start, tail) = entry.code_points.split_first()?;
        let cp_count = u8::try_from(entry.code_points.len()).ok()?;
        let weight_count = u8::try_from(entry.weights.len()).ok()?;
        if cp_count > 7 || weight_count > 31 {
            return None;
        }
        lengths.push((cp_count << 5) | weight_count);
        signed_delta(&mut starts, &mut prev_start, start, 0);
        for &cp in tail {
            varint(&mut tails, cp);
        }
        for (l1, l2, l3) in entry.weights {
            if l1 == 0 {
                primary.push(0);
            } else {
                signed_delta(&mut primary, &mut prev_primary, u32::from(l1), 1);
            }
            varint(&mut secondary, u32::from(l2));
            tertiary.push(l3);
        }
    }

    source.decompositions.sort_unstable_by_key(|&(cp, _)| cp);
    let mut decomp_starts = Vec::new();
    let mut decomp_lengths = Vec::new();
    let mut decomp_values = Vec::new();
    let (mut prev_start, mut prev_value) = (0, 0);
    for (cp, values) in source.decompositions {
        varint(&mut decomp_starts, cp - prev_start);
        prev_start = cp;
        decomp_lengths.push(u8::try_from(values.len()).ok()?);
        for value in values {
            signed_delta(&mut decomp_values, &mut prev_value, value, 0);
        }
    }

    source.classes.sort_unstable_by_key(|&(cp, _)| cp);
    let mut class_starts = Vec::new();
    let mut class_values = Vec::new();
    let mut prev_start = 0;
    for (cp, class) in source.classes {
        varint(&mut class_starts, cp - prev_start);
        prev_start = cp;
        class_values.push(class);
    }

    let mut packed = b"RDUCET2\0".to_vec();
    for column in [
        lengths,
        starts,
        tails,
        primary,
        secondary,
        tertiary,
        decomp_lengths,
        decomp_starts,
        decomp_values,
        class_values,
        class_starts,
    ] {
        packed.extend(u32::try_from(column.len()).ok()?.to_le_bytes());
        packed.extend(column);
    }
    Some(packed)
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=src/collate/ducet.bin");
    println!("cargo:rerun-if-changed=src/collate/legacy.rs");
    let manifest = env::var_os("CARGO_MANIFEST_DIR")
        .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?;
    let data = fs::read(PathBuf::from(manifest).join("src/collate/ducet.bin"))?;
    let packed = legacy::read(&data)
        .and_then(pack)
        .ok_or_else(|| io::Error::other("Cannot pack the DUCET table"))?;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&packed)?;
    let out = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?;
    fs::write(PathBuf::from(out).join("ducet.zlib"), encoder.finish()?)
}
