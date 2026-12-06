//! Pure-Rust image decoders for CMYK/oversized JPEG, GIF, and WebP.

use weavon_core::Context;

use super::image::{ColorSpace, Failure, MAX_DIMENSION, MAX_IMAGE_BYTES, skip, skip_str};

pub(super) const MAX_INPUT_DIMENSION: u32 = 32_768;
pub(super) const MAX_INPUT_PIXELS: usize = 256_000_000;

pub(super) struct DecodedImage {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) color_space: ColorSpace,
    pub(super) color: Vec<u8>,
    pub(super) alpha: Option<Vec<u8>>,
}

pub(super) fn check_input_dimensions(width: u32, height: u32) -> Result<(), Failure> {
    if width == 0 || height == 0 {
        return skip("the image has no pixels");
    }
    if width > MAX_INPUT_DIMENSION || height > MAX_INPUT_DIMENSION {
        return skip(format!(
            "the image is {width} x {height} pixels, and the limit is {MAX_INPUT_DIMENSION} pixels for each side"
        ));
    }
    let pixels = (width as usize).checked_mul(height as usize);
    if pixels.is_none_or(|p| p > MAX_INPUT_PIXELS) {
        return skip(format!(
            "the image is {width} x {height} pixels, exceeding the {MAX_INPUT_PIXELS}-pixel input limit"
        ));
    }
    Ok(())
}

/// Computes output dimensions fitting within `MAX_DIMENSION` per side and
/// `max_bytes` total decoded output (`out_channels + has_alpha` bytes/pixel).
pub(super) fn target_dimensions(
    width: u32,
    height: u32,
    out_channels: usize,
    has_alpha: bool,
    max_bytes: usize,
) -> Result<(u32, u32), Failure> {
    let bpp = out_channels + usize::from(has_alpha);
    let cap = max_bytes.min(MAX_IMAGE_BYTES);
    if cap < bpp {
        return skip(format!(
            "the decoded image needs more than {MAX_IMAGE_BYTES} bytes"
        ));
    }
    let mut scale = 1.0f64;
    if width > MAX_DIMENSION {
        scale = scale.min(f64::from(MAX_DIMENSION) / f64::from(width));
    }
    if height > MAX_DIMENSION {
        scale = scale.min(f64::from(MAX_DIMENSION) / f64::from(height));
    }
    let mut dst_w = ((f64::from(width) * scale).floor() as u32).clamp(1, MAX_DIMENSION);
    let mut dst_h = ((f64::from(height) * scale).floor() as u32).clamp(1, MAX_DIMENSION);
    let needed = (dst_w as usize)
        .saturating_mul(dst_h as usize)
        .saturating_mul(bpp);
    if needed > cap {
        let ratio = (cap as f64 / needed as f64).sqrt();
        dst_w = ((f64::from(dst_w) * ratio).floor() as u32).max(1);
        dst_h = ((f64::from(dst_h) * ratio).floor() as u32).max(1);
        while (dst_w as usize)
            .saturating_mul(dst_h as usize)
            .saturating_mul(bpp)
            > cap
        {
            if dst_w >= dst_h && dst_w > 1 {
                dst_w -= 1;
            } else if dst_h > 1 {
                dst_h -= 1;
            } else {
                break;
            }
        }
    }
    Ok((dst_w, dst_h))
}

/// Box-averages a decoded image buffer to `(dst_w, dst_h)` when smaller.
pub(super) fn downscale_buffers(
    src_w: u32,
    src_h: u32,
    channels: usize,
    color: Vec<u8>,
    alpha: Option<Vec<u8>>,
    dst_w: u32,
    dst_h: u32,
) -> (Vec<u8>, Option<Vec<u8>>) {
    if src_w == dst_w && src_h == dst_h {
        return (color, alpha);
    }
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut out_color = vec![0u8; dw * dh * channels];
    let mut out_alpha = alpha.as_ref().map(|_| vec![0u8; dw * dh]);
    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = ((dy + 1) * sh / dh).max(y0 + 1).min(sh);
        for dx in 0..dw {
            let x0 = dx * sw / dw;
            let x1 = ((dx + 1) * sw / dw).max(x0 + 1).min(sw);
            let mut sum = [0u64; 3];
            let mut sum_a = 0u64;
            let mut count = 0u64;
            for sy in y0..y1 {
                let row = sy * sw;
                for sx in x0..x1 {
                    let idx = (row + sx) * channels;
                    for (c, slot) in sum.iter_mut().take(channels).enumerate() {
                        *slot += u64::from(color.get(idx + c).copied().unwrap_or(0));
                    }
                    if let Some(a) = &alpha {
                        sum_a += u64::from(a.get(row + sx).copied().unwrap_or(255));
                    }
                    count += 1;
                }
            }
            let out_idx = (dy * dw + dx) * channels;
            for (c, &s) in sum.iter().take(channels).enumerate() {
                out_color[out_idx + c] = ((s + count / 2) / count.max(1)) as u8;
            }
            if let Some(oa) = out_alpha.as_mut() {
                oa[dy * dw + dx] = ((sum_a + count / 2) / count.max(1)) as u8;
            }
        }
    }
    (out_color, out_alpha)
}

// GIF decoder (GIF87a / GIF89a)

pub(super) fn is_gif(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
}

pub(super) fn decode_gif(
    bytes: &[u8],
    context: &Context,
    max_bytes: usize,
) -> Result<DecodedImage, Failure> {
    if bytes.len() < 13 || !is_gif(bytes) {
        return skip("the GIF header is invalid");
    }
    let width = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    let height = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    check_input_dimensions(width, height)?;
    let (dst_w, dst_h) = target_dimensions(width, height, 3, true, max_bytes)?;
    let packed = bytes[10];
    let has_gct = (packed & 0x80) != 0;
    let gct_size = 1usize << ((packed & 0x07) + 1);
    let mut pos = 13usize;
    let gct = if has_gct {
        let len = gct_size * 3;
        let Some(slice) = bytes.get(pos..pos + len) else {
            return skip("the GIF global color table is truncated");
        };
        pos += len;
        Some(slice)
    } else {
        None
    };

    let mut transparent_idx: Option<u8> = None;
    let mut blocks_seen = 0usize;
    while pos < bytes.len() {
        blocks_seen += 1;
        if blocks_seen.is_multiple_of(256) {
            context.check_deadline()?;
        }
        match bytes[pos] {
            0x3B => break,
            0x21 => {
                pos += 1;
                let Some(&label) = bytes.get(pos) else {
                    return skip("the GIF extension is truncated");
                };
                pos += 1;
                if label == 0xF9 {
                    let Some(&sz) = bytes.get(pos) else {
                        return skip("the GIF graphics control extension is truncated");
                    };
                    pos += 1;
                    if sz >= 4
                        && let Some(ext) = bytes.get(pos..pos + usize::from(sz))
                    {
                        transparent_idx = if (ext[0] & 0x01) != 0 {
                            Some(ext[3])
                        } else {
                            None
                        };
                    }
                    pos = pos.saturating_add(usize::from(sz));
                }
                pos = skip_gif_subblocks(bytes, pos)?;
            }
            0x2C => {
                if bytes.len().saturating_sub(pos) < 10 {
                    return skip("the GIF image descriptor is truncated");
                }
                let left = usize::from(u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]));
                let top = usize::from(u16::from_le_bytes([bytes[pos + 3], bytes[pos + 4]]));
                let img_w = usize::from(u16::from_le_bytes([bytes[pos + 5], bytes[pos + 6]]));
                let img_h = usize::from(u16::from_le_bytes([bytes[pos + 7], bytes[pos + 8]]));
                let img_packed = bytes[pos + 9];
                pos += 10;
                let has_lct = (img_packed & 0x80) != 0;
                let interlaced = (img_packed & 0x40) != 0;
                let lct = if has_lct {
                    let len = (1usize << ((img_packed & 0x07) + 1)) * 3;
                    let Some(slice) = bytes.get(pos..pos + len) else {
                        return skip("the GIF local color table is truncated");
                    };
                    pos += len;
                    Some(slice)
                } else {
                    None
                };
                let Some(palette) = lct.or(gct) else {
                    return skip("the GIF frame has no color table");
                };
                let Some(&min_code_size) = bytes.get(pos) else {
                    return skip("the GIF image data is truncated");
                };
                pos += 1;
                if !(2..=8).contains(&min_code_size) {
                    return skip(format!("invalid GIF LZW code size {min_code_size}"));
                }
                let mut lzw_data = Vec::new();
                while let Some(&sub_len) = bytes.get(pos) {
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    let n = usize::from(sub_len);
                    let Some(chunk) = bytes.get(pos..pos + n) else {
                        return skip("the GIF image sub-block is truncated");
                    };
                    lzw_data.extend_from_slice(chunk);
                    pos += n;
                }
                let expected_pixels = img_w.saturating_mul(img_h);
                if expected_pixels == 0 || expected_pixels > MAX_INPUT_PIXELS {
                    return skip("the GIF frame dimensions are invalid");
                }
                let indices = gif_lzw_decode(&lzw_data, min_code_size, expected_pixels, context)?;
                let w = width as usize;
                let h = height as usize;
                let mut color = vec![0u8; w * h * 3];
                let mut alpha = transparent_idx.map(|_| vec![0u8; w * h]);
                let mut any_transparent = false;
                let mut src_row = 0usize;
                let passes: &[(usize, usize)] = if interlaced {
                    &[(0, 8), (4, 8), (2, 4), (1, 2)]
                } else {
                    &[(0, 1)]
                };
                for &(start_y, step_y) in passes {
                    let mut ly = start_y;
                    while ly < img_h {
                        let dy = top + ly;
                        if dy < h {
                            for lx in 0..img_w {
                                let dx = left + lx;
                                if dx >= w {
                                    continue;
                                }
                                let idx = indices.get(src_row * img_w + lx).copied().unwrap_or(0);
                                let dst = dy * w + dx;
                                if transparent_idx == Some(idx) {
                                    any_transparent = true;
                                    if let Some(a) = alpha.as_mut() {
                                        a[dst] = 0;
                                    }
                                } else {
                                    let p = usize::from(idx) * 3;
                                    if let Some(rgb) = palette.get(p..p + 3) {
                                        color[dst * 3..dst * 3 + 3].copy_from_slice(rgb);
                                    }
                                    if let Some(a) = alpha.as_mut() {
                                        a[dst] = 255;
                                    }
                                }
                            }
                        }
                        src_row += 1;
                        ly += step_y;
                    }
                }
                let alpha = if any_transparent { alpha } else { None };
                let (color, alpha) =
                    downscale_buffers(width, height, 3, color, alpha, dst_w, dst_h);
                return Ok(DecodedImage {
                    width: dst_w,
                    height: dst_h,
                    color_space: ColorSpace::Rgb,
                    color,
                    alpha,
                });
            }
            _ => pos += 1,
        }
    }
    skip("the GIF file contains no image frames")
}

fn skip_gif_subblocks(bytes: &[u8], mut pos: usize) -> Result<usize, Failure> {
    while let Some(&len) = bytes.get(pos) {
        pos += 1;
        if len == 0 {
            return Ok(pos);
        }
        pos = pos
            .checked_add(usize::from(len))
            .filter(|&p| p <= bytes.len())
            .ok_or_else(|| skip_str("the GIF sub-block is truncated".to_owned()))?;
    }
    Ok(pos)
}

fn gif_lzw_decode(
    data: &[u8],
    min_code_size: u8,
    max_pixels: usize,
    context: &Context,
) -> Result<Vec<u8>, Failure> {
    let clear = 1u16 << min_code_size;
    let eoi = clear + 1;
    let mut code_size = min_code_size + 1;
    let mut next_code = eoi + 1;
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    for i in 0..clear {
        suffix[usize::from(i)] = i as u8;
    }
    let mut out = Vec::with_capacity(max_pixels.min(262_144));
    let mut stack = Vec::with_capacity(4096);
    let mut bit_buf = 0u32;
    let mut bit_count = 0u8;
    let mut byte_pos = 0usize;
    let mut prev_code: Option<u16> = None;
    let mut first_char = 0u8;
    let mut iter = 0usize;

    loop {
        iter += 1;
        if iter.is_multiple_of(8192) {
            context.check_deadline()?;
        }
        while bit_count < code_size {
            let Some(&b) = data.get(byte_pos) else {
                break;
            };
            byte_pos += 1;
            bit_buf |= u32::from(b) << bit_count;
            bit_count += 8;
        }
        if bit_count < code_size {
            break;
        }
        let code = (bit_buf & ((1u32 << code_size) - 1)) as u16;
        bit_buf >>= code_size;
        bit_count -= code_size;

        if code == clear {
            code_size = min_code_size + 1;
            next_code = eoi + 1;
            prev_code = None;
            continue;
        }
        if code == eoi {
            break;
        }
        let mut cur = code;
        stack.clear();
        if cur >= next_code {
            if cur == next_code
                && let Some(prev) = prev_code
            {
                stack.push(first_char);
                cur = prev;
            } else {
                return skip("corrupt GIF LZW code stream");
            }
        }
        let mut steps = 0usize;
        while cur >= clear {
            steps += 1;
            if steps > 4096 {
                return skip("cyclic GIF LZW dictionary");
            }
            stack.push(suffix[usize::from(cur)]);
            cur = prefix[usize::from(cur)];
        }
        first_char = suffix[usize::from(cur)];
        stack.push(first_char);
        for &pixel in stack.iter().rev() {
            if out.len() >= max_pixels {
                return Ok(out);
            }
            out.push(pixel);
        }
        if let Some(prev) = prev_code
            && next_code < 4096
        {
            prefix[usize::from(next_code)] = prev;
            suffix[usize::from(next_code)] = first_char;
            next_code += 1;
            if next_code == (1u16 << code_size) && code_size < 12 {
                code_size += 1;
            }
        }
        prev_code = Some(code);
        if out.len() >= max_pixels {
            break;
        }
    }
    Ok(out)
}

// Pure-Rust JPEG decoder (baseline SOF0 + progressive SOF2, CMYK/YCCK/RGB/Gray)

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Default)]
struct HuffTable {
    codes: Vec<(u16, u8, u8)>, // (code, len, symbol)
    max_code: [i32; 17],
    min_code: [i32; 17],
    val_offset: [usize; 17],
    values: Vec<u8>,
}

