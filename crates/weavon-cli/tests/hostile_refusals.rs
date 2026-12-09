//! Named refusals of three hostile package inputs. These are an XML part that
//! uses an external entity, a ZIP archive that is cut off before its
//! end-of-central-directory record, and a password-protected Office file (an
//! OLE compound file). Native mode names the cause and exits with 64. Compat
//! mode keeps the message and the exit code of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed command or temp file operation stops the test"
)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use weavon_archive::zip::ArchiveWriter;

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");
static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct Work(PathBuf);

impl Work {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "weavon-hostile-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> String {
        fs::write(self.0.join(name), bytes).expect("write input");
        name.to_owned()
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn weavon(dir: &Path, args: &[&str]) -> Run {
    let out = Command::new(WEAVON)
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", dir.join("home"))
        .stdin(Stdio::null())
        .output()
        .expect("run weavon");
    Run {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

const SENTENCE: &str = "The copper lantern marks the harbor.";

fn docx(document: &str) -> Vec<u8> {
    let mut zip = ArchiveWriter::new();
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        ("word/document.xml", document),
    ];
    for (name, text) in parts {
        zip.write_deflated(name, text.as_bytes())
            .expect("write part");
    }
    zip.finish().expect("finish package")
}

fn document(doctype: &str, extra_text: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>{doctype}<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{SENTENCE}</w:t></w:r></w:p><w:p><w:r><w:t>{extra_text}</w:t></w:r></w:p></w:body></w:document>"#
    )
}

const EXTERNAL_DTD: &str =
    r#"<!DOCTYPE w:document [<!ENTITY lol "lol"><!ENTITY xxe SYSTEM "file:///etc/hosts">]>"#;

fn compound_file(streams: &[&str]) -> Vec<u8> {
    const MINOR_VERSION: usize = 0x18;
    const MINI_SECTOR_SHIFT: usize = 0x20;
    const NUMBER_OF_FAT_SECTORS: usize = 0x2C;
    const FIRST_DIRECTORY_SECTOR: usize = 0x30;
    const MINI_STREAM_CUTOFF: usize = 0x38;
    const FIRST_MINI_FAT_SECTOR: usize = 0x3C;
    const NUMBER_OF_MINI_FAT_SECTORS: usize = 0x40;
    const FIRST_DIFAT_SECTOR: usize = 0x44;
    const NUMBER_OF_DIFAT_SECTORS: usize = 0x48;
    const DIFAT: usize = 0x4C;
    const FREE: u32 = 0xFFFF_FFFF;
    const END_OF_CHAIN: u32 = 0xFFFF_FFFE;
    const FAT_SECTOR: u32 = 0xFFFF_FFFD;
    let mut file = vec![0u8; 512 * 3];
    file[..8].copy_from_slice(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1");
    let header: [(usize, u32); 8] = [
        (NUMBER_OF_FAT_SECTORS, 1),
        (FIRST_DIRECTORY_SECTOR, 1),
        (MINI_STREAM_CUTOFF, 0x1000),
        (FIRST_MINI_FAT_SECTOR, END_OF_CHAIN),
        (FIRST_DIFAT_SECTOR, END_OF_CHAIN),
        (DIFAT, 0),
        (NUMBER_OF_MINI_FAT_SECTORS, 0),
        (NUMBER_OF_DIFAT_SECTORS, 0),
    ];
    file[MINOR_VERSION..MINOR_VERSION + 8].copy_from_slice(&[0x3E, 0, 3, 0, 0xFE, 0xFF, 9, 0]);
    file[MINI_SECTOR_SHIFT..MINI_SECTOR_SHIFT + 2].copy_from_slice(&[6, 0]);
    for (at, value) in header {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    for slot in 1..109 {
        let at = DIFAT + slot * 4;
        file[at..at + 4].copy_from_slice(&FREE.to_le_bytes());
    }
    let fat = 512;
    for (index, value) in [FAT_SECTOR, END_OF_CHAIN].into_iter().enumerate() {
        file[fat + index * 4..fat + index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    for index in 2..128 {
        file[fat + index * 4..fat + index * 4 + 4].copy_from_slice(&FREE.to_le_bytes());
    }
    let names = std::iter::once(("Root Entry", 5u8)).chain(streams.iter().map(|name| (*name, 2)));
    for (index, (name, kind)) in names.enumerate() {
        let entry = 1024 + index * 128;
        let utf16: Vec<u8> = name
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        file[entry..entry + utf16.len()].copy_from_slice(&utf16);
        file[entry + 64..entry + 66].copy_from_slice(&(utf16.len() as u16).to_le_bytes());
        file[entry + 66] = kind;
    }
    file
}

fn assert_native_refusal(run: &Run, needles: &[&str]) {
    assert_eq!(run.code, 64, "{}", run.stderr);
    assert!(run.stdout.is_empty(), "stdout: {}", run.stdout);
    for needle in needles {
        assert!(
            run.stderr.contains(needle),
            "{needle:?} not in {:?}",
            run.stderr
        );
    }
}

fn assert_compat(run: &Run, code: i32, stderr: &str) {
    assert_eq!((run.code, run.stderr.as_str()), (code, stderr));
    assert!(run.stdout.is_empty(), "stdout: {}", run.stdout);
}

#[test]
fn a_used_external_entity_is_refused_by_name() {
    let work = Work::new("xxe");
    let input = work.write("b5.docx", &docx(&document(EXTERNAL_DTD, "&lol;&xxe;")));

    let native = weavon(&work.0, &[&input, "-t", "plain"]);
    assert_native_refusal(
        &native,
        &["DOCX", "external entity &xxe;", "file:///etc/hosts"],
    );

    let compat = weavon(&work.0, &["--compat=pandoc-3.14", &input, "-t", "plain"]);
    assert_compat(&compat, 63, "couldn't parse docx file: DocxError\n");
}

#[test]
fn an_unused_external_entity_declaration_still_converts() {
    let work = Work::new("xxe-unused");
    let input = work.write("unused.docx", &docx(&document(EXTERNAL_DTD, "&lol;")));
    for mode in [None, Some("--compat=pandoc-3.14")] {
        let mut args = vec![input.as_str(), "-t", "plain"];
        args.extend(mode);
        let run = weavon(&work.0, &args);
        assert_eq!(run.code, 0, "{mode:?}: {}", run.stderr);
        assert_eq!(run.stdout, format!("{SENTENCE}\n\nlol\n"), "{mode:?}");
    }
}

#[test]
fn the_first_declaration_of_an_entity_binds_it_in_native_mode() {
    let work = Work::new("first-binds");
    let external = r#"<!ENTITY xxe SYSTEM "file:///etc/hosts">"#;
    let internal = r#"<!ENTITY xxe "SAFE">"#;
    let external_first = work.write(
        "external-first.docx",
        &docx(&document(
            &format!("<!DOCTYPE w:document [{external}{internal}]>"),
            "&xxe;",
        )),
    );
    let internal_first = work.write(
        "internal-first.docx",
        &docx(&document(
            &format!("<!DOCTYPE w:document [{internal}{external}]>"),
            "&xxe;",
        )),
    );
    let converted = format!("{SENTENCE}\n\nSAFE\n");

    let native = weavon(&work.0, &[&external_first, "-t", "plain"]);
    assert_native_refusal(
        &native,
        &["DOCX", "external entity &xxe;", "file:///etc/hosts"],
    );
    let native = weavon(&work.0, &[&internal_first, "-t", "plain"]);
    assert_eq!(
        (native.code, native.stdout.as_str()),
        (0, converted.as_str())
    );

    for input in [&external_first, &internal_first] {
        let compat = weavon(&work.0, &["--compat=pandoc-3.14", input, "-t", "plain"]);
        assert_eq!(
            (compat.code, compat.stdout.as_str()),
            (0, converted.as_str()),
            "{input}: {}",
            compat.stderr
        );
    }
}

fn cut_off(bytes: &[u8]) -> Vec<u8> {
    bytes[..bytes.len() - 64].to_vec()
}

const UNPACK_PREFIXES: [(&str, &str, i32); 5] = [
    ("docx", "couldn't unpack docx container: ", 63),
    ("odt", "Could not unzip ODT: ", 64),
    ("epub", "Couldn't extract ePub file: ", 64),
    ("pptx", "Failed to unpack PPTX archive: ", 64),
    ("xlsx", "Failed to unpack XLSX archive: ", 64),
];

#[test]
fn a_cut_off_archive_is_refused_by_name_in_each_zip_reader() {
    let work = Work::new("cut");
    let truncated = cut_off(&docx(&document("", "")));
    for (format, prefix, code) in UNPACK_PREFIXES {
        let input = work.write(&format!("cut.{format}"), &truncated);
        let native = weavon(&work.0, &["-f", format, &input, "-t", "plain"]);
        assert_native_refusal(
            &native,
            &[
                &format.to_ascii_uppercase(),
                "cut off",
                "end-of-central-directory record",
            ],
        );
        let compat = weavon(
            &work.0,
            &["--compat=pandoc-3.14", "-f", format, &input, "-t", "plain"],
        );
        assert_compat(&compat, code, &format!("{prefix}not enough bytes\n"));
    }
}

#[test]
fn bytes_that_are_not_an_archive_are_not_called_cut_off() {
    let work = Work::new("not-zip");
    let input = work.write("random.docx", &[b'x'; 100]);
    let native = weavon(&work.0, &[&input, "-t", "plain"]);
    assert_eq!(native.code, 63, "{}", native.stderr);
    assert!(!native.stderr.contains("cut off"), "{}", native.stderr);
    let whole = work.write("whole.docx", &docx(&document("", "")));
    let run = weavon(&work.0, &[&whole, "-t", "plain"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.starts_with(SENTENCE), "{}", run.stdout);
}

#[test]
fn a_password_protected_office_file_is_refused_by_name_in_each_zip_reader() {
    let work = Work::new("encrypted");
    let encrypted = compound_file(&["EncryptionInfo", "EncryptedPackage"]);
    for (format, prefix, code) in UNPACK_PREFIXES {
        let input = work.write(&format!("locked.{format}"), &encrypted);
        let native = weavon(&work.0, &["-f", format, &input, "-t", "plain"]);
        assert_native_refusal(
            &native,
            &[
                &format.to_ascii_uppercase(),
                "encrypted with a password",
                "save it with no password",
            ],
        );
        let compat = weavon(
            &work.0,
            &["--compat=pandoc-3.14", "-f", format, &input, "-t", "plain"],
        );
        assert_compat(
            &compat,
            code,
            &format!("{prefix}Did not find end of central directory signature\n"),
        );
    }
    let docx = weavon(&work.0, &["locked.docx", "-t", "plain"]);
    assert!(docx.stderr.contains("Microsoft Word"), "{}", docx.stderr);
}

#[test]
fn a_legacy_binary_office_file_is_not_called_encrypted() {
    let work = Work::new("legacy");
    let input = work.write("legacy.docx", &compound_file(&["WordDocument", "1Table"]));
    let native = weavon(&work.0, &[&input, "-t", "plain"]);
    assert_native_refusal(&native, &["DOCX", "legacy binary Office file"]);
    assert!(!native.stderr.contains("password"), "{}", native.stderr);
    let compat = weavon(&work.0, &["--compat=pandoc-3.14", &input, "-t", "plain"]);
    assert_compat(
        &compat,
        63,
        "couldn't unpack docx container: Did not find end of central directory signature\n",
    );
}

fn mcp_convert_by_extension(dir: &Path, path: &str) -> String {
    let call = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"convert","arguments":{{"path":"{path}","to":"plain"}}}}}}"#
    );
    let mut child = Command::new(WEAVON)
        .args(["mcp", "--root", "."])
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", dir.join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("run weavon mcp");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(format!("{call}\n").as_bytes())
        .expect("write the call");
    let out = child.wait_with_output().expect("weavon mcp ends");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn weavon_mcp_names_the_three_refusals() {
    let work = Work::new("mcp");
    let encrypted = compound_file(&["EncryptionInfo", "EncryptedPackage"]);
    for (format, _, _) in UNPACK_PREFIXES {
        let input = work.write(&format!("locked.{format}"), &encrypted);
        let reply = mcp_convert_by_extension(&work.0, &input);
        assert!(reply.contains(r#""isError":true"#), "{reply}");
        assert!(reply.contains("encrypted with a password"), "{reply}");
    }
    let cut = work.write("cut.docx", &cut_off(&docx(&document("", "lol"))));
    assert!(mcp_convert_by_extension(&work.0, &cut).contains("is cut off"));
    let entity = work.write("entity.docx", &docx(&document(EXTERNAL_DTD, "&xxe;")));
    assert!(mcp_convert_by_extension(&work.0, &entity).contains("external entity &xxe;"));
}
