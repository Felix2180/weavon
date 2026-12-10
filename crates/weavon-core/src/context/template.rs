//! Template rendering within the conversion limits.

use weavon_layout::{Doc, Parts, Stream, Tape, doc_to_tape, remove_final_newline, tape_to_doc};
use weavon_templates::{Template, Val};

use super::Context;
use crate::error::{Error, Result};

/// The estimated size from which [`Context::render_template`] lays out the
/// body in parts. A smaller body costs less than the second evaluation of
/// the template that this needs.
const STREAMED_BODY_BYTES: usize = 8 << 20;

/// The body of a template that a writer adds in parts, laid out between
/// the parts of the template around it. [`Parts::is_empty`] sees only the
/// body.
pub struct TemplateBody {
    out: Stream,
    /// The last part that is not empty. It waits until the end, because
    /// the template removes the final newline of the body.
    last: Doc,
    after: Doc,
    empty: bool,
}

impl Parts for TemplateBody {
    fn push(&mut self, doc: Doc) {
        if !doc.is_empty() {
            self.empty = false;
            let ready = std::mem::replace(&mut self.last, doc);
            self.out.push(ready);
        }
    }

    fn is_empty(&self) -> bool {
        self.empty
    }
}

impl Context {
    /// Renders template fields within the conversion limits.
    ///
    /// A large body is laid out one part at a time between the parts of the
    /// template around it, when the template puts the body in one place.
    pub fn render_template(
        &self,
        template: &Template,
        mut fields: weavon_templates::Context,
        width: Option<usize>,
    ) -> Result<String> {
        let (limit, work_limit) = self.template_limits();
        let deadline = self.inner.deadline;
        if let Some(Val::Simple(body)) = fields.get("body")
            && (STREAMED_BODY_BYTES..=work_limit).contains(&body.estimated_size())
            && let Some(Val::Simple(body)) = fields.0.remove("body")
        {
            if let Some(mut out) = self.template_body(template, &mut fields, width) {
                out.push_items(body);
                return self.finish_body(out);
            }
            fields.insert("body", Val::Simple(body));
        }
        let output = template.render_limited_width(&fields, width, work_limit, limit, deadline);
        self.check_deadline()?;
        output.ok_or_else(output_limit_error)
    }

    /// Renders template fields with the events of `body` as the value of
    /// `body`, unless `fields` has a body. When the template puts the body
    /// in one place, the template and the body are laid out in one pass,
    /// without a document of the body.
    pub fn render_template_body(
        &self,
        template: &Template,
        mut fields: weavon_templates::Context,
        mut body: Tape,
        width: Option<usize>,
    ) -> Result<String> {
        if fields.get("body").is_none() && !body.is_empty() {
            let (limit, work_limit) = self.template_limits();
            let deadline = self.inner.deadline;
            if let Some((before, after)) =
                template.render_around(&mut fields, "body", work_limit, deadline)
                && let Some(mut tape) = doc_to_tape(&before)
                && let Some(after) = doc_to_tape(&after)
            {
                body.remove_final_newline();
                tape.append(&body);
                tape.append(&after);
                let output = tape.render_limited_until(width, limit, deadline);
                self.check_deadline()?;
                return output.ok_or_else(output_limit_error);
            }
        }
        fields
            .0
            .entry("body".to_owned())
            .or_insert_with(|| Val::Simple(tape_to_doc(&body)));
        self.render_template(template, fields, width)
    }

    /// Starts a template whose body the writer adds in parts, or returns
    /// `None` when `fields` has a body or the template does not put the
    /// body in one place as it is.
    pub fn template_body(
        &self,
        template: &Template,
        fields: &mut weavon_templates::Context,
        width: Option<usize>,
    ) -> Option<TemplateBody> {
        let (limit, work_limit) = self.template_limits();
        let deadline = self.inner.deadline;
        let (before, after) = template.render_around(fields, "body", work_limit, deadline)?;
        let mut out = Stream::limited(width, limit).until(deadline);
        out.push(before);
        Some(TemplateBody {
            out,
            last: Doc::default(),
            after,
            empty: true,
        })
    }

    /// Lays out the rest of `body` and the template after it. Returns
    /// `None` for an empty body, because a condition on the body is false
    /// for it. The writer then renders the template without a body.
    pub fn finish_template_body(&self, body: TemplateBody) -> Result<Option<String>> {
        if body.empty {
            return Ok(None);
        }
        self.finish_body(body).map(Some)
    }

    fn finish_body(&self, mut body: TemplateBody) -> Result<String> {
        body.out.push(remove_final_newline(body.last));
        body.out.push(body.after);
        let output = body.out.finish_limited();
        self.check_deadline()?;
        output.ok_or_else(output_limit_error)
    }

    /// The limits of the output and of the work of a template.
    fn template_limits(&self) -> (usize, usize) {
        let limit = usize::try_from(self.limits.max_output_size).unwrap_or(usize::MAX);
        (limit, limit.saturating_mul(4))
    }
}

fn output_limit_error() -> Error {
    Error::App(crate::shared::text_from(
        "The template exceeds the output limit.",
    ))
}
