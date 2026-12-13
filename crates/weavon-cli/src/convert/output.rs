//! The writer of a conversion, the log and the output files.

use super::*;

/// Pandoc writes the log after the conversion (so it reads its inputs first)
/// and before the output; a failure for warnings writes no output. In
/// native mode, a structured warning or error, for example
/// `W_PDF_GLYPH_MISSING`, also fails `--fail-if-warnings`.
pub(super) fn finalize_log_and_warnings(settings: &Settings, context: &Context) -> Result<()> {
    if let Some(path) = &settings.log_file {
        write_log(path, context.log()).map_err(|error| error.uncaught_io(settings.native.mode))?;
    }
    let logged_warning = context
        .log()
        .iter()
        .any(|message| message.level() <= Verbosity::Warning);
    let structured_warning = settings.native.mode.is_native()
        && context.diagnostics().iter().any(|diagnostic| {
            matches!(
                diagnostic.severity,
                weavon::Severity::Warning | weavon::Severity::Error
            )
        });
    if settings.fail_if_warnings && (logged_warning || structured_warning) {
        return Err(Error::FailOnWarning);
    }
    Ok(())
}

/// Creates missing parent directories of `path` matching Haskell's
/// `createDirectoryIfMissing True` on the normalized parent path (I-CLI-29).
pub(super) fn create_parent_dirs(path: &str) -> Result<()> {
    let Some(parent) = Path::new(path).parent() else {
        return Ok(());
    };
    let raw = parent.to_string_lossy();
    if raw.is_empty() {
        return Ok(());
    }
    let normalized = crate::defaults::collapse_separators(&raw);
    if normalized.is_empty() || normalized == "." || normalized == "/" {
        return Ok(());
    }
    create_dir_if_missing(&normalized)
}

fn create_dir_if_missing(dir: &str) -> Result<()> {
    if Path::new(dir).is_dir() {
        return Ok(());
    }
    match std::fs::create_dir(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = Path::new(dir).parent() {
                let parent_str = parent.to_string_lossy();
                if !parent_str.is_empty() && parent_str != dir {
                    create_dir_if_missing(&parent_str)?;
                    return std::fs::create_dir(dir).or_else(|retry_error| {
                        if Path::new(dir).is_dir() {
                            Ok(())
                        } else {
                            Err(io_error(dir, "createDirectory", &retry_error))
                        }
                    });
                }
            }
            Err(io_error(dir, "createDirectory", &error))
        }
        Err(_) if Path::new(dir).is_dir() => Ok(()),
        Err(error) => Err(io_error(dir, "createDirectory", &error)),
    }
}

/// Writes the output to a file or to standard output.
pub(super) fn write_output(output: Option<&str>, bytes: &[u8]) -> Result<()> {
    match output {
        // The output file is written also in sandbox mode, so it bypasses the host.
        Some(path) => {
            crate::memory::end_watch_before_output();
            crate::memory::child::record_output(Path::new(path));
            create_parent_dirs(path)?;
            std::fs::write(path, bytes).map_err(|error| write_error(path, "withFile", &error))
        }
        None => crate::write_stdout(bytes),
    }
}

/// Returns `true` when `path` has the extension `.zip` (any case).
pub(super) fn is_zip_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