impl HuffTable {
    fn build(counts: &[u8; 16], symbols: &[u8]) -> Result<Self, Failure> {
        let mut table = HuffTable {
            codes: Vec::with_capacity(symbols.len()),
            max_code: [-1; 17],
            min_code: [0; 17],
            val_offset: [0; 17],
            values: symbols.to_vec(),
        };
        let mut code = 0i32;
        let mut sym_idx = 0usize;
        for bits in 1..=16usize {
            let count = usize::from(counts[bits - 1]);
            table.min_code[bits] = code;
            table.val_offset[bits] = sym_idx;
            for _ in 0..count {
                let Some(&sym) = symbols.get(sym_idx) else {
                    return skip("truncated JPEG Huffman table");
                };
                table.codes.push((code as u16, bits as u8, sym));
                code += 1;
                sym_idx += 1;
            }
            table.max_code[bits] = if count > 0 { code - 1 } else { -1 };
            code <<= 1;
        }
        Ok(table)
    }
}

struct JpegBits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits: u8,
    hit_marker: Option<u8>,
}

impl<'a> JpegBits<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        JpegBits {
            data,
            pos,
            buf: 0,
            bits: 0,
            hit_marker: None,
        }
    }

    fn refill(&mut self) {
        while self.bits <= 24 {
            if self.hit_marker.is_some() {
                return;
            }
            let Some(&b) = self.data.get(self.pos) else {
                return;
            };
            self.pos += 1;
            if b == 0xFF {
                while self.data.get(self.pos) == Some(&0xFF) {
                    self.pos += 1;
                }
                match self.data.get(self.pos).copied() {
                    Some(0x00) => {
                        self.pos += 1;
                        self.buf = (self.buf << 8) | 0xFF;
                        self.bits += 8;
                    }
                    Some(m) => {
                        self.pos += 1;
                        self.hit_marker = Some(m);
                        return;
                    }
                    None => return,
                }
            } else {
                self.buf = (self.buf << 8) | u32::from(b);
                self.bits += 8;
            }
        }
    }

    fn read_bits(&mut self, n: u8) -> Result<u16, Failure> {
        if n == 0 {
            return Ok(0);
        }
        self.refill();
        if self.bits < n {
            let pad = n - self.bits;
            let val = if self.bits == 0 {
                0
            } else {
                self.buf & ((1u32 << self.bits) - 1)
            };
            self.bits = 0;
            return Ok(((val << pad) & 0xFFFF) as u16);
        }
        self.bits -= n;
        let val = (self.buf >> self.bits) & ((1u32 << n) - 1);
        Ok(val as u16)
    }

    fn decode_huff(&mut self, table: &HuffTable) -> Result<u8, Failure> {
        let mut code = 0i32;
        for bits in 1..=16usize {
            let bit = i32::from(self.read_bits(1)?);
            code = (code << 1) | bit;
            if table.max_code[bits] >= 0 && code <= table.max_code[bits] {
                let idx = table.val_offset[bits] + (code - table.min_code[bits]) as usize;
                return table
                    .values
                    .get(idx)
                    .copied()
                    .ok_or_else(|| skip_str("invalid JPEG Huffman symbol".to_owned()));
            }
        }
        skip("invalid JPEG Huffman code")
    }

    fn receive_extend(&mut self, n: u8) -> Result<i16, Failure> {
        if n == 0 {
            return Ok(0);
        }
        let v = i32::from(self.read_bits(n)?);
        let threshold = 1i32 << (n - 1);
        if v < threshold {
            Ok((v - ((1i32 << n) - 1)) as i16)
        } else {
            Ok(v as i16)
        }
    }

    fn consume_restart(&mut self) {
        self.buf = 0;
        self.bits = 0;
        if let Some(m) = self.hit_marker {
            if (0xD0..=0xD7).contains(&m) {
                self.hit_marker = None;
                return;
            }
            return;
        }
        while let Some(&b) = self.data.get(self.pos) {
            if b == 0xFF {
                let mut next_pos = self.pos + 1;
                while self.data.get(next_pos) == Some(&0xFF) {
                    next_pos += 1;
                }
                if let Some(&m) = self.data.get(next_pos) {
                    if (0xD0..=0xD7).contains(&m) {
                        self.pos = next_pos + 1;
                        return;
                    }
                    if m != 0x00 {
                        return;
                    }
                }
            }
            self.pos += 1;
        }
    }

    fn advance_to_next_marker(&mut self) -> usize {
        if let Some(m) = self.hit_marker
            && m != 0x00
        {
            return self.pos.saturating_sub(2);
        }
        while self.pos < self.data.len() {
            if self.data[self.pos] == 0xFF {
                let mut next = self.pos + 1;
                while self.data.get(next) == Some(&0xFF) {
                    next += 1;
                }
                match self.data.get(next).copied() {
                    Some(0x00) => {
                        self.pos = next + 1;
                        continue;
                    }
                    Some(0xD0..=0xD7) => {
                        self.pos = next + 1;
                        continue;
                    }
                    Some(_) => return next - 1,
                    None => return self.data.len(),
                }
            }
            self.pos += 1;
        }
        self.data.len()
    }
}

#[derive(Clone)]
struct JpegComp {
    id: u8,
    h: usize,
    v: usize,
    qt: usize,
    blocks_w: usize,
    blocks_h: usize,
    coeffs: Vec<[i16; 64]>,
}

pub(super) fn decode_jpeg(
    bytes: &[u8],
    context: &Context,
    max_bytes: usize,
) -> Result<DecodedImage, Failure> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return skip("the JPEG file is invalid");
    }
    let mut pos = 2usize;
    let mut qtables: [Option<[u16; 64]>; 4] = [None; 4];
    let mut dc_tables: [Option<HuffTable>; 4] = [None, None, None, None];
    let mut ac_tables: [Option<HuffTable>; 4] = [None, None, None, None];
    let mut restart_interval = 0usize;
    let mut adobe_transform: Option<u8> = None;
    let mut progressive = false;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut comps: Vec<JpegComp> = Vec::new();
    let mut max_h = 1usize;
    let mut max_v = 1usize;
    let mut scans_decoded = 0usize;

    while pos < bytes.len() {
        context.check_deadline()?;
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else {
            break;
        };
        pos += 1;
        match marker {
            0xD9 => break,
            0x01 | 0xD0..=0xD7 => continue,
            0x00 | 0xD8 => return skip("the JPEG file has an invalid marker"),
            _ => {}
        }
        let Some(len_pair) = bytes.get(pos..pos + 2) else {
            return skip("the JPEG file is truncated");
        };
        let seg_len = usize::from(u16::from_be_bytes([len_pair[0], len_pair[1]]));
        if seg_len < 2 || pos + seg_len > bytes.len() {
            return skip("the JPEG segment is truncated");
        }
        let seg = &bytes[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            0xDB => {
                let mut i = 0usize;
                while i < seg.len() {
                    let info = seg[i];
                    i += 1;
                    let prec = info >> 4;
                    let id = usize::from(info & 0x0F);
                    if id >= 4 {
                        return skip("invalid JPEG quantization table id");
                    }
                    let mut qt = [0u16; 64];
                    if prec == 0 {
                        if i + 64 > seg.len() {
                            return skip("truncated JPEG DQT");
                        }
                        for k in 0..64 {
                            qt[ZIGZAG[k]] = u16::from(seg[i + k]);
                        }
                        i += 64;
                    } else {
                        if i + 128 > seg.len() {
                            return skip("truncated JPEG 16-bit DQT");
                        }
                        for k in 0..64 {
                            qt[ZIGZAG[k]] =
                                u16::from_be_bytes([seg[i + 2 * k], seg[i + 2 * k + 1]]);
                        }
                        i += 128;
                    }
                    qtables[id] = Some(qt);
                }
            }
            0xC4 => {
                let mut i = 0usize;
                while i < seg.len() {
                    let info = seg[i];
                    i += 1;
                    let tc = info >> 4;
                    let th = usize::from(info & 0x0F);
                    if th >= 4 || i + 16 > seg.len() {
                        return skip("invalid JPEG DHT");
                    }
                    let mut counts = [0u8; 16];
                    counts.copy_from_slice(&seg[i..i + 16]);
                    i += 16;
                    let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
                    if i + total > seg.len() {
                        return skip("truncated JPEG DHT symbols");
                    }
                    let table = HuffTable::build(&counts, &seg[i..i + total])?;
                    i += total;
                    if tc == 0 {
                        dc_tables[th] = Some(table);
                    } else {
                        ac_tables[th] = Some(table);
                    }
                }
            }
            0xDD => {
                if seg.len() < 2 {
                    return skip("truncated JPEG DRI");
                }
                restart_interval = usize::from(u16::from_be_bytes([seg[0], seg[1]]));
            }
            0xEE if seg.len() >= 12 && seg.starts_with(b"Adobe") => {
                adobe_transform = Some(seg[11]);
            }
            0xC0 | 0xC2 => {
                if !comps.is_empty() {
                    return skip("the JPEG file has more than one frame");
                }
                progressive = marker == 0xC2;
                if seg.len() < 6 || seg[0] != 8 {
                    return skip("unsupported JPEG precision or truncated SOF");
                }
                height = u32::from(u16::from_be_bytes([seg[1], seg[2]]));
                width = u32::from(u16::from_be_bytes([seg[3], seg[4]]));
                check_input_dimensions(width, height)?;
                let nf = usize::from(seg[5]);
                if !matches!(nf, 1 | 3 | 4) || seg.len() < 6 + 3 * nf {
                    return skip("unsupported JPEG component count");
                }
                max_h = 1;
                max_v = 1;
                for c in 0..nf {
                    let id = seg[6 + 3 * c];
                    let sf = seg[6 + 3 * c + 1];
                    let h = usize::from(sf >> 4);
                    let v = usize::from(sf & 0x0F);
                    let qt = usize::from(seg[6 + 3 * c + 2]);
                    if h == 0 || h > 4 || v == 0 || v > 4 || qt >= 4 {
                        return skip("invalid JPEG sampling factors");
                    }
                    max_h = max_h.max(h);
                    max_v = max_v.max(v);
                    comps.push(JpegComp {
                        id,
                        h,
                        v,
                        qt,
                        blocks_w: 0,
                        blocks_h: 0,
                        coeffs: Vec::new(),
                    });
                }
                let mcu_cols = (width as usize).div_ceil(max_h * 8);
                let mcu_rows = (height as usize).div_ceil(max_v * 8);
                let mut total_blocks = 0usize;
                for comp in &mut comps {
                    comp.blocks_w = mcu_cols * comp.h;
                    comp.blocks_h = mcu_rows * comp.v;
                    let n = comp.blocks_w.saturating_mul(comp.blocks_h);
                    total_blocks = total_blocks.saturating_add(n);
                    if total_blocks > 2_000_000 {
                        return skip("the JPEG image exceeds the internal decode memory cap");
                    }
                    comp.coeffs = vec![[0i16; 64]; n];
                }
            }
            0xDA => {
                if comps.is_empty() {
                    return skip("JPEG SOS before SOF");
                }
                if seg.is_empty() {
                    return skip("truncated JPEG SOS");
                }
                let ns = usize::from(seg[0]);
                if ns == 0 || seg.len() < 1 + 2 * ns + 3 {
                    return skip("truncated JPEG SOS header");
                }
                let mut scan_comps = Vec::with_capacity(ns);
                for i in 0..ns {
                    let cid = seg[1 + 2 * i];
                    let td_ta = seg[1 + 2 * i + 1];
                    let td = usize::from(td_ta >> 4);
                    let ta = usize::from(td_ta & 0x0F);
                    let Some(cidx) = comps.iter().position(|c| c.id == cid) else {
                        return skip("JPEG SOS references unknown component");
                    };
                    if td >= 4 || ta >= 4 {
                        return skip("invalid JPEG Huffman table selector");
                    }
                    scan_comps.push((cidx, td, ta));
                }
                let ss = usize::from(seg[1 + 2 * ns]);
                let se = usize::from(seg[1 + 2 * ns + 1]);
                let ah_al = seg[1 + 2 * ns + 2];
                let ah = ah_al >> 4;
                let al = ah_al & 0x0F;
                if ss > se || se >= 64 {
                    return skip("invalid JPEG spectral selection");
                }
                let mut bits = JpegBits::new(bytes, pos);
                decode_jpeg_scan(
                    &mut bits,
                    &mut comps,
                    &scan_comps,
                    &dc_tables,
                    &ac_tables,
                    max_h,
                    max_v,
                    width as usize,
                    height as usize,
                    restart_interval,
                    progressive,
                    ss,
                    se,
                    ah,
                    al,
                    context,
                )?;
                scans_decoded += 1;
                pos = bits.advance_to_next_marker();
            }
            _ => {}
        }
    }

    if comps.is_empty() || scans_decoded == 0 {
        return skip("the JPEG file has no decodable scan");
    }

    let out_channels = if comps.len() == 1 { 1 } else { 3 };
    let (dst_w, dst_h) = target_dimensions(width, height, out_channels, false, max_bytes)?;

    // Inverse DCT per component plane.
    let mut planes: Vec<(usize, usize, Vec<u8>)> = Vec::with_capacity(comps.len());
    for comp in &comps {
        let Some(qt) = qtables[comp.qt] else {
            return skip("JPEG component references missing quantization table");
        };
        let pw = comp.blocks_w * 8;
        let ph = comp.blocks_h * 8;
        let mut plane = vec![0u8; pw * ph];
        for by in 0..comp.blocks_h {
            if by.is_multiple_of(32) {
                context.check_deadline()?;
            }
            for bx in 0..comp.blocks_w {
                let coeffs = &comp.coeffs[by * comp.blocks_w + bx];
                let block = idct_8x8(coeffs, &qt);
                for y in 0..8 {
                    let row = (by * 8 + y) * pw + bx * 8;
                    plane[row..row + 8].copy_from_slice(&block[y * 8..y * 8 + 8]);
                }
            }
        }
        planes.push((pw, ph, plane));
    }

    let w = width as usize;
    let h = height as usize;
    let mut out = vec![0u8; w * h * out_channels];
    let sample = |comp_idx: usize, x: usize, y: usize| -> u8 {
        let comp = &comps[comp_idx];
        let (pw, _ph, plane) = &planes[comp_idx];
        let sx = x * comp.h / max_h;
        let sy = y * comp.v / max_v;
        plane[sy * pw + sx]
    };

    for y in 0..h {
        if y.is_multiple_of(64) {
            context.check_deadline()?;
        }
        for x in 0..w {
            match comps.len() {
                1 => {
                    out[y * w + x] = sample(0, x, y);
                }
                3 => {
                    let c0 = sample(0, x, y);
                    let c1 = sample(1, x, y);
                    let c2 = sample(2, x, y);
                    let (r, g, b) = if adobe_transform == Some(0) {
                        (c0, c1, c2)
                    } else {
                        ycbcr_to_rgb(c0, c1, c2)
                    };
                    let idx = (y * w + x) * 3;
                    out[idx] = r;
                    out[idx + 1] = g;
                    out[idx + 2] = b;
                }
                4 => {
                    let c0 = sample(0, x, y);
                    let c1 = sample(1, x, y);
                    let c2 = sample(2, x, y);
                    let k = sample(3, x, y);
                    let (r, g, b) = match adobe_transform {
                        Some(2) => {
                            // Adobe YCCK: YCbCr encodes inverted (C, M, Y), K is inverted.
                            let (c_inv, m_inv, y_inv) = ycbcr_to_rgb(c0, c1, c2);
                            (
                                (u16::from(c_inv) * u16::from(k) / 255) as u8,
                                (u16::from(m_inv) * u16::from(k) / 255) as u8,
                                (u16::from(y_inv) * u16::from(k) / 255) as u8,
                            )
                        }
                        Some(_) => {
                            // Adobe inverted CMYK.
                            (
                                (u16::from(c0) * u16::from(k) / 255) as u8,
                                (u16::from(c1) * u16::from(k) / 255) as u8,
                                (u16::from(c2) * u16::from(k) / 255) as u8,
                            )
                        }
                        None => {
                            // Standard non-inverted CMYK.
                            let k_inv = 255u16 - u16::from(k);
                            (
                                ((255 - u16::from(c0)) * k_inv / 255) as u8,
                                ((255 - u16::from(c1)) * k_inv / 255) as u8,
                                ((255 - u16::from(c2)) * k_inv / 255) as u8,
                            )
                        }
                    };
                    let idx = (y * w + x) * 3;
                    out[idx] = r;
                    out[idx + 1] = g;
                    out[idx + 2] = b;
                }
                _ => {}
            }
        }
    }

    let (color, _) = downscale_buffers(width, height, out_channels, out, None, dst_w, dst_h);
    Ok(DecodedImage {
        width: dst_w,
        height: dst_h,
        color_space: if out_channels == 1 {
            ColorSpace::Gray
        } else {
            ColorSpace::Rgb
        },
        color,
        alpha: None,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "JPEG scan decoder threads bitstream, components, tables, geometry, and progressive parameters"
)]
fn decode_jpeg_scan(
    bits: &mut JpegBits<'_>,
    comps: &mut [JpegComp],
    scan_comps: &[(usize, usize, usize)],
    dc_tables: &[Option<HuffTable>; 4],
    ac_tables: &[Option<HuffTable>; 4],
    max_h: usize,
    max_v: usize,
    width: usize,
    height: usize,
    restart_interval: usize,
    progressive: bool,
    ss: usize,
    se: usize,
    ah: u8,
    al: u8,
    context: &Context,
) -> Result<(), Failure> {
    let mut dc_pred = [0i16; 4];
    let mut eobrun = 0usize;
    let mut mcus_since_rst = 0usize;

    let interleaved = scan_comps.len() > 1;
    if !interleaved {
        let (cidx, td, ta) = scan_comps[0];
        let comp = &mut comps[cidx];
        let bw = width.div_ceil(8 * max_h / comp.h).min(comp.blocks_w);
        let bh = height.div_ceil(8 * max_v / comp.v).min(comp.blocks_h);
        for by in 0..bh {
            if by.is_multiple_of(32) {
                context.check_deadline()?;
            }
            for bx in 0..bw {
                if restart_interval > 0 && mcus_since_rst == restart_interval {
                    bits.consume_restart();
                    dc_pred = [0; 4];
                    eobrun = 0;
                    mcus_since_rst = 0;
                }
                let block = &mut comp.coeffs[by * comp.blocks_w + bx];
                decode_jpeg_block(
                    bits,
                    block,
                    &mut dc_pred[cidx],
                    &mut eobrun,
                    dc_tables[td].as_ref(),
                    ac_tables[ta].as_ref(),
                    progressive,
                    ss,
                    se,
                    ah,
                    al,
                )?;
                mcus_since_rst += 1;
            }
        }
    } else {
        let mcu_cols = width.div_ceil(max_h * 8);
        let mcu_rows = height.div_ceil(max_v * 8);
        for my in 0..mcu_rows {
            if my.is_multiple_of(32) {
                context.check_deadline()?;
            }
            for mx in 0..mcu_cols {
                if restart_interval > 0 && mcus_since_rst == restart_interval {
                    bits.consume_restart();
                    dc_pred = [0; 4];
                    eobrun = 0;
                    mcus_since_rst = 0;
                }
                for &(cidx, td, ta) in scan_comps {
                    let comp = &mut comps[cidx];
                    for v in 0..comp.v {
                        for h in 0..comp.h {
                            let bx = mx * comp.h + h;
                            let by = my * comp.v + v;
                            let block = &mut comp.coeffs[by * comp.blocks_w + bx];
                            decode_jpeg_block(
                                bits,
                                block,
                                &mut dc_pred[cidx],
                                &mut eobrun,
                                dc_tables[td].as_ref(),
                                ac_tables[ta].as_ref(),
                                progressive,
                                ss,
                                se,
                                ah,
                                al,
                            )?;
                        }
                    }
                }
                mcus_since_rst += 1;
            }
        }
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "single 8x8 JPEG block decoder needs bitstream, block, predictor, eobrun, tables, and scan params"
)]
fn decode_jpeg_block(
    bits: &mut JpegBits<'_>,
    block: &mut [i16; 64],
    dc_pred: &mut i16,
    eobrun: &mut usize,
    dc_table: Option<&HuffTable>,
    ac_table: Option<&HuffTable>,
    progressive: bool,
    ss: usize,
    se: usize,
    ah: u8,
    al: u8,
) -> Result<(), Failure> {
    if !progressive {
        let Some(dct) = dc_table else {
            return skip("missing JPEG DC Huffman table");
        };
        let Some(act) = ac_table else {
            return skip("missing JPEG AC Huffman table");
        };
        let t = bits.decode_huff(dct)?;
        let diff = bits.receive_extend(t)?;
        *dc_pred = dc_pred.wrapping_add(diff);
        block[0] = *dc_pred;
        let mut k = 1usize;
        while k < 64 {
            let rs = bits.decode_huff(act)?;
            let run = usize::from(rs >> 4);
            let size = rs & 0x0F;
            if size == 0 {
                if run == 15 {
                    k += 16;
                } else {
                    break;
                }
            } else {
                k += run;
                if k >= 64 {
                    break;
                }
                block[ZIGZAG[k]] = bits.receive_extend(size)?;
                k += 1;
            }
        }
        return Ok(());
    }

    if ss == 0 {
        if ah == 0 {
            let Some(dct) = dc_table else {
                return skip("missing JPEG progressive DC table");
            };
            let t = bits.decode_huff(dct)?;
            let diff = bits.receive_extend(t)?;
            *dc_pred = dc_pred.wrapping_add(diff);
            block[0] = dc_pred.wrapping_shl(u32::from(al));
        } else {
            let bit = bits.read_bits(1)? as i16;
            block[0] |= bit << al;
        }
        return Ok(());
    }

    let Some(act) = ac_table else {
        return skip("missing JPEG progressive AC table");
    };
    if ah == 0 {
        if *eobrun > 0 {
            *eobrun -= 1;
            return Ok(());
        }
        let mut k = ss;
        while k <= se {
            let rs = bits.decode_huff(act)?;
            let r = usize::from(rs >> 4);
            let s = rs & 0x0F;
            if s == 0 {
                if r == 15 {
                    k += 16;
                } else {
                    *eobrun = (1usize << r) + usize::from(bits.read_bits(r as u8)?) - 1;
                    break;
                }
            } else {
                k += r;
                if k > se {
                    break;
                }
                block[ZIGZAG[k]] = bits.receive_extend(s)?.wrapping_shl(u32::from(al));
                k += 1;
            }
        }
    } else {
        let p1 = 1i16 << al;
        let m1 = (-1i16).wrapping_shl(u32::from(al));
        let mut k = ss;
        if *eobrun > 0 {
            while k <= se {
                let idx = ZIGZAG[k];
                if block[idx] != 0 && bits.read_bits(1)? != 0 {
                    block[idx] = block[idx].wrapping_add(if block[idx] > 0 { p1 } else { m1 });
                }
                k += 1;
            }
            *eobrun -= 1;
            return Ok(());
        }
        while k <= se {
            let rs = bits.decode_huff(act)?;
            let mut r = usize::from(rs >> 4);
            let s = rs & 0x0F;
            let new_val = if s != 0 {
                if bits.read_bits(1)? != 0 { p1 } else { m1 }
            } else {
                if r != 15 {
                    *eobrun = (1usize << r) + usize::from(bits.read_bits(r as u8)?) - 1;
                    while k <= se {
                        let idx = ZIGZAG[k];
                        if block[idx] != 0 && bits.read_bits(1)? != 0 {
                            block[idx] =
                                block[idx].wrapping_add(if block[idx] > 0 { p1 } else { m1 });
                        }
                        k += 1;
                    }
                    break;
                }
                0
            };
            while k <= se {
                let idx = ZIGZAG[k];
                if block[idx] != 0 {
                    if bits.read_bits(1)? != 0 {
                        block[idx] = block[idx].wrapping_add(if block[idx] > 0 { p1 } else { m1 });
                    }
                } else if r == 0 {
                    if new_val != 0 {
                        block[idx] = new_val;
                    }
                    k += 1;
                    break;
                } else {
                    r -= 1;
                }
                k += 1;
            }
        }
    }
    Ok(())
}

