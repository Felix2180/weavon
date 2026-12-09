use super::*;

#[cfg(feature = "lua")]
#[test]
fn v1_named_lua_filter_transforms_html_pdf_and_docx() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings
        .lua_filters
        .insert("upper".into(), UPPER_LUA.into());
    let server = bind_server(&settings).unwrap();
    let reply = raw_post(
        &server,
        "/v1/convert?from=markdown&to=html&lua_filter=upper",
        b"Some words.",
    );
    assert_eq!((reply.status, reply.body()), (200, "<p>SOME WORDS.</p>\n"));
    assert_eq!(reply.header("X-Weavon-Detected-Format"), Some("markdown"));
    let reply = raw_post(
        &server,
        "/v1/convert?from=markdown&to=pdf&lua_filter=upper",
        b"Some words.",
    );
    assert_pdf(&reply);
    assert_eq!(pdf_extracted_text(&reply.body), "SOME WORDS.");
    let docx = raw_post(
        &server,
        "/v1/convert?from=markdown&to=docx&lua_filter=upper",
        b"Some words.",
    );
    assert_eq!(docx.status, 200);
    let text = raw_post(&server, "/v1/convert?from=docx&to=plain", &docx.body);
    assert_eq!((text.status, text.body()), (200, "SOME WORDS.\n"));
    let reply = raw_post(&server, "/v1/convert?lua_filter=unknown", b"Some words.");
    assert_eq!(reply.status, 400);
    assert_eq!(reply.json()["error"], "The Lua filter name is unknown.");
}

#[test]
fn v1_inline_lua_is_disabled_by_default() {
    let server = native_server();
    let header = inline_lua_header(b"return {}");
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"Some words.");
    assert_eq!(reply.status, 403);
    assert_eq!(
        reply.json()["error"],
        "This server does not permit inline Lua filters."
    );
}

#[test]
fn v1_disabled_inline_lua_uses_the_regular_header_limit() {
    let server = native_server();
    let header = inline_lua_header(&vec![b'x'; 56 << 10]);
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
    assert_eq!(reply.status, 431);
}

#[cfg(feature = "lua")]
#[test]
fn v1_inline_lua_reads_binary_docx_and_text_with_a_byte_order_mark() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    let server = bind_server(&settings).unwrap();
    let docx = raw_post(&server, "/v1/convert?from=markdown&to=docx", b"Some words.");
    assert_eq!(docx.status, 200);
    let header = inline_lua_header(UPPER_LUA.as_bytes());
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, &docx.body);
    assert_eq!((reply.status, reply.body()), (200, "<p>SOME WORDS.</p>\n"));
    assert_eq!(reply.header("X-Weavon-Detected-Format"), Some("docx"));

    let utf16 = |mark, encode: fn(u16) -> [u8; 2]| {
        let mut bytes: Vec<u8> = mark;
        bytes.extend("Some words.".encode_utf16().flat_map(encode));
        bytes
    };
    for input in [
        b"\xef\xbb\xbfSome words.".to_vec(),
        utf16(vec![0xff, 0xfe], u16::to_le_bytes),
        utf16(vec![0xfe, 0xff], u16::to_be_bytes),
    ] {
        let reply = raw_post_with_headers(
            &server,
            "/v1/convert?from=markdown&to=html",
            &header,
            &input,
        );
        assert_eq!((reply.status, reply.body()), (200, "<p>SOME WORDS.</p>\n"));
    }
}

#[cfg(feature = "lua")]
#[test]
fn v1_lua_stops_shared_inline_nodes_at_the_document_tree_limit() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    let server = bind_server(&settings).unwrap();
    let header = inline_lua_header(
        br#"
function Pandoc(doc)
    local child = pandoc.Str("word")
    for _ = 1, 6 do
        local parent = pandoc.Emph{}
        parent.content = {child, child, child, child, child, child, child, child, child, child}
        child = parent
    end
    doc.blocks = {pandoc.Para{child}}
    return doc
end
"#,
    );
    let start = Instant::now();
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
    assert_eq!(reply.status, 400);
    assert_eq!(
        reply.json()["error"],
        "The Lua filter exceeded the document tree limit."
    );
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    assert_eq!(raw_post(&server, "/v1/convert", b"word").status, 200);
}

