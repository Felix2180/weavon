//! `weavon diff` keeps the images of both inputs in a DOCX redline. Each
//! test builds its own DOCX files with 1x1 GIF images.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed command or temp file operation stops the test"
)]

use std::fs;
use std::process::{Command, Stdio};

use weavon_archive::zip::{Archive, ArchiveLimits, ArchiveWriter};

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");

/// A 1x1 GIF whose one palette color is `rgb`.
fn gif(rgb: [u8; 3]) -> Vec<u8> {
    let mut bytes = b"GIF89a\x01\x00\x01\x00\x80\x00\x00".to_vec();
    bytes.extend_from_slice(&rgb);
    bytes.extend_from_slice(b"\x00\x00\x00");
    bytes.extend_from_slice(b"\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b");
    bytes
}

fn drawing(rel: &str, id: usize) -> String {
    format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="{id}" name="Picture {id}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="image{id}.gif"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel}"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

/// A DOCX file with one paragraph of text and one picture for each
/// `(media name, bytes)` pair, in order.
fn docx(text: &str, images: &[(&str, &[u8])]) -> Vec<u8> {
    let mut body = format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let mut rels = String::new();
    for (index, (name, _)) in images.iter().enumerate() {
        let rel = format!("rIdImg{index}");
        body.push_str(&format!("<w:p>{}</w:p>", drawing(&rel, index + 1)));
        rels.push_str(&format!(
            r#"<Relationship Id="{rel}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{name}"/>"#
        ));
    }
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{body}</w:body></w:document>"#
    );
    let mut zip = ArchiveWriter::new();
    let parts = [
        (
            "[Content_Types].xml".to_owned(),
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="gif" ContentType="image/gif"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.as_bytes().to_vec(),
        ),
        (
            "_rels/.rels".to_owned(),
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.as_bytes().to_vec(),
        ),
        ("word/document.xml".to_owned(), document.into_bytes()),
        (
            "word/_rels/document.xml.rels".to_owned(),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
            )
            .into_bytes(),
        ),
    ];
    for (name, bytes) in parts {
        zip.write_deflated(&name, &bytes).expect("write part");
    }
    for (name, bytes) in images {
        zip.write_stored(&format!("word/media/{name}"), bytes)
            .expect("write image");
    }
    zip.finish().expect("finish package")
}

struct Redline {
    /// Each part name with its bytes.
    parts: Vec<(String, Vec<u8>)>,
    document: String,
    rels: String,
}

impl Redline {
    fn part(&self, name: &str) -> Option<&[u8]> {
        self.parts
            .iter()
            .find(|(part, _)| part == name)
            .map(|(_, bytes)| bytes.as_slice())
    }

