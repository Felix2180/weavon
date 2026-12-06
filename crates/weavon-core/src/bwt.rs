//! Compact BWT + MTF + RLE0 + adaptive range decoder for embedded data tables.

/// Decompresses a stream written by `weavon_buildutil::bwt_compress`.
///
/// Returns `None` if the header is truncated or inconsistent.
#[inline(never)]
pub fn decompress_bwt(data: &[u8]) -> Option<Vec<u8>> {
    let raw_len = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?) as usize;
    let primary = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) as usize;
    if raw_len == 0 {
        return Some(Vec::new());
    }
    if primary >= raw_len {
        return None;
    }
    let bitmap = data.get(8..40)?;
    let mut alpha = Vec::with_capacity(256);
    for b in 0u16..=255 {
        if (bitmap[usize::from(b >> 3)] & (1u8 << (b & 7))) != 0 {
            alpha.push(b as u8);
        }
    }
    if alpha.is_empty() {
        return None;
    }

    // 1. Order-0 adaptive range decoder + inverse RLE0 + inverse MTF.
    let payload = data.get(40..)?;
    let mut pos = 0usize;
    let mut code = 0u32;
    for _ in 0..4 {
        code = (code << 8) | u32::from(payload.get(pos).copied().unwrap_or(0));
        pos += 1;
    }
    let mut range = 0xFFFF_FFFFu32;
    let alpha_sz = alpha.len() + 1;
    let mut freq = vec![1u16; alpha_sz];
    let mut tot = alpha_sz as u32;

    let mut last = Vec::with_capacity(raw_len);
    let mut run_shift = 0u32;
    let mut run_len = 0usize;
    let mut in_run = false;

    while last.len() + run_len < raw_len {
        let step = range.checked_div(tot)?;
        let target = code.checked_div(step)?.min(tot.saturating_sub(1));
        let mut cum = 0u32;
        let mut sym = 0usize;
        while sym + 1 < alpha_sz {
            let f = u32::from(freq.get(sym).copied().unwrap_or(0));
            if cum + f > target {
                break;
            }
            cum += f;
            sym += 1;
        }
        code -= step * cum;
        range = step * u32::from(freq.get(sym).copied().unwrap_or(0));
        while range < (1 << 24) {
            range <<= 8;
            code = (code << 8) | u32::from(payload.get(pos).copied().unwrap_or(0));
            pos += 1;
        }
        if let Some(f) = freq.get_mut(sym) {
            *f += 8;
        }
        tot += 8;
        if tot >= 16384 {
            tot = 0;
            for v in &mut freq {
                *v = (*v + 1) >> 1;
                tot += u32::from(*v);
            }
        }

        if sym < 2 {
            in_run = true;
            run_len += (sym + 1) << run_shift;
            run_shift += 1;
        } else {
            if in_run {
                let take = run_len.min(raw_len - last.len());
                last.resize(last.len() + take, alpha.first().copied().unwrap_or(0));
                run_len = 0;
                run_shift = 0;
                in_run = false;
                if last.len() >= raw_len {
                    break;
                }
            }
            let idx = sym - 1;
            let byte = *alpha.get(idx)?;
            if let Some(prefix) = alpha.get_mut(..=idx) {
                prefix.rotate_right(1);
            }
            last.push(byte);
        }
    }
    if in_run && last.len() < raw_len {
        let take = run_len.min(raw_len - last.len());
        last.resize(last.len() + take, alpha.first().copied().unwrap_or(0));
    }
    if last.len() != raw_len {
        return None;
    }

    // 2. Inverse BWT via LF-mapping.
    let mut counts = [0u32; 256];
    for &b in &last {
        counts[usize::from(b)] += 1;
    }
    let mut base = [0u32; 256];
    let mut sum = 0u32;
    for i in 0..256 {
        base[i] = sum;
        sum += counts[i];
    }
    let mut lf = Vec::with_capacity(raw_len);
    for &b in &last {
        let slot = &mut base[usize::from(b)];
        lf.push(*slot);
        *slot += 1;
    }
    let mut out = vec![0u8; raw_len];
    let mut idx = primary;
    for slot in out.iter_mut().rev() {
        *slot = *last.get(idx)?;
        idx = *lf.get(idx)? as usize;
    }
    Some(out)
}
