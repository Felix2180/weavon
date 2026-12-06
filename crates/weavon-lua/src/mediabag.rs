//! Access to the conversion's media bag.

use std::fmt::Write;
use std::path::Path;

use mlua::{Lua, Value};
use weavon_archive::{fetch, media, mime};
use weavon_ast::{Inline, Target, walk::walk_inlines_mut};
use weavon_core::{Context, LogMessage, MediaItem, error::io_error};

use crate::construct::Call;
use crate::host::Host;
use crate::peek::{Cx, Peek, PeekError, is_none, mismatch};
use crate::{push, walk::check_document};

pub(crate) fn bytes(cx: &Cx, value: &Value) -> Peek<mlua::LuaString> {
    cx.lua
        .coerce_string(value.clone())?
        .ok_or_else(|| mismatch("string", value))
}

pub(crate) fn call(host: &Host, call: &Call) -> Peek<Vec<Value>> {
    let cx = call.cx;
    let lua = cx.lua;
    let text = |index, name| call.text(index, name);
    match call.name {
        "insert" => {
            let path = text(0, "filepath")?;
            let mime_type = if is_none(&call.argument(1)) {
                Some(text(1, "mimetype")?)
            } else {
                call.opt_text(1, "mimetype")?
            }
            .unwrap_or_else(|| {
                mime::by_path(&path)
                    .unwrap_or("application/octet-stream")
                    .into()
            });
            let contents = call
                .required(2, "contents", |v| bytes(cx, v))?
                .as_bytes()
                .to_vec();
            host.context(|context| {
                context.media.insert(
                    path,
                    MediaItem {
                        mime_type,
                        contents,
                    },
                );
                Ok(vec![])
            })
        }
        "lookup" => {
            let path = text(0, "filepath")?;
            let item = host.context(|context| Ok(context.media.get(&path).cloned()))?;
            match item {
                Some(item) => pair(lua, &item.mime_type, &item.contents),
                None => Ok(vec![Value::Nil, Value::Nil]),
            }
        }
        "list" | "items" => {
            let snapshot = host.context(|context| {
                Ok(context
                    .media
                    .iter()
                    .map(|(path, item)| {
                        let contents = (call.name == "items").then(|| item.contents.clone());
                        (
                            path.clone(),
                            item.mime_type.clone(),
                            item.contents.len(),
                            contents,
                        )
                    })
                    .collect::<Vec<_>>())
            })?;
            let mut items = Vec::with_capacity(snapshot.len());
            for (path, mime, len, contents) in snapshot {
                let entry = lua.create_table()?;
                if let Some(contents) = contents {
                    push::raw_set_index(&entry, 1, push::text(lua, &path)?)?;
                    push::raw_set_index(&entry, 2, push::text(lua, &mime)?)?;
                    push::raw_set_index(&entry, 3, Value::String(lua.create_string(contents)?))?;
                } else {
                    push::raw_set_text(lua, &entry, "path", path.as_str())?;
                    push::raw_set_text(lua, &entry, "type", mime.as_str())?;
                    push::raw_set_value(&entry, "length", Value::Integer(len as i64))?;
                }
                items.push(Value::Table(entry));
            }
            Ok(vec![push::list_of(lua, "List", items)?])
        }
        "delete" => {
            let path = text(0, "filepath")?;
            host.context(|context| {
                context.media.remove(&path);
                Ok(vec![])
            })
        }
        "empty" => host.context(|context| {
            context.media = Default::default();
            Ok(vec![])
        }),
        "make_data_uri" => {
            let mime = text(0, "mime_type")?;
            let data = call.required(1, "raw_data", |v| bytes(cx, v))?;
            Ok(vec![push::text(lua, &data_uri(&mime, &data.as_bytes()))?])
        }
        "fetch" => {
            let source = text(0, "source")?;
            let (bytes, mime) = host.system(|context| fetch_one(host, context, &source))?;
            pair(lua, &mime, &bytes)
        }
        "fill" => {
            let mut doc = call.pandoc(0, "doc")?;
            check_document(cx, &doc)?;
            host.system(|context| {
                walk_inlines_mut(&mut doc, |inline| fill_image(host, context, inline));
                Ok(())
            })?;
            Ok(vec![push::pandoc(lua, &doc)?])
        }
        "write" => {
            let dir = text(0, "dir")?;
            let path = call.opt_text(1, "fp")?;
            host.require_full("pandoc.mediabag.write")?;
            host.system(|context| write_items(context, &dir, path.as_deref()))?;
            Ok(vec![])
        }
        other => Err(crate::host::missing("pandoc.mediabag", other)),
    }
}

fn pair(lua: &Lua, mime: &str, bytes: &[u8]) -> Peek<Vec<Value>> {
    Ok(vec![
        push::text(lua, mime)?,
        Value::String(lua.create_string(bytes)?),
    ])
}

fn data_uri(mime: &str, data: &[u8]) -> String {
    if !mime.starts_with("text/") {
        return format!("data:{mime};base64,{}", media::base64_encode(data));
    }
    let charset = if mime.contains(';') {
        ""
    } else {
        ";charset=utf-8"
    };
    let mut result = format!("data:{mime}{charset},");
    for &byte in data {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

fn fetch_one(
    host: &Host,
    context: &mut Context,
    source: &str,
) -> Peek<(Vec<u8>, weavon_ast::Text)> {
    fetch::fetch_resource(
        context,
        source,
        &host.environment.resource_path,
        &host.environment.request_headers,
        context.limits.max_resource_size,
    )
    .map_err(|error| PeekError::throw(error.to_string()))
}

#[inline(never)]
fn fill_image(host: &Host, context: &mut Context, inline: &mut Inline) {
    let Inline::Image(b) = inline else {
        return;
    };
    let (attr, alt, Target { url: source, title }) = &mut **b;
    if context.media.get(source).is_some() {
        return;
    }
    match fetch_one(host, context, source) {
        Ok((contents, mime_type)) => {
            let key = fetch::media_key(source, &mime_type, &contents);
            context.media.insert(
                key,
                MediaItem {
                    mime_type,
                    contents,
                },
            );
        }
        Err(_) => {
            let tf = weavon_core::shared::text_from;
            context.report(LogMessage::CouldNotFetchResource(
                source.clone(),
                tf("replacing image with description"),
            ));
            attr.classes.splice(..0, [tf("image"), tf("placeholder")]);
            attr.attributes.splice(
                ..0,
                [
                    (tf("original-image-src"), source.clone()),
                    (tf("original-image-title"), title.clone()),
                ],
            );
            let attr = std::mem::take(attr);
            *inline = Inline::span(attr, std::mem::take(alt));
        }
    }
}

fn write_items(context: &mut Context, dir: &str, selected: Option<&str>) -> Peek<()> {
    let paths = if let Some(path) = selected {
        if context.media.get(path).is_none() {
            return Err(PeekError::throw(format!(
                "Resource not in mediabag: {path}"
            )));
        }
        vec![weavon_core::shared::text_from(path)]
    } else {
        context.media.iter().map(|(path, _)| path.clone()).collect()
    };
    for path in paths {
        let Some(item) = context.media.get(&path).cloned() else {
            continue;
        };
        let safe = media::sanitize_media_path(&path, &item.contents);
        let target = Path::new(dir).join(&safe).to_string_lossy().into_owned();
        context.report(LogMessage::Extracting(weavon_core::shared::text_from(
            &target,
        )));
        context
            .host()
            .write_media_file(dir, &safe, &item.contents)
            .map_err(|error| {
                PeekError::throw(io_error(&target, "withBinaryFile", &error).to_string())
            })?;
    }
    Ok(())
}