fn idct_8x8(coeffs: &[i16; 64], qt: &[u16; 64]) -> [u8; 64] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[[f64; 8]; 8]> = OnceLock::new();
    let cos = TABLE.get_or_init(|| {
        let mut t = [[0.0f64; 8]; 8];
        for (u, row) in t.iter_mut().enumerate() {
            let alpha = if u == 0 {
                std::f64::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            for (x, cell) in row.iter_mut().enumerate() {
                *cell =
                    alpha * 0.5 * (((2 * x + 1) * u) as f64 * std::f64::consts::PI / 16.0).cos();
            }
        }
        t
    });
    let mut deq = [0.0f64; 64];
    for i in 0..64 {
        deq[i] = f64::from(coeffs[i]) * f64::from(qt[i]);
    }
    let mut tmp = [0.0f64; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut sum = 0.0;
            for u in 0..8 {
                sum += deq[y * 8 + u] * cos[u][x];
            }
            tmp[y * 8 + x] = sum;
        }
    }
    let mut out = [0u8; 64];
    for x in 0..8 {
        for y in 0..8 {
            let mut sum = 0.0;
            for v in 0..8 {
                sum += tmp[v * 8 + x] * cos[v][y];
            }
            out[y * 8 + x] = (sum + 128.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn ycbcr_to_rgb(y: u8, cb: u8, cr: u8) -> (u8, u8, u8) {
    let yf = f64::from(y);
    let cbf = f64::from(cb) - 128.0;
    let crf = f64::from(cr) - 128.0;
    let r = (yf + 1.402 * crf).round().clamp(0.0, 255.0) as u8;
    let g = (yf - 0.344_136 * cbf - 0.714_136 * crf)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = (yf + 1.772 * cbf).round().clamp(0.0, 255.0) as u8;
    (r, g, b)
}

// Pure-Rust WebP decoder (VP8L lossless, VP8 lossy intra keyframe, VP8X+ALPH)

pub(super) fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

pub(super) fn decode_webp(
    bytes: &[u8],
    context: &Context,
    max_bytes: usize,
) -> Result<DecodedImage, Failure> {
    if !is_webp(bytes) {
        return skip("the WebP header is invalid");
    }
    let mut pos = 12usize;
    let mut alph_chunk: Option<&[u8]> = None;
    let mut canvas_dims: Option<(u32, u32)> = None;

    while pos + 8 <= bytes.len() {
        context.check_deadline()?;
        let fourcc = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let Some(chunk) = bytes.get(pos..pos.saturating_add(size)) else {
            return skip("the WebP chunk is truncated");
        };
        pos = pos.saturating_add(size).saturating_add(size & 1);
        match fourcc {
            b"VP8X" if chunk.len() >= 10 => {
                let cw = 1
                    + (u32::from(chunk[4])
                        | (u32::from(chunk[5]) << 8)
                        | (u32::from(chunk[6]) << 16));
                let ch = 1
                    + (u32::from(chunk[7])
                        | (u32::from(chunk[8]) << 8)
                        | (u32::from(chunk[9]) << 16));
                check_input_dimensions(cw, ch)?;
                canvas_dims = Some((cw, ch));
            }
            b"ALPH" => alph_chunk = Some(chunk),
            b"VP8L" => {
                let (w, h, argb) = decode_vp8l(chunk, context)?;
                let (dst_w, dst_h) = target_dimensions(w, h, 3, true, max_bytes)?;
                let mut color = Vec::with_capacity(argb.len() * 3);
                let mut alpha = Vec::with_capacity(argb.len());
                let mut any_trans = false;
                for px in argb {
                    let a = (px >> 24) as u8;
                    color.push((px >> 16) as u8);
                    color.push((px >> 8) as u8);
                    color.push(px as u8);
                    alpha.push(a);
                    any_trans |= a != 255;
                }
                let alpha = any_trans.then_some(alpha);
                let (color, alpha) = downscale_buffers(w, h, 3, color, alpha, dst_w, dst_h);
                return Ok(DecodedImage {
                    width: dst_w,
                    height: dst_h,
                    color_space: ColorSpace::Rgb,
                    color,
                    alpha,
                });
            }
            b"VP8 " => {
                let (w, h, rgb) = decode_vp8_lossy(chunk, context)?;
                let alpha = if let Some(ac) = alph_chunk {
                    let (aw, ah) = canvas_dims.unwrap_or((w, h));
                    if aw == w && ah == h {
                        decode_webp_alph(ac, w, h, context)?
                    } else {
                        None
                    }
                } else {
                    None
                };
                let has_alpha = alpha.is_some();
                let (dst_w, dst_h) = target_dimensions(w, h, 3, has_alpha, max_bytes)?;
                let (color, alpha) = downscale_buffers(w, h, 3, rgb, alpha, dst_w, dst_h);
                return Ok(DecodedImage {
                    width: dst_w,
                    height: dst_h,
                    color_space: ColorSpace::Rgb,
                    color,
                    alpha,
                });
            }
            _ => {}
        }
    }
    skip("the WebP file contains no supported image stream")
}

fn decode_webp_alph(
    chunk: &[u8],
    w: u32,
    h: u32,
    context: &Context,
) -> Result<Option<Vec<u8>>, Failure> {
    let Some(&header) = chunk.first() else {
        return Ok(None);
    };
    let comp = header & 0x03;
    let filter = (header >> 2) & 0x03;
    let payload = &chunk[1..];
    let n = (w as usize).saturating_mul(h as usize);
    let mut plane = match comp {
        0 => {
            if payload.len() < n {
                return skip("truncated raw WebP ALPH plane");
            }
            payload[..n].to_vec()
        }
        1 => {
            let argb = decode_vp8l_raw_image(payload, w as usize, h as usize, context)?;
            argb.into_iter()
                .map(|px| ((px >> 8) & 0xFF) as u8)
                .collect()
        }
        _ => return skip("unknown WebP ALPH compression method"),
    };
    let width = w as usize;
    let height = h as usize;
    if filter != 0 {
        for y in 0..height {
            for x in 0..width {
                let idx = y * width + x;
                let pred = match filter {
                    1 => {
                        if x > 0 {
                            plane[idx - 1]
                        } else if y > 0 {
                            plane[idx - width]
                        } else {
                            0
                        }
                    }
                    2 => {
                        if y > 0 {
                            plane[idx - width]
                        } else if x > 0 {
                            plane[idx - 1]
                        } else {
                            0
                        }
                    }
                    3 => {
                        if x > 0 && y > 0 {
                            let l = i16::from(plane[idx - 1]);
                            let t = i16::from(plane[idx - width]);
                            let tl = i16::from(plane[idx - width - 1]);
                            (l + t - tl).clamp(0, 255) as u8
                        } else if x > 0 {
                            plane[idx - 1]
                        } else if y > 0 {
                            plane[idx - width]
                        } else {
                            0
                        }
                    }
                    _ => 0,
                };
                plane[idx] = plane[idx].wrapping_add(pred);
            }
        }
    }
    Ok(plane.iter().any(|&a| a != 255).then_some(plane))
}

// --- VP8L lossless WebP ---

struct LsbBits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> LsbBits<'a> {
    fn new(data: &'a [u8]) -> Self {
        LsbBits {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    fn refill(&mut self) {
        while self.bits <= 56 && self.pos < self.data.len() {
            self.buf |= u64::from(self.data[self.pos]) << self.bits;
            self.bits += 8;
            self.pos += 1;
        }
    }

    fn read(&mut self, n: u32) -> Result<u32, Failure> {
        if n == 0 {
            return Ok(0);
        }
        self.refill();
        if self.bits < n {
            return skip("truncated VP8L bitstream");
        }
        let val = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.bits -= n;
        Ok(val)
    }

    fn peek(&mut self, n: u32) -> u32 {
        self.refill();
        (self.buf & ((1u64 << n) - 1)) as u32
    }

    fn consume(&mut self, n: u32) {
        self.buf >>= n;
        self.bits = self.bits.saturating_sub(n);
    }
}

#[derive(Clone)]
struct Vp8lTree {
    single: Option<u16>,
    // Sorted canonical decoding: (code_len, first_code, first_index, count) + symbols.
    lens: Vec<(u8, u32, usize, u32)>,
    symbols: Vec<u16>,
    max_bits: u8,
}

impl Vp8lTree {
    fn from_lengths(code_lengths: &[u8]) -> Result<Self, Failure> {
        let mut counts = [0u32; 16];
        let mut non_zero = 0usize;
        let mut last_sym = 0u16;
        let mut max_bits = 0u8;
        for (sym, &len) in code_lengths.iter().enumerate() {
            if len > 15 {
                return skip("invalid VP8L Huffman code length");
            }
            if len > 0 {
                counts[usize::from(len)] += 1;
                non_zero += 1;
                last_sym = sym as u16;
                max_bits = max_bits.max(len);
            }
        }
        if non_zero == 0 {
            return Ok(Vp8lTree {
                single: Some(0),
                lens: Vec::new(),
                symbols: Vec::new(),
                max_bits: 0,
            });
        }
        if non_zero == 1 {
            return Ok(Vp8lTree {
                single: Some(last_sym),
                lens: Vec::new(),
                symbols: Vec::new(),
                max_bits: 0,
            });
        }
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for b in 1..=15 {
            code = (code + counts[b - 1]) << 1;
            next_code[b] = code;
        }
        let mut by_len: [Vec<u16>; 16] = Default::default();
        for (sym, &len) in code_lengths.iter().enumerate() {
            if len > 0 {
                by_len[usize::from(len)].push(sym as u16);
            }
        }
        let mut lens = Vec::new();
        let mut symbols = Vec::with_capacity(non_zero);
        for b in 1..=15usize {
            if counts[b] > 0 {
                lens.push((b as u8, next_code[b], symbols.len(), counts[b]));
                symbols.extend_from_slice(&by_len[b]);
            }
        }
        Ok(Vp8lTree {
            single: None,
            lens,
            symbols,
            max_bits,
        })
    }

    fn decode(&self, bits: &mut LsbBits<'_>) -> Result<u16, Failure> {
        if let Some(sym) = self.single {
            return Ok(sym);
        }
        let peeked = bits.peek(u32::from(self.max_bits));
        let mut rev = 0u32;
        let mut prev_len = 0u8;
        for &(len, first_code, first_idx, count) in &self.lens {
            for bit_pos in prev_len..len {
                rev = (rev << 1) | ((peeked >> bit_pos) & 1);
            }
            prev_len = len;
            if rev >= first_code && rev - first_code < count {
                bits.consume(u32::from(len));
                return self
                    .symbols
                    .get(first_idx + (rev - first_code) as usize)
                    .copied()
                    .ok_or_else(|| skip_str("VP8L Huffman symbol out of bounds".to_owned()));
            }
        }
        skip("invalid VP8L Huffman code")
    }
}

fn read_vp8l_tree(bits: &mut LsbBits<'_>, alphabet_size: usize) -> Result<Vp8lTree, Failure> {
    let is_simple = bits.read(1)?;
    if is_simple == 1 {
        let num_symbols = bits.read(1)? + 1;
        let is_first_8bits = bits.read(1)?;
        let s0 = bits.read(if is_first_8bits == 1 { 8 } else { 1 })? as u16;
        if num_symbols == 1 {
            return Ok(Vp8lTree {
                single: Some(s0),
                lens: Vec::new(),
                symbols: Vec::new(),
                max_bits: 0,
            });
        }
        let s1 = bits.read(8)? as u16;
        let mut lens = vec![0u8; alphabet_size.max(usize::from(s0.max(s1)) + 1)];
        lens[usize::from(s0)] = 1;
        lens[usize::from(s1)] = 1;
        return Vp8lTree::from_lengths(&lens);
    }
    const ORDER: [usize; 19] = [
        17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    ];
    let num_code_lengths = (bits.read(4)? + 4) as usize;
    if num_code_lengths > 19 {
        return skip("invalid VP8L code length count");
    }
    let mut cl_lens = [0u8; 19];
    for &idx in ORDER.iter().take(num_code_lengths) {
        cl_lens[idx] = bits.read(3)? as u8;
    }
    let cl_tree = Vp8lTree::from_lengths(&cl_lens)?;
    let max_symbol = if bits.read(1)? == 1 {
        let length_nbits = 2 + 2 * bits.read(3)?;
        let ms = bits.read(length_nbits)? as usize + 2;
        if ms > alphabet_size {
            return skip("VP8L max_symbol exceeds alphabet");
        }
        ms
    } else {
        alphabet_size
    };
    let mut lengths = vec![0u8; alphabet_size];
    let mut sym = 0usize;
    let mut prev_non_zero = 8u8;
    let mut remaining = max_symbol;
    while sym < alphabet_size && remaining > 0 {
        remaining -= 1;
        let code = cl_tree.decode(bits)?;
        match code {
            0..=15 => {
                lengths[sym] = code as u8;
                if code > 0 {
                    prev_non_zero = code as u8;
                }
                sym += 1;
            }
            16 => {
                let repeat = bits.read(2)? as usize + 3;
                for _ in 0..repeat {
                    if sym >= alphabet_size {
                        return skip("VP8L code length repeat overflow");
                    }
                    lengths[sym] = prev_non_zero;
                    sym += 1;
                }
            }
            17 => {
                let repeat = bits.read(3)? as usize + 3;
                sym = sym.saturating_add(repeat);
            }
            18 => {
                let repeat = bits.read(7)? as usize + 11;
                sym = sym.saturating_add(repeat);
            }
            _ => return skip("invalid VP8L code length symbol"),
        }
    }
    Vp8lTree::from_lengths(&lengths)
}

enum Vp8lTransform {
    Predictor {
        bits: u32,
        w: usize,
        data: Vec<u32>,
    },
    Color {
        bits: u32,
        w: usize,
        data: Vec<u32>,
    },
    SubtractGreen,
    ColorIndexing {
        orig_width: usize,
        width_bits: u32,
        palette: Vec<u32>,
    },
}

fn decode_vp8l(bytes: &[u8], context: &Context) -> Result<(u32, u32, Vec<u32>), Failure> {
    if bytes.len() < 5 || bytes[0] != 0x2F {
        return skip("invalid VP8L signature");
    }
    let mut bits = LsbBits::new(&bytes[1..]);
    let width = bits.read(14)? + 1;
    let height = bits.read(14)? + 1;
    let _alpha_used = bits.read(1)?;
    let version = bits.read(3)?;
    if version != 0 {
        return skip("unsupported VP8L version");
    }
    check_input_dimensions(width, height)?;
    let pixels = decode_vp8l_stream(&mut bits, width as usize, height as usize, true, context)?;
    Ok((width, height, pixels))
}

fn decode_vp8l_raw_image(
    bytes: &[u8],
    width: usize,
    height: usize,
    context: &Context,
) -> Result<Vec<u32>, Failure> {
    let mut bits = LsbBits::new(bytes);
    decode_vp8l_stream(&mut bits, width, height, true, context)
}

fn decode_vp8l_stream(
    bits: &mut LsbBits<'_>,
    mut width: usize,
    height: usize,
    top_level: bool,
    context: &Context,
) -> Result<Vec<u32>, Failure> {
    let mut transforms = Vec::new();
    if top_level {
        let mut seen = [false; 4];
        while bits.read(1)? == 1 {
            let kind = bits.read(2)? as usize;
            if seen[kind] {
                return skip("duplicate VP8L transform");
            }
            seen[kind] = true;
            match kind {
                0 => {
                    let sbits = bits.read(3)? + 2;
                    let tw = width.div_ceil(1usize << sbits);
                    let th = height.div_ceil(1usize << sbits);
                    let data = decode_vp8l_stream(bits, tw, th, false, context)?;
                    transforms.push(Vp8lTransform::Predictor {
                        bits: sbits,
                        w: tw,
                        data,
                    });
                }
                1 => {
                    let sbits = bits.read(3)? + 2;
                    let tw = width.div_ceil(1usize << sbits);
                    let th = height.div_ceil(1usize << sbits);
                    let data = decode_vp8l_stream(bits, tw, th, false, context)?;
                    transforms.push(Vp8lTransform::Color {
                        bits: sbits,
                        w: tw,
                        data,
                    });
                }
                2 => transforms.push(Vp8lTransform::SubtractGreen),
                3 => {
                    let palette_size = bits.read(8)? as usize + 1;
                    let mut palette = decode_vp8l_stream(bits, palette_size, 1, false, context)?;
                    for i in 1..palette.len() {
                        palette[i] = add_pixels(palette[i], palette[i - 1]);
                    }
                    let width_bits = if palette_size <= 2 {
                        3
                    } else if palette_size <= 4 {
                        2
                    } else if palette_size <= 16 {
                        1
                    } else {
                        0
                    };
                    let orig_width = width;
                    width = width.div_ceil(1usize << width_bits);
                    transforms.push(Vp8lTransform::ColorIndexing {
                        orig_width,
                        width_bits,
                        palette,
                    });
                }
                _ => return skip("unknown VP8L transform"),
            }
        }
    }

    let color_cache_bits = if bits.read(1)? == 1 {
        let cb = bits.read(4)?;
        if !(1..=11).contains(&cb) {
            return skip("invalid VP8L color cache size");
        }
        cb
    } else {
        0
    };
    let mut color_cache = if color_cache_bits > 0 {
        vec![0u32; 1usize << color_cache_bits]
    } else {
        Vec::new()
    };

    let (meta_bits, meta_w, meta_img, num_groups) = if top_level && bits.read(1)? == 1 {
        let mb = bits.read(3)? + 2;
        let mw = width.div_ceil(1usize << mb);
        let mh = height.div_ceil(1usize << mb);
        let img = decode_vp8l_stream(bits, mw, mh, false, context)?;
        let max_g = img
            .iter()
            .map(|&px| ((px >> 8) & 0xFFFF) as usize)
            .max()
            .unwrap_or(0);
        (mb, mw, Some(img), max_g + 1)
    } else {
        (0, 0, None, 1)
    };
    if num_groups > 65_536 {
        return skip("too many VP8L Huffman groups");
    }

    let green_size = 256
        + 24
        + if color_cache_bits > 0 {
            1usize << color_cache_bits
        } else {
            0
        };
    let mut groups = Vec::with_capacity(num_groups);
    for _ in 0..num_groups {
        let g = read_vp8l_tree(bits, green_size)?;
        let r = read_vp8l_tree(bits, 256)?;
        let b = read_vp8l_tree(bits, 256)?;
        let a = read_vp8l_tree(bits, 256)?;
        let d = read_vp8l_tree(bits, 40)?;
        groups.push((g, r, b, a, d));
    }

    let total = width
        .checked_mul(height)
        .filter(|&n| n <= MAX_INPUT_PIXELS)
        .ok_or_else(|| skip_str("VP8L image dimensions overflow".to_owned()))?;
    let mut out = vec![0u32; total];
    let mut idx = 0usize;
    while idx < total {
        if idx.is_multiple_of(8192) {
            context.check_deadline()?;
        }
        let group_idx = if let Some(ref mimg) = meta_img {
            let x = idx % width;
            let y = idx / width;
            let m = mimg[(y >> meta_bits) * meta_w + (x >> meta_bits)];
            ((m >> 8) & 0xFFFF) as usize
        } else {
            0
        };
        let (ref g_tree, ref r_tree, ref b_tree, ref a_tree, ref d_tree) = groups[group_idx];
        let sym = usize::from(g_tree.decode(bits)?);
        if sym < 256 {
            let r = u32::from(r_tree.decode(bits)?);
            let b = u32::from(b_tree.decode(bits)?);
            let a = u32::from(a_tree.decode(bits)?);
            let px = (a << 24) | (r << 16) | ((sym as u32) << 8) | b;
            out[idx] = px;
            if color_cache_bits > 0 {
                let hash = (px.wrapping_mul(0x1e35_a7bd)) >> (32 - color_cache_bits);
                color_cache[hash as usize] = px;
            }
            idx += 1;
        } else if sym < 256 + 24 {
            let len = vp8l_prefix_code(bits, (sym - 256) as u32)?;
            let d_sym = u32::from(d_tree.decode(bits)?);
            let dist_code = vp8l_prefix_code(bits, d_sym)?;
            let dist = vp8l_plane_to_code(width, dist_code);
            if dist == 0 || dist > idx {
                return skip("invalid VP8L backreference distance");
            }
            for _ in 0..len {
                if idx >= total {
                    return skip("VP8L backreference exceeds image size");
                }
                let px = out[idx - dist];
                out[idx] = px;
                if color_cache_bits > 0 {
                    let hash = (px.wrapping_mul(0x1e35_a7bd)) >> (32 - color_cache_bits);
                    color_cache[hash as usize] = px;
                }
                idx += 1;
            }
        } else {
            let cache_idx = sym - 256 - 24;
            let Some(&px) = color_cache.get(cache_idx) else {
                return skip("invalid VP8L color cache index");
            };
            out[idx] = px;
            idx += 1;
        }
    }

    for transform in transforms.into_iter().rev() {
        match transform {
            Vp8lTransform::SubtractGreen => {
                for px in &mut out {
                    let g = (*px >> 8) & 0xFF;
                    let r = ((*px >> 16) + g) & 0xFF;
                    let b = (*px + g) & 0xFF;
                    *px = (*px & 0xFF00_FF00) | (r << 16) | b;
                }
            }
            Vp8lTransform::Color {
                bits: sbits,
                w: tw,
                data,
            } => {
                for y in 0..height {
                    for x in 0..width {
                        let c = data[(y >> sbits) * tw + (x >> sbits)];
                        let g_to_r = (c & 0xFF) as i8 as i32;
                        let g_to_b = ((c >> 8) & 0xFF) as i8 as i32;
                        let r_to_b = ((c >> 16) & 0xFF) as i8 as i32;
                        let px = out[y * width + x];
                        let g = ((px >> 8) & 0xFF) as i8 as i32;
                        let mut r = ((px >> 16) & 0xFF) as i32;
                        let mut b = (px & 0xFF) as i32;
                        r = (r + ((g_to_r * g) >> 5)) & 0xFF;
                        let r_signed = (r as u8) as i8 as i32;
                        b = (b + ((g_to_b * g) >> 5) + ((r_to_b * r_signed) >> 5)) & 0xFF;
                        out[y * width + x] = (px & 0xFF00_FF00) | ((r as u32) << 16) | (b as u32);
                    }
                }
            }
            Vp8lTransform::Predictor {
                bits: sbits,
                w: tw,
                data,
            } => {
                if !out.is_empty() {
                    out[0] = add_pixels(out[0], 0xFF00_0000);
                }
                for x in 1..width {
                    out[x] = add_pixels(out[x], out[x - 1]);
                }
                for y in 1..height {
                    out[y * width] = add_pixels(out[y * width], out[(y - 1) * width]);
                    for x in 1..width {
                        let mode = (data[(y >> sbits) * tw + (x >> sbits)] >> 8) & 0xFF;
                        let l = out[y * width + x - 1];
                        let t = out[(y - 1) * width + x];
                        let tl = out[(y - 1) * width + x - 1];
                        let tr = if x + 1 < width {
                            out[(y - 1) * width + x + 1]
                        } else {
                            out[y * width]
                        };
                        let pred = match mode {
                            0 => 0xFF00_0000,
                            1 => l,
                            2 => t,
                            3 => tr,
                            4 => tl,
                            5 => avg2(avg2(l, tr), t),
                            6 => avg2(l, tl),
                            7 => avg2(l, t),
                            8 => avg2(tl, t),
                            9 => avg2(t, tr),
                            10 => avg2(avg2(l, tl), avg2(t, tr)),
                            11 => select_pred(l, t, tl),
                            12 => clamp_add_sub_full(l, t, tl),
                            13 => clamp_add_sub_half(avg2(l, t), tl),
                            _ => 0xFF00_0000,
                        };
                        out[y * width + x] = add_pixels(out[y * width + x], pred);
                    }
                }
            }
            Vp8lTransform::ColorIndexing {
                orig_width,
                width_bits,
                palette,
            } => {
                let mut expanded = vec![0u32; orig_width * height];
                let pixels_per_unit = 1usize << width_bits;
                let shift_bits = 8 >> width_bits;
                let mask = (1u32 << shift_bits) - 1;
                for y in 0..height {
                    for x in 0..orig_width {
                        let packed_px = out[y * width + (x >> width_bits)];
                        let g = (packed_px >> 8) & 0xFF;
                        let shift = (x & (pixels_per_unit - 1)) * shift_bits;
                        let p_idx = ((g >> shift) & mask) as usize;
                        expanded[y * orig_width + x] = palette.get(p_idx).copied().unwrap_or(0);
                    }
                }
                width = orig_width;
                out = expanded;
            }
        }
    }
    Ok(out)
}

fn add_pixels(a: u32, b: u32) -> u32 {
    let aa = ((a >> 24).wrapping_add(b >> 24)) & 0xFF;
    let rr = (((a >> 16) & 0xFF).wrapping_add((b >> 16) & 0xFF)) & 0xFF;
    let gg = (((a >> 8) & 0xFF).wrapping_add((b >> 8) & 0xFF)) & 0xFF;
    let bb = ((a & 0xFF).wrapping_add(b & 0xFF)) & 0xFF;
    (aa << 24) | (rr << 16) | (gg << 8) | bb
}

fn avg2(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xFEFE_FEFE) >> 1) + (a & b)
}

fn select_pred(l: u32, t: u32, tl: u32) -> u32 {
    let mut pl = 0i32;
    let mut pt = 0i32;
    for shift in [0, 8, 16, 24] {
        let lc = ((l >> shift) & 0xFF) as i32;
        let tc = ((t >> shift) & 0xFF) as i32;
        let tlc = ((tl >> shift) & 0xFF) as i32;
        let p = lc + tc - tlc;
        pl += (p - lc).abs();
        pt += (p - tc).abs();
    }
    if pl < pt { l } else { t }
}

fn clamp_add_sub_full(a: u32, b: u32, c: u32) -> u32 {
    let mut out = 0u32;
    for shift in [0, 8, 16, 24] {
        let av = ((a >> shift) & 0xFF) as i32;
        let bv = ((b >> shift) & 0xFF) as i32;
        let cv = ((c >> shift) & 0xFF) as i32;
        out |= ((av + bv - cv).clamp(0, 255) as u32) << shift;
    }
    out
}

fn clamp_add_sub_half(a: u32, b: u32) -> u32 {
    let mut out = 0u32;
    for shift in [0, 8, 16, 24] {
        let av = ((a >> shift) & 0xFF) as i32;
        let bv = ((b >> shift) & 0xFF) as i32;
        out |= ((av + (av - bv) / 2).clamp(0, 255) as u32) << shift;
    }
    out
}

fn vp8l_prefix_code(bits: &mut LsbBits<'_>, prefix: u32) -> Result<usize, Failure> {
    if prefix < 4 {
        return Ok((prefix + 1) as usize);
    }
    let extra_bits = (prefix - 2) >> 1;
    let offset = (2 + (prefix & 1)) << extra_bits;
    let extra = bits.read(extra_bits)?;
    Ok((offset + extra + 1) as usize)
}

fn vp8l_plane_to_code(width: usize, dist_code: usize) -> usize {
    const MAP: [(i8, i8); 120] = [
        (0, 1),
        (1, 0),
        (1, 1),
        (-1, 1),
        (0, 2),
        (2, 0),
        (1, 2),
        (-1, 2),
        (2, 1),
        (-2, 1),
        (2, 2),
        (-2, 2),
        (0, 3),
        (3, 0),
        (1, 3),
        (-1, 3),
        (3, 1),
        (-3, 1),
        (2, 3),
        (-2, 3),
        (3, 2),
        (-3, 2),
        (0, 4),
        (4, 0),
        (1, 4),
        (-1, 4),
        (4, 1),
        (-4, 1),
        (3, 3),
        (-3, 3),
        (2, 4),
        (-2, 4),
        (4, 2),
        (-4, 2),
        (0, 5),
        (3, 4),
        (-3, 4),
        (4, 3),
        (-4, 3),
        (5, 0),
        (1, 5),
        (-1, 5),
        (5, 1),
        (-5, 1),
        (2, 5),
        (-2, 5),
        (5, 2),
        (-5, 2),
        (4, 4),
        (-4, 4),
        (3, 5),
        (-3, 5),
        (5, 3),
        (-5, 3),
        (0, 6),
        (6, 0),
        (1, 6),
        (-1, 6),
        (6, 1),
        (-6, 1),
        (2, 6),
        (-2, 6),
        (6, 2),
        (-6, 2),
        (4, 5),
        (-4, 5),
        (5, 4),
        (-5, 4),
        (3, 6),
        (-3, 6),
        (6, 3),
        (-6, 3),
        (0, 7),
        (7, 0),
        (1, 7),
        (-1, 7),
        (5, 5),
        (-5, 5),
        (7, 1),
        (-7, 1),
        (4, 6),
        (-4, 6),
        (6, 4),
        (-6, 4),
        (2, 7),
        (-2, 7),
        (7, 2),
        (-7, 2),
        (3, 7),
        (-3, 7),
        (7, 3),
        (-7, 3),
        (5, 6),
        (-5, 6),
        (6, 5),
        (-6, 5),
        (8, 0),
        (4, 7),
        (-4, 7),
        (7, 4),
        (-7, 4),
        (8, 1),
        (8, 2),
        (6, 6),
        (-6, 6),
        (8, 3),
        (5, 7),
        (-5, 7),
        (7, 5),
        (-7, 5),
        (8, 4),
        (6, 7),
        (-6, 7),
        (7, 6),
        (-7, 6),
        (8, 5),
        (7, 7),
        (-7, 7),
        (8, 6),
        (8, 7),
    ];
    if dist_code > 120 {
        return dist_code - 120;
    }
    let (xi, yi) = MAP[dist_code - 1];
    let dist = (yi as isize) * (width as isize) + (xi as isize);
    if dist < 1 { 1 } else { dist as usize }
}

// --- VP8 lossy WebP (RFC 6386 intra keyframe) ---

struct BoolDec<'a> {
    data: &'a [u8],
    pos: usize,
    value: u32,
    range: u32,
    count: i32,
}

impl<'a> BoolDec<'a> {
    fn new(data: &'a [u8]) -> Result<Self, Failure> {
        if data.len() < 2 {
            return skip("truncated VP8 bool stream");
        }
        let value = (u32::from(data[0]) << 8) | u32::from(data[1]);
        Ok(BoolDec {
            data,
            pos: 2,
            value,
            range: 255,
            count: 0,
        })
    }

    fn read_bool(&mut self, prob: u8) -> u8 {
        let split = 1 + (((self.range - 1) * u32::from(prob)) >> 8);
        let bigsplit = split << 8;
        let bit = if self.value >= bigsplit {
            self.range -= split;
            self.value -= bigsplit;
            1u8
        } else {
            self.range = split;
            0u8
        };
        while self.range < 128 {
            self.range <<= 1;
            self.value <<= 1;
            self.count += 1;
            if self.count == 8 {
                self.count = 0;
                if self.pos < self.data.len() {
                    self.value |= u32::from(self.data[self.pos]);
                    self.pos += 1;
                }
            }
        }
        bit
    }

    fn read_flag(&mut self) -> bool {
        self.read_bool(128) != 0
    }

    fn read_lit(&mut self, n: u8) -> u32 {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | u32::from(self.read_bool(128));
        }
        v
    }

    fn read_signed(&mut self, n: u8) -> i32 {
        let v = self.read_lit(n) as i32;
        if self.read_flag() { -v } else { v }
    }

    fn read_tree(&mut self, tree: &[i8], probs: &[u8]) -> i8 {
        let mut i = 0i8;
        loop {
            let bit = self.read_bool(probs[(i >> 1) as usize]);
            i = tree[usize::from((i as u8) + bit)];
            if i <= 0 {
                return -i;
            }
        }
    }
}

