use super::*;

use weavon_core::templates::Val;

const MIB: usize = 1 << 20;

/// Builds a PNG file with one IDAT chunk of `idat`. The `tag` goes into a
/// text chunk, so files with the same pixels have different bytes.
fn tagged_png(
    width: u32,
    height: u32,
    depth: u8,
    color_type: u8,
    idat: &[u8],
    tag: u32,
) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([depth, color_type, 0, 0, 0]);
    out.extend(png_chunk(b"IHDR", &header));
    out.extend(png_chunk(b"tEXt", &tag.to_be_bytes()));
    out.extend(png_chunk(b"IDAT", idat));
    out.extend(png_chunk(b"IEND", b""));
    out
}

/// Returns the compressed scanlines of an image with one color.
fn solid_idat(row_bytes: usize, height: u32) -> Vec<u8> {
    let mut scanlines = Vec::with_capacity((row_bytes + 1) * height as usize);
    for _ in 0..height {
        scanlines.push(0);
        scanlines.extend(std::iter::repeat_n(0x80, row_bytes));
    }
    zlib(&scanlines)
}

/// Returns an RGB PNG file of random pixels, which zlib cannot make smaller.
fn noise_png(side: u32, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let rows: Vec<Vec<u8>> = (0..side)
        .map(|_| {
            (0..side * 3)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state.to_le_bytes()[0]
                })
                .collect()
        })
        .collect();
    png_rows(side, 2, &rows, 0)
}

fn svg() -> Vec<u8> {
    br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#.to_vec()
}

fn render_vars(document: &Pandoc, context: &mut Context, mib: Option<&str>) -> Vec<u8> {
    let mut options = WriterOptions::default();
    if let Some(mib) = mib {
        options
            .variables
            .insert("pdf-max-image-mib", Val::text(mib));
    }
    let pdf = write_embedded_pdf_from_writer_options(document, &options, context).unwrap();
    check_structure(&pdf);
    pdf
}

fn widths(pdf: &[u8]) -> Vec<u32> {
    image_objects(pdf)
        .iter()
        .filter_map(|object| {
            let after = object.dict.split("/Width ").nth(1)?;
            after.split_whitespace().next()?.parse().ok()
        })
        .collect()
}

fn fallbacks(context: &Context) -> Vec<(String, String)> {
    context
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.code, "W_PDF_IMAGE_FALLBACK");
            (
                diagnostic.message.clone(),
                diagnostic.help.clone().unwrap_or_default(),
            )
        })
        .collect()
}

fn image_doc(names: &[String]) -> Pandoc {
    let images = names.iter().map(|name| image(name, name, &[])).collect();
    doc(&[], vec![Block::Para(images)])
}

#[test]
fn images_that_decode_to_more_than_64_mib_embed_at_full_size_by_default() {
    let idat = solid_idat(4096 * 3, 2048);
    // Each image decodes to 24 MiB, so the three images need 72 MiB.
    let files: Vec<(String, Vec<u8>)> = (0..3)
        .map(|tag| {
            (
                format!("big{tag}.png"),
                tagged_png(4096, 2048, 8, 2, &idat, tag),
            )
        })
        .collect();
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    let mut context = media_context(&refs);
    let pdf = render_vars(&image_doc(&names), &mut context, None);
    assert_eq!(fallbacks(&context), Vec::new());
    assert_eq!(widths(&pdf), vec![4096; 3]);
}

#[test]
fn an_image_over_the_stored_limit_falls_back_and_a_later_svg_still_shows() {
    // The image stores 1.2 MiB and decodes to 2.4 MiB with its scanlines,
    // so only the stored limit stops it.
    let noise = noise_png(640, 1);
    assert!(noise.len() > MIB, "the file has {} bytes", noise.len());
    let svg = svg();
    let mut context = media_context(&[("noise.png", &noise), ("formula.svg", &svg)]);
    let names = ["noise.png".to_owned(), "formula.svg".to_owned()];
    let pdf = render_vars(&image_doc(&names), &mut context, Some("1"));
    let warnings = fallbacks(&context);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let (message, help) = &warnings[0];
    assert!(message.contains("noise.png"), "{message}");
    assert!(message.contains("more than 1 MiB"), "{message}");
    assert_eq!(
        help,
        "Raise the limit with -V pdf-max-image-mib=N (up to 4096)."
    );
    assert!(widths(&pdf).is_empty());
    assert!(
        raw_streams(&pdf)
            .iter()
            .any(|stream| stream.dict.contains("/Subtype /Form")),
        "the SVG image is a form XObject"
    );
}

