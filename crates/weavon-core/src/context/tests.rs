use std::path::Path;
use std::sync::{Arc, Mutex};

use super::*;
use crate::logging::SourcePos;

#[test]
fn native_host_generates_random_bytes() {
    assert!(NativeHost.random_bytes(0).is_empty());
    let first = NativeHost.random_bytes(33);
    let second = NativeHost.random_bytes(33);
    assert_eq!(first.len(), 33);
    assert_eq!(second.len(), 33);
    assert_ne!(first, second);
}

#[test]
fn nested_holds_keep_messages_in_report_order() {
    let mut context = Context::pure();
    let message = |label: &str| LogMessage::NoTranslation(label.into());
    context.report(message("before"));
    context.hold_messages();
    context.report(message("outer first"));
    context.hold_messages();
    context.report(message("inner first"));
    context.report(message("inner second"));
    assert_eq!(
        context.release_messages(),
        [message("inner first"), message("inner second")]
    );
    context.report(message("outer second"));
    assert_eq!(context.log(), [message("before")]);
    assert_eq!(
        context.release_messages(),
        [message("outer first"), message("outer second")]
    );
    assert!(context.release_messages().is_empty());
    context.report(message("after"));
    assert_eq!(context.log(), [message("before"), message("after")]);
}

#[test]
fn term_uses_english_only_when_the_table_is_unset() {
    let mut context = Context::pure();
    assert_eq!(context.term(Term::ListOfFigures), "List of Figures");
    assert_eq!(context.term(Term::See), "see");
    assert!(context.log().is_empty());

    context.set_translations(Some([("Figure".into(), "Abbildung".into())].into()));
    assert_eq!(context.term(Term::Figure), "Abbildung");
    assert!(context.term(Term::ListOfFigures).is_empty());
    assert!(context.term(Term::ListOfFigures).is_empty());
    assert_eq!(
        context.log(),
        [
            LogMessage::NoTranslation("ListOfFigures".into()),
            LogMessage::NoTranslation("ListOfFigures".into()),
        ]
    );
}

#[test]
fn missing_translation_is_lazy_and_restarts_with_each_phase() {
    let mut context = Context::pure();
    let load = LogMessage::CouldNotLoadTranslations("xx-ZZ".into(), "translations/xx.yaml".into());
    let term = LogMessage::NoTranslation("Figure".into());
    context.set_translation_missing("xx-ZZ".into(), "translations/xx.yaml".into());
    assert!(context.log().is_empty());
    assert!(context.term(Term::Figure).is_empty());
    assert_eq!(context.log(), [load.clone(), term.clone()]);
    assert!(context.term(Term::Figure).is_empty());
    assert_eq!(context.log(), [load.clone(), term.clone(), term.clone()]);

    context.set_translation_missing("xx-ZZ".into(), "translations/xx.yaml".into());
    assert!(context.term(Term::Figure).is_empty());
    assert_eq!(&context.log()[3..], [load, term]);

    context.set_translation_missing("xx-ZZ".into(), "translations/xx.yaml".into());
    context.set_translations(None);
    assert_eq!(context.term(Term::Figure), "Figure");
    assert_eq!(context.log().len(), 5);
}

#[test]
fn held_translation_warnings_do_not_consume_the_pending_warning() {
    let mut context = Context::pure();
    context.set_translation_missing("xx".into(), "translations/xx.yaml".into());
    let load = LogMessage::CouldNotLoadTranslations("xx".into(), "translations/xx.yaml".into());
    let term = LogMessage::NoTranslation("Figure".into());
    context.hold_messages();
    context.term(Term::Figure);
    context.term(Term::Figure);
    assert!(context.log().is_empty());
    assert_eq!(
        context.release_messages(),
        [load.clone(), term.clone(), term.clone()]
    );
    context.term(Term::Figure);
    assert_eq!(context.log(), [load, term.clone()]);
    context.hold_messages();
    context.term(Term::Figure);
    assert_eq!(context.release_messages(), [term]);
}

#[test]
fn missing_translation_reset_rearms_nested_holds_before_main_log() {
    let mut context = Context::pure();
    let first = LogMessage::CouldNotLoadTranslations("xx".into(), "translations/xx.yaml".into());
    let second = LogMessage::CouldNotLoadTranslations("yy".into(), "translations/yy.yaml".into());
    let term = LogMessage::NoTranslation("Figure".into());
    context.set_translation_missing("xx".into(), "translations/xx.yaml".into());
    context.hold_messages();
    context.term(Term::Figure);
    context.hold_messages();
    context.set_translation_missing("yy".into(), "translations/yy.yaml".into());
    context.term(Term::Figure);
    assert_eq!(context.release_messages(), [second.clone(), term.clone()]);
    context.term(Term::Figure);
    assert_eq!(
        context.release_messages(),
        [first, term.clone(), second.clone(), term.clone()]
    );
    assert!(context.log().is_empty());
    context.term(Term::Figure);
    assert_eq!(context.log(), [second, term]);
}

