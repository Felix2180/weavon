//! The PDF 1.7 file structure: objects, streams, the cross-reference table
//! and the trailer.
//!
//! The page content streams are compressed with zlib (`/FlateDecode`). The
//! compression depends on the input bytes only, so the output stays
//! reproducible. The XMP metadata stream stays uncompressed, as PDF/UA
//! and PDF/A expect.

use std::fmt::{self, Write as _};

use weavon_core::shared::{civil_date, sha256_parts};
use weavon_core::{Context, Error, Result};

use super::DocInfo;
use super::font::Font;
use super::image::{Filter, Image, deflate};
use super::layout::{Action, Outline, Rendered};
use super::tags::AnnotRef;

/// The time and the identity seed of one file.
pub(super) struct Stamp {
    /// The seconds since 1970-01-01 00:00:00 UTC.
    pub(super) seconds: i64,
    /// Extra bytes for the file identifier. With `SOURCE_DATE_EPOCH`, the
    /// salt is the epoch seconds, so the identifier is the same on each run.
    /// Without it, the salt is the current time with nanoseconds.
    pub(super) salt: Vec<u8>,
}

/// A number in a content stream or a dictionary: at most two decimals and
/// no trailing zeros. A value that is not finite writes as `0`, and a very
/// large value writes as [`Num::LIMIT`], so the PDF syntax stays valid.
pub(super) struct Num(pub(super) f64);

impl Num {
    /// The largest absolute value. It is far above any page coordinate and
    /// far below the integer limit of PDF readers.
    const LIMIT: f64 = 1e9;
}

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.0.is_finite() {
            self.0.clamp(-Self::LIMIT, Self::LIMIT)
        } else {
            0.0
        };
        let value = (value * 100.0).round() / 100.0;
        if value.fract() == 0.0 {
            return write!(f, "{}", value as i64);
        }
        let text = format!("{value:.2}");
        f.write_str(text.trim_end_matches('0'))
    }
}

/// Appends bytes as a PDF literal string. Bytes outside printable ASCII
/// become octal escapes, so the content stream stays ASCII.
pub(super) fn push_literal(out: &mut String, bytes: &[u8]) {
    out.push('(');
    for &byte in bytes {
        match byte {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(char::from(byte));
            }
            0x20..=0x7E => out.push(char::from(byte)),
            _ => {
                let _ = write!(out, "\\{byte:03o}");
            }
        }
    }
    out.push(')');
}

/// Returns a PDF text string in UTF-16BE with a byte order mark.
pub(super) fn text_string(text: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in text.encode_utf16() {
        let _ = write!(out, "{unit:04X}");
    }
    out.push('>');
    out
}

/// Returns a URI as a literal string. Bytes outside visible ASCII become
/// percent escapes, as the URI action requires 7-bit ASCII.
fn uri_string(uri: &str) -> String {
    let mut ascii = Vec::with_capacity(uri.len());
    for &byte in uri.trim().as_bytes() {
        if (0x21..=0x7E).contains(&byte) {
            ascii.push(byte);
        } else {
            ascii.extend(format!("%{byte:02X}").bytes());
        }
    }
    let mut out = String::new();
    push_literal(&mut out, &ascii);
    out
}

/// The seconds of 0000-01-01 00:00:00 UTC.
const FIRST_SECOND: i64 = -62_167_219_200;
/// The seconds of 9999-12-31 23:59:59 UTC.
const LAST_SECOND: i64 = 253_402_300_799;

/// Returns the year, the month, the day and the seconds in the day. The
/// year is from 0 to 9999, as PDF and XMP dates have four digits.
fn date_parts(seconds: i64) -> (i64, u8, u8, i64) {
    let seconds = seconds.clamp(FIRST_SECOND, LAST_SECOND);
    let (year, month, day) = civil_date(seconds.div_euclid(86_400));
    (year, month, day, seconds.rem_euclid(86_400))
}