#[cfg(feature = "lua")]
#[test]
fn v1_lua_stops_expensive_patterns_at_the_work_limit() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    let server = bind_server(&settings).unwrap();
    let header = inline_lua_header(br#"string.find(string.rep("a", 20000), ".-.-.-.-.-b")"#);
    let start = Instant::now();
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
    assert_eq!(reply.status, 400);
    assert_eq!(
        reply.json()["error"],
        "The Lua filter exceeded the string pattern limit."
    );
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(start.elapsed() < Duration::from_millis(500));
    }
    assert_eq!(raw_post(&server, "/v1/convert", b"word").status, 200);
}

#[cfg(feature = "lua")]
#[test]
fn v1_inline_lua_applies_before_clean_and_url_resolution() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    let server = bind_server(&settings).unwrap();
    let header = inline_lua_header(
        br#"
function Link(link)
    assert(link.target == "original.html")
    assert(link.identifier == "original")
    link.target = "changed.html"
    return link
end
"#,
    );
    let reply = raw_post_with_headers(
        &server,
        "/v1/convert?from=markdown%2Blink_attributes&to=html&clean&base_url=https%3A%2F%2Fexample.test%2Fdocs%2F",
        &header,
        b"[A link](original.html){#original}",
    );
    assert_eq!(
        (reply.status, reply.body()),
        (
            200,
            "<p><a href=\"https://example.test/docs/changed.html\">A link</a></p>\n"
        )
    );
}

#[cfg(feature = "lua")]
#[test]
fn v1_lua_rejects_bad_encoding_and_multiple_filters() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    settings
        .lua_filters
        .insert("upper".into(), UPPER_LUA.into());
    let server = bind_server(&settings).unwrap();
    let inline = inline_lua_header(UPPER_LUA.as_bytes());
    for (target, headers, message) in [
        ("/v1/convert?lua_filter=upper", inline.clone(), "only one"),
        ("/v1/convert", inline.repeat(2), "only one"),
        (
            "/v1/convert?lua_filter=upper&lua_filter=upper",
            String::new(),
            "more than once",
        ),
        (
            "/v1/convert",
            "X-Weavon-Lua-Filter: $$$\r\n".into(),
            "Base64",
        ),
        (
            "/v1/convert",
            "X-Weavon-Lua-Filter: Zg==AAAA\r\n".into(),
            "Base64",
        ),
        ("/v1/convert", inline_lua_header(&[0xff]), "UTF-8"),
    ] {
        let reply = raw_post_with_headers(&server, target, &headers, b"x");
        assert_eq!(reply.status, 400, "{target}: {}", reply.body());
        assert!(
            reply.json()["error"].as_str().unwrap().contains(message),
            "{}",
            reply.body()
        );
    }
}

#[cfg(feature = "lua")]
#[test]
fn v1_lua_caps_source_bytes_and_validates_registered_filters() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    let limits = ServerLimits::default();
    let server = bind_server(&settings).unwrap();
    let prefix = format!("{UPPER_LUA}\n--");
    let source = prefix.clone() + &"x".repeat(limits.max_lua_filter_bytes - prefix.len());
    let header = inline_lua_header(source.as_bytes());
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
    assert_eq!((reply.status, reply.body()), (200, "<p>WORD</p>\n"));
    let source = source + "x";
    let header = inline_lua_header(source.as_bytes());
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
    assert_eq!(reply.status, 400);
    assert_eq!(
        reply.json()["error"],
        "The Lua filter exceeds the source byte limit."
    );
    let huge = inline_lua_header(&vec![b'x'; 2 * limits.max_lua_filter_bytes]);
    let reply = raw_post_with_headers(&server, "/v1/convert", &huge, b"word");
    assert_eq!(reply.status, 400);
    assert_eq!(
        reply.json()["error"],
        "The Lua filter exceeds the source byte limit."
    );
    let reply = raw_post_with_headers(&server, "/", &header, b"word");
    assert_eq!(reply.status, 431);
    settings.lua_filters.insert("large".into(), source);
    let error = bind_server(&settings).err().unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("source byte limit"));
    settings.lua_filters.clear();
    settings.lua_filters.insert(String::new(), UPPER_LUA.into());
    assert_eq!(
        bind_server(&settings).err().unwrap().kind(),
        std::io::ErrorKind::InvalidInput
    );
    settings.lua_filters.clear();
    let limits = ServerLimits {
        max_lua_filter_bytes: 16,
        ..limits
    };
    let server = bind_server_with_limits(&settings, limits).unwrap();
    let header = inline_lua_header(UPPER_LUA.as_bytes());
    let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
    assert_eq!(reply.status, 400);
    assert!(
        reply.json()["error"]
            .as_str()
            .unwrap()
            .contains("source byte limit")
    );
}

