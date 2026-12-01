use super::*;

impl Html<'_> {
    pub(crate) fn inlines(&mut self, inlines: &[Inline], depth: usize) -> Result<Doc> {
        let mut doc = empty();
        for inline in inlines {
            doc += self.inline(inline, depth)?;
        }
        Ok(doc)
    }

    fn wrapped(&mut self, name: &str, inlines: &[Inline], depth: usize) -> Result<Doc> {
        let body = self.inlines(inlines, depth)?;
        Ok(self.inline_element(name, &[], body))
    }

    fn inline(&mut self, inline: &Inline, depth: usize) -> Result<Doc> {
        let depth = self.enter(depth)?;
        Ok(match inline {
            Inline::Str(text) => self.text(text),
            Inline::Emph(content) => self.wrapped("em", content, depth)?,
            Inline::Underline(content) => self.wrapped("u", content, depth)?,
            Inline::Strong(content) => self.wrapped("strong", content, depth)?,
            Inline::Strikeout(content) => self.wrapped("del", content, depth)?,
            Inline::Superscript(content) => self.wrapped("sup", content, depth)?,
            Inline::Subscript(content) => self.wrapped("sub", content, depth)?,
            Inline::SmallCaps(content) => {
                let body = self.inlines(content, depth)?;
                let attrs = [("class".to_owned(), "smallcaps".to_owned())];
                self.inline_element("span", &attrs, body)
            }
            Inline::Quoted(quote, content) => {
                if self.options.html_q_tags {
                    self.wrote_q_tags = true;
                    self.wrapped("q", content, depth)?
                } else {
                    let (open, close) = match quote {
                        QuoteType::SingleQuote => ("\u{2018}", "\u{2019}"),
                        QuoteType::DoubleQuote => ("\u{201C}", "\u{201D}"),
                    };
                    let mut doc = self.text(open);
                    doc += self.inlines(content, depth)?;
                    doc += self.text(close);
                    doc
                }
            }
            Inline::Cite(citations, content) => {
                let outer = std::mem::replace(&mut self.in_cite, true);
                let body = self.inlines(content, depth);
                self.in_cite = outer;
                let body = body?;
                let mut attrs = vec![("class".to_owned(), "citation".to_owned())];
                if self.html5() {
                    let ids: Vec<&str> = citations.iter().map(|c| c.id.as_str()).collect();
                    attrs.push(("data-cites".to_owned(), ids.join(" ")));
                }
                self.inline_element("span", &attrs, body)
            }
            Inline::Code(attr, code) => {
                let variable = attr.classes.iter().position(|class| class == "variable");
                if !self.obfuscating
                    && let Some(doc) = self.highlighted_code(attr, code, variable.is_some())?
                {
                    return Ok(doc);
                }
                if let Some(index) = variable {
                    let mut attr = attr.clone();
                    attr.classes.remove(index);
                    self.inline_element("var", &self.attrs(&attr), self.text(code))
                } else {
                    let body = if self.obfuscating {
                        lit(&obfuscate(code))
                    } else {
                        lit(&self.escape(code))
                    };
                    self.inline_element("code", &self.attrs(attr), body)
                }
            }
            Inline::Space if self.obfuscating => lit_static("&#32;"),
            Inline::SoftBreak if self.obfuscating => match self.options.wrap_text {
                WrapOption::WrapPreserve => lit_static("&#10;"),
                WrapOption::WrapAuto | WrapOption::WrapNone => lit_static("&#32;"),
            },
            // Only `--wrap=auto` makes spaces breakable; the other modes keep each space.
            Inline::Space if self.wraps() => space(),
            Inline::Space => lit_static(" "),
            Inline::SoftBreak => match self.options.wrap_text {
                WrapOption::WrapAuto => space(),
                WrapOption::WrapNone => lit_static(" "),
                WrapOption::WrapPreserve => lit_static("\n"),
            },
            Inline::LineBreak => {
                let mut doc = lit_static("<br />");
                doc += cr();
                doc
            }
            Inline::Math(kind, tex) => self.math(*kind, tex, depth)?,
            Inline::RawInline(format, text) => {
                self.raw(format, text, depth)?.unwrap_or_else(|| {
                    self.report_skipped_inline(inline);
                    empty()
                })
            }
            Inline::Link(attr, content, target) => self.link(attr, content, target, depth)?,
            Inline::Image(attr, content, target) => self.image(attr, content, target),
            Inline::Note(blocks) => self.note(blocks, depth)?,
            Inline::Span(attr, content) => self.span(attr, content, depth)?,
        })
    }

    /// Renders a span. As in Pandoc, the first of the classes `smallcaps`,
    /// `underline`, `mark`, `kbd` and `abbr` gives the element and keeps
    /// the attributes. Each later special class gives an element inside it.
    fn span(&mut self, attr: &Attr, content: &[Inline], depth: usize) -> Result<Doc> {
        // Pandoc applies each special class, also a repeated one, before it
        // removes repeated names from the class list.
        let classes: Vec<Text> = attr
            .classes
            .iter()
            .filter(|c| !c.is_empty())
            .cloned()
            .collect();
        let styles = csl_styles(&classes);
        let body = self.inlines(content, depth)?;
        if self.native
            && let Some(name) = tracked_change_element(attr)
        {
            return Ok(self.tracked_change(name, attr, body));
        }
        if let Some(first) = classes
            .iter()
            .position(|c| special_span_element(c).is_some())
        {
            let after = classes.get(first + 1..).unwrap_or_default();
            let inner: Vec<&str> = after
                .iter()
                .map(String::as_str)
                .filter(|c| special_span_element(c).is_some())
                .collect();
            let rest: Vec<Text> = after
                .iter()
                .rev()
                .filter(|c| special_span_element(c).is_none())
                .cloned()
                .collect();
            let mut body = body;
            for class in inner.iter().rev() {
                body = self.special_span(class, Attrs::new(), body);
            }
            let outer = classes.get(first).map_or("", String::as_str);
            // The `csl-no-*` classes stay and add their styles before the pairs.
            let mut pairs = Vec::new();
            if !styles.is_empty() {
                pairs.push((Text::from("style"), styles));
            }
            pairs.extend(attr.attributes.iter().cloned());
            let attrs = self.attrs(&Attr::new(attr.id.clone(), rest, pairs));
            return Ok(self.special_span(outer, attrs, body));
        }
        // A span whose only attribute is one CSL block class is a `div`, as in Pandoc.
        let element = if let ([class], true, true) = (
            attr.classes.as_slice(),
            attr.id.is_empty(),
            attr.attributes.is_empty(),
        ) && is_csl_block_class(class)
        {
            "div"
        } else {
            "span"
        };
        if styles.is_empty() {
            return Ok(self.inline_element(element, &self.attrs(attr), body));
        }
        let rest: Vec<Text> = classes
            .iter()
            .filter(|c| !is_csl_style_class(c))
            .cloned()
            .collect();
        let mut pairs = vec![(Text::from("style"), styles)];
        pairs.extend(attr.attributes.iter().cloned());
        let attrs = self.attrs(&Attr::new(attr.id.clone(), rest, pairs));
        Ok(self.inline_element(element, &attrs, body))
    }

    /// Renders a tracked change in native mode: an `ins` or `del` element.
    /// The `author` and `date` pairs become `data-author` and `data-date`.
    #[inline(never)]
    fn tracked_change(&self, name: &str, attr: &Attr, body: Doc) -> Doc {
        let pairs = attr
            .attributes
            .iter()
            .map(|(key, value)| {
                let key = match key.as_str() {
                    "author" | "date" => format!("data-{key}"),
                    _ => key.clone(),
                };
                (key, value.clone())
            })
            .collect();
        let attrs = self.attrs(&Attr::new(attr.id.clone(), attr.classes.clone(), pairs));
        self.inline_element(name, &attrs, body)
    }

    fn special_span(&self, class: &str, attrs: Attrs, body: Doc) -> Doc {
        match special_span_element(class) {
            Some("span") => {
                let mut all = vec![("class".to_owned(), "smallcaps".to_owned())];
                all.extend(attrs);
                self.inline_element("span", &all, body)
            }
            Some(element) => self.inline_element(element, &attrs, body),
            None => body,
        }
    }

    pub(super) fn url(&self, url: &str) -> String {
        if self.html5() {
            return url.to_owned();
        }
        let mut out = String::with_capacity(url.len());
        for c in url.chars() {
            if c.is_whitespace() || !c.is_ascii() || "<>|\"{}[]^`".contains(c) {
                let mut buffer = [0u8; 4];
                for byte in c.encode_utf8(&mut buffer).bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    fn link(
        &mut self,
        attr: &Attr,
        content: &[Inline],
        target: &Target,
        depth: usize,
    ) -> Result<Doc> {
        if self.in_link {
            // HTML does not permit a link inside a link: Pandoc writes it as a span.
            return self.span(attr, content, depth);
        }
        self.in_link = true;
        let result = if self.in_cite && self.html5() && target.url.starts_with("#ref-") {
            let mut attr = attr.clone();
            attr.attributes
                .insert(0, ("role".to_owned(), "doc-biblioref".to_owned()));
            self.link_body(&attr, content, target, depth)
        } else {
            self.link_body(attr, content, target, depth)
        };
        self.in_link = false;
        result
    }

    fn link_body(
        &mut self,
        attr: &Attr,
        content: &[Inline],
        target: &Target,
        depth: usize,
    ) -> Result<Doc> {
        let mailto = target.url.starts_with("mailto:");
        if let Some(address) = target.url.strip_prefix("mailto:")
            && self.options.email_obfuscation == ObfuscationMethod::JavascriptObfuscation
        {
            return self.javascript_email(attr, content, address, depth);
        }
        if mailto && self.options.email_obfuscation == ObfuscationMethod::ReferenceObfuscation {
            let saved = std::mem::replace(&mut self.obfuscating, true);
            let body = self.inlines(content, depth);
            self.obfuscating = saved;
            // Pandoc encodes the link body as one text: its line ends are character references.
            let body = body.map(|doc| lit(&doc.render(None).replace('\n', "&#10;")));
            let mut classes = vec![Text::from("email")];
            classes.extend(attr.classes.iter().cloned());
            let attrs = self.attrs(&Attr::new(
                attr.id.clone(),
                classes,
                attr.attributes.clone(),
            ));
            let mut escaped = vec![("href".to_owned(), obfuscate(&target.url))];
            escaped.extend(
                attrs
                    .into_iter()
                    .map(|(key, value)| (key, escape_attribute(&value, false))),
            );
            let mut doc = tag_start_escaped("a", &escaped);
            doc += lit_static(">");
            doc += body?;
            doc += lit_static("</a>");
            return Ok(doc);
        }
        let body = self.inlines(content, depth)?;
        let href = match target.url.strip_prefix('#') {
            Some(fragment) => self.fragment_href(fragment),
            _ => self.url(&target.url),
        };
        let mut attrs = vec![("href".to_owned(), href)];
        let mut own = self.attrs(attr);
        if self.revealjs()
            && self.writing_toc
            && let Some((_, id)) = own.iter_mut().find(|(key, _)| key == "id")
        {
            id.insert(0, '/');
        }
        attrs.extend(own);
        if !target.title.is_empty() && !mailto {
            attrs.push(("title".to_owned(), target.title.clone()));
        }
        Ok(self.inline_element("a", &attrs, body))
    }

    #[inline(never)]
    fn javascript_email(
        &mut self,
        attr: &Attr,
        content: &[Inline],
        address: &str,
        depth: usize,
    ) -> Result<Doc> {
        let (local, domain) = address.split_once('@').unwrap_or((address, ""));
        let address_text = format!("{local} at {}", domain.replace('.', " dot "));
        let attrs = self.attrs(attr);
        let mut attributes = String::new();
        let mut class_suffix = String::new();
        for (key, value) in attrs {
            let value = escape_attribute(&value, false);
            if key == "class" {
                class_suffix = format!(" {value}");
            } else {
                attributes.push_str(&format!(" {key}=\"{value}\""));
            }
        }
        let js_escape = |text: &str| {
            text.replace('\\', "\\\\")
                .replace('\'', "\\'")
                .replace("</", "<\\/")
                .replace('\n', "\\n")
                .replace('\r', "\\r")
        };
        let (body, fallback) = if matches!(content, [Inline::Str(text)] if text == address) {
            ("'+e+'".to_owned(), obfuscate(&address_text))
        } else {
            let saved = std::mem::replace(&mut self.obfuscating, true);
            let label = self.inlines(content, depth);
            self.obfuscating = saved;
            let label = label?.render(None);
            (
                format!("'+'{}'+'", js_escape(&label)),
                format!("{label}{}", obfuscate(&format!(" ({address_text})"))),
            )
        };
        let definitions = [("h", domain), ("a", "@"), ("n", local)]
            .map(|(name, part)| format!("{name}='{}';", obfuscate(part)))
            .concat();
        let javascript_object = "document";
        let javascript_method = "write";
        let script = format!(
            "\n<!--\n{definitions}e=n+a+h;\n\
             {javascript_object}.{javascript_method}('<a h'+'ref'+'=\"ma'+'ilto'+':'+e+'\" clas'+'s=\"em' + 'ail{}\"{}>{body}<\\/'+'a'+'>');\n\
             // -->\n</script><noscript>{fallback}</noscript>",
            js_escape(&class_suffix),
            js_escape(&attributes),
        );
        let attribute = "type=\"text/javascript\">";
        let continuation = script.lines().next_back().map_or(0, str::len);
        let wrap = self.options.wrap_text == WrapOption::WrapAuto
            && self.options.columns < ("<script ".len() + attribute.len() + continuation) as i64;
        let separator = if wrap { cr() } else { space() };
        Ok(lit_static("<script") + separator + lit(attribute) + lit(&script))
    }

    #[inline(never)]
    fn image(&self, attr: &Attr, content: &[Inline], target: &Target) -> Doc {
        let src = if self.revealjs() { "data-src" } else { "src" };
        let url = self.url(&target.url);
        let mut attrs = vec![(src.to_owned(), url.clone())];
        if !target.title.is_empty() {
            attrs.push(("title".to_owned(), target.title.clone()));
        }
        // Pandoc joins each `style` pair and the size styles with semicolons.
        let mut styles: Vec<String> = attr
            .attributes
            .iter()
            .filter(|(key, _)| key == "style")
            .map(|(_, value)| value.clone())
            .collect();
        let mut sizes = Attrs::new();
        for key in ["width", "height"] {
            let Some(value) = attr.get(key) else { continue };
            match Dimension::parse(value) {
                Some(Dimension::Pixel(digits)) => sizes.push((key.to_owned(), digits)),
                Some(length) => styles.push(format!("{key}:{}", length.css())),
                None => {}
            }
        }
        let mut pairs: Vec<(Text, Text)> = Vec::new();
        if !styles.is_empty() {
            pairs.push((Text::from("style"), styles.join(";")));
        }
        pairs.extend(
            attr.attributes
                .iter()
                .filter(|(key, _)| key != "width" && key != "height" && key != "style")
                .cloned(),
        );
        attrs.extend(self.attrs(&Attr::new(attr.id.clone(), attr.classes.clone(), pairs)));
        attrs.extend(sizes);
        match image_element(&target.url) {
            "img" => {
                // An `alt` pair takes the place of the description.
                if !content.is_empty() && attr.get("alt").is_none() {
                    attrs.push(("alt".to_owned(), stringify(content)));
                }
                self.void("img", &attrs)
            }
            "embed" => self.void("embed", &attrs),
            element => {
                attrs.push(("controls".to_owned(), String::new()));
                let label = if content.is_empty() {
                    if element == "audio" { "Audio" } else { "Video" }.to_owned()
                } else {
                    stringify(content)
                };
                let fallback =
                    self.inline_element("a", &[("href".to_owned(), url)], self.text(&label));
                self.inline_element(element, &attrs, fallback)
            }
        }
    }

    #[inline(never)]
    pub(super) fn math(&mut self, kind: MathType, tex: &str, depth: usize) -> Result<Doc> {
        self.wrote_math = true;
        let class = match kind {
            MathType::InlineMath => "math inline",
            MathType::DisplayMath => "math display",
        };
        let class_attr = [("class".to_owned(), class.to_owned())];
        let options = self.options;
        Ok(match &options.html_math_method {
            HtmlMathMethod::KaTex(_) => {
                let body = self.quoted_text(tex);
                self.inline_element("span", &class_attr, body)
            }
            HtmlMathMethod::MathJax(_) => {
                let text = match kind {
                    MathType::InlineMath => format!("\\({tex}\\)"),
                    MathType::DisplayMath => format!("\\[{tex}\\]"),
                };
                let body = self.quoted_text(&text);
                self.inline_element("span", &class_attr, body)
            }
            HtmlMathMethod::GladTex => {
                let env = match kind {
                    MathType::InlineMath => "math",
                    MathType::DisplayMath => "displaymath",
                };
                let body = self.text(tex);
                self.inline_element("eq", &[("env".to_owned(), env.to_owned())], body)
            }
            HtmlMathMethod::WebTex(url) => {
                let style = match kind {
                    MathType::InlineMath => "\\textstyle",
                    MathType::DisplayMath => "\\displaystyle",
                };
                let attrs = vec![
                    ("style".to_owned(), "vertical-align:middle".to_owned()),
                    (
                        "src".to_owned(),
                        format!("{url}{}", url_encode(&format!("{style} {tex}"))),
                    ),
                    ("alt".to_owned(), tex.to_owned()),
                    ("title".to_owned(), tex.to_owned()),
                    ("class".to_owned(), class.to_owned()),
                ];
                self.void("img", &attrs)
            }
            HtmlMathMethod::PlainMath => match weavon_math::to_inlines(kind, tex, self.max_depth) {
                Ok(inlines) => {
                    let body = self.inlines(&inlines, depth)?;
                    self.inline_element("span", &class_attr, body)
                }
                Err(error) => self.math_as_tex(kind, tex, &class_attr, &error),
            },
            HtmlMathMethod::MathMl => match weavon_math::to_mathml(kind, tex, self.max_depth) {
                Ok(mathml) if self.obfuscating => lit(&obfuscate_markup(&mathml)),
                Ok(mathml) => lit(&mathml),
                Err(error) => self.math_as_tex(kind, tex, &class_attr, &error),
            },
            // The `<svg>` element carries the `math inline` or `math display`
            // class itself, as the `<math>` element of MathML needs no span.
            HtmlMathMethod::MathSvg => match weavon_math::to_svg(kind, tex, self.max_depth) {
                Ok(svg) if self.obfuscating => lit(&obfuscate_markup(&svg)),
                Ok(svg) => lit(&svg),
                Err(error) => self.math_as_tex(kind, tex, &class_attr, &error),
            },
        })
    }

    /// Writes a formula that `weavon-math` cannot convert: the TeX source
    /// with its delimiters, and the warning of Pandoc.
    #[inline(never)]
    fn math_as_tex(
        &self,
        kind: MathType,
        tex: &str,
        class_attr: &[(String, String)],
        error: &weavon_math::MathError,
    ) -> Doc {
        self.warnings
            .borrow_mut()
            .push(LogMessage::CouldNotConvertTexMath(
                tex.into(),
                error.detail(tex),
            ));
        let delimiter = match kind {
            MathType::InlineMath => "$",
            MathType::DisplayMath => "$$",
        };
        let body = self.text(&format!("{delimiter}{tex}{delimiter}"));
        self.inline_element("span", class_attr, body)
    }
}

/// Returns the native-mode tracked-change element of a span (`ins` or `del`).
fn tracked_change_element(attr: &Attr) -> Option<&'static str> {
    match (attr.has_class("insertion"), attr.has_class("deletion")) {
        (true, false) => Some("ins"),
        (false, true) => Some("del"),
        _ => None,
    }
}

/// Returns the element of a span class that Pandoc writes as its own element.
fn special_span_element(class: &str) -> Option<&'static str> {
    match class {
        "smallcaps" => Some("span"),
        "underline" => Some("u"),
        "mark" => Some("mark"),
        "kbd" => Some("kbd"),
        "abbr" => Some("abbr"),
        "dfn" => Some("dfn"),
        _ => None,
    }
}