#[cfg(unix)]
#[test]
fn extract_media_replaces_a_hard_link_instead_of_writing_through_it() {
    let dir = std::env::temp_dir().join(format!("weavon-hard-link-{}", std::process::id()));
    let dir = dir.to_string_lossy().into_owned();
    std::fs::create_dir_all(&dir).unwrap();
    let dest = format!("{dir}/image.png");
    let original = format!("{dir}/original.png");
    std::fs::write(&original, b"original").unwrap();
    match nix::unistd::linkat(
        nix::fcntl::AT_FDCWD,
        original.as_str(),
        nix::fcntl::AT_FDCWD,
        dest.as_str(),
        nix::fcntl::AtFlags::empty(),
    ) {
        Ok(()) => {
            write_real_media_file(&dir, "image.png", b"new contents").unwrap();
            assert_eq!(std::fs::read(&original).unwrap(), b"original");
            assert_eq!(std::fs::read(&dest).unwrap(), b"new contents");
        }
        Err(nix::errno::Errno::ENOTSUP) => {
            // Some filesystems, including exFAT, do not support hard links.
            std::fs::write(&dest, b"old contents").unwrap();
            write_real_media_file(&dir, "image.png", b"new contents").unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), b"new contents");
        }
        Err(error) => panic!("{error}"),
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn process_overrides_apply_only_to_the_child() {
    let parent_dir = std::env::current_dir().unwrap();
    let child_dir = std::env::temp_dir().canonicalize().unwrap();
    let request = ProcessRequest {
        program: "/bin/sh",
        arguments: &[
            "-c".into(),
            r#"pwd -P; printf '%s\n' "$WEAVON_CHILD_TEST" "${WEAVON_CHILD_REMOVED-unset}"; /bin/cat"#.into(),
        ],
        input: b"input",
        working_directory: child_dir.to_str(),
        environment: &[
            ("WEAVON_CHILD_TEST".into(), Some("child".into())),
            ("WEAVON_CHILD_REMOVED".into(), None),
        ],
        max_stdout_bytes: None,
        max_stderr_bytes: None,
    };
    let mut host = NativeHost;
    host.set_environment_variable("WEAVON_CHILD_TEST", Some("host"))
        .unwrap();
    host.set_environment_variable("WEAVON_CHILD_REMOVED", Some("host"))
        .unwrap();
    let output = host.run_process_with(&request).unwrap();
    assert_eq!(output.exit_code, 0);
    assert_eq!(
        output.stdout,
        format!("{}\nchild\nunset\ninput", child_dir.display()).as_bytes()
    );
    assert_eq!(
        host.environment_variable("WEAVON_CHILD_TEST").as_deref(),
        Some("host")
    );
    assert_eq!(
        host.environment_variable("WEAVON_CHILD_REMOVED").as_deref(),
        Some("host")
    );
    assert_eq!(std::env::current_dir().unwrap(), parent_dir);
    assert!(PureHost::default().run_process_with(&request).is_err());
}