    /// The media parts that hold `bytes`.
    fn media_with(&self, bytes: &[u8]) -> Vec<&str> {
        self.parts
            .iter()
            .filter(|(name, contents)| name.starts_with("word/media/") && contents == bytes)
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// The relationship ID of the image part `part`.
    fn rel_of(&self, part: &str) -> String {
        let target = part.strip_prefix("word/").unwrap();
        let at = self
            .rels
            .find(&format!(r#"Target="{target}""#))
            .unwrap_or_else(|| panic!("no relationship to {part}: {}", self.rels));
        let start = self.rels[..at].rfind(r#"Id=""#).unwrap() + 4;
        let end = start + self.rels[start..].find('"').unwrap();
        self.rels[start..end].to_owned()
    }

    /// The innermost revision element (`w:ins` or `w:del`) around the
    /// picture with relationship `rel`, or `None`.
    fn revision_of(&self, rel: &str) -> Option<&'static str> {
        let at = self.document.find(&format!(r#"r:embed="{rel}""#))?;
        let before = &self.document[..at];
        let open = |tag: &str| before.rfind(&format!("<w:{tag} "));
        let close = |tag: &str| before.rfind(&format!("</w:{tag}>"));
        ["ins", "del"]
            .into_iter()
            .filter(|tag| open(tag) > close(tag))
            .max_by_key(|tag| open(tag))
    }
}

fn redline(label: &str, old: &[u8], new: &[u8]) -> Redline {
    let dir =
        std::env::temp_dir().join(format!("weavon-diff-media-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("old.docx"), old).unwrap();
    fs::write(dir.join("new.docx"), new).unwrap();
    let out = Command::new(WEAVON)
        .args(["diff", "old.docx", "new.docx", "-o", "redline.docx"])
        .current_dir(&dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", dir.join("home"))
        .stdin(Stdio::null())
        .output()
        .expect("run weavon diff");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!stderr.contains("Could not fetch resource"), "{stderr}");
    let bytes = fs::read(dir.join("redline.docx")).unwrap();
    let _ = fs::remove_dir_all(&dir);
    let mut archive = Archive::open(&bytes, ArchiveLimits::default()).unwrap();
    let names: Vec<String> = archive
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let parts: Vec<(String, Vec<u8>)> = names
        .into_iter()
        .map(|name| {
            let contents = archive.read(&name).unwrap().unwrap();
            (name, contents)
        })
        .collect();
    let text = |name: &str, parts: &[(String, Vec<u8>)]| {
        let bytes = parts.iter().find(|(part, _)| part == name).unwrap();
        String::from_utf8(bytes.1.clone()).unwrap()
    };
    Redline {
        document: text("word/document.xml", &parts),
        rels: text("word/_rels/document.xml.rels", &parts),
        parts,
    }
}

#[test]
fn a_docx_redline_keeps_the_images_of_both_inputs() {
    let shared = gif([10, 20, 30]);
    let old_only = gif([200, 0, 0]);
    let new_only = gif([0, 200, 0]);
    let same_name_old = gif([1, 1, 1]);
    let same_name_new = gif([2, 2, 2]);
    let old = docx(
        "The copper lantern marks the harbor.",
        &[
            ("image1.gif", &shared),
            ("image2.gif", &old_only),
            ("image9.gif", &same_name_old),
        ],
    );
    let new = docx(
        "The copper lantern marks the harbor.",
        &[
            ("image7.gif", &shared),
            ("image9.gif", &same_name_new),
            ("image3.gif", &new_only),
        ],
    );
    let redline = redline("both", &old, &new);
    let expected = [
        (&shared, None),
        (&old_only, Some("del")),
        (&same_name_old, Some("del")),
        (&same_name_new, Some("ins")),
        (&new_only, Some("ins")),
    ];
    for (bytes, revision) in expected {
        let parts = redline.media_with(bytes);
        assert_eq!(parts.len(), 1, "{bytes:?} in {parts:?}");
        let rel = redline.rel_of(parts[0]);
        assert_eq!(redline.revision_of(&rel), revision, "{}", parts[0]);
    }
}

#[test]
fn each_relationship_and_content_type_of_a_redline_names_a_part() {
    let old = docx("Old text.", &[("image1.gif", &gif([5, 5, 5]))]);
    let new = docx("New text.", &[("image1.gif", &gif([6, 6, 6]))]);
    let redline = redline("parts", &old, &new);
    for (name, bytes) in &redline.parts {
        if !name.ends_with(".rels") {
            continue;
        }
        let rels = String::from_utf8(bytes.clone()).unwrap();
        let source = name.replace("_rels/", "").replace(".rels", "");
        for relationship in rels.split("<Relationship ").skip(1) {
            if relationship.contains(r#"TargetMode="External""#) {
                continue;
            }
            let target = relationship.split(r#"Target=""#).nth(1).unwrap();
            let target = &target[..target.find('"').unwrap()];
            let part = weavon_archive::opc::resolve_target(&source, target).unwrap();
            assert!(redline.part(&part).is_some(), "{name}: {target}");
        }
    }
    let types = String::from_utf8(redline.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
    for part in types.split(r#"PartName="/"#).skip(1) {
        let part = &part[..part.find('"').unwrap()];
        assert!(redline.part(part).is_some(), "content type for {part}");
    }
}