/// Returns a PDF date, `D:YYYYMMDDHHmmSSZ`, in UTC.
pub(super) fn pdf_date(seconds: i64) -> String {
    let (year, month, day, in_day) = date_parts(seconds);
    format!(
        "D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    )
}

/// A PDF file in progress.
struct PdfFile {
    buf: Vec<u8>,
    offsets: Vec<Option<usize>>,
    limit: u64,
}

impl PdfFile {
    fn new(limit: u64) -> Self {
        PdfFile {
            buf: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            offsets: Vec::new(),
            limit,
        }
    }

    /// Reserves the next object number.
    fn alloc(&mut self) -> u32 {
        self.offsets.push(None);
        self.offsets.len() as u32
    }

    fn begin(&mut self, id: u32) {
        self.offsets[id as usize - 1] = Some(self.buf.len());
        self.buf.extend(format!("{id} 0 obj\n").bytes());
    }

    fn end(&mut self) -> Result<()> {
        self.buf.extend(b"\nendobj\n");
        self.check()
    }

    fn check(&self) -> Result<()> {
        if self.buf.len() as u64 > self.limit {
            return Err(Error::Pdf(
                format!("The PDF output exceeds {} bytes.", self.limit).into(),
            ));
        }
        Ok(())
    }

    fn object(&mut self, id: u32, body: &str) -> Result<()> {
        self.begin(id);
        self.buf.extend(body.bytes());
        self.end()
    }

    /// Writes a stream object. `entries` are more dictionary entries, each
    /// with a leading space.
    fn stream(&mut self, id: u32, entries: &str, data: &[u8]) -> Result<()> {
        self.begin(id);
        self.buf
            .extend(format!("<< /Length {}{entries} >>\nstream\n", data.len()).bytes());
        self.buf.extend(data);
        self.buf.extend(b"\nendstream");
        self.end()
    }

    /// Writes a stream object with the data compressed by zlib.
    fn flate_stream(&mut self, id: u32, entries: &str, data: &[u8]) -> Result<()> {
        let compressed = deflate(data).map_err(|error| {
            Error::Pdf(format!("The stream compression failed: {error}").into())
        })?;
        self.stream(id, &format!(" /Filter /FlateDecode{entries}"), &compressed)
    }

    fn finish(mut self, root: u32, info: u32, salt: &[u8]) -> Result<Vec<u8>> {
        let id: String = sha256_parts(&[&self.buf, salt])[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let start = self.buf.len();
        let size = self.offsets.len() + 1;
        let mut table = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for offset in &self.offsets {
            let offset = offset.ok_or_else(|| {
                Error::Pdf("The embedded PDF engine left an object unwritten.".into())
            })?;
            let _ = writeln!(table, "{offset:010} 00000 n ");
        }
        let _ = write!(
            table,
            "trailer\n<< /Size {size} /Root {root} 0 R /Info {info} 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{start}\n%%EOF\n"
        );
        self.buf.extend(table.bytes());
        self.check()?;
        Ok(self.buf)
    }
}

/// Writes the pages, the links, the outline, the images, the structure
/// tree and the metadata as a PDF file.
pub(super) fn assemble(
    rendered: &Rendered,
    info: &DocInfo,
    stamp: &Stamp,
    context: &Context,
) -> Result<Vec<u8>> {
    let mut file = PdfFile::new(context.limits.max_output_size);
    let catalog = file.alloc();
    let pages = file.alloc();
    let info_id = file.alloc();
    let resources = file.alloc();
    let fonts: Vec<u32> = Font::ALL.iter().map(|_| file.alloc()).collect();
    let page_ids: Vec<(u32, u32)> = rendered
        .pages
        .iter()
        .map(|_| (file.alloc(), file.alloc()))
        .collect();
    let annot_ids: Vec<u32> = rendered.annots.iter().map(|_| file.alloc()).collect();
    let outline_root = (!rendered.outlines.is_empty()).then(|| file.alloc());
    let outline_ids: Vec<u32> = rendered.outlines.iter().map(|_| file.alloc()).collect();
    let image_ids: Vec<(u32, Option<u32>)> = rendered
        .images
        .iter()
        .map(|image| (file.alloc(), image.alpha.as_ref().map(|_| file.alloc())))
        .collect();
    let metadata = file.alloc();

    for (font, &id) in Font::ALL.iter().zip(&fonts) {
        file.object(
            id,
            &format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>",
                font.base_font()
            ),
        )?;
    }
    let mut resource_dict = String::from("<< /Font <<");
    for (font, id) in Font::ALL.iter().zip(&fonts) {
        let _ = write!(resource_dict, " /{} {id} 0 R", font.resource());
    }
    resource_dict.push_str(" >>");
    if image_ids.is_empty() {
        resource_dict.push_str(" /ProcSet [/PDF /Text] >>");
    } else {
        resource_dict.push_str(" /XObject <<");
        for (index, (id, _)) in image_ids.iter().enumerate() {
            let _ = write!(resource_dict, " /Im{} {id} 0 R", index + 1);
        }
        resource_dict.push_str(" >> /ProcSet [/PDF /Text /ImageB /ImageC] >>");
    }
    file.object(resources, &resource_dict)?;

    for (image, &(id, alpha_id)) in rendered.images.iter().zip(&image_ids) {
        context.check_deadline()?;
        write_image(&mut file, image, id, alpha_id)?;
    }

    let dest = |page: usize, y: f64| format!("[{} 0 R /XYZ 0 {} null]", page_ids[page].0, Num(y));

    // Each tagged annotation gets a parent tree key after the page keys.
    let page_count = rendered.pages.len();
    let mut annot_refs: Vec<Option<AnnotRef>> = Vec::with_capacity(rendered.annots.len());
    let mut next_key = page_count;
    for (annot, &id) in rendered.annots.iter().zip(&annot_ids) {
        let tagged = annot.elem.map(|_| {
            next_key += 1;
            AnnotRef {
                obj: id,
                page: annot.page,
                key: next_key - 1,
            }
        });
        let [x1, y1, x2, y2] = annot.rect;
        let target = match &annot.action {
            Action::Uri(uri) => format!("/A << /S /URI /URI {} >>", uri_string(uri)),
            Action::Dest { page, y } => format!("/Dest {}", dest(*page, *y)),
        };
        let contents = if annot.contents.is_empty() {
            String::new()
        } else {
            format!(" /Contents {}", text_string(&annot.contents))
        };
        let parent = tagged.as_ref().map_or(String::new(), |tagged| {
            format!(" /StructParent {}", tagged.key)
        });
        file.object(
            id,
            &format!(
                "<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] {target} /F 4{contents}{parent} >>",
                Num(x1),
                Num(y1),
                Num(x2),
                Num(y2)
            ),
        )?;
        annot_refs.push(tagged);
    }

    let mut by_page: Vec<Vec<u32>> = vec![Vec::new(); page_count];
    for (annot, &id) in rendered.annots.iter().zip(&annot_ids) {
        if let Some(ids) = by_page.get_mut(annot.page) {
            ids.push(id);
        }
    }
    let media_box = format!("[0 0 {} {}]", Num(rendered.width), Num(rendered.height));
    for (index, ((content, &(page_id, content_id)), page_annots)) in rendered
        .pages
        .iter()
        .zip(&page_ids)
        .zip(&by_page)
        .enumerate()
    {
        context.check_deadline()?;
        file.flate_stream(content_id, "", content.as_bytes())?;
        let mut annots = String::new();
        for id in page_annots {
            let _ = write!(annots, " {id} 0 R");
        }
        let annots = if annots.is_empty() {
            String::new()
        } else {
            format!(" /Annots [{} ]", annots)
        };
        file.object(
            page_id,
            &format!(
                "<< /Type /Page /Parent {pages} 0 R /MediaBox {media_box} /Resources {resources} 0 R /Contents {content_id} 0 R{annots} /StructParents {index} /Tabs /S >>"
            ),
        )?;
    }
    let kids: Vec<String> = page_ids.iter().map(|(id, _)| format!("{id} 0 R")).collect();
    file.object(
        pages,
        &format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            page_ids.len()
        ),
    )?;

    if let Some(root) = outline_root {
        write_outlines(
            &mut file,
            root,
            &outline_ids,
            &rendered.outlines,
            &dest,
            context,
        )?;
    }

    context.check_deadline()?;
    let page_objects: Vec<u32> = page_ids.iter().map(|(id, _)| *id).collect();
    let tree = rendered.tree.objects(
        &mut || file.alloc(),
        &page_objects,
        &annot_refs,
        &text_string,
    );
    for (id, body) in &tree.objects {
        file.object(*id, body)?;
    }

    let date = pdf_date(stamp.seconds);
    let mut info_dict = String::from("<<");
    if let Some(title) = &info.title {
        let _ = write!(info_dict, " /Title {}", text_string(title));
    }
    if !info.authors.is_empty() {
        let _ = write!(
            info_dict,
            " /Author {}",
            text_string(&info.authors.join(", "))
        );
    }
    let _ = write!(
        info_dict,
        " /Creator (Weavon) /Producer (Weavon Embedded PDF Engine) /CreationDate ({date}) /ModDate ({date}) >>"
    );
    file.object(info_id, &info_dict)?;

    let lang_code = language_tag(&info.lang);
    file.stream(
        metadata,
        " /Type /Metadata /Subtype /XML",
        xmp(info, &lang_code, stamp.seconds).as_bytes(),
    )?;

    let mut lang = String::new();
    push_literal(&mut lang, lang_code.as_bytes());
    let outlines = outline_root.map_or(String::new(), |root| {
        format!(" /Outlines {root} 0 R /PageMode /UseOutlines")
    });
    file.object(
        catalog,
        &format!(
            "<< /Type /Catalog /Pages {pages} 0 R{outlines} /Lang {lang} /ViewerPreferences << /DisplayDocTitle true >> /MarkInfo << /Marked true >> /StructTreeRoot {} 0 R /Metadata {metadata} 0 R >>",
            tree.root
        ),
    )?;
    file.finish(catalog, info_id, &stamp.salt)
}

