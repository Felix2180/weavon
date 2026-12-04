use std::time::{Duration, SystemTime};

use super::*;

/// A folder in the temporary folder that the test removes at the end.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "weavon-cache-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn file(&self, name: &str, contents: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, contents).unwrap();
        path.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn set_modified(path: &str, time: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn threads_share_one_entry_for_one_file_version() {
    let dir = TempDir::new("threads");
    let path = dir.file("style.css", "body { color: red }");
    let cache = BatchCache::new();
    let results: Vec<Arc<[u8]>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let cache = Arc::clone(&cache);
                let path = path.clone();
                scope.spawn(move || {
                    let mut bytes = cache.get_or_load_bytes(&path).unwrap();
                    for _ in 1..10 {
                        bytes = cache.get_or_load_bytes(&path).unwrap();
                    }
                    bytes
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for bytes in &results {
        assert_eq!(&**bytes, b"body { color: red }");
    }
    let stats = cache.stats();
    assert_eq!(stats.hits + stats.misses, 80);
    assert!(stats.hits >= 72, "{stats:?}");
    assert_eq!(stats.entries, 1);
    // A later read gives the bytes of the shared entry.
    let again = cache.get_or_load_bytes(&path).unwrap();
    assert!(results.iter().any(|bytes| Arc::ptr_eq(bytes, &again)));
}

#[test]
fn a_new_modification_time_or_length_gives_a_new_entry() {
    let dir = TempDir::new("mtime");
    let path = dir.file("a.csl", "one");
    let early = SystemTime::UNIX_EPOCH + Duration::from_secs(1_577_836_800);
    set_modified(&path, early);
    let cache = BatchCache::new();
    assert_eq!(&*cache.get_or_load_bytes(&path).unwrap(), b"one");
    // The same length and a new time.
    std::fs::write(&path, "two").unwrap();
    set_modified(&path, early + Duration::from_secs(5));
    assert_eq!(&*cache.get_or_load_bytes(&path).unwrap(), b"two");
    // A new length.
    std::fs::write(&path, "three").unwrap();
    assert_eq!(&*cache.get_or_load_bytes(&path).unwrap(), b"three");
    assert_eq!(&*cache.get_or_load_bytes(&path).unwrap(), b"three");
    let stats = cache.stats();
    assert_eq!((stats.hits, stats.misses), (1, 3));
    assert!(cache.get_or_load_bytes(dir.0.join("missing")).is_err());
}

#[test]
fn templates_compile_once_and_recompile_after_a_change() {
    let dir = TempDir::new("template");
    let path = dir.file("t.html", "\u{feff}<b>$x$</b>\r\n");
    let cache = BatchCache::new();
    let mut no_partials = |_: &str| -> Result<String> { Err(Error::Template("none".into())) };
    let first = cache
        .get_or_compile_template(&path, 64, &mut no_partials)
        .unwrap();
    let second = cache
        .get_or_compile_template(&path, 64, &mut no_partials)
        .unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.source(), "<b>$x$</b>\n");
    std::fs::write(&path, "<i>$x$</i>\n").unwrap();
    let third = cache
        .get_or_compile_template(&path, 64, &mut no_partials)
        .unwrap();
    assert_eq!(third.source(), "<i>$x$</i>\n");
    std::fs::write(&path, "$if(x)$").unwrap();
    assert!(matches!(
        cache.get_or_compile_template(&path, 64, &mut no_partials),
        Err(Error::Template(_))
    ));
}

#[test]
fn a_template_with_partials_is_not_kept() {
    let dir = TempDir::new("partials");
    let path = dir.file("t.html", "$part()$");
    let cache = BatchCache::new();
    let mut calls = 0;
    let mut load = |_: &str| -> Result<String> {
        calls += 1;
        Ok("p".to_owned())
    };
    cache.get_or_compile_template(&path, 64, &mut load).unwrap();
    cache.get_or_compile_template(&path, 64, &mut load).unwrap();
    assert_eq!(calls, 2);
}

#[test]
fn parsed_values_are_shared_per_type() {
    let dir = TempDir::new("parsed");
    let path = dir.file("refs.txt", "a\nb\nc\n");
    let cache = BatchCache::new();
    let mut parses = 0;
    for _ in 0..3 {
        let lines = cache
            .get_or_parse(&path, |bytes| {
                parses += 1;
                Ok(bytes.split(|b| *b == b'\n').count())
            })
            .unwrap();
        assert_eq!(*lines, 4);
    }
    let text = cache
        .get_or_parse(&path, |bytes| {
            Ok(String::from_utf8_lossy(bytes).into_owned())
        })
        .unwrap();
    assert_eq!(*text, "a\nb\nc\n");
    assert_eq!(parses, 1);
}

#[cfg(feature = "citeproc")]
#[test]
fn bibliographies_parse_once() {
    let dir = TempDir::new("bib");
    let path = dir.file("refs.bib", "@book{key, title={T}, year={2020}}\n");
    let cache = BatchCache::new();
    let mut context = weavon_core::Context::pure();
    let format = weavon_citeproc::filter::BibFormat::BibTeX;
    let first = cache
        .get_or_parse_references(&path, format, &mut context)
        .unwrap();
    let second = cache
        .get_or_parse_references(&path, format, &mut context)
        .unwrap();
    assert_eq!(first.len(), 1);
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn the_cached_host_keeps_a_file_from_its_second_read() {
    let dir = TempDir::new("host");
    let input = dir.file("input.md", "# Input\n");
    let shared = dir.file("template.html", "$body$\n");
    let cache = BatchCache::new();
    let mut host = CachedHost::new(weavon_core::NativeHost, Arc::clone(&cache));
    assert_eq!(host.read_file(&input).unwrap(), b"# Input\n");
    assert_eq!(cache.stats().entries, 0);
    for _ in 0..3 {
        assert_eq!(host.read_file(&shared).unwrap(), b"$body$\n");
    }
    assert_eq!(cache.stats().entries, 1);
    assert_eq!(cache.stats().hits, 1);
    let error = host.read_file_limited(&shared, 2).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    assert!(host.read_file(&dir.file("x", "")).unwrap().is_empty());
    assert!(host.read_file("/no/such/weavon/file").is_err());
}

#[test]
fn the_byte_budget_stops_new_entries() {
    let dir = TempDir::new("budget");
    let small = dir.file("small.css", "0123456789");
    let large = dir.file("large.css", "0123456789abcdef");
    let cache = BatchCache::with_budget(20);
    for _ in 0..2 {
        assert_eq!(&*cache.get_or_load_bytes(&small).unwrap(), b"0123456789");
    }
    assert_eq!(cache.stats().entries, 1);
    // The second file does not fit in the rest of the budget, so the cache
    // reads it each time and keeps no entry for it.
    for _ in 0..2 {
        assert_eq!(
            &*cache.get_or_load_bytes(&large).unwrap(),
            b"0123456789abcdef"
        );
    }
    let stats = cache.stats();
    assert_eq!(stats.entries, 1);
    assert_eq!((stats.hits, stats.misses), (1, 3));
}

#[test]
fn a_folder_is_not_a_cache_key() {
    let dir = TempDir::new("folder");
    let error = FileKey::of(&dir.0).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[cfg(unix)]
#[test]
fn a_device_keeps_the_byte_limit_of_the_inner_host() {
    let cache = BatchCache::new();
    let mut host = CachedHost::new(weavon_core::NativeHost, Arc::clone(&cache));
    let error = host.read_file_limited("/dev/zero", 16).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    assert_eq!(cache.stats().entries, 0);
}

#[test]
fn relative_paths_use_the_working_directory_of_the_inner_host() {
    let dir = TempDir::new("relative");
    dir.file("shared.css", "inner");
    let cache = BatchCache::new();
    let mut inner = weavon_core::ScopedNativeHost::new();
    inner
        .set_working_directory(&dir.0.to_string_lossy())
        .unwrap();
    let mut host = CachedHost::new(inner, Arc::clone(&cache));
    for _ in 0..3 {
        assert_eq!(host.read_file("shared.css").unwrap(), b"inner");
        assert_eq!(host.read_file_limited("shared.css", 5).unwrap(), b"inner");
    }
    assert_eq!(cache.stats().entries, 1);
}

#[test]
fn a_sandboxed_inner_host_does_not_use_the_cache() {
    let dir = TempDir::new("sandboxed");
    let path = dir.file("secret.css", "real");
    let cache = BatchCache::new();
    let mut host = CachedHost::new(weavon_core::PureHost::sandboxed(), Arc::clone(&cache));
    assert!(host.read_file(&path).is_err());
    assert!(host.read_file_limited(&path, 100).is_err());
    let stats = cache.stats();
    assert_eq!((stats.hits, stats.misses, stats.entries), (0, 0, 0));
}

#[test]
fn parse_warnings_go_to_each_context() {
    let dir = TempDir::new("warnings");
    let path = dir.file("refs.txt", "a\n");
    let cache = BatchCache::new();
    let mut parses = 0;
    let mut contexts = [weavon_core::Context::pure(), weavon_core::Context::pure()];
    for context in &mut contexts {
        let value = cache
            .get_or_parse_with_context(&path, context, |bytes, context| {
                parses += 1;
                context.report(LogMessage::IgnoredElement("x".into()));
                context.emit_diagnostic(weavon_core::Diagnostic::warning("W_TEST", "w"));
                Ok(bytes.len())
            })
            .unwrap();
        assert_eq!(*value, 2);
    }
    assert_eq!(parses, 1);
    for context in &contexts {
        assert_eq!(context.log(), [LogMessage::IgnoredElement("x".into())]);
        assert_eq!(context.diagnostics().len(), 1);
        assert_eq!(context.diagnostics()[0].code, "W_TEST");
    }
}

/// A network host that answers each URL from a table of redirects and
/// records each request that it gets.
#[derive(Default)]
struct RedirectHost {
    requests: Arc<std::sync::Mutex<Vec<(String, u32)>>>,
}

impl Host for RedirectHost {
    fn supports_single_hop_fetch(&self) -> bool {
        true
    }

    fn fetch(&mut self, request: &FetchRequest<'_>) -> Result<FetchResponse> {
        self.requests
            .lock()
            .unwrap()
            .push((request.url.to_owned(), request.max_redirects));
        let redirect = |target: &str| FetchResponse {
            status: 302,
            body: Vec::new(),
            content_type: None,
            final_url: request.url.into(),
            location: Some(target.into()),
        };
        Ok(match request.url {
            "https://allowed.test/start" => redirect("https://allowed.test/next"),
            "https://allowed.test/next" => redirect("https://evil.test/secret"),
            "https://allowed.test/good" => redirect("/done"),
            "https://allowed.test/done" => FetchResponse {
                status: 200,
                body: b"ok".to_vec(),
                content_type: Some("text/plain".into()),
                final_url: request.url.into(),
                location: None,
            },
            _ => FetchResponse {
                status: 200,
                body: b"secret".to_vec(),
                content_type: None,
                final_url: request.url.into(),
                location: None,
            },
        })
    }
}

fn policy_over_cache(
    requests: &Arc<std::sync::Mutex<Vec<(String, u32)>>>,
) -> weavon_core::PolicyHost<CachedHost<RedirectHost>> {
    let inner = RedirectHost {
        requests: Arc::clone(requests),
    };
    weavon_core::PolicyHost::new(
        CachedHost::new(inner, BatchCache::new()),
        weavon_core::CapabilityPolicy::deny_all().allow_network_host("allowed.test"),
    )
}

// Without `CachedHost::fetch`, the default `fetch` calls `fetch_url`, and the
// inner host follows each redirect without a check of the policy.
#[test]
fn a_policy_host_over_the_cache_checks_each_redirect() {
    let requests = Arc::default();
    let mut host = policy_over_cache(&requests);
    let error = host
        .fetch(&FetchRequest::new("https://allowed.test/start", &[]))
        .unwrap_err();
    assert!(
        matches!(&error, Error::Http { url, .. } if url == "https://evil.test/secret"),
        "{error:?}"
    );
    assert_eq!(
        *requests.lock().unwrap(),
        [
            ("https://allowed.test/start".to_owned(), 0),
            ("https://allowed.test/next".to_owned(), 0),
        ]
    );
}

#[test]
fn a_policy_host_over_the_cache_follows_permitted_redirects() {
    let requests = Arc::default();
    let mut host = policy_over_cache(&requests);
    let response = host
        .fetch(&FetchRequest::new("https://allowed.test/good", &[]))
        .unwrap();
    assert_eq!(response.body, b"ok");
    assert_eq!(response.final_url, "https://allowed.test/done");
    assert_eq!(requests.lock().unwrap().len(), 2);
}

#[test]
fn the_cache_gives_each_fetch_to_the_inner_host() {
    let requests = Arc::default();
    let inner = RedirectHost {
        requests: Arc::clone(&requests),
    };
    let mut host = CachedHost::new(inner, BatchCache::new());
    let request = FetchRequest::new("https://allowed.test/start", &[]).no_redirects();
    let response = host.fetch(&request).unwrap();
    assert!(response.is_redirect());
    assert_eq!(
        response.location.as_deref(),
        Some("https://allowed.test/next")
    );
    assert_eq!(
        *requests.lock().unwrap(),
        [("https://allowed.test/start".to_owned(), 0)]
    );
}
