//! Platform linker flags and BWT-packed cold texts for the `weavon` CLI binary.

use std::io;
use std::path::PathBuf;

/// Compresses `raw` with BWT + MTF + bijective RLE0 (RUNA/RUNB) + order-0
/// adaptive range coding. Decoded by `weavon::decompress_bwt`.
fn bwt_compress(raw: &[u8]) -> io::Result<Vec<u8>> {
    let n = raw.len();
    let len_u32 = u32::try_from(n).map_err(io::Error::other)?;
    if n == 0 {
        return Ok(vec![0; 8]);
    }

    let mut sa: Vec<usize> = (0..n).collect();
    let mut rank: Vec<usize> = raw.iter().map(|&b| usize::from(b)).collect();
    let mut tmp = vec![0usize; n];
    let mut sa_tmp = vec![0usize; n];
    let mut classes = 256usize;
    let mut k = 1usize;

    let mut cnt = vec![0usize; classes.max(n) + 1];
    for &r in &rank {
        cnt[r] += 1;
    }
    let mut sum = 0usize;
    for c in &mut cnt[..classes] {
        let v = *c;
        *c = sum;
        sum += v;
    }
    for (i, &r) in rank.iter().enumerate() {
        sa[cnt[r]] = i;
        cnt[r] += 1;
    }
    tmp[sa[0]] = 0;
    let mut num_classes = 1usize;
    for j in 1..n {
        if rank[sa[j]] != rank[sa[j - 1]] {
            num_classes += 1;
        }
        tmp[sa[j]] = num_classes - 1;
    }
    std::mem::swap(&mut rank, &mut tmp);
    classes = num_classes;

    while k < n && classes < n {
        for j in 0..n {
            let idx = sa[j];
            sa_tmp[j] = if idx >= k { idx - k } else { idx + n - k };
        }
        cnt[..classes].fill(0);
        for &idx in &sa_tmp {
            cnt[rank[idx]] += 1;
        }
        let mut s = 0usize;
        for c in &mut cnt[..classes] {
            let v = *c;
            *c = s;
            s += v;
        }
        for &idx in &sa_tmp {
            let r = rank[idx];
            sa[cnt[r]] = idx;
            cnt[r] += 1;
        }
        tmp[sa[0]] = 0;
        let mut next_classes = 1usize;
        for j in 1..n {
            let prev = sa[j - 1];
            let cur = sa[j];
            let prev2 = (prev + k) % n;
            let cur2 = (cur + k) % n;
            if rank[prev] != rank[cur] || rank[prev2] != rank[cur2] {
                next_classes += 1;
            }
            tmp[cur] = next_classes - 1;
        }
        std::mem::swap(&mut rank, &mut tmp);
        classes = next_classes;
        k <<= 1;
    }

    let primary = sa
        .iter()
        .position(|&i| i == 0)
        .ok_or_else(|| io::Error::other("BWT missing primary index"))?;
    let primary_u32 = u32::try_from(primary).map_err(io::Error::other)?;
    let last: Vec<u8> = sa
        .iter()
        .map(|&i| raw[if i == 0 { n - 1 } else { i - 1 }])
        .collect();

    let mut bitmap = [0u8; 32];
    for &b in raw {
        bitmap[usize::from(b >> 3)] |= 1u8 << (b & 7);
    }
    let mut alpha = Vec::with_capacity(256);
    for b in 0u16..=255 {
        if (bitmap[usize::from(b >> 3)] & (1u8 << (b & 7))) != 0 {
            alpha.push(b as u8);
        }
    }

    let mut syms: Vec<u16> = Vec::with_capacity(n);
    let mut zeros = 0usize;
    let flush_zeros = |zeros: &mut usize, syms: &mut Vec<u16>| {
        let mut z = *zeros;
        while z > 0 {
            z -= 1;
            syms.push((z & 1) as u16);
            z >>= 1;
        }
        *zeros = 0;
    };
    for &b in &last {
        let idx = alpha
            .iter()
            .position(|&x| x == b)
            .ok_or_else(|| io::Error::other("MTF missing byte"))?;
        if idx == 0 {
            zeros += 1;
        } else {
            flush_zeros(&mut zeros, &mut syms);
            syms.push((idx + 1) as u16);
            alpha.copy_within(0..idx, 1);
            alpha[0] = b;
        }
    }
    flush_zeros(&mut zeros, &mut syms);

    let alpha_sz = alpha.len() + 1;
    let mut freq = vec![1u16; alpha_sz];
    let mut tot = alpha_sz as u32;
    let mut low = 0u64;
    let mut range = 0xFFFF_FFFFu32;
    let mut cache = 0u8;
    let mut cache_size = 1u64;
    let mut coded = Vec::with_capacity(n / 2);

    let shift_low = |low: &mut u64, cache: &mut u8, cache_size: &mut u64, out: &mut Vec<u8>| {
        if (*low as u32) < 0xFF00_0000 || (*low >> 32) != 0 {
            let mut temp = *cache;
            let carry = (*low >> 32) as u8;
            loop {
                out.push(temp.wrapping_add(carry));
                temp = 0xFF;
                *cache_size -= 1;
                if *cache_size == 0 {
                    break;
                }
            }
            *cache = ((*low >> 24) & 0xFF) as u8;
        }
        *cache_size += 1;
        *low = ((*low as u32) << 8) as u64;
    };

    for &sym in &syms {
        let s = usize::from(sym);
        let mut cum = 0u32;
        for &f in &freq[..s] {
            cum += u32::from(f);
        }
        let f = u32::from(freq[s]);
        let step = range / tot;
        low += u64::from(step) * u64::from(cum);
        range = step * f;
        while range < (1 << 24) {
            range <<= 8;
            shift_low(&mut low, &mut cache, &mut cache_size, &mut coded);
        }
        freq[s] += 8;
        tot += 8;
        if tot >= 16384 {
            tot = 0;
            for v in &mut freq {
                *v = (*v + 1) >> 1;
                tot += u32::from(*v);
            }
        }
    }
    for _ in 0..5 {
        shift_low(&mut low, &mut cache, &mut cache_size, &mut coded);
    }

    let mut out = Vec::with_capacity(40 + coded.len());
    out.extend_from_slice(&len_u32.to_le_bytes());
    out.extend_from_slice(&primary_u32.to_le_bytes());
    out.extend_from_slice(&bitmap);
    if let Some(payload) = coded.get(1..) {
        out.extend_from_slice(payload);
    }
    Ok(out)
}

