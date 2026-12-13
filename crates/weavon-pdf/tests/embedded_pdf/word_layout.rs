use std::sync::Arc;

use weavon_scene::tree::TreePath;
use weavon_scene::{
    Align, Attach, Color, ColorRef, DocSettings, Family, FieldKind, Indent, Length, NonEmpty,
    Orientation, PageMargins, PageSetup, PageSize, ParaFormat, ParaPiece, Paragraph,
    PositiveLength, Run, RunFormat, RunKind, SceneBuilder, SceneDoc, Section, SectionKind,
    SignedLength, Space, WordSection,
};

use super::*;

fn twips(n: u32) -> PositiveLength {
    PositiveLength::new(Length::twips(n)).unwrap()
}

fn centred_a4_scene(reader_doc: &Pandoc, page_field: bool) -> SceneDoc {
    let mut b = SceneBuilder::new(Family::Docx, DocSettings::default(), 1 << 24);
    let body = b.body();
    let mut format = ParaFormat::default();
    format.space_after = Space::Abs {
        length: Length::twips(240),
    };
    format.start = Indent::Abs {
        length: SignedLength::twips(1440),
    };
    format.align = Align::Center;
    let format = b.para_format(format).unwrap();
    let mut run = RunFormat::default();
    run.size = PositiveLength::new(Length::half_points(28)).unwrap();
    run.color = ColorRef::Rgb {
        color: Color::rgb(255, 0, 0),
    };
    let run = b.run_format(run).unwrap();
    let mut para = Paragraph::new(format, run);
    para.runs = vec![Run::new(
        RunKind::Text {
            text: "Source text".into(),
        },
        run,
    )];
    let para = b.para(body, para).unwrap();
    let pieces = NonEmpty::one(ParaPiece::new(para, 0..1));
    b.attach(TreePath::top(0), Attach::Paras { pieces })
        .unwrap();
    let mut section = WordSection::default();
    let a4 = PageSize::new(twips(11_906), twips(16_838));
    section.page = PageSetup::new(a4, PageMargins::default(), Orientation::Portrait);
    if page_field {
        let footer = b.footer().unwrap();
        let defaults = b.current_defaults();
        let mut para = Paragraph::new(defaults.para, defaults.run);
        let page = RunKind::FieldBegin {
            instruction: "PAGE".into(),
            kind: FieldKind::Page,
        };
        para.runs = vec![Run::new(page, defaults.run)];
        b.para(footer, para).unwrap();
        section.footers.default = Some(footer);
    }
    let section = Section::new(SectionKind::Word {
        section: Box::new(section),
    });
    b.end_section(section).unwrap();
    b.finish(reader_doc).scene
}

fn render_word(document: &Pandoc, scene: Option<SceneDoc>) -> Vec<u8> {
    let mut context = Context::pure();
    context.set_compat_mode(CompatMode::Native);
    context.scene = scene.map(Arc::new);
    write_embedded_pdf(document, &EmbeddedPdfOptions::default(), &mut context).unwrap()
}

fn media_box(pdf: &[u8]) -> (f64, f64) {
    let body = text(pdf);
    let start = body.find("/MediaBox [0 0 ").unwrap() + 15;
    let mut numbers = body[start..]
        .split([' ', ']'])
        .map(|number| number.parse::<f64>().unwrap());
    (numbers.next().unwrap(), numbers.next().unwrap())
}

#[test]
fn a_word_source_gives_its_page_and_paragraph_format() {
    let reader_doc = doc(&[], vec![para("Source text")]);
    let plain = render_word(&reader_doc, None);
    assert_eq!(media_box(&plain), (612.0, 792.0), "Letter with no source");

    let pdf = render_word(&reader_doc, Some(centred_a4_scene(&reader_doc, false)));
    check_structure(&pdf);
    let (width, height) = media_box(&pdf);
    assert!((width - 595.3).abs() < 0.1 && (height - 841.9).abs() < 0.1);
    let body = text(&pdf);
    assert!(body.contains(" 14 Tf"), "the 14 pt run size");
    assert!(body.contains("1 0 0 rg"), "the red run colour");
}

#[test]
fn an_edited_block_keeps_the_format_of_its_source() {
    let reader_doc = doc(&[], vec![para("Source text")]);
    let filtered = doc(&[], vec![para("Source text with an addition")]);
    let pdf = render_word(&filtered, Some(centred_a4_scene(&reader_doc, false)));
    let body = text(&pdf);
    assert!(body.contains(" 14 Tf") && body.contains("1 0 0 rg"));
}

#[test]
fn a_heading_keeps_the_format_of_its_source() {
    let reader_doc = doc(&[], vec![header(1, "", "Source text")]);
    let pdf = render_word(&reader_doc, Some(centred_a4_scene(&reader_doc, false)));
    let body = text(&pdf);
    assert!(body.contains(" 14 Tf") && body.contains("1 0 0 rg"));
}

#[test]
fn page_numbers_follow_the_footer_of_the_source() {
    let reader_doc = doc(&[], vec![para("Source text")]);
    let numbered = |page_field| {
        let pdf = render_word(&reader_doc, Some(centred_a4_scene(&reader_doc, page_field)));
        text(&pdf).contains("(1) Tj")
    };
    assert!(numbered(true), "a PAGE field keeps the page numbers");
    assert!(!numbered(false), "no PAGE field, no page numbers");
}