/// The TeX environments that the writer shows as display math when a raw
/// TeX element starts with one, as Pandoc does.
pub(crate) const MATH_ENVIRONMENTS: &[&str] = &[
    "Bmatrix",
    "CD",
    "Vmatrix",
    "align",
    "align*",
    "alignat",
    "alignat*",
    "aligned",
    "alignedat",
    "array",
    "bmatrix",
    "cases",
    "eqnarray",
    "eqnarray*",
    "equation",
    "equation*",
    "gather",
    "gather*",
    "gathered",
    "matrix",
    "multline",
    "multline*",
    "pmatrix",
    "smallmatrix",
    "split",
    "subarray",
    "vmatrix",
];

/// Returns `true` when TeX text starts with a math environment.
pub(super) fn starts_math_environment(text: &str) -> bool {
    text.strip_prefix("\\begin{")
        .and_then(|rest| rest.split_once('}'))
        .is_some_and(|(name, _)| MATH_ENVIRONMENTS.binary_search(&name).is_ok())
}

/// Selects an HTML element for the type of media in an image target.
fn image_element(url: &str) -> &'static str {
    if let Some(data) = url.strip_prefix("data:") {
        return match data.split([';', ',']).next().unwrap_or_default() {
            mime if mime.starts_with("image/") => "img",
            mime if mime.starts_with("video/") => "video",
            mime if mime.starts_with("audio/") => "audio",
            _ => "embed",
        };
    }
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let path = match path
        .strip_prefix("//")
        .or_else(|| path.split_once("://").map(|(_, rest)| rest))
    {
        Some(authority) => authority.split_once('/').map_or("", |(_, path)| path),
        None => path,
    };
    let extension = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'));
    match extension
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some(
            "3g2" | "3gp" | "3gpp" | "asf" | "asx" | "avi" | "f4v" | "flv" | "m4v" | "mkv" | "mov"
            | "mp4" | "mpeg" | "mpg" | "ogv" | "qt" | "vob" | "webm" | "wmv",
        ) => "video",
        Some(
            "aac" | "aif" | "aifc" | "aiff" | "au" | "caf" | "flac" | "m4a" | "mid" | "midi"
            | "mka" | "mp2" | "mp3" | "mpga" | "oga" | "ogg" | "opus" | "ra" | "ram" | "rm" | "snd"
            | "spx" | "wav" | "weba" | "wma",
        ) => "audio",
        Some(
            "bin" | "docx" | "html" | "m3u" | "m3u8" | "mts" | "ogx" | "pdf" | "rmvb" | "rtx"
            | "swf" | "ts" | "txt" | "xml" | "zip",
        ) => "embed",
        _ => "img",
    }
}

