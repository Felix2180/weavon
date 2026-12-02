use std::collections::BTreeMap;
use std::io;

use weavon_ast::Text;

use crate::logging::LogMessage;

use super::files::{
    copy_real_file, is_plain_file_name, list_real_directory, read_real_file_limited,
    real_path_kind, write_real_media_file,
};
use super::{Host, PathKind, PathTimes, ProcessOutput, ProcessRequest, Timestamp};

fn timestamp(time: std::time::SystemTime) -> Timestamp {
    let since_epoch = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    Timestamp {
        unix_seconds: i64::try_from(since_epoch.as_secs()).unwrap_or(i64::MAX),
        nanoseconds: since_epoch.subsec_nanos(),
        utc_offset_minutes: 0,
    }
}

pub(super) fn path_text(path: &std::path::Path) -> io::Result<Text> {
    path.to_str().map(Text::from).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: the path is not UTF-8", path.display()),
        )
    })
}

/// The environment changes of [`NativeHost`]: a value, or `None` for a
/// removed variable. The process environment itself stays unchanged,
/// because a change of it is `unsafe` in Rust 2024 when other threads run.
static ENVIRONMENT_CHANGES: std::sync::Mutex<BTreeMap<Text, Option<Text>>> =
    std::sync::Mutex::new(BTreeMap::new());

fn environment_changes() -> std::sync::MutexGuard<'static, BTreeMap<Text, Option<Text>>> {
    ENVIRONMENT_CHANGES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The text of an environment name or value: each byte that is not part of
/// a valid UTF-8 sequence gives one U+FFFD, as Pandoc decodes such bytes.
pub(super) fn os_text(text: &std::ffi::OsStr) -> Text {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(text);
    #[cfg(not(unix))]
    let lossy = text.to_string_lossy();
    #[cfg(not(unix))]
    let bytes = lossy.as_bytes();
    let mut out = Text::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                out.push_str(valid);
                return out;
            }
            Err(error) => {
                let (valid, invalid) = rest.split_at(error.valid_up_to());
                out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                let count = error.error_len().unwrap_or(invalid.len());
                out.extend(std::iter::repeat_n('\u{FFFD}', count));
                rest = invalid.get(count..).unwrap_or_default();
            }
        }
    }
}

/// A host that uses the real file system, clock and environment.
///
/// Network access and the processor time are not available in this host yet.
/// Environment changes are a table of the program that
/// [`Host::environment_variable`], [`Host::environment`] and
/// [`Host::run_process`] apply; the process environment stays unchanged.
#[derive(Debug, Default)]
pub struct NativeHost;

impl Host for NativeHost {
    fn random_bytes(&mut self, count: usize) -> Vec<u8> {
        use std::hash::{BuildHasher, RandomState};

        let mut bytes = vec![0; count];
        if bytes.is_empty() {
            return bytes;
        }
        #[cfg(unix)]
        {
            use std::io::Read;
            if std::fs::File::open("/dev/urandom")
                .and_then(|mut source| source.read_exact(&mut bytes))
                .is_ok()
            {
                return bytes;
            }
        }
        // Use the standard library's randomized hash seed if the device is unavailable.
        let seed = RandomState::new();
        for (index, chunk) in bytes.chunks_mut(8).enumerate() {
            chunk.copy_from_slice(&seed.hash_one(index).to_ne_bytes()[..chunk.len()]);
        }
        bytes
    }

    fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn read_file_limited(&mut self, path: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
        read_real_file_limited(path, max_bytes)
    }

    fn file_exists(&mut self, path: &str) -> bool {
        std::path::Path::new(path).is_file()
    }

    fn write_file(&mut self, path: &str, contents: &[u8]) -> io::Result<()> {
        std::fs::write(path, contents)
    }

    fn write_media_file(
        &mut self,
        root_dir: &str,
        rel_path: &str,
        contents: &[u8],
    ) -> io::Result<()> {
        write_real_media_file(root_dir, rel_path, contents)
    }

    fn current_time(&mut self) -> Timestamp {
        timestamp(std::time::SystemTime::now())
    }

    fn environment_variable(&mut self, name: &str) -> Option<Text> {
        match environment_changes().get(name) {
            Some(changed) => changed.clone(),
            None => std::env::var(name).ok().map(Text::from),
        }
    }

    fn show_log_message(&mut self, message: &LogMessage) {
        use std::io::Write;
        // A failure to write a log message must not stop the conversion.
        let _ = io::stderr().write_all(message.render().as_bytes());
    }

    fn list_directory(&mut self, path: &str) -> io::Result<Vec<Text>> {
        list_real_directory(path)
    }

    fn create_directory(&mut self, path: &str, parents: bool) -> io::Result<()> {
        if parents {
            std::fs::create_dir_all(path)
        } else {
            std::fs::create_dir(path)
        }
    }