#[cfg(unix)]
#[test]
fn process_output_limits_apply_to_each_pipe() {
    let mut host = NativeHost;
    let request = ProcessRequest {
        program: "/bin/sh",
        arguments: &["-c".into(), "printf out; printf err >&2".into()],
        input: &[],
        working_directory: None,
        environment: &[],
        max_stdout_bytes: Some(3),
        max_stderr_bytes: Some(3),
    };
    let output = host.run_process_with(&request).unwrap();
    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, b"err");

    // The child fills one pipe and leaves the other open. It never reads stdin.
    let input = vec![0; 128 * 1024];
    for script in [
        "while :; do printf 'too much output'; done",
        "while :; do printf 'too much output' >&2; done",
    ] {
        let error = host
            .run_process_with(&ProcessRequest {
                arguments: &["-c".into(), script.into()],
                input: &input,
                ..request
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    }
}

#[derive(Default)]
struct RecordingHost {
    shown: Arc<Mutex<Vec<Text>>>,
}

impl Host for RecordingHost {
    fn show_log_message(&mut self, message: &LogMessage) {
        self.shown.lock().unwrap().push(message.render());
    }
}

#[test]
fn a_copy_onto_the_same_file_keeps_its_bytes() {
    let folder = std::env::temp_dir().join(format!("weavon-core-copy-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    let file = folder.join("a.txt");
    std::fs::write(&file, "text").unwrap();
    let path = file.to_str().unwrap().to_owned();
    let other_form = folder.join("sub/../a.txt").to_str().unwrap().to_owned();
    let mut host = NativeHost;
    host.copy_file(&path, &path).unwrap();
    host.copy_file(&path, &other_form).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "text");
    let copy = folder.join("b.txt").to_str().unwrap().to_owned();
    host.copy_file(&path, &copy).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "text");
    // A failed copy leaves the target as it was and no temporary file.
    let missing = folder.join("nosuch").to_str().unwrap().to_owned();
    assert!(host.copy_file(&missing, &copy).is_err());
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "text");
    let names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with("._"))
        .collect();
    assert!(
        names.iter().all(|name| !name.starts_with(".copyFile")),
        "{names:?}"
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn environment_text_that_is_not_utf8_gives_one_replacement_for_each_byte() {
    use std::os::unix::ffi::OsStrExt;
    let text = std::ffi::OsStr::from_bytes(b"a\xffb\xe2\xa0");
    assert_eq!(native::os_text(text), "a\u{FFFD}b\u{FFFD}\u{FFFD}");
}

#[test]
fn report_keeps_each_message_and_shows_only_the_permitted_levels() {
    let shown = Arc::new(Mutex::new(Vec::new()));
    let mut context = Context::new(Box::new(RecordingHost {
        shown: Arc::clone(&shown),
    }));
    let warning = LogMessage::DuplicateIdentifier("a".into(), SourcePos::new("", 1, 1));
    let info = LogMessage::Fetching("b".into());

    context.report(warning.clone());
    context.report(info.clone());
    assert_eq!(context.log(), [warning.clone(), info.clone()]);
    assert_eq!(*shown.lock().unwrap(), [warning.render()]);

    context.state.verbosity = Verbosity::Info;
    context.report(info.clone());
    assert_eq!(shown.lock().unwrap().len(), 2);

    context.state.verbosity = Verbosity::Error;
    context.report(warning);
    assert_eq!(shown.lock().unwrap().len(), 2);
    assert_eq!(context.log().len(), 4);
}

#[test]
fn pure_host_reads_only_its_own_files() {
    let mut host = PureHost::default();
    host.files.insert("a.txt".into(), b"hello".to_vec());
    host.environment.insert("HOME".into(), "/home/u".into());
    host.time = Timestamp {
        unix_seconds: 5,
        nanoseconds: 6,
        utc_offset_minutes: 60,
    };
    let mut context = Context::new(Box::new(host));

    assert_eq!(context.read_file("a.txt").unwrap(), b"hello");
    assert!(context.host().file_exists("a.txt"));
    assert!(!context.host().file_exists("/etc/passwd"));
    let error = context.read_file("/etc/passwd").unwrap_err();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(context.host().current_time().unix_seconds, 5);
    assert_eq!(
        context.host().environment_variable("HOME").as_deref(),
        Some("/home/u")
    );
    assert_eq!(context.host().environment_variable("PATH"), None);

    context.host().write_file("b.txt", b"x").unwrap();
    assert_eq!(context.read_file("b.txt").unwrap(), b"x");
}

#[test]
fn a_host_without_services_reports_each_one_as_not_available() {
    struct Bare;
    impl Host for Bare {}
    let mut host = Bare;
    assert_eq!(
        host.read_file("a").unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(
        host.write_file("a", b"").unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert!(!host.file_exists("a"));
    assert_eq!(host.fetch_url("http://x", &[]).unwrap_err().exit_code(), 61);
    assert_eq!(host.current_time(), Timestamp::default());
    assert_eq!(host.random_bytes(3), [0, 0, 0]);
    assert_eq!(host.environment_variable("A"), None);
    let unsupported = io::ErrorKind::Unsupported;
    assert_eq!(host.list_directory("a").unwrap_err().kind(), unsupported);
    assert_eq!(
        host.create_directory("a", true).unwrap_err().kind(),
        unsupported
    );
    assert_eq!(host.remove_file("a").unwrap_err().kind(), unsupported);
    assert_eq!(
        host.remove_directory("a", true).unwrap_err().kind(),
        unsupported
    );
    assert_eq!(host.rename("a", "b").unwrap_err().kind(), unsupported);
    assert_eq!(host.copy_file("a", "b").unwrap_err().kind(), unsupported);
    assert_eq!(host.path_kind("a", true).unwrap_err().kind(), unsupported);
    assert_eq!(host.path_times("a").unwrap_err().kind(), unsupported);
    assert_eq!(host.working_directory().unwrap_err().kind(), unsupported);
    assert_eq!(
        host.set_working_directory("a").unwrap_err().kind(),
        unsupported
    );
    assert_eq!(host.environment().unwrap_err().kind(), unsupported);
    assert_eq!(
        host.set_environment_variable("A", Some("1"))
            .unwrap_err()
            .kind(),
        unsupported
    );
    assert_eq!(
        host.run_process("true", &[], b"").unwrap_err().kind(),
        unsupported
    );
    assert_eq!(
        host.create_temporary_directory(".", "t")
            .unwrap_err()
            .kind(),
        unsupported
    );
    assert_eq!(host.processor_time().unwrap_err().kind(), unsupported);
}

#[test]
fn pure_host_answers_from_its_file_map() {
    let mut host = PureHost::default();
    for path in ["d/a.txt", "d/e/b.txt", "d.txt", "top.txt"] {
        host.files.insert(path.into(), path.as_bytes().to_vec());
    }
    assert_eq!(host.list_directory("d").unwrap(), ["a.txt", "e"]);
    assert_eq!(host.list_directory("d/").unwrap(), ["a.txt", "e"]);
    assert_eq!(host.list_directory(".").unwrap(), ["d", "d.txt", "top.txt"]);
    assert_eq!(
        host.list_directory("x").unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(host.path_kind("d", true).unwrap(), PathKind::Directory);
    assert_eq!(host.path_kind("d/e", false).unwrap(), PathKind::Directory);
    assert_eq!(host.path_kind("d.txt", true).unwrap(), PathKind::File);
    assert_eq!(host.path_kind("d/a", true).unwrap(), PathKind::Missing);
    assert_eq!(host.path_kind("e", true).unwrap(), PathKind::Missing);

    host.copy_file("top.txt", "copy.txt").unwrap();
    assert_eq!(host.files["copy.txt"], b"top.txt");
    host.rename("copy.txt", "moved.txt").unwrap();
    assert!(!host.files.contains_key("copy.txt"));
    assert_eq!(host.files["moved.txt"], b"top.txt");
    host.remove_file("moved.txt").unwrap();
    assert_eq!(
        host.path_kind("moved.txt", true).unwrap(),
        PathKind::Missing
    );
    for result in [
        host.remove_file("moved.txt"),
        host.rename("moved.txt", "x"),
        host.copy_file("moved.txt", "x"),
    ] {
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
    }
    assert_eq!(
        host.create_directory("n", false).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );

    host.set_environment_variable("B", Some("2")).unwrap();
    host.set_environment_variable("A", Some("1")).unwrap();
    assert_eq!(
        host.environment().unwrap(),
        [("A".into(), "1".into()), ("B".into(), "2".into())]
    );
    host.set_environment_variable("A", None).unwrap();
    assert_eq!(host.environment_variable("A"), None);
    assert_eq!(host.environment().unwrap().len(), 1);
}

#[test]
fn media_bag_keeps_items_in_path_order() {
    let mut bag = MediaBag::default();
    assert!(bag.is_empty());
    let item = |byte: u8| MediaItem {
        mime_type: "image/png".into(),
        contents: vec![byte],
    };
    assert_eq!(bag.insert("b.png", item(2)), None);
    assert_eq!(bag.insert("a.png", item(1)), None);
    assert_eq!(bag.insert("a.png", item(3)), Some(item(1)));
    assert_eq!(bag.len(), 2);
    let paths: Vec<&str> = bag.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(paths, ["a.png", "b.png"]);
    assert_eq!(bag.get("a.png"), Some(&item(3)));
    assert_eq!(bag.remove("a.png"), Some(item(3)));
    assert_eq!(bag.get("a.png"), None);
}

#[test]
fn restricted_limits_are_lower_than_the_defaults() {
    let normal = Limits::default();
    let strict = Limits::restricted();
    assert!(strict.max_nesting_depth < normal.max_nesting_depth);
    assert!(strict.max_archive_size < normal.max_archive_size);
    assert!(strict.max_archive_entries < normal.max_archive_entries);
    assert!(strict.max_resource_size < normal.max_resource_size);
    assert!(strict.max_table_cells < normal.max_table_cells);
    assert!(strict.max_input_size < normal.max_input_size);
    // The macro budget stays the same, so the server output in compat mode
    // does not change.
    assert_eq!(strict.max_macro_expansions, normal.max_macro_expansions);
    assert!(strict.max_filter_steps < normal.max_filter_steps);
}

#[test]
fn native_host_reads_and_writes_real_files() {
    let dir = std::env::temp_dir().join(format!("weavon-core-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("f.txt");
    let path = path.to_str().unwrap();
    let mut context = Context::native();
    assert!(!context.host().file_exists(path));
    context.host().write_file(path, b"data").unwrap();
    assert!(context.host().file_exists(path));
    assert_eq!(context.read_file(path).unwrap(), b"data");
    assert!(context.host().current_time().unix_seconds > 1_700_000_000);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_limited_read_stops_after_the_limit() {
    let dir = scratch("limited");
    let path = format!("{dir}/f.txt");
    std::fs::write(&path, b"data").unwrap();
    let mut native = NativeHost;
    assert_eq!(native.read_file_limited(&path, 4).unwrap(), b"data");
    let error = native.read_file_limited(&path, 3).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    // An endless stream ends after the limit.
    #[cfg(unix)]
    assert_eq!(
        native
            .read_file_limited("/dev/zero", 10)
            .unwrap_err()
            .kind(),
        io::ErrorKind::FileTooLarge
    );
    let mut pure = PureHost::default();
    pure.files.insert("a".into(), b"data".to_vec());
    assert_eq!(pure.read_file_limited("a", 4).unwrap(), b"data");
    assert!(pure.read_file_limited("a", 3).is_err());
    let mut context = Context::new(Box::new(pure));
    let error = context.read_file_limited("a", 3).unwrap_err();
    assert_eq!(error.to_string(), "a: the file is larger than 3 bytes");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("weavon-core-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_str().unwrap().to_owned()
}

#[test]
fn native_host_manages_files_and_directories() {
    let dir = scratch("files");
    let mut host = NativeHost;
    let path = |name: &str| format!("{dir}/{name}");

    assert_eq!(
        host.create_directory(&path("a/b"), false)
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    host.create_directory(&path("a/b"), true).unwrap();
    host.create_directory(&path("a/b"), true).unwrap();
    assert_eq!(
        host.create_directory(&path("a/b"), false)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    host.write_file(&path("a/f.txt"), b"text").unwrap();
    // The system lists each entry; on exFAT, macOS adds `._` entries.
    let mut names = host.list_directory(&path("a")).unwrap();
    names.retain(|name| !name.starts_with("._"));
    names.sort();
    assert_eq!(names, ["b", "f.txt"]);
    assert_eq!(
        host.list_directory(&path("none")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );

    assert_eq!(
        host.path_kind(&path("a"), true).unwrap(),
        PathKind::Directory
    );
    assert_eq!(
        host.path_kind(&path("a/f.txt"), false).unwrap(),
        PathKind::File
    );
    assert_eq!(
        host.path_kind(&path("none"), true).unwrap(),
        PathKind::Missing
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(path("a/f.txt"), path("link")).unwrap();
        std::os::unix::fs::symlink(path("none"), path("dangling")).unwrap();
        assert_eq!(
            host.path_kind(&path("link"), false).unwrap(),
            PathKind::SymbolicLink
        );
        assert_eq!(host.path_kind(&path("link"), true).unwrap(), PathKind::File);
        assert_eq!(
            host.path_kind(&path("dangling"), false).unwrap(),
            PathKind::SymbolicLink
        );
        assert_eq!(
            host.path_kind(&path("dangling"), true).unwrap(),
            PathKind::Missing
        );
    }

    let times = host.path_times(&path("a/f.txt")).unwrap();
    assert!(times.modified.unix_seconds > 1_700_000_000);
    assert!(times.accessed.unix_seconds > 1_700_000_000);
    assert_eq!(
        host.path_times(&path("none")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );

    host.copy_file(&path("a/f.txt"), &path("copy.txt")).unwrap();
    assert_eq!(host.read_file(&path("copy.txt")).unwrap(), b"text");
    host.rename(&path("copy.txt"), &path("moved.txt")).unwrap();
    assert_eq!(
        host.path_kind(&path("copy.txt"), true).unwrap(),
        PathKind::Missing
    );
    assert_eq!(host.read_file(&path("moved.txt")).unwrap(), b"text");
    host.remove_file(&path("moved.txt")).unwrap();
    assert_eq!(
        host.remove_file(&path("moved.txt")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        host.rename(&path("moved.txt"), &path("x"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        host.copy_file(&path("moved.txt"), &path("x"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );

    assert!(host.remove_directory(&path("a"), false).is_err());
    host.remove_directory(&path("a/b"), false).unwrap();
    host.remove_directory(&path("a"), true).unwrap();
    assert_eq!(host.path_kind(&path("a"), true).unwrap(), PathKind::Missing);

    let first = host.create_temporary_directory(&dir, "tpl").unwrap();
    let second = host.create_temporary_directory(&dir, "tpl").unwrap();
    assert_ne!(first, second);
    for made in [&first, &second] {
        let made_path = Path::new(made);
        assert_eq!(made_path.parent(), Some(Path::new(&dir)));
        let suffix = made_path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("tpl-"))
            .unwrap();
        assert_eq!(suffix.len(), 16);
        assert!(suffix.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(host.path_kind(made, true).unwrap(), PathKind::Directory);
    }
    assert_eq!(
        host.create_temporary_directory(&path("none"), "tpl")
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn native_host_changes_the_working_directory() {
    let dir = scratch("cwd");
    let mut host = NativeHost;
    let before = host.working_directory().unwrap();
    host.set_working_directory(&dir).unwrap();
    let inside = host.working_directory().unwrap();
    host.set_working_directory(&before).unwrap();
    let canonical = std::fs::canonicalize(&dir).unwrap();
    assert_eq!(std::fs::canonicalize(&inside).unwrap(), canonical);
    assert_eq!(host.working_directory().unwrap(), before);
    assert_eq!(
        host.set_working_directory(&format!("{dir}/none"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn native_host_runs_a_process_with_input_and_the_changed_environment() {
    let mut host = NativeHost;
    let shell = |host: &mut NativeHost, script: &str, input: &[u8]| {
        host.run_process("sh", &["-c".into(), script.into()], input)
            .unwrap()
    };
    let output = shell(&mut host, "cat; printf err >&2; exit 3", b"abc");
    assert_eq!(
        output,
        ProcessOutput {
            exit_code: 3,
            stdout: b"abc".to_vec(),
            stderr: b"err".to_vec(),
        }
    );
    let large = vec![b'x'; 1 << 20];
    assert_eq!(shell(&mut host, "cat", &large).stdout.len(), large.len());
    assert_eq!(shell(&mut host, "exit 0", &large).exit_code, 0);
    assert_eq!(shell(&mut host, "kill -9 $$", b"").exit_code, -9);
    assert_eq!(
        host.run_process("weavon-no-such-program", &[], b"")
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );

    let name = "WEAVON_CORE_HOST_TEST";
    let show = "printf %s \"${WEAVON_CORE_HOST_TEST-unset}\"";
    host.set_environment_variable(name, Some("v=1")).unwrap();
    assert_eq!(host.environment_variable(name).as_deref(), Some("v=1"));
    assert!(
        host.environment()
            .unwrap()
            .contains(&(name.into(), "v=1".into()))
    );
    assert_eq!(shell(&mut host, show, b"").stdout, b"v=1");
    host.set_environment_variable(name, None).unwrap();
    assert_eq!(host.environment_variable(name), None);
    assert!(host.environment().unwrap().iter().all(|(n, _)| n != name));
    assert_eq!(shell(&mut host, show, b"").stdout, b"unset");
    assert!(host.environment().unwrap().iter().any(|(n, _)| n == "PATH"));
    for (bad, value) in [("", Some("1")), ("A=B", Some("1")), ("A", Some("\0"))] {
        assert_eq!(
            host.set_environment_variable(bad, value)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[test]
fn native_host_has_no_processor_time_yet() {
    assert_eq!(
        NativeHost.processor_time().unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
}

const UNSAFE_MEDIA_PATHS: [&str; 16] = [
    "C:evil.png",
    "sub/C:evil.png",
    "a.png:$DATA",
    "CON",
    "NUL.png",
    "sub/aux.txt",
    "com9.png",
    "LPT1",
    "a\u{1}b.png",
    "a\u{7f}b.png",
    "sub\nname/a.png",
    "trailing.",
    "trailing ",
    "dir./a.png",
    "a\\b.png",
    "/abs.png",
];

#[test]
fn media_segments_that_windows_resolves_elsewhere_are_unsafe() {
    for path in UNSAFE_MEDIA_PATHS {
        let error = files::validate_relative_media_path(path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path:?}");
    }
    for segment in [
        "console.png",
        "com10",
        "lpt0.txt",
        "nul_",
        "a b.png",
        ".hidden",
    ] {
        assert!(is_safe_media_segment(segment), "{segment:?}");
    }
    assert_eq!(
        files::validate_relative_media_path("media/sub/a.png").unwrap(),
        ("a.png", vec!["media", "sub"])
    );
}

#[test]
fn media_extraction_refuses_unsafe_paths_and_writes_nothing() {
    let dir = scratch("unsafe-media");
    for path in UNSAFE_MEDIA_PATHS {
        let error = write_real_media_file(&dir, path, b"x").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path:?}");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    write_real_media_file(&format!("{dir}//"), "media/a.png", b"x").unwrap();
    assert_eq!(std::fs::read(format!("{dir}/media/a.png")).unwrap(), b"x");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn media_root_keeps_a_root_and_rejects_an_empty_folder() {
    assert_eq!(files::media_root("/").unwrap(), "/");
    assert_eq!(files::media_root("///").unwrap(), "/");
    assert_eq!(files::media_root("out//").unwrap(), "out");
    assert_eq!(files::media_root("C:/").unwrap(), "C:/");
    assert_eq!(files::media_root("C:").unwrap(), "C:");
    #[cfg(windows)]
    {
        assert_eq!(files::media_root("C:\\").unwrap(), "C:\\");
        assert_eq!(files::media_root("out\\").unwrap(), "out");
    }
    #[cfg(not(windows))]
    assert_eq!(files::media_root("out\\").unwrap(), "out\\");
    for root in ["", "/", "out"] {
        let result = write_real_media_file(root, "../a.png", b"x");
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
    let error = write_real_media_file("", "a.png", b"x").unwrap_err();
    assert_eq!(error.to_string(), "empty media extraction directory");
}

#[test]
fn default_media_write_rejects_an_empty_root_and_unsafe_paths() {
    let mut host = PureHost::default();
    let error = host.write_media_file("", "a.png", b"x").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    for path in UNSAFE_MEDIA_PATHS {
        let error = host.write_media_file("out", path, b"x").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path:?}");
    }
    assert!(host.files.is_empty());
    host.write_media_file("/", "m/a.png", b"1").unwrap();
    host.write_media_file("out/", "b.png", b"2").unwrap();
    host.write_media_file("C:/", "c.png", b"3").unwrap();
    assert_eq!(
        host.files.keys().collect::<Vec<_>>(),
        ["/m/a.png", "C:/c.png", "out/b.png"]
    );
}

#[test]
fn a_copy_to_a_path_without_a_file_name_fails_before_any_write() {
    let folder = scratch("copy-root");
    let source = format!("{folder}/a.txt");
    std::fs::write(&source, "text").unwrap();
    let mut host = NativeHost;
    for to in ["/", "..", &format!("{folder}/.."), ""] {
        let error = host.copy_file(&source, to).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{to:?}");
    }
    let leftovers = std::fs::read_dir(".")
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".copyFile"))
        .count();
    assert_eq!(leftovers, 0);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn a_failed_copy_of_a_read_only_file_removes_its_temporary_file() {
    use std::os::unix::fs::PermissionsExt;

    let folder = scratch("copy-read-only");
    let source = format!("{folder}/a.txt");
    std::fs::write(&source, "text").unwrap();
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o444)).unwrap();
    let target = format!("{folder}/target");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(format!("{target}/keep"), "").unwrap();
    let mut host = NativeHost;

    assert!(host.copy_file(&source, &target).is_err());
    let names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with("._"))
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");

    let copy = format!("{folder}/b.txt");
    host.copy_file(&source, &copy).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "text");
    let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
    if std::fs::metadata(&source).unwrap().permissions().mode() & 0o777 == 0o444 {
        assert_eq!(mode & 0o777, 0o444);
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn pure_host_is_not_in_sandbox_mode_unless_asked() {
    assert!(!PureHost::default().is_sandboxed());
    assert!(!Context::pure().host().is_sandboxed());
    assert!(PureHost::sandboxed().is_sandboxed());
    assert!(!PureHost::sandboxed().with_sandboxed(false).is_sandboxed());
    assert!(PureHost::default().with_sandboxed(true).is_sandboxed());
}

#[test]
fn pure_host_keeps_absolute_and_relative_trees_apart() {
    let mut host = PureHost::default();
    for path in ["/a/b.txt", "/c.txt", "d.txt", "e/f.txt"] {
        host.files.insert(path.into(), Vec::new());
    }
    assert_eq!(host.list_directory("/").unwrap(), ["a", "c.txt"]);
    assert_eq!(host.list_directory("//").unwrap(), ["a", "c.txt"]);
    assert_eq!(host.list_directory("/a").unwrap(), ["b.txt"]);
    assert_eq!(host.list_directory(".").unwrap(), ["d.txt", "e"]);
    assert_eq!(host.list_directory("").unwrap(), ["d.txt", "e"]);
    for path in ["/", ".", "/a", "e"] {
        assert_eq!(host.path_kind(path, true).unwrap(), PathKind::Directory);
    }

    let mut relative = PureHost::default();
    relative.files.insert("d.txt".into(), Vec::new());
    assert_eq!(relative.path_kind("/", true).unwrap(), PathKind::Missing);
    let error = relative.list_directory("/").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);

    let mut absolute = PureHost::default();
    absolute.files.insert("/a.txt".into(), Vec::new());
    assert_eq!(absolute.path_kind(".", true).unwrap(), PathKind::Missing);
    let error = absolute.list_directory(".").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn pure_host_limited_read_checks_the_size_and_the_path() {
    let mut host = PureHost::default();
    host.files.insert("a".into(), b"data".to_vec());
    assert_eq!(host.read_file_limited("a", 4).unwrap(), b"data");
    let error = host.read_file_limited("a", 3).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    let error = host.read_file_limited("b", 3).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert_eq!(error.to_string(), "b: does not exist");
}

#[test]
fn temporary_directory_template_must_be_a_plain_file_name() {
    let dir = scratch("temp-template");
    let mut host = NativeHost;
    for template in [
        "../escape",
        "a/b",
        "a\\b",
        "C:x",
        "",
        ".",
        "..",
        "a\0b",
        "a\nb",
    ] {
        let error = host.create_temporary_directory(&dir, template).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{template:?}");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let parent_entries = |dir: &str| {
        std::fs::read_dir(Path::new(dir).parent().unwrap())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("escape-"))
            .count()
    };
    assert_eq!(parent_entries(&dir), 0);

    let made = host.create_temporary_directory(&dir, "tpl").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&made).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    assert_eq!(Path::new(&made).parent(), Some(Path::new(&dir)));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_context_is_in_compat_mode_with_empty_native_state() {
    let context = Context::pure();
    assert_eq!(context.compat_mode(), crate::CompatMode::Pandoc3_13);
    assert!(context.source_map().is_empty());
    assert!(context.span_table().is_empty());
    assert!(context.diagnostics().is_empty());
    assert!(context.cancel_token().is_none());
    assert!(context.progress_sink().is_none());
    let mut context = context.with_compat(crate::CompatMode::Native);
    assert!(context.compat_mode().is_native());
    context.set_compat_mode(crate::CompatMode::Pandoc3_13);
    assert!(context.compat_mode().is_compat());
}

#[test]
fn the_context_keeps_spans_and_diagnostics() {
    let mut context = Context::pure().with_compat(crate::CompatMode::Native);
    let file = context.source_map_mut().add_file("a.md", "text\n");
    let span = crate::ByteSpan::new(file, 0, 4);
    context.span_table_mut().insert(1, span);
    assert_eq!(context.span_table().get(1), Some(span));
    context.emit_diagnostic(crate::Diagnostic::warning("w", "m").with_span(span));
    assert_eq!(context.diagnostics().len(), 1);
    let text = crate::render_human(context.diagnostics(), context.source_map(), false);
    assert!(text.contains(" --> a.md:1:1"), "{text}");
    context.clear_diagnostics();
    assert!(context.diagnostics().is_empty());
}

#[test]
fn a_cancel_token_stops_the_conversion_at_the_next_check() {
    let mut context = Context::pure();
    assert_eq!(context.check_deadline(), Ok(()));
    let token = crate::CancelToken::new();
    context.set_cancel_token(Some(token.clone()));
    assert_eq!(context.check_deadline(), Ok(()));
    token.cancel();
    assert!(context.is_cancelled());
    assert_eq!(context.check_deadline(), Err(Error::Cancelled));
    context.set_cancel_token(None);
    assert_eq!(context.check_deadline(), Ok(()));
}

#[test]
fn the_progress_sink_gets_each_event() {
    use crate::{ProgressEvent, ProgressSink, Stage};
    let mut context = Context::pure();
    context.report_progress(&ProgressEvent::new(Stage::Read));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    let sink: Arc<dyn ProgressSink> = Arc::new(move |event: &ProgressEvent| {
        record.lock().unwrap().push(event.stage);
    });
    context.set_progress_sink(Some(sink));
    context.report_progress(&ProgressEvent::new(Stage::Read));
    context.report_progress(&ProgressEvent::new(Stage::Write).with_file(0, 2));
    assert_eq!(*seen.lock().unwrap(), [Stage::Read, Stage::Write]);
}

#[test]
fn source_date_epoch_reads_the_host_only_in_native_mode() {
    let host = || {
        let mut host = PureHost::default();
        host.environment
            .insert("SOURCE_DATE_EPOCH".into(), " 1700000000\n".into());
        Box::new(host)
    };
    let mut compat = Context::new(host());
    assert_eq!(compat.source_date_epoch(), None);
    compat.set_source_date_epoch(Some(5));
    assert_eq!(compat.source_date_epoch(), Some(5));

    let mut native = Context::new(host()).with_compat(crate::CompatMode::Native);
    assert_eq!(native.source_date_epoch(), Some(1_700_000_000));
    native.set_source_date_epoch(None);
    assert_eq!(native.source_date_epoch(), None);

    let mut bad = PureHost::default();
    bad.environment
        .insert("SOURCE_DATE_EPOCH".into(), "soon".into());
    let mut native = Context::new(Box::new(bad)).with_compat(crate::CompatMode::Native);
    assert_eq!(native.source_date_epoch(), None);
}