/// Writes an image object and its soft mask.
fn write_image(file: &mut PdfFile, image: &Image, id: u32, alpha_id: Option<u32>) -> Result<()> {
    let size = format!(
        " /Type /XObject /Subtype /Image /Width {} /Height {}",
        image.width, image.height
    );
    let mut entries = format!(
        "{size} /ColorSpace /{} /BitsPerComponent 8",
        image.color.name()
    );
    entries.push_str(match image.filter {
        Filter::Dct => " /Filter /DCTDecode",
        Filter::Flate => " /Filter /FlateDecode",
    });
    if image.inverted {
        entries.push_str(" /Decode [1 0 1 0 1 0 1 0]");
    }
    if let Some(alpha_id) = alpha_id {
        let _ = write!(entries, " /SMask {alpha_id} 0 R");
    }
    file.stream(id, &entries, &image.data)?;
    if let (Some(alpha_id), Some(alpha)) = (alpha_id, &image.alpha) {
        file.stream(
            alpha_id,
            &format!("{size} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode"),
            alpha,
        )?;
    }
    Ok(())
}

/// Returns a language tag with only letters, digits and hyphens, or `en`
/// for an empty tag.
fn language_tag(lang: &str) -> String {
    let tag: String = lang
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(35)
        .collect();
    let tag = tag.trim_matches('-');
    if tag.is_empty() {
        "en".to_owned()
    } else {
        tag.to_owned()
    }
}