/// Writes the files of the `chunkedhtml` archive `zip` into the new folder
/// `dir`, as Pandoc does. An existing `dir` is an error, so no file is
/// replaced. An entry with an absolute path or a `..` part is an error.
#[cold]
#[inline(never)]
pub(super) fn write_chunked_html_dir(dir: &str, zip: &[u8]) -> Result<()> {
    use weavon_archive::zip::{Archive, ArchiveLimits};
    crate::memory::end_watch_before_output();
    crate::memory::child::record_output(Path::new(dir));
    create_parent_dirs(dir)?;
    std::fs::create_dir(dir).map_err(|error| io_error(dir, "createDirectory", &error))?;
    let archive_error = |error: weavon_archive::zip::ArchiveError| {
        Error::Io(weavon_data::concat3(dir, ": ", &error.to_string()).into())
    };
    let mut archive = Archive::open(zip, ArchiveLimits::default()).map_err(archive_error)?;
    let names: Vec<String> = archive
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    for name in names {
        if name.ends_with('/') {
            continue;
        }
        let safe = !name.is_empty()
            && !name.starts_with('/')
            && !name.contains(['\\', ':'])
            && name.split('/').all(|part| !matches!(part, "" | "." | ".."));
        if !safe {
            return Err(Error::Io(
                weavon_data::concat3(dir, ": unsafe path in the chunkedhtml archive: ", &name)
                    .into(),
            ));
        }
        let path = Path::new(dir).join(&name);
        let shown = path.to_string_lossy().into_owned();
        crate::memory::child::record_output(&path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| io_error(&parent.to_string_lossy(), "createDirectory", &error))?;
        }
        let contents = archive
            .read(&name)
            .map_err(archive_error)?
            .unwrap_or_default();
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut file| file.write_all(&contents))
            .map_err(|error| write_error(&shown, "withFile", &error))?;
    }
    Ok(())
}

/// Streams Pandoc JSON directly into a 64 KiB buffered writer without
/// materializing the full JSON string while the `Pandoc` AST is still live.
pub(super) fn stream_json_output(
    doc: &Pandoc,
    output: Option<&str>,
    standalone: bool,
    eol: Eol,
) -> Result<()> {
    const STREAM_BUF_BYTES: usize = 64 << 10;
    let trailer: &[u8] = if standalone {
        b""
    } else if eol.is_crlf() {
        b"\r\n"
    } else {
        b"\n"
    };
    crate::memory::end_watch_before_output();
    match output {
        Some(path) => {
            crate::memory::child::record_output(Path::new(path));
            create_parent_dirs(path)?;
            let file = std::fs::File::create(path)
                .map_err(|error| write_error(path, "withFile", &error))?;
            let mut writer = BufWriter::with_capacity(STREAM_BUF_BYTES, file);
            weavon::ast::json::to_json_writer(doc, &mut writer)
                .and_then(|()| writer.write_all(trailer))
                .and_then(|()| writer.flush())
                .map_err(|error| write_error(path, "withFile", &error))
        }
        None => {
            let stdout = std::io::stdout();
            let mut writer = BufWriter::with_capacity(STREAM_BUF_BYTES, stdout.lock());
            match weavon::ast::json::to_json_writer(doc, &mut writer)
                .and_then(|()| writer.write_all(trailer))
                .and_then(|()| writer.flush())
            {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
                Err(error) => Err(Error::Io(format!("<stdout>: {error}").into())),
            }
        }
    }
}

/// The writer of a conversion: a built-in writer, or a custom writer
/// script with its kind and the extension names that it sees.
pub(super) enum OutputWriter {
    Builtin(weavon::Writer),
    Script(crate::lua::CustomScript, ScriptKind, Vec<weavon::ast::Text>),
}

impl OutputWriter {
    /// `true` when the writer uses the template text. A custom writer gets
    /// the template in its options.
    pub(super) fn renders_template(&self) -> bool {
        match self {
            OutputWriter::Builtin(writer) => writer.renders_template(),
            OutputWriter::Script(..) => true,
        }
    }

    pub(super) fn lays_out_what_it_drops(&self) -> bool {
        matches!(self, OutputWriter::Builtin(_))
    }

    pub(super) fn write(
        &mut self,
        doc: &Pandoc,
        options: &WriterOptions,
        context: &mut Context,
    ) -> Result<Output> {
        match self {
            OutputWriter::Builtin(writer) => writer.write(doc, options, context),
            OutputWriter::Script(script, kind, names) => {
                script.write(*kind, doc, options, names, context)
            }
        }
    }
}