#[test]
fn v1_pandoc_mode_rejects_lua_parameters() {
    let server = native_server();
    let header = inline_lua_header(b"return {}");
    for (target, headers) in [
        ("/v1/convert?compat=pandoc-3.14&lua_filter=upper", ""),
        ("/v1/convert?compat=pandoc-3.14", header.as_str()),
    ] {
        let reply = raw_post_with_headers(&server, target, headers, b"word");
        assert_eq!(reply.status, 400);
        assert_eq!(reply.json()["error"], "Lua filters require native mode.");
    }
}

#[cfg(feature = "lua")]
#[test]
fn pandoc_endpoints_ignore_lua_on_a_native_server() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings
        .lua_filters
        .insert("upper".into(), UPPER_LUA.into());
    settings.allow_inline_lua_filters = true;
    let server = bind_server(&settings).unwrap();
    let header = inline_lua_header(b"error('This filter must not run.')");
    let single = r#"{"text":"word","from":"markdown","to":"html"}"#;
    let batch = format!("[{single}]");
    for (method, target, body) in [
        ("POST", "/?lua_filter=upper", single),
        ("POST", "/batch?lua_filter=upper", batch.as_str()),
        ("GET", "/version?lua_filter=upper", ""),
        ("GET", "/babelmark?text=word&lua_filter=upper", ""),
    ] {
        let send = |headers: &str| {
            request(
                &server,
                format!(
                    "{method} {target} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}\r\n{body}",
                    body.len(),
                ),
            )
        };
        let original = send("");
        let with_lua = send(&header);
        assert_eq!(original.status, 200, "{target}");
        assert_eq!(
            (with_lua.status, with_lua.body()),
            (200, original.body()),
            "{target}"
        );
        assert!(!with_lua.body().contains("WORD"));
    }
}

#[cfg(feature = "lua")]
#[test]
fn v1_lua_stops_at_instruction_and_memory_limits() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    let server = bind_server(&settings).unwrap();
    for (source, limit) in [
        ("while true do end", "instruction limit"),
        (
            r#"local t = {}; while true do t[#t+1] = string.rep("x", 1048576) end"#,
            "memory limit",
        ),
    ] {
        let start = std::time::Instant::now();
        let header = inline_lua_header(source.as_bytes());
        let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
        assert_eq!(reply.status, 400, "{}", reply.body());
        assert!(
            reply.json()["error"].as_str().unwrap().contains(limit),
            "{}",
            reply.body()
        );
        if std::env::var_os("WEAVON_TIMING").is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }
    let reply = raw_post(&server, "/v1/convert", b"word");
    assert_eq!((reply.status, reply.body()), (200, "<p>word</p>\n"));
}

#[cfg(feature = "lua")]
#[test]
fn v1_lua_denies_host_access_and_bytecode_without_exposing_error_details() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    let server = bind_server(&settings).unwrap();
    for source in [
        r#"assert(io.open("/etc/passwd"))"#,
        r#"os.execute("id")"#,
        r#"package.loadlib("example", "example")"#,
        "debug.getinfo(1)",
        r#"assert(load("\x1bLua", "test", "b"))"#,
        "\x1bLua",
        "function (",
        r#"error("/private/server-filter-test")"#,
    ] {
        let header = inline_lua_header(source.as_bytes());
        let reply = raw_post_with_headers(&server, "/v1/convert", &header, b"word");
        assert_eq!(reply.status, 400, "{source}: {}", reply.body());
        assert_eq!(
            reply.json(),
            json!({"error": "The Lua filter failed."}),
            "{source}"
        );
    }
}

#[cfg(not(feature = "lua"))]
#[test]
fn v1_rejects_lua_when_the_feature_is_off() {
    let mut settings = config(10).with_compat(CompatMode::Native);
    settings.allow_inline_lua_filters = true;
    settings
        .lua_filters
        .insert("filter".into(), "return {}".into());
    let server = bind_server(&settings).unwrap();
    for (target, header) in [
        ("/v1/convert?lua_filter=filter", String::new()),
        ("/v1/convert", inline_lua_header(b"return {}")),
    ] {
        let reply = raw_post_with_headers(&server, target, &header, b"word");
        assert_eq!(reply.status, 400);
        assert_eq!(
            reply.json()["error"],
            "This server build does not support Lua filters."
        );
    }
}
