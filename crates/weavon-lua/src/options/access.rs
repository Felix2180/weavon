use mlua::Value;
use weavon_ast::SortCold as _;
use weavon_core::{
    Extensions, HighlightMethod, HtmlMathMethod, LoadedFile, ReaderOptions, Text, WriterOptions,
};

use super::{
    CAPTION_POSITIONS, CITE_METHODS, Field, LuaReaderOptions, LuaWriterOptions,
    OBFUSCATION_METHODS, REFERENCE_LOCATIONS, ReadOnlyReaderOptions, TOP_LEVEL_DIVISIONS,
    TRACK_CHANGES, WRAP_OPTIONS, integral, json_kind, json_text, named, push_field, reader_fields,
    reader_object, show_reader, show_writer, text_list, truthy, unknown_property, writer_fields,
    writer_object,
};
use crate::construct::Call;
use crate::object::ensure_cache;
use crate::peek::{Cx, LuaText, Peek, PeekError, mismatch, retrieving};
use crate::push;

/// Pandoc 3.14 library default abbreviations for `pandoc.ReaderOptions{}`.
const LIBRARY_DEFAULT_ABBREVIATIONS: [&str; 28] = [
    "Capt.", "Dr.", "Gen.", "Gov.", "Hon.", "M.A.", "M.D.", "Mr.", "Mrs.", "Ms.", "Ph.D.", "Pres.",
    "Prof.", "Rep.", "Rev.", "Sen.", "Sgt.", "St.", "cf.", "ch.", "cp.", "e.g.", "i.e.", "p.",
    "pp.", "sec.", "vol.", "vs.",
];

/// Reads a reader options userdata or a table of option values.
pub(crate) fn reader_options(cx: &Cx, value: &Value) -> Peek<ReaderOptions> {
    if let Value::UserData(data) = value {
        if let Ok(options) = data.borrow::<LuaReaderOptions>() {
            return Ok(options.0.clone());
        }
        if let Ok(options) = data.borrow::<ReadOnlyReaderOptions>() {
            return Ok(options.0.clone());
        }
    }
    let Value::Table(table) = value else {
        return Err(mismatch("ReaderOptions userdata or table", value));
    };
    let mut options = ReaderOptions::default();
    options.abbreviations = LIBRARY_DEFAULT_ABBREVIATIONS
        .iter()
        .map(|s| weavon_core::shared::text_from(s))
        .collect::<std::collections::BTreeSet<_>>()
        .into();
    for pair in table.pairs::<Value, Value>() {
        let (key, value) = pair?;
        set_reader(
            cx,
            &mut options,
            &cx.text(&key).map_err(|_| unknown_property())?,
            &value,
        )?;
    }
    Ok(options)
}

fn set_reader(cx: &Cx, options: &mut ReaderOptions, key: &str, value: &Value) -> Peek<()> {
    match key {
        "abbreviations" => {
            let Value::Table(set) = value else {
                return Err(PeekError::throw(format!(
                    "{}\n\twhile retrieving Set",
                    mismatch("table", value).text()
                )));
            };
            let mut items = std::collections::BTreeSet::new();
            for pair in set.pairs::<Value, Value>() {
                let (item, member) = pair?;
                if truthy(&member) {
                    items.insert(cx.text(&item).map_err(PeekError::thrown)?);
                }
            }
            options.abbreviations = items.into();
        }
        "columns" => options.columns = integral(cx, value)?,
        "default_image_extension" => {
            options.default_image_extension = cx.text(value).map_err(PeekError::thrown)?;
        }
        "extensions" => options.extensions = extensions(cx, value)?.0,
        "indented_code_classes" => options.indented_code_classes = text_list(cx, value)?,
        "standalone" => options.standalone = truthy(value),
        "strip_comments" => options.strip_comments = truthy(value),
        "tab_stop" => options.tab_stop = integral(cx, value)?,
        "track_changes" => {
            options.track_changes = named(&TRACK_CHANGES, "track changes", value)
                .map_err(|_| PeekError::throw("all choices failed".into()))?;
        }
        _ => return Err(unknown_property()),
    }
    Ok(())
}

/// Reads a writer options userdata or a table of option values.
pub(crate) fn writer_options(cx: &Cx, value: &Value) -> Peek<WriterOptions> {
    if let Value::UserData(data) = value
        && let Ok(options) = data.borrow::<LuaWriterOptions>()
    {
        return Ok(options.0.clone());
    }
    let Value::Table(table) = value else {
        return Err(mismatch("WriterOptions userdata or table", value));
    };
    let mut options = WriterOptions::default();
    for pair in table.pairs::<Value, Value>() {
        let (key, value) = pair?;
        set_writer(
            cx,
            &mut options,
            &cx.text(&key).map_err(|_| unknown_property())?,
            &value,
        )?;
    }
    Ok(options)
}