#[test]
fn many_large_solid_pngs_stop_at_the_decode_work_limit() {
    let idat = solid_idat(8192 / 8, 8192);
    let files: Vec<(String, Vec<u8>)> = (0..40)
        .map(|tag| {
            (
                format!("wide{tag}.png"),
                tagged_png(8192, 8192, 1, 0, &idat, tag),
            )
        })
        .collect();
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    let mut context = media_context(&refs);
    let started = Instant::now();
    let pdf = render_vars(&image_doc(&names), &mut context, Some("8"));
    let elapsed = started.elapsed();
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(elapsed.as_secs() < 10, "{elapsed:?}");
    }
    // Each file decodes to 32 MiB from 8 MiB of scanlines, and the work
    // limit is 32 MiB, so each file stops before its decode.
    assert!(image_objects(&pdf).is_empty());
    let warnings = fallbacks(&context);
    assert_eq!(warnings.len(), 40, "{warnings:?}");
    for (message, help) in &warnings {
        assert!(
            message.contains("tried to decode more than 32 MiB"),
            "{message}"
        );
        assert_eq!(
            help,
            "Raise the limit with -V pdf-max-image-mib=N (up to 4096)."
        );
    }
}

#[test]
fn an_image_near_the_stored_limit_keeps_its_size_or_falls_back() {
    let files: Vec<(String, Vec<u8>)> = (0..6)
        .map(|seed| (format!("noise{seed}.png"), noise_png(300, seed)))
        .collect();
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    let mut context = media_context(&refs);
    let pdf = render_vars(&image_doc(&names), &mut context, Some("1"));
    // Each image stores about 270 KiB, so three fit in 1 MiB.
    assert_eq!(widths(&pdf), vec![300; 3]);
    let warnings = fallbacks(&context);
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(warnings[0].0.contains("noise3.png"), "{}", warnings[0].0);
}

#[test]
fn the_output_size_limit_caps_the_image_limit() {
    let mut jpeg = jpeg(8, 16, 16, 3, false);
    let end = jpeg.split_off(jpeg.len() - 2);
    jpeg.resize(jpeg.len() + 65 * MIB, 0);
    jpeg.extend(end);
    let mut context = media_context(&[("large.jpg", &jpeg)]);
    context.limits.max_output_size = 64 * MIB as u64;
    context.limits.max_resource_size = 128 * MIB as u64;
    let names = ["large.jpg".to_owned()];
    let pdf = render_vars(&image_doc(&names), &mut context, Some("4096"));
    assert!(image_objects(&pdf).is_empty());
    let warnings = fallbacks(&context);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].0.contains("more than 64 MiB"),
        "{}",
        warnings[0].0
    );
    assert_eq!(warnings[0].1, "Use smaller or fewer images.");
}

#[test]
fn an_invalid_image_limit_stops_the_conversion() {
    let one = doc(&[], vec![para("Hello")]);
    for bad in [
        "0",
        "-1",
        "+5",
        "1.5",
        "64M",
        "4097",
        "99999999999999999999",
        "",
    ] {
        let mut options = WriterOptions::default();
        options
            .variables
            .insert("pdf-max-image-mib", Val::text(bad));
        let err = write_embedded_pdf_from_writer_options(&one, &options, &mut Context::pure())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(&format!(
                "Invalid pdf-max-image-mib value '{bad}': expected a whole number of MiB from 1 to 4096."
            )),
            "{err}"
        );
    }
    for value in [Val::Bool(true), Val::Null, Val::List(Vec::new())] {
        let mut options = WriterOptions::default();
        options.variables.insert("pdf-max-image-mib", value);
        let err = write_embedded_pdf_from_writer_options(&one, &options, &mut Context::pure())
            .unwrap_err()
            .to_string();
        assert!(err.contains("Invalid pdf-max-image-mib value ''"), "{err}");
    }
    let mut repeated = WriterOptions::default();
    repeated.variables.insert(
        "pdf-max-image-mib",
        Val::List(vec![Val::text("0"), Val::text("2")]),
    );
    assert!(write_embedded_pdf_from_writer_options(&one, &repeated, &mut Context::pure()).is_ok());
}
