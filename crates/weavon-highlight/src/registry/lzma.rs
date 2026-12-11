/// Decompresses the first `limit` bytes of a clean-room LZMA1 (`lc=2, lp=0, pb=0`)
/// stream written by `build.rs`. Stops as soon as `out.len() >= limit`.
#[inline(never)]
pub(super) fn lzma_decompress_prefix(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    const LC: usize = 2;
    const NUM_STATES: usize = 12;
    const BIT_MODEL_BITS: u32 = 11;
    const PROB_INIT: u16 = 1 << (BIT_MODEL_BITS - 1);
    const MOVE_BITS: u32 = 5;
    const MATCH_MIN_LEN: usize = 2;
    const ALIGN_BITS: u32 = 4;
    const END_POS_MODEL_INDEX: u32 = 14;

    let raw_len = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?) as usize;
    let target_len = limit.min(raw_len);
    if target_len == 0 {
        return Some(Vec::new());
    }
    let payload = data.get(4..)?;
    let mut rpos = 0usize;
    let mut code = 0u32;
    for _ in 0..4 {
        code = (code << 8) | u32::from(payload.get(rpos).copied().unwrap_or(0));
        rpos += 1;
    }
    let range = 0xFFFF_FFFFu32;

    struct Dec<'a> {
        payload: &'a [u8],
        rpos: usize,
        range: u32,
        code: u32,
    }
    impl Dec<'_> {
        fn bit(&mut self, prob: &mut u16) -> u32 {
            let p = u32::from(*prob);
            let bound = (self.range >> BIT_MODEL_BITS) * p;
            let bit = if self.code < bound {
                self.range = bound;
                *prob += ((1 << BIT_MODEL_BITS) - p) as u16 >> MOVE_BITS;
                0
            } else {
                self.range -= bound;
                self.code -= bound;
                *prob -= (p >> MOVE_BITS) as u16;
                1
            };
            if self.range < (1 << 24) {
                self.range <<= 8;
                self.code =
                    (self.code << 8) | u32::from(self.payload.get(self.rpos).copied().unwrap_or(0));
                self.rpos += 1;
            }
            bit
        }

        fn tree(&mut self, probs: &mut [u16], bits: u32) -> u32 {
            let mut sym = 1usize;
            for _ in 0..bits {
                let b = self.bit(&mut probs[sym]) as usize;
                sym = (sym << 1) | b;
            }
            (sym - (1 << bits)) as u32
        }

        fn rev_tree(&mut self, probs: &mut [u16], start: usize, bits: u32) -> u32 {
            let mut m = 1usize;
            let mut res = 0u32;
            for i in 0..bits {
                let b = self.bit(&mut probs[start + m]);
                m = (m << 1) | (b as usize);
                res |= b << i;
            }
            res
        }

        fn len(
            &mut self,
            choice: &mut [u16; 2],
            low: &mut [u16; 8],
            mid: &mut [u16; 8],
            high: &mut [u16; 256],
        ) -> usize {
            let l = if self.bit(&mut choice[0]) == 0 {
                self.tree(low, 3) as usize
            } else if self.bit(&mut choice[1]) == 0 {
                8 + self.tree(mid, 3) as usize
            } else {
                16 + self.tree(high, 8) as usize
            };
            l + MATCH_MIN_LEN
        }
    }

    let mut dec = Dec {
        payload,
        rpos,
        range,
        code,
    };

    let mut is_match = [PROB_INIT; NUM_STATES];
    let mut is_rep = [PROB_INIT; NUM_STATES];
    let mut is_rep_g0 = [PROB_INIT; NUM_STATES];
    let mut is_rep_g1 = [PROB_INIT; NUM_STATES];
    let mut is_rep_g2 = [PROB_INIT; NUM_STATES];
    let mut is_rep0_long = [PROB_INIT; NUM_STATES];
    let mut pos_slot = [[PROB_INIT; 64]; 4];
    let mut spec_pos = [PROB_INIT; 128 - 14 + 1];
    let mut align = [PROB_INIT; 16];
    let mut len_choice = [PROB_INIT; 2];
    let mut len_low = [PROB_INIT; 8];
    let mut len_mid = [PROB_INIT; 8];
    let mut len_high = [PROB_INIT; 256];
    let mut rep_len_choice = [PROB_INIT; 2];
    let mut rep_len_low = [PROB_INIT; 8];
    let mut rep_len_mid = [PROB_INIT; 8];
    let mut rep_len_high = [PROB_INIT; 256];
    let mut lit = vec![PROB_INIT; 0x300 << LC];

    let mut state = 0usize;
    let mut reps = [0usize; 4];
    let mut out = Vec::with_capacity(target_len);

    while out.len() < target_len {
        if dec.bit(&mut is_match[state]) == 0 {
            let prev_byte = out.last().copied().unwrap_or(0);
            let lit_ctx = (usize::from(prev_byte) >> (8 - LC)) * 0x300;
            let mut sym = 1usize;
            if state >= 7 {
                let mut match_byte = u32::from(*out.get(out.len().checked_sub(reps[0] + 1)?)?);
                while sym < 0x100 {
                    let match_bit = (match_byte >> 7) & 1;
                    match_byte <<= 1;
                    let bit = dec.bit(&mut lit[lit_ctx + ((1 + match_bit as usize) << 8) + sym]);
                    sym = (sym << 1) | (bit as usize);
                    if match_bit != bit {
                        break;
                    }
                }
            }
            while sym < 0x100 {
                let bit = dec.bit(&mut lit[lit_ctx + sym]);
                sym = (sym << 1) | (bit as usize);
            }
            out.push(sym as u8);
            state = match state {
                0..=3 => 0,
                4..=9 => state - 3,
                _ => state - 6,
            };
        } else {
            let len = if dec.bit(&mut is_rep[state]) != 0 {
                if dec.bit(&mut is_rep_g0[state]) == 0 {
                    if dec.bit(&mut is_rep0_long[state]) == 0 {
                        let b = *out.get(out.len().checked_sub(reps[0] + 1)?)?;
                        out.push(b);
                        state = if state < 7 { 9 } else { 11 };
                        continue;
                    }
                } else {
                    let d = if dec.bit(&mut is_rep_g1[state]) == 0 {
                        reps[1]
                    } else if dec.bit(&mut is_rep_g2[state]) == 0 {
                        let d = reps[2];
                        reps[2] = reps[1];
                        d
                    } else {
                        let d = reps[3];
                        reps[3] = reps[2];
                        reps[2] = reps[1];
                        d
                    };
                    reps[1] = reps[0];
                    reps[0] = d;
                }
                state = if state < 7 { 8 } else { 11 };
                dec.len(
                    &mut rep_len_choice,
                    &mut rep_len_low,
                    &mut rep_len_mid,
                    &mut rep_len_high,
                )
            } else {
                reps[3] = reps[2];
                reps[2] = reps[1];
                reps[1] = reps[0];
                let l = dec.len(&mut len_choice, &mut len_low, &mut len_mid, &mut len_high);
                state = if state < 7 { 7 } else { 10 };
                let lts = (l - MATCH_MIN_LEN).min(3);
                let slot = dec.tree(&mut pos_slot[lts], 6);
                let dist = if slot < 4 {
                    slot
                } else {
                    let footer = (slot >> 1) - 1;
                    let base = (2 | (slot & 1)) << footer;
                    if slot < END_POS_MODEL_INDEX {
                        base + dec.rev_tree(&mut spec_pos, (base - slot) as usize, footer)
                    } else {
                        let mut direct = 0u32;
                        for _ in 0..(footer - ALIGN_BITS) {
                            dec.range >>= 1;
                            dec.code = dec.code.wrapping_sub(dec.range);
                            let t = 0u32.wrapping_sub(dec.code >> 31);
                            dec.code = dec.code.wrapping_add(dec.range & t);
                            direct = (direct << 1) | (1 - (t & 1));
                            if dec.range < (1 << 24) {
                                dec.range <<= 8;
                                dec.code = (dec.code << 8)
                                    | u32::from(dec.payload.get(dec.rpos).copied().unwrap_or(0));
                                dec.rpos += 1;
                            }
                        }
                        base + (direct << ALIGN_BITS) + dec.rev_tree(&mut align, 0, ALIGN_BITS)
                    }
                };
                reps[0] = dist as usize;
                l
            };
            let dist = reps[0] + 1;
            if dist > out.len() {
                return None;
            }
            let take = len.min(target_len - out.len());
            for _ in 0..take {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
    Some(out)
}