pub(super) const EPUB_CHAPTER_LEVEL: &str = "epub_chapter_level";
pub(super) const SPLIT_LEVEL: &str = "split_level";

fn set_writer(cx: &Cx, o: &mut WriterOptions, key: &str, value: &Value) -> Peek<()> {
    match key {
        "chunk_template" => o.chunk_template = weavon_core::shared::text_owned(json_text(value)?),
        "cite_method" => o.cite_method = named(&CITE_METHODS, "citation method:", value)?,
        "columns" => o.columns = integral(cx, value)?,
        "dpi" => o.dpi = integral(cx, value)?,
        "email_obfuscation" => {
            o.email_obfuscation = named(&OBFUSCATION_METHODS, "obfuscation method", value)?;
        }
        EPUB_CHAPTER_LEVEL | SPLIT_LEVEL => o.split_level = integral(cx, value)?,
        "epub_fonts" => o.epub_fonts = text_list(cx, value)?,
        "epub_metadata" => o.epub_metadata = cx.text(value).ok(),
        "epub_subdirectory" => {
            o.epub_subdirectory = weavon_core::shared::text_owned(json_text(value)?);
        }
        "epub_title_page" => o.epub_title_page = truthy(value),
        "extensions" => o.extensions = extensions(cx, value)?.0,
        "figure_caption_position" => {
            o.figure_caption_position = named(&CAPTION_POSITIONS, "caption position", value)?;
        }
        "html_q_tags" => o.html_q_tags = truthy(value),
        "identifier_prefix" => {
            o.identifier_prefix = cx.text(value).map_err(PeekError::thrown)?;
        }
        "incremental" => o.incremental = truthy(value),
        "link_images" => o.link_images = truthy(value),
        "list_of_figures" => o.list_of_figures = truthy(value),
        "list_of_tables" => o.list_of_tables = truthy(value),
        "list_tables" => o.list_tables = truthy(value),
        "number_offset" => {
            o.number_offset = cx
                .list(value, |item| cx.integral(item))
                .map_err(PeekError::thrown)?;
        }
        "number_sections" => o.number_sections = truthy(value),
        "prefer_ascii" => o.prefer_ascii = truthy(value),
        "reference_doc" => o.reference_doc = cx.text(value).ok(),
        "reference_links" => o.reference_links = truthy(value),
        "reference_location" => {
            o.reference_location = named(&REFERENCE_LOCATIONS, "reference location", value)?;
        }
        "section_divs" => o.section_divs = truthy(value),
        "setext_headers" => o.setext_headers = truthy(value),
        "slide_level" => o.slide_level = cx.integral(value).ok(),
        "tab_stop" => o.tab_stop = integral(cx, value)?,
        "table_caption_position" => {
            o.table_caption_position = named(&CAPTION_POSITIONS, "caption position", value)?;
        }
        "table_of_contents" => o.table_of_contents = truthy(value),
        "toc_depth" => o.toc_depth = integral(cx, value)?,
        "top_level_division" => {
            o.top_level_division = named(&TOP_LEVEL_DIVISIONS, "top level division", value)?;
        }
        "wrap_text" => o.wrap_text = named(&WRAP_OPTIONS, "wrap method", value)?,
        "variables" => o.variables = crate::template::context(cx, value)?,
        "template" => {
            o.template = if matches!(value, Value::Nil) {
                None
            } else {
                Some(crate::template::extract_template(cx, value)?)
            };
        }
        "html_math_method" => o.html_math_method = math_method(cx, value)?,
        "highlight_method" => match value {
            Value::String(name) if name.as_bytes() == b"default" => {
                o.highlight_method = HighlightMethod::Default;
                o.listings = false;
                o.highlight_style = Some(weavon_core::shared::text_from("pygments"));
                o.highlight_theme = None;
            }
            Value::String(name) if name.as_bytes() == b"none" => {
                o.highlight_method = HighlightMethod::None;
                o.listings = false;
                o.highlight_style = None;
                o.highlight_theme = None;
            }
            Value::String(name) if name.as_bytes() == b"idiomatic" => {
                o.highlight_method = HighlightMethod::Idiomatic;
                o.listings = true;
                o.highlight_style = None;
                o.highlight_theme = None;
            }
            Value::Table(_) => {
                let json = crate::json::encode_to_string(cx, value)?;
                weavon_highlight::Style::from_json(&json)
                    .map_err(|err| PeekError::throw(format!("failed to decode: {err}")))?;
                let label = weavon_core::shared::text_from("custom.theme");
                o.highlight_method = HighlightMethod::Style(label.clone());
                o.highlight_style = Some(label.clone());
                o.highlight_theme = Some(LoadedFile {
                    path: label,
                    bytes: std::sync::Arc::from(json.into_bytes()),
                });
                o.listings = false;
            }
            value => {
                return Err(PeekError::throw(format!(
                    "failed to decode: Unknown highlighting method {}",
                    cx.text(value)
                        .unwrap_or_else(|_| weavon_core::shared::text_from(json_kind(value)))
                )));
            }
        },
        _ => return Err(unknown_property()),
    }
    Ok(())
}