fn pack_cold_texts() -> io::Result<()> {
    println!("cargo:rerun-if-changed=cold_texts.txt");
    let manifest = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?,
    );
    let out_dir = PathBuf::from(
        std::env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );
    let text = std::fs::read_to_string(manifest.join("cold_texts.txt"))?.replace("\r\n", "\n");
    std::fs::write(out_dir.join("cli_cold.bwt"), bwt_compress(text.as_bytes())?)
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=link/elf-no-eh-frame.ld");
    println!("cargo:rerun-if-env-changed=WEAVON_DIST_LINK");
    pack_cold_texts()?;

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let dist_link = std::env::var("WEAVON_DIST_LINK")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
    if target_os == "macos" {
        // Drop unused system dylibs (such as libiconv.2.dylib) to cut cold-start cost.
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,-dead_strip_dylibs");
        if std::env::var("CARGO_CFG_DEBUG_ASSERTIONS").is_err() {
            // Release/dist binaries strip symbols; omit the 59 KB LC_FUNCTION_STARTS
            // table generated for LLVM's AArch64 machine-outlined stubs.
            println!("cargo:rustc-link-arg-bin=weavon=-Wl,-no_function_starts");
        }
    } else if target_os == "linux" && dist_link {
        let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?;
        let script = PathBuf::from(manifest_dir)
            .join("link")
            .join("elf-no-eh-frame.ld")
            .canonicalize()?;
        let script = script
            .to_str()
            .ok_or_else(|| io::Error::other("link/elf-no-eh-frame.ld path is not valid UTF-8"))?;
        // With panic = "abort" and lld (opted in via WEAVON_DIST_LINK=1 in
        // release CI; Cargo always reports CARGO_CFG_PANIC=unwind to build.rs),
        // Linux dist binaries do not unwind through ELF .eh_frame tables;
        // discarding them alongside ICF saves ~1.5-2.0 MB. Pass the script via
        // -Xlinker so commas in checkout paths do not split the argument.
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,--icf=all");
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,-O2");
        println!("cargo:rustc-link-arg-bin=weavon=-Wl,--no-eh-frame-hdr");
        println!("cargo:rustc-link-arg-bin=weavon=-Xlinker");
        println!("cargo:rustc-link-arg-bin=weavon={script}");
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
            // DT_RELR is supported by musl 1.2+; omit for gnu to keep glibc 2.35 compatibility.
            println!("cargo:rustc-link-arg-bin=weavon=-Wl,-z,pack-relative-relocs");
        }
    }

    Ok(())
}
