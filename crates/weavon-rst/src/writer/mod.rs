mod blocks;
mod inlines;
mod standalone;
mod tables;

use crate::CrateResult as Result;
use weavon_ast::{Attr, Block, Pandoc, Text};
use weavon_core::{Context, Error, WrapOption, WriterOptions};
use weavon_layout::{Doc, Parts, Stream, literal, nest, vcat, vsep};

struct Writer<'a> {
    options: &'a WriterOptions,
    context: &'a mut Context,
    notes: Vec<(Vec<Block>, usize)>,
    links: Vec<Doc>,
    link_urls: Vec<(String, String)>,
    images: Vec<Doc>,
    image_number: usize,
    image_ids: Vec<(String, Image)>,
    raw_tex: bool,
    in_citation: bool,
    in_style: bool,
}

#[derive(PartialEq)]
struct Image {
    attr: Attr,
    url: String,
    target: Option<String>,
}

impl Writer<'_> {
    fn check_depth(&self, depth: usize) -> Result<()> {
        if depth >= self.context.limits.max_nesting_depth.min(128) {
            return Err(crate::BoxError::from(Error::Parse(
                weavon_core::shared::text_from(
                    "The reStructuredText document is nested too deeply.",
                ),
            )));
        }
        Ok(())
    }

    fn width(&self) -> Option<usize> {
        (self.options.wrap_text == WrapOption::WrapAuto)
            .then(|| usize::try_from(self.options.columns).ok())
            .flatten()
    }

    fn append_definitions(&mut self, out: &mut impl Parts) -> Result<()> {
        let mut notes = Vec::new();
        while notes.len() < self.notes.len() {
            let number = notes.len() + 1;
            let (blocks, depth) = std::mem::take(&mut self.notes[number - 1]);
            let body = self.blocks(&blocks, depth)?;
            notes.push(
                literal(crate::concat_slices(&[
                    ".. [",
                    &crate::usize_str(number),
                    "]",
                ]))
                .above(nest(3, body)),
            );
        }
        self.notes.clear();
        out.push_below_blank(vsep(notes));
        out.push_below_blank(vcat(std::mem::take(&mut self.links)));
        out.push_below_blank(vcat(std::mem::take(&mut self.images)));
        Ok(())
    }
}

pub(super) fn write(doc: &Pandoc, options: &WriterOptions, context: &mut Context) -> Result<Text> {
    let mut writer = Writer {
        options,
        context,
        notes: Vec::new(),
        links: Vec::new(),
        link_urls: Vec::new(),
        images: Vec::new(),
        image_number: 0,
        image_ids: Vec::new(),
        raw_tex: false,
        in_citation: false,
        in_style: false,
    };
    if options.template.is_some() {
        writer.standalone(doc).map(Text::from)
    } else {
        let mut out = Stream::new(writer.width());
        writer.render_blocks_into(&doc.blocks, 0, false, &mut out)?;
        writer.append_definitions(&mut out)?;
        let mut output = out.finish();
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        Ok(weavon_core::shared::text_owned(output))
    }
}