fn extensions(cx: &Cx, value: &Value) -> Peek<(Extensions, Vec<Text>)> {
    let mut standard = Extensions::empty();
    let mut custom: Vec<Text> = Vec::new();
    for name in text_list(cx, value)? {
        if let Some(extension) = weavon_core::Extension::from_name(&name) {
            standard.enable(extension);
        } else {
            custom.push(name);
        }
    }
    custom.sort_cold();
    custom.dedup();
    let names = crate::formats::extension_names(standard)
        .into_iter()
        .map(weavon_core::shared::text_from)
        .chain(custom)
        .collect();
    Ok((standard, names))
}

/// Reads a math method. `mathsvg` is a native method: it needs native mode
/// and no URL. In compatibility mode it gives the error of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->.
fn math_method(cx: &Cx, value: &Value) -> Peek<HtmlMathMethod> {
    let (name, url) = match value {
        Value::Table(table) => {
            let method = json_text(&crate::push::raw_get_value(table, "method")?)?;
            let url = match crate::push::raw_get_value(table, "url")? {
                Value::Nil => String::new(),
                other => json_text(&other)?,
            };
            (method, url)
        }
        _ => (json_text(value)?, String::new()),
    };
    match name.as_str() {
        "plain" => Ok(HtmlMathMethod::PlainMath),
        "mathml" => Ok(HtmlMathMethod::MathMl),
        "gladtex" => Ok(HtmlMathMethod::GladTex),
        "webtex" => Ok(HtmlMathMethod::WebTex(weavon_core::shared::text_owned(url))),
        "mathjax" => Ok(HtmlMathMethod::MathJax(weavon_core::shared::text_owned(
            url,
        ))),
        "katex" => Ok(HtmlMathMethod::KaTex(weavon_core::shared::text_owned(url))),
        "mathsvg" if url.is_empty() && is_native(cx) => Ok(HtmlMathMethod::MathSvg),
        _ => Err(PeekError::throw(format!(
            "failed to decode: Unknown HTML math method {}",
            name
        ))),
    }
}

/// Returns `true` when the run is in native mode. A state outside a run
/// counts as compatibility mode.
fn is_native(cx: &Cx) -> bool {
    cx.lua
        .app_data_ref::<weavon_core::CompatMode>()
        .is_some_and(|mode| mode.is_native())
}