const VP8_DC_QLOOKUP: [i16; 128] = [
    4, 5, 6, 7, 8, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 17, 18, 19, 20, 20, 21, 21, 22, 22, 23,
    23, 24, 25, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 37, 38, 39, 40, 41, 42, 43, 44,
    45, 46, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67,
    68, 69, 70, 71, 72, 73, 74, 75, 76, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 91,
    93, 95, 96, 98, 100, 101, 102, 104, 106, 108, 110, 112, 114, 116, 118, 122, 124, 126, 128, 130,
    132, 134, 136, 138, 140, 143, 145, 148, 151, 154, 157,
];

const VP8_AC_QLOOKUP: [i16; 128] = [
    4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28,
    29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52,
    53, 54, 55, 56, 57, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 78, 80, 82, 84, 86, 88, 90, 92, 94,
    96, 98, 100, 102, 104, 106, 108, 110, 112, 114, 116, 119, 122, 125, 128, 131, 134, 137, 140,
    143, 146, 149, 152, 155, 158, 161, 164, 167, 170, 173, 177, 181, 185, 189, 193, 197, 201, 205,
    209, 213, 217, 221, 225, 229, 234, 239, 245, 249, 254, 259, 264, 269, 274, 279, 284,
];

const VP8_COEFF_BANDS: [usize; 16] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7];
const VP8_ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

