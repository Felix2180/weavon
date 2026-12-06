//! A scan of 8 bytes at a time for the bytes that end the plain part of a
//! JSON string: `"`, `\` and the control characters below 0x20.
//!
//! The scan reads each group of 8 bytes as one `u64` (SWAR: SIMD within a
//! register). The code is safe Rust and gives the same index as a scan of
//! one byte at a time.

/// The byte 0x01 in each of the 8 bytes.
const ONES: u64 = u64::from_ne_bytes([0x01; 8]);
/// The byte 0x80 in each of the 8 bytes.
const HIGHS: u64 = u64::from_ne_bytes([0x80; 8]);

/// Returns `true` for `"`, `\` and a control character below 0x20.
#[inline]
pub(super) fn is_special(byte: u8) -> bool {
    byte < 0x20 || byte == b'"' || byte == b'\\'
}

/// Returns a word with the high bit set in each byte of `word` that is
/// below 0x20 or equal to `"` or `\`. A byte from 0x80 never matches. A
/// bit above the first match can be set without a match, so a caller uses
/// the word only to find a group with a match.
#[inline]
fn special_bits(word: u64) -> u64 {
    let below_space = word.wrapping_sub(ONES * 0x20);
    let quote = word ^ (ONES * u64::from(b'"'));
    let backslash = word ^ (ONES * u64::from(b'\\'));
    (below_space | quote.wrapping_sub(ONES) & !quote | backslash.wrapping_sub(ONES) & !backslash)
        & !word
        & HIGHS
}

/// Returns `true` if any byte in `bytes` is `"`, `\` or `< 0x20`.
///
/// Uses branchless packed SWAR loads for short slices (`< 8` bytes, which make
/// up over 90% of Pandoc `Str` nodes) and 8-byte SWAR chunks with an
/// overlapping tail load for longer slices.
#[inline]
pub(super) fn has_special(bytes: &[u8]) -> bool {
    let len = bytes.len();
    if len >= 8 {
        return has_special_long(bytes);
    }
    if len >= 4 {
        let word = u64::from_ne_bytes([
            bytes[0],
            bytes[1],
            bytes[2],
            bytes[3],
            bytes[len - 4],
            bytes[len - 3],
            bytes[len - 2],
            bytes[len - 1],
        ]);
        return special_bits(word) != 0;
    }
    if len == 0 {
        return false;
    }
    let word = u64::from_ne_bytes([
        bytes[0],
        bytes[len >> 1],
        bytes[len - 1],
        b' ',
        b' ',
        b' ',
        b' ',
        b' ',
    ]);
    special_bits(word) != 0
}

#[inline(never)]
fn has_special_long(bytes: &[u8]) -> bool {
    let (chunks, remainder) = bytes.as_chunks::<8>();
    let mut acc = 0u64;
    for chunk in chunks {
        acc |= special_bits(u64::from_ne_bytes(*chunk));
    }
    if !remainder.is_empty() {
        let tail = &bytes[bytes.len() - 8..];
        let word = u64::from_ne_bytes([
            tail[0], tail[1], tail[2], tail[3], tail[4], tail[5], tail[6], tail[7],
        ]);
        acc |= special_bits(word);
    }
    acc != 0
}

/// Returns the index of the first special byte of `bytes` at or after
/// `from`.
#[inline]
pub(super) fn find_special(bytes: &[u8], from: usize) -> Option<usize> {
    let rest = bytes.get(from..)?;
    if rest.len() < 8 {
        for (i, &byte) in rest.iter().enumerate() {
            if is_special(byte) {
                return Some(from + i);
            }
        }
        return None;
    }
    let (chunks, remainder) = rest.as_chunks::<8>();
    let mut offset = from;
    for chunk in chunks {
        let mask = special_bits(u64::from_ne_bytes(*chunk));
        if mask != 0 {
            #[cfg(target_endian = "little")]
            {
                return Some(offset + ((mask.trailing_zeros() as usize) >> 3));
            }
            #[cfg(not(target_endian = "little"))]
            if let Some(index) = chunk.iter().position(|&byte| is_special(byte)) {
                return Some(offset + index);
            }
        }
        offset += 8;
    }
    for (i, &byte) in remainder.iter().enumerate() {
        if is_special(byte) {
            return Some(offset + i);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow(bytes: &[u8], from: usize) -> Option<usize> {
        bytes
            .get(from..)?
            .iter()
            .position(|&byte| is_special(byte))
            .map(|index| from + index)
    }

    #[test]
    fn the_scan_agrees_with_a_scan_of_one_byte_at_a_time() {
        // Each byte value at each position of a 19-byte text, on a
        // background of plain ASCII and of UTF-8 lead and continuation bytes.
        for background in [b'a', 0x80, 0xC3, 0xFF, 0x21, 0x1F + 1, 0x5B, 0x5D] {
            for position in 0..19 {
                for value in 0..=255u8 {
                    let mut bytes = vec![background; 19];
                    bytes[position] = value;
                    for from in [0, 1, 7, 8, 9, 18, 19, 20] {
                        assert_eq!(
                            find_special(&bytes, from),
                            slow(&bytes, from),
                            "{background} {position} {value} {from}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_special_byte_matches_and_no_other_byte_does() {
        for value in 0..=255u8 {
            let word = u64::from_ne_bytes([value; 8]);
            assert_eq!(special_bits(word) != 0, is_special(value), "{value}");
        }
    }

    #[test]
    fn has_special_agrees_with_byte_scan_across_all_lengths() {
        assert!(!has_special(b""));
        for len in 1..=25 {
            for background in [b'a', 0x20, 0x7F, 0x80, 0xC3, 0xFF] {
                let clean = vec![background; len];
                assert!(!has_special(&clean), "{len} {background}");
                for pos in 0..len {
                    for value in [
                        0x00, 0x09, 0x0A, 0x0D, 0x1F, 0x20, b'"', b'\\', b'/', 0x7F, 0x80,
                    ] {
                        let mut bytes = vec![background; len];
                        bytes[pos] = value;
                        assert_eq!(
                            has_special(&bytes),
                            is_special(value),
                            "{len} {background} {pos} {value}"
                        );
                    }
                }
            }
        }
    }
}