/// Writes each character as a character reference: odd code points in
/// hexadecimal, even code points in decimal, as Pandoc does.
/// Obfuscates each text node of a MathML or SVG string, as Pandoc does in an
/// e-mail link: the markup stays, and the text gets one character reference
/// for each character of its decoded form.
fn obfuscate_markup(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() * 4);
    let mut rest = xml;
    while !rest.is_empty() {
        let (part, after) = if rest.starts_with('<') {
            let end = rest.find('>').map_or(rest.len(), |i| i + 1);
            let (tag, after) = rest.split_at(end);
            out.push_str(tag);
            (None, after)
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let (text, after) = rest.split_at(end);
            (Some(text), after)
        };
        if let Some(text) = part {
            out.push_str(&obfuscate(&decode_references(text)));
        }
        rest = after;
    }
    out
}

/// Decodes the character references of XML text: the five named ones and
/// the numeric ones. Other text stays.
fn decode_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        let (before, reference) = rest.split_at(start);
        out.push_str(before);
        let decoded = reference.find(';').and_then(|end| {
            let name = reference.get(1..end)?;
            let c = match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = match name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => name.strip_prefix('#')?.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end + 1))
        });
        match decoded {
            Some((c, length)) => {
                out.push(c);
                rest = reference.get(length..).unwrap_or_default();
            }
            None => {
                out.push('&');
                rest = reference.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn obfuscate(text: &str) -> String {
    text.chars()
        .map(|c| {
            let code = u32::from(c);
            if code % 2 == 1 {
                format!("&#x{code:x};")
            } else {
                format!("&#{code};")
            }
        })
        .collect()
}

/// Percent-encodes each byte that is not an unreserved URL character.
fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