const VP8_KF_YMODE_TREE: [i8; 8] = [-4, 2, 4, 6, 0, -1, -2, -3];
const VP8_KF_YMODE_PROBS: [u8; 4] = [145, 156, 163, 128];
const VP8_UV_MODE_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
const VP8_KF_UV_PROBS: [u8; 3] = [142, 114, 183];
const VP8_BMODE_TREE: [i8; 18] = [
    0, 2, -1, 4, -2, 6, 8, 12, -3, 10, -4, -5, -6, 14, -7, 16, -8, -9,
];
const VP8_COEFF_TREE: [i8; 22] = [
    -11, 2, 0, 4, -1, 6, 8, 12, -2, 10, -3, -4, 14, 16, -5, -6, 18, 20, -7, -8, -9, -10,
];

const VP8_DEFAULT_COEFF_PROBS: [[[[u8; 11]; 3]; 8]; 4] = [
    [
        [[128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]; 3],
        [
            [253, 136, 254, 255, 228, 219, 128, 128, 128, 128, 128],
            [189, 129, 242, 255, 227, 213, 255, 219, 128, 128, 128],
            [106, 126, 227, 252, 214, 209, 255, 255, 128, 128, 128],
        ],
        [
            [1, 98, 248, 255, 236, 226, 255, 255, 128, 128, 128],
            [181, 133, 238, 254, 221, 234, 255, 154, 128, 128, 128],
            [78, 134, 202, 247, 198, 180, 255, 219, 128, 128, 128],
        ],
        [
            [1, 185, 249, 255, 243, 255, 128, 128, 128, 128, 128],
            [184, 150, 247, 255, 236, 224, 128, 128, 128, 128, 128],
            [77, 110, 216, 255, 236, 230, 128, 128, 128, 128, 128],
        ],
        [
            [1, 101, 251, 255, 241, 255, 128, 128, 128, 128, 128],
            [170, 139, 241, 252, 236, 209, 255, 255, 128, 128, 128],
            [37, 116, 196, 243, 228, 255, 255, 255, 128, 128, 128],
        ],
        [
            [1, 204, 254, 255, 245, 255, 128, 128, 128, 128, 128],
            [207, 160, 250, 255, 238, 128, 128, 128, 128, 128, 128],
            [102, 103, 231, 255, 211, 171, 128, 128, 128, 128, 128],
        ],
        [
            [1, 152, 252, 255, 240, 255, 128, 128, 128, 128, 128],
            [177, 135, 243, 255, 234, 225, 128, 128, 128, 128, 128],
            [80, 129, 211, 255, 194, 224, 128, 128, 128, 128, 128],
        ],
        [
            [1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128],
            [246, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128],
            [255, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128],
        ],
    ],
    [
        [
            [198, 35, 237, 223, 193, 187, 162, 160, 145, 155, 62],
            [131, 45, 198, 221, 172, 176, 220, 157, 252, 221, 1],
            [68, 47, 146, 208, 149, 167, 221, 162, 255, 223, 128],
        ],
        [
            [1, 149, 241, 255, 221, 224, 255, 255, 128, 128, 128],
            [184, 141, 234, 253, 222, 220, 255, 199, 128, 128, 128],
            [81, 99, 181, 242, 176, 190, 249, 202, 255, 255, 128],
        ],
        [
            [1, 129, 232, 253, 214, 197, 242, 196, 255, 255, 128],
            [99, 121, 210, 250, 201, 198, 255, 202, 128, 128, 128],
            [23, 91, 163, 242, 170, 187, 247, 210, 255, 255, 128],
        ],
        [
            [1, 200, 246, 255, 234, 255, 128, 128, 128, 128, 128],
            [109, 178, 241, 255, 231, 245, 255, 255, 128, 128, 128],
            [44, 130, 201, 253, 205, 192, 255, 255, 128, 128, 128],
        ],
        [
            [1, 132, 239, 251, 219, 209, 255, 165, 128, 128, 128],
            [94, 136, 225, 251, 218, 190, 255, 255, 128, 128, 128],
            [22, 100, 174, 245, 186, 161, 255, 199, 128, 128, 128],
        ],
        [
            [1, 182, 249, 255, 232, 235, 128, 128, 128, 128, 128],
            [124, 143, 241, 255, 227, 234, 128, 128, 128, 128, 128],
            [35, 77, 181, 251, 193, 211, 255, 205, 128, 128, 128],
        ],
        [
            [1, 157, 247, 255, 236, 231, 255, 255, 128, 128, 128],
            [121, 141, 235, 255, 225, 227, 255, 255, 128, 128, 128],
            [45, 99, 188, 251, 195, 217, 255, 224, 128, 128, 128],
        ],
        [
            [1, 1, 251, 255, 213, 255, 128, 128, 128, 128, 128],
            [203, 1, 248, 255, 255, 128, 128, 128, 128, 128, 128],
            [137, 1, 177, 255, 224, 255, 128, 128, 128, 128, 128],
        ],
    ],
    [
        [
            [253, 9, 248, 251, 207, 208, 255, 192, 128, 128, 128],
            [175, 13, 224, 243, 193, 185, 249, 198, 255, 255, 128],
            [73, 17, 171, 221, 161, 179, 236, 167, 255, 234, 128],
        ],
        [
            [1, 95, 247, 253, 212, 183, 255, 255, 128, 128, 128],
            [239, 90, 244, 250, 211, 209, 255, 255, 128, 128, 128],
            [155, 77, 195, 248, 188, 195, 255, 255, 128, 128, 128],
        ],
        [
            [1, 24, 239, 251, 218, 219, 255, 205, 128, 128, 128],
            [201, 51, 219, 255, 196, 186, 128, 128, 128, 128, 128],
            [69, 46, 190, 239, 201, 218, 255, 228, 128, 128, 128],
        ],
        [
            [1, 191, 251, 255, 255, 128, 128, 128, 128, 128, 128],
            [223, 165, 249, 255, 213, 255, 128, 128, 128, 128, 128],
            [141, 124, 248, 255, 255, 128, 128, 128, 128, 128, 128],
        ],
        [
            [1, 16, 248, 255, 255, 128, 128, 128, 128, 128, 128],
            [190, 36, 230, 255, 236, 255, 128, 128, 128, 128, 128],
            [149, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128],
        ],
        [
            [1, 226, 255, 128, 128, 128, 128, 128, 128, 128, 128],
            [247, 192, 255, 128, 128, 128, 128, 128, 128, 128, 128],
            [240, 128, 255, 128, 128, 128, 128, 128, 128, 128, 128],
        ],
        [
            [1, 134, 252, 255, 255, 128, 128, 128, 128, 128, 128],
            [213, 62, 250, 255, 255, 128, 128, 128, 128, 128, 128],
            [55, 93, 255, 128, 128, 128, 128, 128, 128, 128, 128],
        ],
        [[128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]; 3],
    ],
    [
        [
            [202, 24, 213, 235, 186, 191, 220, 160, 240, 175, 255],
            [126, 38, 182, 232, 169, 184, 228, 174, 255, 187, 128],
            [61, 46, 138, 219, 151, 178, 240, 170, 255, 216, 128],
        ],
        [
            [1, 112, 230, 250, 199, 191, 247, 159, 255, 255, 128],
            [166, 109, 228, 252, 211, 215, 255, 174, 128, 128, 128],
            [39, 77, 162, 232, 172, 180, 245, 178, 255, 255, 128],
        ],
        [
            [1, 52, 220, 246, 198, 199, 249, 220, 255, 255, 128],
            [124, 74, 191, 243, 183, 193, 250, 221, 255, 255, 128],
            [24, 71, 130, 219, 154, 170, 243, 182, 255, 255, 128],
        ],
        [
            [1, 182, 225, 249, 219, 240, 255, 224, 128, 128, 128],
            [149, 150, 226, 252, 216, 205, 255, 171, 128, 128, 128],
            [28, 108, 170, 242, 183, 194, 254, 223, 255, 255, 128],
        ],
        [
            [1, 81, 230, 252, 204, 203, 255, 192, 128, 128, 128],
            [123, 102, 209, 247, 188, 196, 255, 233, 128, 128, 128],
            [20, 95, 153, 243, 164, 173, 255, 203, 128, 128, 128],
        ],
        [
            [1, 222, 248, 255, 216, 213, 128, 128, 128, 128, 128],
            [168, 175, 246, 252, 235, 205, 255, 255, 128, 128, 128],
            [47, 116, 215, 255, 211, 212, 255, 255, 128, 128, 128],
        ],
        [
            [1, 121, 236, 253, 212, 214, 255, 255, 128, 128, 128],
            [141, 84, 213, 252, 201, 202, 255, 219, 128, 128, 128],
            [42, 80, 160, 240, 162, 185, 255, 205, 128, 128, 128],
        ],
        [
            [1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128],
            [244, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128],
            [238, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128],
        ],
    ],
];