fn constructor_extensions(cx: &Cx, value: &Value) -> Peek<Option<Vec<Text>>> {
    match value {
        Value::Table(table) => {
            let value = crate::push::raw_get_value(table, "extensions")?;
            if matches!(value, Value::Nil) {
                Ok(None)
            } else {
                extensions(cx, &value).map(|(_, names)| Some(names))
            }
        }
        Value::UserData(data) => {
            if let Ok(reader) = data.borrow::<LuaReaderOptions>() {
                Ok(reader.1.clone())
            } else if let Ok(writer) = data.borrow::<LuaWriterOptions>() {
                Ok(writer.1.clone())
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

pub(crate) fn call(call: &Call) -> Peek<Value> {
    let cx = call.cx;
    match call.name {
        "ReaderOptions" => {
            let options = call.required(0, "opts", |value| {
                retrieving("ReaderOptions", reader_options(cx, value))
            })?;
            let names = constructor_extensions(cx, &call.argument(0))?;
            return Ok(reader_object(cx, &options, names.as_deref())?);
        }
        "WriterOptions" => {
            let options = call.required(0, "opts", |value| {
                retrieving("WriterOptions", writer_options(cx, value))
            })?;
            let names = constructor_extensions(cx, &call.argument(0))?;
            return Ok(writer_object(cx, &options, names.as_deref())?);
        }
        _ => {}
    }
    let object = call.argument(0);
    let Value::UserData(data) = object else {
        return Err(mismatch("ReaderOptions or WriterOptions", &object));
    };
    let key = call.argument(1);
    let key = if let Value::String(key) = key {
        key.text()
    } else {
        weavon_ast::Text::default()
    };
    if call.name == "set" {
        let value = call.argument(2);
        let extensions = if key == "extensions" {
            Some(extensions(cx, &value)?)
        } else {
            None
        };
        let update_extensions = |known: &mut Extensions, supplied: &mut Option<Vec<Text>>| {
            if let Some((set, names)) = extensions {
                *known = set;
                *supplied = Some(names);
                true
            } else {
                false
            }
        };
        let map_unknown = |error: PeekError| {
            if error.text() == "Cannot set unknown property." {
                PeekError::string_error(error.text())
            } else {
                error
            }
        };
        if let Ok(mut reader) = data.borrow_mut::<LuaReaderOptions>() {
            let LuaReaderOptions(options, supplied) = &mut *reader;
            if !update_extensions(&mut options.extensions, supplied) {
                set_reader(cx, options, &key, &value).map_err(map_unknown)?;
            }
        } else if let Ok(mut writer) = data.borrow_mut::<LuaWriterOptions>() {
            let LuaWriterOptions(options, supplied) = &mut *writer;
            if !update_extensions(&mut options.extensions, supplied) {
                set_writer(cx, options, &key, &value).map_err(map_unknown)?;
            }
        } else {
            return Err(PeekError::throw(
                "This ReaderOptions value is read-only.".into(),
            ));
        }
        let cache = ensure_cache(cx.lua, &data)?;
        if matches!(key.as_str(), EPUB_CHAPTER_LEVEL | SPLIT_LEVEL) {
            for alias in [EPUB_CHAPTER_LEVEL, SPLIT_LEVEL] {
                crate::push::raw_set_value(&cache, alias, Value::Nil)?;
            }
        }
        if key == "highlight_method" {
            crate::push::raw_set_value(&cache, key.as_str(), Value::Nil)?;
        } else {
            crate::push::raw_set_value(&cache, key.as_str(), value)?;
        }
        return Ok(Value::Nil);
    }
    let reader = data.borrow::<LuaReaderOptions>().ok();
    let read_only = data.borrow::<ReadOnlyReaderOptions>().ok();
    let writer = data.borrow::<LuaWriterOptions>().ok();
    let (fields, custom_extensions) = if let Some(reader) = reader.as_ref() {
        (reader_fields(&reader.0), reader.1.as_deref())
    } else if let Some(reader) = read_only.as_ref() {
        (reader_fields(&reader.0), None)
    } else if let Some(writer) = writer.as_ref() {
        (writer_fields(&writer.0), writer.1.as_deref())
    } else {
        return Err(unknown_property());
    };
    match call.name {
        "keys" => {
            let mut keys = Vec::with_capacity(fields.len());
            for (name, _) in &fields {
                keys.push(push::text(cx.lua, name)?);
            }
            Ok(Value::Table(push::seq(cx.lua, keys)?))
        }
        "get" => {
            let cache = ensure_cache(cx.lua, &data)?;
            let cached = crate::push::raw_get_value(&cache, key.as_str())?;
            if !matches!(cached, Value::Nil) {
                return Ok(cached);
            }
            let Some((_, field)) = fields.iter().find(|(name, _)| *name == key) else {
                return Ok(Value::Nil);
            };
            let value = if key == "extensions" && let Some(names) = custom_extensions {
                push_field(cx.lua, &Field::Texts(names), cx.max_depth)?
            } else {
                push_field(cx.lua, field, cx.max_depth)?
            };
            crate::push::raw_set_value(&cache, key.as_str(), value.clone())?;
            Ok(value)
        }
        "tostring" if read_only.is_some() => Err(PeekError::string_error(
            "ReaderOptions expected, got ReaderOptions (read-only)\n\twhile retrieving function argument opts\n\twhile retrieving arguments for function ".into(),
        )),
        "tostring" => {
            if let Some(reader) = reader.as_ref() {
                return Ok(push::text(cx.lua, &show_reader(&reader.0, custom_extensions, cx.max_depth))?);
            }
            if let Some(writer) = writer.as_ref() {
                return Ok(push::text(
                    cx.lua,
                    &show_writer(&writer.0, custom_extensions, cx.max_depth),
                )?);
            }
            Ok(push::text(cx.lua, &format!("WriterOptions: {:p}", data.to_pointer()))?)
        }
        _ => Err(unknown_property()),
    }
}