/// Escapes text for XML. Characters that XML 1.0 does not allow are
/// left out: control characters other than tab and line feed, and the
/// noncharacters U+FFFE and U+FFFF.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() && !matches!(c, '\t' | '\n') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Returns the XMP metadata packet. The date is the date of the
/// information dictionary, so both agree.
fn xmp(info: &DocInfo, lang: &str, seconds: i64) -> String {
    let (year, month, day, in_day) = date_parts(seconds);
    let date = format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    );
    let mut out = String::from(
        "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         <rdf:Description rdf:about=\"\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
         xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" \
         xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\">\n\
         <dc:format>application/pdf</dc:format>\n",
    );
    if let Some(title) = &info.title {
        let _ = writeln!(
            out,
            "<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>",
            xml_escape(title)
        );
    }
    if !info.authors.is_empty() {
        out.push_str("<dc:creator><rdf:Seq>");
        for author in &info.authors {
            let _ = write!(out, "<rdf:li>{}</rdf:li>", xml_escape(author));
        }
        out.push_str("</rdf:Seq></dc:creator>\n");
    }
    let _ = write!(
        out,
        "<dc:language><rdf:Bag><rdf:li>{lang}</rdf:li></rdf:Bag></dc:language>\n\
         <xmp:CreateDate>{date}</xmp:CreateDate>\n\
         <xmp:ModifyDate>{date}</xmp:ModifyDate>\n\
         <xmp:MetadataDate>{date}</xmp:MetadataDate>\n\
         <xmp:CreatorTool>Weavon</xmp:CreatorTool>\n\
         <pdf:Producer>Weavon Embedded PDF Engine</pdf:Producer>\n\
         <pdfuaid:part>1</pdfuaid:part>\n\
         </rdf:Description>\n\
         </rdf:RDF>\n\
         </x:xmpmeta>\n\
         <?xpacket end=\"r\"?>"
    );
    out
}