const VP8_COEFF_UPDATE_PROBS: [[[[u8; 11]; 3]; 8]; 4] = [
    [
        [[255; 11]; 3],
        [
            [217, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [225, 252, 241, 253, 255, 255, 254, 255, 255, 255, 255],
            [234, 250, 241, 250, 253, 255, 253, 254, 255, 255, 255],
        ],
        [
            [255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [223, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [238, 253, 254, 254, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [249, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [247, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [252, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 254, 253, 255, 254, 255, 255, 255, 255, 255, 255],
            [250, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255],
            [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255; 11],
            [255; 11],
            [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
    ],
    [
        [
            [186, 251, 250, 255, 255, 255, 255, 255, 255, 255, 255],
            [234, 251, 244, 254, 255, 255, 255, 255, 255, 255, 255],
            [251, 251, 243, 253, 254, 255, 254, 255, 255, 255, 255],
        ],
        [
            [255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [236, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [251, 253, 253, 254, 254, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [[255; 11]; 3],
    ],
    [
        [
            [248, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [250, 254, 252, 254, 255, 255, 255, 255, 255, 255, 255],
            [248, 254, 249, 253, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255],
            [246, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255],
            [252, 254, 251, 254, 254, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 254, 252, 255, 255, 255, 255, 255, 255, 255, 255],
            [248, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255],
            [253, 255, 254, 254, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [245, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [253, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 251, 253, 255, 255, 255, 255, 255, 255, 255, 255],
            [252, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 252, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [249, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255],
            [250, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
    ],
    [
        [
            [245, 251, 243, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 251, 243, 254, 255, 255, 255, 255, 255, 255, 255],
            [253, 253, 246, 254, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 251, 251, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 251, 252, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 252, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 252, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [
            [255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255],
            [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
            [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        ],
        [[255; 11]; 3],
    ],
];

const VP8_KF_BMODE_PROBS: [[[u8; 9]; 10]; 10] = [
    [
        [231, 120, 48, 89, 115, 113, 120, 152, 112],
        [152, 179, 64, 126, 170, 118, 46, 70, 95],
        [175, 69, 143, 80, 85, 82, 72, 155, 103],
        [56, 58, 10, 171, 218, 189, 17, 13, 152],
        [144, 71, 10, 38, 171, 213, 144, 34, 26],
        [114, 26, 17, 163, 44, 195, 21, 10, 173],
        [121, 24, 80, 195, 26, 62, 44, 64, 85],
        [170, 46, 55, 19, 136, 160, 33, 206, 71],
        [63, 20, 8, 114, 114, 208, 12, 9, 226],
        [81, 40, 11, 96, 182, 84, 29, 16, 36],
    ],
    [
        [134, 183, 89, 137, 98, 101, 106, 165, 148],
        [72, 187, 100, 130, 157, 111, 32, 75, 80],
        [66, 102, 167, 99, 74, 62, 40, 234, 128],
        [41, 53, 9, 178, 241, 141, 26, 8, 107],
        [104, 79, 12, 27, 217, 255, 87, 17, 7],
        [74, 43, 26, 146, 73, 166, 49, 23, 157],
        [65, 38, 105, 160, 51, 52, 31, 115, 128],
        [87, 68, 71, 44, 114, 51, 15, 186, 23],
        [47, 41, 14, 110, 182, 183, 21, 17, 194],
        [66, 45, 25, 102, 197, 189, 23, 18, 22],
    ],
    [
        [88, 88, 147, 150, 42, 46, 45, 196, 205],
        [43, 97, 183, 117, 85, 38, 35, 179, 61],
        [39, 53, 200, 87, 26, 21, 43, 232, 171],
        [56, 34, 51, 104, 114, 102, 29, 93, 77],
        [107, 54, 32, 26, 51, 1, 81, 43, 31],
        [39, 28, 85, 171, 58, 165, 90, 98, 64],
        [34, 22, 116, 206, 23, 34, 43, 166, 73],
        [68, 25, 106, 22, 64, 171, 36, 225, 114],
        [34, 19, 21, 102, 132, 188, 16, 76, 124],
        [62, 18, 78, 95, 85, 57, 50, 48, 51],
    ],
    [
        [193, 101, 35, 159, 215, 111, 89, 46, 111],
        [60, 148, 31, 172, 219, 228, 21, 18, 111],
        [112, 113, 77, 85, 179, 255, 38, 120, 114],
        [40, 42, 1, 196, 245, 209, 10, 25, 109],
        [100, 80, 8, 43, 154, 1, 51, 26, 71],
        [88, 43, 29, 140, 166, 213, 37, 43, 154],
        [61, 63, 30, 155, 67, 45, 68, 1, 209],
        [142, 78, 78, 16, 255, 128, 34, 197, 171],
        [41, 40, 5, 102, 211, 183, 4, 1, 221],
        [51, 50, 17, 168, 209, 192, 23, 25, 82],
    ],
    [
        [125, 98, 42, 88, 104, 85, 117, 175, 82],
        [95, 84, 53, 89, 128, 100, 113, 101, 45],
        [75, 79, 123, 47, 51, 128, 81, 171, 1],
        [57, 17, 5, 71, 102, 57, 53, 41, 49],
        [115, 21, 2, 10, 102, 255, 166, 23, 6],
        [38, 33, 13, 121, 57, 73, 26, 1, 85],
        [41, 10, 67, 138, 77, 110, 90, 47, 114],
        [101, 29, 16, 10, 85, 128, 101, 196, 26],
        [57, 18, 10, 102, 102, 213, 34, 20, 43],
        [117, 20, 15, 36, 163, 128, 68, 1, 26],
    ],
    [
        [138, 31, 36, 171, 27, 166, 38, 44, 229],
        [67, 87, 58, 169, 82, 115, 26, 59, 179],
        [63, 59, 90, 180, 59, 166, 93, 73, 154],
        [40, 40, 21, 116, 143, 209, 34, 39, 175],
        [57, 46, 22, 24, 128, 1, 54, 17, 37],
        [47, 15, 16, 183, 34, 223, 49, 45, 183],
        [46, 17, 33, 183, 6, 98, 15, 32, 183],
        [65, 32, 73, 115, 28, 128, 23, 128, 205],
        [40, 3, 9, 115, 51, 192, 18, 6, 223],
        [87, 37, 9, 115, 59, 77, 64, 21, 47],
    ],
    [
        [104, 55, 44, 218, 9, 54, 53, 130, 226],
        [64, 90, 70, 205, 40, 41, 23, 26, 57],
        [54, 57, 112, 184, 5, 41, 38, 166, 213],
        [30, 34, 26, 133, 152, 116, 10, 32, 134],
        [75, 32, 12, 51, 192, 255, 160, 43, 51],
        [39, 19, 53, 221, 26, 114, 32, 73, 255],
        [31, 9, 65, 234, 2, 15, 1, 118, 73],
        [88, 31, 35, 67, 102, 85, 55, 186, 85],
        [56, 21, 23, 111, 59, 205, 45, 37, 192],
        [55, 38, 70, 124, 73, 102, 1, 34, 98],
    ],
    [
        [102, 61, 71, 37, 34, 53, 31, 243, 192],
        [69, 60, 71, 38, 73, 119, 28, 222, 37],
        [68, 45, 128, 34, 1, 47, 11, 245, 171],
        [62, 17, 19, 70, 146, 85, 55, 62, 70],
        [75, 15, 9, 9, 64, 255, 184, 119, 16],
        [37, 43, 37, 154, 100, 163, 85, 160, 1],
        [63, 9, 92, 136, 28, 64, 32, 201, 85],
        [86, 6, 28, 5, 64, 255, 25, 248, 1],
        [56, 8, 17, 132, 137, 255, 55, 116, 128],
        [58, 15, 20, 82, 135, 57, 26, 121, 40],
    ],
    [
        [164, 50, 31, 137, 154, 133, 25, 35, 218],
        [51, 103, 44, 131, 131, 123, 31, 6, 158],
        [86, 40, 64, 135, 148, 224, 45, 183, 128],
        [22, 26, 17, 131, 240, 154, 14, 1, 209],
        [83, 12, 13, 54, 192, 255, 68, 47, 28],
        [45, 16, 21, 91, 64, 222, 7, 1, 197],
        [56, 21, 39, 155, 60, 138, 23, 102, 213],
        [85, 26, 85, 85, 128, 128, 32, 146, 171],
        [18, 11, 7, 63, 144, 171, 4, 4, 246],
        [35, 27, 10, 146, 174, 171, 12, 26, 128],
    ],
    [
        [190, 80, 35, 99, 180, 80, 126, 54, 45],
        [85, 126, 47, 87, 176, 51, 41, 20, 32],
        [101, 75, 128, 139, 118, 146, 116, 128, 85],
        [56, 41, 15, 176, 236, 85, 37, 9, 62],
        [146, 36, 19, 30, 171, 128, 97, 19, 19],
        [71, 30, 17, 119, 118, 255, 17, 18, 138],
        [101, 38, 60, 138, 55, 70, 43, 26, 142],
        [138, 45, 61, 62, 219, 1, 81, 188, 64],
        [32, 41, 20, 117, 151, 142, 20, 21, 163],
        [112, 19, 12, 61, 195, 128, 48, 4, 24],
    ],
];

fn decode_vp8_lossy(bytes: &[u8], context: &Context) -> Result<(u32, u32, Vec<u8>), Failure> {
    if bytes.len() < 10 {
        return skip("truncated VP8 frame header");
    }
    let tag = u32::from(bytes[0]) | (u32::from(bytes[1]) << 8) | (u32::from(bytes[2]) << 16);
    if (tag & 1) != 0 {
        return skip("VP8 inter-frame is not supported in still WebP");
    }
    let part0_len = (tag >> 5) as usize;
    if bytes[3] != 0x9D || bytes[4] != 0x01 || bytes[5] != 0x2A {
        return skip("invalid VP8 keyframe start code");
    }
    let width = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]) & 0x3FFF);
    let height = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]) & 0x3FFF);
    check_input_dimensions(width, height)?;
    let part0_end = 10usize
        .checked_add(part0_len)
        .filter(|&e| e <= bytes.len())
        .ok_or_else(|| skip_str("truncated VP8 partition 0".to_owned()))?;

    let mut hdr = BoolDec::new(&bytes[10..part0_end])?;
    let _color_space = hdr.read_flag();
    let _clamping = hdr.read_flag();

    // Segmentation header.
    let seg_enabled = hdr.read_flag();
    let mut seg_update_map = false;
    let mut seg_abs = false;
    let mut seg_q = [0i32; 4];
    let mut seg_probs = [255u8; 3];
    if seg_enabled {
        seg_update_map = hdr.read_flag();
        let update_data = hdr.read_flag();
        if update_data {
            seg_abs = hdr.read_flag();
            for q in &mut seg_q {
                if hdr.read_flag() {
                    *q = hdr.read_signed(7);
                }
            }
            for _ in 0..4 {
                if hdr.read_flag() {
                    let _ = hdr.read_signed(6);
                }
            }
        }
        if seg_update_map {
            for p in &mut seg_probs {
                if hdr.read_flag() {
                    *p = hdr.read_lit(8) as u8;
                }
            }
        }
    }

    // Loop filter header (skip values cleanly).
    let _filter_type = hdr.read_flag();
    let _filter_level = hdr.read_lit(6);
    let _sharpness = hdr.read_lit(3);
    if hdr.read_flag() && hdr.read_flag() {
        for _ in 0..4 {
            if hdr.read_flag() {
                let _ = hdr.read_signed(6);
            }
        }
        for _ in 0..4 {
            if hdr.read_flag() {
                let _ = hdr.read_signed(6);
            }
        }
    }

    let log2_parts = hdr.read_lit(2) as usize;
    let num_parts = 1usize << log2_parts;
    let y_ac_qi = hdr.read_lit(7) as i32;
    let y_dc_delta = if hdr.read_flag() {
        hdr.read_signed(4)
    } else {
        0
    };
    let y2_dc_delta = if hdr.read_flag() {
        hdr.read_signed(4)
    } else {
        0
    };
    let y2_ac_delta = if hdr.read_flag() {
        hdr.read_signed(4)
    } else {
        0
    };
    let uv_dc_delta = if hdr.read_flag() {
        hdr.read_signed(4)
    } else {
        0
    };
    let uv_ac_delta = if hdr.read_flag() {
        hdr.read_signed(4)
    } else {
        0
    };
    let _refresh_entropy = hdr.read_flag();

    let mut coeff_probs = VP8_DEFAULT_COEFF_PROBS;
    for t in 0..4 {
        for b in 0..8 {
            for c in 0..3 {
                for p in 0..11 {
                    if hdr.read_bool(VP8_COEFF_UPDATE_PROBS[t][b][c][p]) != 0 {
                        coeff_probs[t][b][c][p] = hdr.read_lit(8) as u8;
                    }
                }
            }
        }
    }
    let mb_no_skip = hdr.read_flag();
    let skip_prob = if mb_no_skip { hdr.read_lit(8) as u8 } else { 0 };

    // Token partitions.
    let mut part_start = part0_end + (num_parts - 1) * 3;
    if part_start > bytes.len() {
        return skip("truncated VP8 token partition table");
    }
    let mut parts = Vec::with_capacity(num_parts);
    for i in 0..num_parts {
        let len = if i + 1 < num_parts {
            let off = part0_end + i * 3;
            usize::from(bytes[off])
                | (usize::from(bytes[off + 1]) << 8)
                | (usize::from(bytes[off + 2]) << 16)
        } else {
            bytes.len().saturating_sub(part_start)
        };
        let end = part_start.saturating_add(len).min(bytes.len());
        parts.push(BoolDec::new(&bytes[part_start..end])?);
        part_start = end;
    }

    let mb_w = (width as usize).div_ceil(16);
    let mb_h = (height as usize).div_ceil(16);
    let y_stride = mb_w * 16;
    let uv_stride = mb_w * 8;
    let mut y_plane = vec![128u8; y_stride * mb_h * 16];
    let mut u_plane = vec![128u8; uv_stride * mb_h * 8];
    let mut v_plane = vec![128u8; uv_stride * mb_h * 8];

    let mut above_bmode = vec![0u8; mb_w * 4];
    let mut above_y_nz = vec![0u8; mb_w * 4];
    let mut above_u_nz = vec![0u8; mb_w * 2];
    let mut above_v_nz = vec![0u8; mb_w * 2];
    let mut above_y2_nz = vec![0u8; mb_w];

    for mby in 0..mb_h {
        if mby.is_multiple_of(8) {
            context.check_deadline()?;
        }
        let mut left_bmode = [0u8; 4];
        let mut left_y_nz = [0u8; 4];
        let mut left_u_nz = [0u8; 2];
        let mut left_v_nz = [0u8; 2];
        let mut left_y2_nz = 0u8;
        let part = &mut parts[mby % num_parts];

        for mbx in 0..mb_w {
            let seg_id = if seg_enabled && seg_update_map {
                let b0 = hdr.read_bool(seg_probs[0]);
                if b0 == 0 {
                    usize::from(hdr.read_bool(seg_probs[1]))
                } else {
                    2 + usize::from(hdr.read_bool(seg_probs[2]))
                }
            } else {
                0
            };
            let base_q = if seg_enabled {
                if seg_abs {
                    seg_q[seg_id]
                } else {
                    y_ac_qi + seg_q[seg_id]
                }
            } else {
                y_ac_qi
            };
            let clamp_q = |q: i32| q.clamp(0, 127) as usize;
            let q_ydc = VP8_DC_QLOOKUP[clamp_q(base_q + y_dc_delta)];
            let q_yac = VP8_AC_QLOOKUP[clamp_q(base_q)];
            let q_y2dc = VP8_DC_QLOOKUP[clamp_q(base_q + y2_dc_delta)] * 2;
            let q_y2ac = (VP8_AC_QLOOKUP[clamp_q(base_q + y2_ac_delta)] * 155 / 100).max(8);
            let q_uvdc = VP8_DC_QLOOKUP[clamp_q(base_q + uv_dc_delta)].min(132);
            let q_uvac = VP8_AC_QLOOKUP[clamp_q(base_q + uv_ac_delta)];

            let skip_coeffs = if mb_no_skip {
                hdr.read_bool(skip_prob) != 0
            } else {
                false
            };
            let y_mode = hdr.read_tree(&VP8_KF_YMODE_TREE, &VP8_KF_YMODE_PROBS) as u8;
            let mut bmodes = [0u8; 16];
            if y_mode == 4 {
                for r in 0..4 {
                    for c in 0..4 {
                        let a = usize::from(above_bmode[mbx * 4 + c]);
                        let l = usize::from(left_bmode[r]);
                        let m = hdr.read_tree(&VP8_BMODE_TREE, &VP8_KF_BMODE_PROBS[a][l]) as u8;
                        bmodes[r * 4 + c] = m;
                        above_bmode[mbx * 4 + c] = m;
                        left_bmode[r] = m;
                    }
                }
            } else {
                let bm = match y_mode {
                    1 => 2, // V_PRED -> B_VE_PRED
                    2 => 3, // H_PRED -> B_HE_PRED
                    3 => 1, // TM_PRED -> B_TM_PRED
                    _ => 0, // DC_PRED -> B_DC_PRED
                };
                for c in 0..4 {
                    above_bmode[mbx * 4 + c] = bm;
                    left_bmode[c] = bm;
                }
            }
            let uv_mode = hdr.read_tree(&VP8_UV_MODE_TREE, &VP8_KF_UV_PROBS) as u8;

            // Decode coefficients.
            let mut y2 = [0i16; 16];
            if y_mode != 4 {
                if !skip_coeffs {
                    let ctx = usize::from(above_y2_nz[mbx] + left_y2_nz);
                    let nz =
                        vp8_decode_block(part, &mut y2, 1, 0, ctx, &coeff_probs, q_y2dc, q_y2ac);
                    above_y2_nz[mbx] = nz;
                    left_y2_nz = nz;
                    vp8_iwht4x4(&mut y2);
                } else {
                    above_y2_nz[mbx] = 0;
                    left_y2_nz = 0;
                }
            }

            if y_mode != 4 {
                vp8_predict_16x16(&mut y_plane, y_stride, mbx * 16, mby * 16, y_mode);
            }
            for r in 0..4 {
                for c in 0..4 {
                    if y_mode == 4 {
                        vp8_predict_4x4(
                            &mut y_plane,
                            y_stride,
                            mbx * 16 + c * 4,
                            mby * 16 + r * 4,
                            bmodes[r * 4 + c],
                            mbx == 0 && c == 0,
                            mby == 0 && r == 0,
                        );
                    }
                    let mut blk = [0i16; 16];
                    if y_mode != 4 {
                        blk[0] = y2[r * 4 + c];
                    }
                    if !skip_coeffs {
                        let btype = if y_mode == 4 { 3 } else { 0 };
                        let first = if y_mode == 4 { 0 } else { 1 };
                        let ctx = usize::from(above_y_nz[mbx * 4 + c] + left_y_nz[r]);
                        let nz = vp8_decode_block(
                            part,
                            &mut blk,
                            btype,
                            first,
                            ctx,
                            &coeff_probs,
                            q_ydc,
                            q_yac,
                        );
                        above_y_nz[mbx * 4 + c] = nz;
                        left_y_nz[r] = nz;
                        if nz != 0 || blk[0] != 0 {
                            vp8_idct4x4_add(
                                &blk,
                                &mut y_plane,
                                y_stride,
                                mbx * 16 + c * 4,
                                mby * 16 + r * 4,
                            );
                        }
                    } else {
                        above_y_nz[mbx * 4 + c] = 0;
                        left_y_nz[r] = 0;
                        if blk[0] != 0 {
                            vp8_idct4x4_add(
                                &blk,
                                &mut y_plane,
                                y_stride,
                                mbx * 16 + c * 4,
                                mby * 16 + r * 4,
                            );
                        }
                    }
                }
            }

            vp8_predict_8x8(&mut u_plane, uv_stride, mbx * 8, mby * 8, uv_mode);
            vp8_predict_8x8(&mut v_plane, uv_stride, mbx * 8, mby * 8, uv_mode);
            for (plane, above_nz, left_nz) in [
                (&mut u_plane, &mut above_u_nz, &mut left_u_nz),
                (&mut v_plane, &mut above_v_nz, &mut left_v_nz),
            ] {
                for (r, lnz) in left_nz.iter_mut().enumerate() {
                    for c in 0..2 {
                        let mut blk = [0i16; 16];
                        if !skip_coeffs {
                            let ctx = usize::from(above_nz[mbx * 2 + c] + *lnz);
                            let nz = vp8_decode_block(
                                part,
                                &mut blk,
                                2,
                                0,
                                ctx,
                                &coeff_probs,
                                q_uvdc,
                                q_uvac,
                            );
                            above_nz[mbx * 2 + c] = nz;
                            *lnz = nz;
                            if nz != 0 {
                                vp8_idct4x4_add(
                                    &blk,
                                    plane,
                                    uv_stride,
                                    mbx * 8 + c * 4,
                                    mby * 8 + r * 4,
                                );
                            }
                        } else {
                            above_nz[mbx * 2 + c] = 0;
                            *lnz = 0;
                        }
                    }
                }
            }
        }
    }

    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let yv = y_plane[y * y_stride + x];
            let uv_idx = (y / 2) * uv_stride + (x / 2);
            let (r, g, b) = ycbcr_to_rgb(yv, u_plane[uv_idx], v_plane[uv_idx]);
            let o = (y * w + x) * 3;
            rgb[o] = r;
            rgb[o + 1] = g;
            rgb[o + 2] = b;
        }
    }
    Ok((width, height, rgb))
}

#[expect(
    clippy::too_many_arguments,
    reason = "VP8 4x4 block token decoder needs bitstream, output, type, start index, context, probs, and quantizers"
)]
fn vp8_decode_block(
    part: &mut BoolDec<'_>,
    out: &mut [i16; 16],
    btype: usize,
    first: usize,
    mut ctx: usize,
    probs: &[[[[u8; 11]; 3]; 8]; 4],
    q_dc: i16,
    q_ac: i16,
) -> u8 {
    const CAT_BASE: [i16; 6] = [5, 7, 11, 19, 35, 67];
    const CAT_PROBS: [&[u8]; 6] = [
        &[159],
        &[165, 145],
        &[173, 148, 140],
        &[176, 155, 140, 135],
        &[180, 157, 141, 134, 130],
        &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129],
    ];
    let mut has_nz = 0u8;
    let mut i = first;
    let mut skip_eob = false;
    while i < 16 {
        let p = &probs[btype][VP8_COEFF_BANDS[i]][ctx];
        if !skip_eob && part.read_bool(p[0]) == 0 {
            break;
        }
        let mut node = 2i8;
        let tok = loop {
            let bit = part.read_bool(p[(node >> 1) as usize]);
            node = VP8_COEFF_TREE[usize::from((node as u8) + bit)];
            if node <= 0 {
                break -node;
            }
        };
        if tok == 0 {
            ctx = 0;
            skip_eob = true;
            i += 1;
            continue;
        }
        skip_eob = false;
        let mag = if tok <= 4 {
            i16::from(tok)
        } else {
            let cat = (tok - 5) as usize;
            let mut extra = 0i16;
            for &cp in CAT_PROBS[cat] {
                extra = (extra << 1) | i16::from(part.read_bool(cp));
            }
            CAT_BASE[cat] + extra
        };
        let val = if part.read_flag() { -mag } else { mag };
        let q = if i == 0 { q_dc } else { q_ac };
        out[VP8_ZIGZAG[i]] = val.saturating_mul(q);
        has_nz = 1;
        ctx = if mag == 1 { 1 } else { 2 };
        i += 1;
    }
    has_nz
}

fn vp8_iwht4x4(b: &mut [i16; 16]) {
    let mut tmp = [0i32; 16];
    for c in 0..4 {
        let a = i32::from(b[c]) + i32::from(b[12 + c]);
        let b1 = i32::from(b[4 + c]) + i32::from(b[8 + c]);
        let c1 = i32::from(b[4 + c]) - i32::from(b[8 + c]);
        let d = i32::from(b[c]) - i32::from(b[12 + c]);
        tmp[c] = a + b1;
        tmp[4 + c] = c1 + d;
        tmp[8 + c] = a - b1;
        tmp[12 + c] = d - c1;
    }
    for r in 0..4 {
        let o = r * 4;
        let a = tmp[o] + tmp[o + 3];
        let b1 = tmp[o + 1] + tmp[o + 2];
        let c1 = tmp[o + 1] - tmp[o + 2];
        let d = tmp[o] - tmp[o + 3];
        b[o] = ((a + b1 + 3) >> 3) as i16;
        b[o + 1] = ((c1 + d + 3) >> 3) as i16;
        b[o + 2] = ((a - b1 + 3) >> 3) as i16;
        b[o + 3] = ((d - c1 + 3) >> 3) as i16;
    }
}

fn vp8_idct4x4_add(input: &[i16; 16], dst: &mut [u8], stride: usize, x0: usize, y0: usize) {
    const C1: i32 = 20091;
    const C2: i32 = 35468;
    let mut tmp = [0i32; 16];
    for c in 0..4 {
        let i0 = i32::from(input[c]);
        let i1 = i32::from(input[4 + c]);
        let i2 = i32::from(input[8 + c]);
        let i3 = i32::from(input[12 + c]);
        let a1 = i0 + i2;
        let b1 = i0 - i2;
        let t1 = (i1 * C2) >> 16;
        let t2 = i3 + ((i3 * C1) >> 16);
        let c1 = t1 - t2;
        let t1 = i1 + ((i1 * C1) >> 16);
        let t2 = (i3 * C2) >> 16;
        let d1 = t1 + t2;
        tmp[c] = a1 + d1;
        tmp[4 + c] = b1 + c1;
        tmp[8 + c] = b1 - c1;
        tmp[12 + c] = a1 - d1;
    }
    for r in 0..4 {
        let o = r * 4;
        let a1 = tmp[o] + tmp[o + 2];
        let b1 = tmp[o] - tmp[o + 2];
        let t1 = (tmp[o + 1] * C2) >> 16;
        let t2 = tmp[o + 3] + ((tmp[o + 3] * C1) >> 16);
        let c1 = t1 - t2;
        let t1 = tmp[o + 1] + ((tmp[o + 1] * C1) >> 16);
        let t2 = (tmp[o + 3] * C2) >> 16;
        let d1 = t1 + t2;
        let vals = [
            (a1 + d1 + 4) >> 3,
            (b1 + c1 + 4) >> 3,
            (b1 - c1 + 4) >> 3,
            (a1 - d1 + 4) >> 3,
        ];
        let row = (y0 + r) * stride + x0;
        for (c, &v) in vals.iter().enumerate() {
            dst[row + c] = (i32::from(dst[row + c]) + v).clamp(0, 255) as u8;
        }
    }
}

fn vp8_predict_block(plane: &mut [u8], stride: usize, x0: usize, y0: usize, size: usize, mode: u8) {
    match mode {
        0 => {
            let mut sum = 0u32;
            let mut sh = 0u32;
            if y0 > 0 {
                for x in 0..size {
                    sum += u32::from(plane[(y0 - 1) * stride + x0 + x]);
                }
                sh += if size == 16 { 4 } else { 3 };
            }
            if x0 > 0 {
                for y in 0..size {
                    sum += u32::from(plane[(y0 + y) * stride + x0 - 1]);
                }
                if y0 > 0 {
                    sh += 1;
                } else {
                    sh += if size == 16 { 4 } else { 3 };
                }
            }
            let dc = if x0 == 0 && y0 == 0 {
                128u8
            } else {
                ((sum + (1u32 << (sh - 1))) >> sh) as u8
            };
            for y in 0..size {
                plane[(y0 + y) * stride + x0..(y0 + y) * stride + x0 + size].fill(dc);
            }
        }
        1 => {
            for y in 0..size {
                for x in 0..size {
                    plane[(y0 + y) * stride + x0 + x] = if y0 > 0 {
                        plane[(y0 - 1) * stride + x0 + x]
                    } else {
                        127
                    };
                }
            }
        }
        2 => {
            for y in 0..size {
                let left = if x0 > 0 {
                    plane[(y0 + y) * stride + x0 - 1]
                } else {
                    129
                };
                plane[(y0 + y) * stride + x0..(y0 + y) * stride + x0 + size].fill(left);
            }
        }
        _ => {
            let tl = if x0 > 0 && y0 > 0 {
                i32::from(plane[(y0 - 1) * stride + x0 - 1])
            } else if y0 > 0 {
                129
            } else {
                127
            };
            for y in 0..size {
                let l = if x0 > 0 {
                    i32::from(plane[(y0 + y) * stride + x0 - 1])
                } else {
                    129
                };
                for x in 0..size {
                    let t = if y0 > 0 {
                        i32::from(plane[(y0 - 1) * stride + x0 + x])
                    } else {
                        127
                    };
                    plane[(y0 + y) * stride + x0 + x] = (l + t - tl).clamp(0, 255) as u8;
                }
            }
        }
    }
}

fn vp8_predict_16x16(plane: &mut [u8], stride: usize, x0: usize, y0: usize, mode: u8) {
    vp8_predict_block(plane, stride, x0, y0, 16, mode);
}

fn vp8_predict_8x8(plane: &mut [u8], stride: usize, x0: usize, y0: usize, mode: u8) {
    vp8_predict_block(plane, stride, x0, y0, 8, mode);
}

fn vp8_predict_4x4(
    plane: &mut [u8],
    stride: usize,
    x0: usize,
    y0: usize,
    mode: u8,
    left_edge: bool,
    top_edge: bool,
) {
    let mut a = [127u8; 8];
    if !top_edge {
        for (i, slot) in a.iter_mut().enumerate().take(4) {
            *slot = plane[(y0 - 1) * stride + x0 + i];
        }
        let a3 = a[3];
        for (i, slot) in a.iter_mut().enumerate().skip(4) {
            *slot = if x0 + i < stride {
                plane[(y0 - 1) * stride + x0 + i]
            } else {
                a3
            };
        }
    }
    let mut l = [129u8; 4];
    if !left_edge {
        for (i, slot) in l.iter_mut().enumerate() {
            *slot = plane[(y0 + i) * stride + x0 - 1];
        }
    }
    let p = if !left_edge && !top_edge {
        plane[(y0 - 1) * stride + x0 - 1]
    } else if !top_edge {
        129
    } else {
        127
    };
    let avg2_u8 = |x: u8, y: u8| ((u16::from(x) + u16::from(y) + 1) >> 1) as u8;
    let avg3_u8 =
        |x: u8, y: u8, z: u8| ((u16::from(x) + 2 * u16::from(y) + u16::from(z) + 2) >> 2) as u8;

    let mut blk = [[0u8; 4]; 4];
    match mode {
        0 => {
            let sum: u16 = a[..4].iter().chain(&l).map(|&v| u16::from(v)).sum();
            let dc = ((sum + 4) >> 3) as u8;
            blk = [[dc; 4]; 4];
        }
        1 => {
            for r in 0..4 {
                for c in 0..4 {
                    blk[r][c] =
                        (i32::from(l[r]) + i32::from(a[c]) - i32::from(p)).clamp(0, 255) as u8;
                }
            }
        }
        2 => {
            let v = [
                avg3_u8(p, a[0], a[1]),
                avg3_u8(a[0], a[1], a[2]),
                avg3_u8(a[1], a[2], a[3]),
                avg3_u8(a[2], a[3], a[4]),
            ];
            blk = [v; 4];
        }
        3 => {
            let h = [
                avg3_u8(p, l[0], l[1]),
                avg3_u8(l[0], l[1], l[2]),
                avg3_u8(l[1], l[2], l[3]),
                avg3_u8(l[2], l[3], l[3]),
            ];
            for r in 0..4 {
                blk[r] = [h[r]; 4];
            }
        }
        4 => {
            let d = [
                avg3_u8(a[0], a[1], a[2]),
                avg3_u8(a[1], a[2], a[3]),
                avg3_u8(a[2], a[3], a[4]),
                avg3_u8(a[3], a[4], a[5]),
                avg3_u8(a[4], a[5], a[6]),
                avg3_u8(a[5], a[6], a[7]),
                avg3_u8(a[6], a[7], a[7]),
            ];
            for (r, row) in blk.iter_mut().enumerate() {
                row.copy_from_slice(&d[r..r + 4]);
            }
        }
        5 => {
            let e = [l[3], l[2], l[1], l[0], p, a[0], a[1], a[2], a[3]];
            for (r, row) in blk.iter_mut().enumerate() {
                for (c, cell) in row.iter_mut().enumerate() {
                    let k = 3 + c - r;
                    *cell = avg3_u8(e[k], e[k + 1], e[k + 2]);
                }
            }
        }
        6 => {
            let e = [l[3], l[2], l[1], l[0], p, a[0], a[1], a[2], a[3]];
            blk[0][0] = avg2_u8(p, a[0]);
            blk[0][1] = avg2_u8(a[0], a[1]);
            blk[0][2] = avg2_u8(a[1], a[2]);
            blk[0][3] = avg2_u8(a[2], a[3]);
            blk[1][0] = avg3_u8(l[0], p, a[0]);
            blk[1][1] = avg3_u8(p, a[0], a[1]);
            blk[1][2] = avg3_u8(a[0], a[1], a[2]);
            blk[1][3] = avg3_u8(a[1], a[2], a[3]);
            blk[2][0] = avg3_u8(e[1], e[2], e[3]);
            blk[2][1] = blk[0][0];
            blk[2][2] = blk[0][1];
            blk[2][3] = blk[0][2];
            blk[3][0] = avg3_u8(e[0], e[1], e[2]);
            blk[3][1] = blk[1][0];
            blk[3][2] = blk[1][1];
            blk[3][3] = blk[1][2];
        }
        7 => {
            blk[0][0] = avg2_u8(a[0], a[1]);
            blk[0][1] = avg2_u8(a[1], a[2]);
            blk[0][2] = avg2_u8(a[2], a[3]);
            blk[0][3] = avg2_u8(a[3], a[4]);
            blk[1][0] = avg3_u8(a[0], a[1], a[2]);
            blk[1][1] = avg3_u8(a[1], a[2], a[3]);
            blk[1][2] = avg3_u8(a[2], a[3], a[4]);
            blk[1][3] = avg3_u8(a[3], a[4], a[5]);
            blk[2][0] = blk[0][1];
            blk[2][1] = blk[0][2];
            blk[2][2] = blk[0][3];
            blk[2][3] = avg3_u8(a[4], a[5], a[6]);
            blk[3][0] = blk[1][1];
            blk[3][1] = blk[1][2];
            blk[3][2] = blk[1][3];
            blk[3][3] = avg3_u8(a[5], a[6], a[7]);
        }
        8 => {
            blk[0][0] = avg2_u8(l[0], p);
            blk[0][1] = avg3_u8(l[0], p, a[0]);
            blk[0][2] = avg3_u8(p, a[0], a[1]);
            blk[0][3] = avg3_u8(a[0], a[1], a[2]);
            blk[1][0] = avg2_u8(l[1], l[0]);
            blk[1][1] = avg3_u8(l[1], l[0], p);
            blk[1][2] = blk[0][0];
            blk[1][3] = blk[0][1];
            blk[2][0] = avg2_u8(l[2], l[1]);
            blk[2][1] = avg3_u8(l[2], l[1], l[0]);
            blk[2][2] = blk[1][0];
            blk[2][3] = blk[1][1];
            blk[3][0] = avg2_u8(l[3], l[2]);
            blk[3][1] = avg3_u8(l[3], l[2], l[1]);
            blk[3][2] = blk[2][0];
            blk[3][3] = blk[2][1];
        }
        _ => {
            blk[0][0] = avg2_u8(l[0], l[1]);
            blk[0][1] = avg3_u8(l[0], l[1], l[2]);
            blk[0][2] = avg2_u8(l[1], l[2]);
            blk[0][3] = avg3_u8(l[1], l[2], l[3]);
            blk[1][0] = blk[0][2];
            blk[1][1] = blk[0][3];
            blk[1][2] = avg2_u8(l[2], l[3]);
            blk[1][3] = avg3_u8(l[2], l[3], l[3]);
            blk[2][0] = blk[1][2];
            blk[2][1] = blk[1][3];
            blk[2][2] = l[3];
            blk[2][3] = l[3];
            blk[3] = [l[3]; 4];
        }
    }
    for (r, blk_row) in blk.iter().enumerate() {
        let row = (y0 + r) * stride + x0;
        plane[row..row + 4].copy_from_slice(blk_row);
    }
}