    fn remove_file(&mut self, path: &str) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_directory(&mut self, path: &str, recursive: bool) -> io::Result<()> {
        if recursive {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_dir(path)
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    /// Copies through a new file in the folder of `to`, then renames it, as
    /// the `copyFile` of the Haskell `directory` library does: a copy of a
    /// file onto itself (also through another form of the path or a link)
    /// keeps its bytes, and a failed copy leaves `to` as it was.
    fn copy_file(&mut self, from: &str, to: &str) -> io::Result<()> {
        copy_real_file(from, to)
    }

    fn path_kind(&mut self, path: &str, follow_links: bool) -> io::Result<PathKind> {
        real_path_kind(path, follow_links)
    }

    fn is_regular_file(&mut self, path: &str) -> io::Result<bool> {
        match std::fs::symlink_metadata(path) {
            Ok(metadata) => Ok(metadata.file_type().is_file()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn path_times(&mut self, path: &str) -> io::Result<PathTimes> {
        let metadata = std::fs::metadata(path)?;
        Ok(PathTimes {
            modified: timestamp(metadata.modified()?),
            accessed: timestamp(metadata.accessed()?),
        })
    }

    fn working_directory(&mut self) -> io::Result<Text> {
        path_text(&std::env::current_dir()?)
    }

    fn canonical_path(&mut self, path: &str) -> io::Result<Text> {
        path_text(&std::fs::canonicalize(path)?)
    }

    fn set_working_directory(&mut self, path: &str) -> io::Result<()> {
        std::env::set_current_dir(path)
    }

    fn environment(&mut self) -> io::Result<Vec<(Text, Text)>> {
        let changes = environment_changes();
        // `vars` panics for a variable that is not UTF-8; `vars_os` does not.
        let mut variables: Vec<(Text, Text)> = std::env::vars_os()
            .map(|(name, value)| (os_text(&name), os_text(&value)))
            .filter(|(name, _)| !changes.contains_key(name))
            .collect();
        variables.extend(
            changes
                .iter()
                .filter_map(|(name, value)| Some((name.clone(), value.clone()?))),
        );
        Ok(variables)
    }

    fn set_environment_variable(&mut self, name: &str, value: Option<&str>) -> io::Result<()> {
        check_environment_change(name, value)?;
        environment_changes().insert(Text::from(name), value.map(Text::from));
        Ok(())
    }

    fn run_process(
        &mut self,
        program: &str,
        arguments: &[Text],
        input: &[u8],
    ) -> io::Result<ProcessOutput> {
        self.run_process_with(&ProcessRequest {
            program,
            arguments,
            input,
            working_directory: None,
            environment: &[],
            max_stdout_bytes: None,
            max_stderr_bytes: None,
        })
    }

    fn run_process_with(&mut self, request: &ProcessRequest<'_>) -> io::Result<ProcessOutput> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut command = Command::new(request.program);
        command
            .args(request.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(directory) = request.working_directory {
            command.current_dir(directory);
        }
        for (name, value) in environment_changes().iter().chain(
            request
                .environment
                .iter()
                .map(|(name, value)| (name, value)),
        ) {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        let mut child = command.spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let mut stdout_bytes = Vec::new();
        let mut stderr_bytes = Vec::new();
        let status = std::thread::scope(|scope| {
            if let Some(mut stdin) = stdin {
                scope.spawn(move || {
                    // The process can end before it reads all of its input.
                    let _ = stdin.write_all(request.input);
                });
            }
            let (stdout_ready, done) = std::sync::mpsc::channel();
            let stderr_ready = stdout_ready.clone();
            let stdout_bytes = &mut stdout_bytes;
            let stderr_bytes = &mut stderr_bytes;
            scope.spawn(move || {
                read_process_pipe(
                    stdout,
                    request.max_stdout_bytes,
                    "Standard output",
                    stdout_bytes,
                    stdout_ready,
                );
            });
            scope.spawn(move || {
                read_process_pipe(
                    stderr,
                    request.max_stderr_bytes,
                    "Standard error",
                    stderr_bytes,
                    stderr_ready,
                );
            });

            // Stop the child before the scope waits for the other threads.
            for _ in 0..2 {
                let result = done
                    .recv()
                    .map_err(io::Error::other)
                    .and_then(|result| result);
                if let Err(error) = result {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
            child.wait()
        })?;
        Ok(ProcessOutput {
            exit_code: exit_code(status),
            stdout: stdout_bytes,
            stderr: stderr_bytes,
        })
    }

    fn create_temporary_directory(&mut self, parent: &str, template: &str) -> io::Result<Text> {
        use std::hash::{BuildHasher, RandomState};
        if !is_plain_file_name(template) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{template}: the template is not a plain file name"),
            ));
        }
        #[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets a mode"))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        let seed = RandomState::new();
        let mut last_error = None;
        for attempt in 0..100_u32 {
            let suffix = seed.hash_one(attempt);
            let path = std::path::Path::new(parent).join(format!("{template}-{suffix:016x}"));
            match builder.create(&path) {
                Ok(()) => return path_text(&path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    last_error = Some(error);
                }
                Err(error) => return Err(error),
            }
        }
        Err(last_error.unwrap_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists)))
    }
}

/// Refuses an empty variable name, a name with `=` or NUL, and a value
/// with NUL.
pub(super) fn check_environment_change(name: &str, value: Option<&str>) -> io::Result<()> {
    if name.is_empty() || name.contains(['=', '\0']) || value.is_some_and(|v| v.contains('\0')) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name}: not a valid environment variable"),
        ));
    }
    Ok(())
}

fn read_process_pipe(
    pipe: Option<impl io::Read>,
    limit: Option<u64>,
    name: &str,
    bytes: &mut Vec<u8>,
    ready: std::sync::mpsc::Sender<io::Result<()>>,
) {
    let read = || -> io::Result<()> {
        use std::io::Read;

        let Some(mut pipe) = pipe else {
            return Ok(());
        };
        if let Some(limit) = limit {
            pipe.take(limit.saturating_add(1)).read_to_end(bytes)?;
            if bytes.len() as u64 > limit {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    format!("{name} exceeds {limit} bytes."),
                ));
            }
        } else {
            pipe.read_to_end(bytes)?;
        }
        Ok(())
    };
    let _ = ready.send(read());
}

#[cfg(unix)]
pub(super) fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| -signal))
        .unwrap_or(-1)
}

#[cfg(not(unix))]
pub(super) fn exit_code(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(-1)
}