/// Writes the outline tree. Each heading is the child of the nearest
/// earlier heading with a lower level.
fn write_outlines(
    file: &mut PdfFile,
    root: u32,
    ids: &[u32],
    outlines: &[Outline],
    dest: &dyn Fn(usize, f64) -> String,
    context: &Context,
) -> Result<()> {
    let count = outlines.len();
    let mut parent: Vec<Option<usize>> = vec![None; count];
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut top: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (index, outline) in outlines.iter().enumerate() {
        while stack
            .last()
            .is_some_and(|&open| outlines[open].level >= outline.level)
        {
            stack.pop();
        }
        match stack.last() {
            Some(&open) => {
                parent[index] = Some(open);
                children[open].push(index);
            }
            None => top.push(index),
        }
        stack.push(index);
    }
    // Each item comes after its descendants in walk order, so one reverse
    // pass gives the descendant counts.
    let mut descendants = vec![0usize; count];
    for index in (0..count).rev() {
        if let Some(open) = parent[index] {
            descendants[open] += descendants[index] + 1;
        }
    }
    let mut prev: Vec<Option<usize>> = vec![None; count];
    let mut next: Vec<Option<usize>> = vec![None; count];
    for list in children.iter().chain(std::iter::once(&top)) {
        for pair in list.windows(2) {
            next[pair[0]] = Some(pair[1]);
            prev[pair[1]] = Some(pair[0]);
        }
    }
    for (index, outline) in outlines.iter().enumerate() {
        if index.is_multiple_of(4096) {
            context.check_deadline()?;
        }
        let mut body = format!(
            "<< /Title {} /Parent {} 0 R",
            text_string(&outline.title),
            parent[index].map_or(root, |open| ids[open])
        );
        if let Some(before) = prev[index] {
            let _ = write!(body, " /Prev {} 0 R", ids[before]);
        }
        if let Some(after) = next[index] {
            let _ = write!(body, " /Next {} 0 R", ids[after]);
        }
        if let (Some(&first), Some(&last)) = (children[index].first(), children[index].last()) {
            let _ = write!(
                body,
                " /First {} 0 R /Last {} 0 R /Count {}",
                ids[first], ids[last], descendants[index]
            );
        }
        let _ = write!(body, " /Dest {} >>", dest(outline.page, outline.y));
        file.object(ids[index], &body)?;
    }
    let first = top.first().map_or(0, |&index| ids[index]);
    let last = top.last().map_or(0, |&index| ids[index]);
    file.object(
        root,
        &format!("<< /Type /Outlines /First {first} 0 R /Last {last} 0 R /Count {count} >>"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers_dates_and_strings() {
        assert_eq!(Num(12.0).to_string(), "12");
        assert_eq!(Num(12.345).to_string(), "12.35");
        assert_eq!(Num(-0.001).to_string(), "0");
        assert_eq!(Num(0.5).to_string(), "0.5");
        assert_eq!(pdf_date(0), "D:19700101000000Z");
        assert_eq!(pdf_date(1_700_000_000), "D:20231114221320Z");
        assert_eq!(text_string("A\u{e9}"), "<FEFF004100E9>");
        let mut out = String::new();
        push_literal(&mut out, b"a(b)\\c\x97");
        assert_eq!(out, "(a\\(b\\)\\\\c\\227)");
        assert_eq!(uri_string("https://x.org/a b"), "(https://x.org/a%20b)");
    }

    #[test]
    fn numbers_that_are_not_finite_stay_valid_pdf_syntax() {
        assert_eq!(Num(f64::INFINITY).to_string(), "0");
        assert_eq!(Num(f64::NEG_INFINITY).to_string(), "0");
        assert_eq!(Num(f64::NAN).to_string(), "0");
        assert_eq!(Num(1e308).to_string(), "1000000000");
        assert_eq!(Num(-1e308).to_string(), "-1000000000");
    }

    #[test]
    fn dates_keep_four_digit_years() {
        assert_eq!(pdf_date(i64::MIN), "D:00000101000000Z");
        assert_eq!(pdf_date(i64::MAX), "D:99991231235959Z");
    }

    #[test]
    fn xml_escape_leaves_out_characters_that_xml_does_not_allow() {
        assert_eq!(
            xml_escape("a\u{FFFE}b\u{FFFF}c\u{1}d\re<&\t\n"),
            "abcde&lt;&amp;\t\n"
        );
    }
}
