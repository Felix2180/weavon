use std::collections::BTreeMap;
use std::io;

use weavon_ast::Text;

use crate::compat::CompatMode;
use crate::error::Result;
use crate::logging::LogMessage;

use super::files::{
    copy_real_file, is_plain_file_name, list_real_directory, read_real_file_limited,
    real_path_kind, write_real_media_file,
};
use super::net::{curl_fetch_once, follow_redirects, http_error, http_scheme};
use super::{
    FetchRequest, FetchResponse, Host, PathKind, PathTimes, ProcessOutput, ProcessRequest,
    Timestamp,
};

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

/// Whether a [`ConfiguredNativeHost`] can use the network.
///
/// ```
/// use weavon_core::{CompatMode, NetworkPolicy};
///
/// assert_eq!(NetworkPolicy::default(), NetworkPolicy::Disabled);
/// assert_eq!(NetworkPolicy::for_mode(CompatMode::Native, false), NetworkPolicy::Enabled);
/// assert_eq!(NetworkPolicy::for_mode(CompatMode::Native, true), NetworkPolicy::Disabled);
/// assert_eq!(NetworkPolicy::for_mode(CompatMode::Pandoc3_13, false), NetworkPolicy::Disabled);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetworkPolicy {
    /// Each fetch fails with [`crate::Error::Http`]. This is the default.
    #[default]
    Disabled,
    /// A fetch sends an HTTP or HTTPS request through `curl`.
    Enabled,
}

impl NetworkPolicy {
    /// Returns the policy of a conversion: enabled in native mode, unless
    /// the conversion is offline; disabled in compat mode.
    pub fn for_mode(mode: CompatMode, offline: bool) -> Self {
        match mode {
            CompatMode::Native if !offline => NetworkPolicy::Enabled,
            _ => NetworkPolicy::Disabled,
        }
    }
}

/// Fetches `request` through `curl` when `network` permits it, and follows
/// each redirect in Rust.
fn native_fetch(network: NetworkPolicy, request: &FetchRequest<'_>) -> Result<FetchResponse> {
    if network == NetworkPolicy::Disabled {
        return Err(http_error(request.url, "network access is not available"));
    }
    follow_redirects(
        request,
        |hop| curl_fetch_once(&mut NativeHost, hop),
        |url| match http_scheme(url) {
            Some(_) => Ok(()),
            None => Err(http_error(url, "only http and https URLs can be fetched")),
        },
    )
}

/// Returns the processor time of the process, from the clock
/// `CLOCK_PROCESS_CPUTIME_ID`: the user time and the system time of all its
/// threads.
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd",
))]
pub(super) fn processor_time() -> io::Result<std::time::Duration> {
    use nix::time::{ClockId, clock_gettime};
    clock_gettime(ClockId::CLOCK_PROCESS_CPUTIME_ID)
        .map(std::time::Duration::from)
        .map_err(io::Error::from)
}

/// Gives an error of the kind [`io::ErrorKind::Unsupported`]: this system
/// has no processor clock that safe Rust can read.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd",
)))]
pub(super) fn processor_time() -> io::Result<std::time::Duration> {
    Err(super::files::not_available("the processor time"))
}

/// A host that uses the real file system, clock and environment.
///
/// The host has no network: each fetch fails. [`ConfiguredNativeHost`] is
/// the same host with a [`NetworkPolicy`] of its own. The processor time comes from the clock
/// `CLOCK_PROCESS_CPUTIME_ID` on Linux, macOS and the BSD systems; other
/// systems give [`io::ErrorKind::Unsupported`].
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

    fn supports_single_hop_fetch(&self) -> bool {
        true
    }

    fn fetch(&mut self, request: &FetchRequest<'_>) -> Result<FetchResponse> {
        native_fetch(NetworkPolicy::Disabled, request)
    }

    fn fetch_url(
        &mut self,
        url: &str,
        headers: &[(Text, Text)],
    ) -> Result<(Vec<u8>, Option<Text>)> {
        let response = self.fetch(&FetchRequest::new(url, headers))?;
        success_body(url, response)
    }

    fn current_time(&mut self) -> Timestamp {
        timestamp(std::time::SystemTime::now())
    }

    fn processor_time(&mut self) -> io::Result<std::time::Duration> {
        processor_time()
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
        self.run_process_until(request, None, None)
    }

    fn run_process_until(
        &mut self,
        request: &ProcessRequest<'_>,
        deadline: Option<std::time::Instant>,
        cancel: Option<&crate::CancelToken>,
    ) -> io::Result<ProcessOutput> {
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
        let check_abort = || -> io::Result<()> {
            if cancel.is_some_and(crate::CancelToken::is_cancelled) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "The conversion was cancelled.",
                ));
            }
            if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The child process exceeded the deadline.",
                ));
            }
            Ok(())
        };
        check_abort()?;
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
            let mut finished_pipes = 0usize;
            while finished_pipes < 2 {
                let wait_step = if deadline.is_some() || cancel.is_some() {
                    Some(std::time::Duration::from_millis(25))
                } else {
                    None
                };
                let recv = match wait_step {
                    Some(step) => match done.recv_timeout(step) {
                        Ok(res) => Some(res),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if let Err(err) = check_abort() {
                                let _ = child.kill();
                                let _ = child.wait();
                                return Err(err);
                            }
                            None
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            return Err(io::Error::other("process pipe channel disconnected"));
                        }
                    },
                    None => Some(done.recv().map_err(io::Error::other)?),
                };
                if let Some(result) = recv {
                    if let Err(error) = result {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(error);
                    }
                    finished_pipes += 1;
                }
            }
            if deadline.is_none() && cancel.is_none() {
                child.wait()
            } else {
                loop {
                    if let Some(status) = child.try_wait()? {
                        break Ok(status);
                    }
                    if let Err(err) = check_abort() {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(err);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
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

/// Returns the body and the content type of a successful response, or an
/// HTTP error with the status.
pub(super) fn success_body(url: &str, response: FetchResponse) -> Result<(Vec<u8>, Option<Text>)> {
    if response.is_success() {
        Ok((response.body, response.content_type))
    } else {
        Err(http_error(url, format!("HTTP status {}", response.status)))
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

/// A [`NativeHost`] with a [`NetworkPolicy`] of its own.
///
/// Each conversion gets its own host, so two conversions in one process
/// can have different policies. With [`NetworkPolicy::Enabled`], a fetch
/// starts `curl` without a shell, and the host follows each redirect
/// itself. Each other access is the access of [`NativeHost`].
///
/// ```
/// use weavon_core::{ConfiguredNativeHost, FetchRequest, Host, NetworkPolicy};
///
/// let mut host = ConfiguredNativeHost::new(NetworkPolicy::Disabled);
/// assert_eq!(host.network(), NetworkPolicy::Disabled);
/// assert!(host.fetch(&FetchRequest::new("https://example.org/", &[])).is_err());
/// ```
#[derive(Debug, Default, Clone, Copy)]
pub struct ConfiguredNativeHost {
    network: NetworkPolicy,
}

impl ConfiguredNativeHost {
    /// Makes a host with the network policy `network`.
    pub fn new(network: NetworkPolicy) -> Self {
        ConfiguredNativeHost { network }
    }

    /// Returns the network policy of the host.
    pub fn network(&self) -> NetworkPolicy {
        self.network
    }
}

/// Implements each listed method of [`Host`] with the method of
/// [`NativeHost`].
macro_rules! native_methods {
    ($(fn $name:ident(&mut self $(, $arg:ident: $ty:ty)*) -> $ret:ty;)*) => {
        $(fn $name(&mut self $(, $arg: $ty)*) -> $ret {
            NativeHost.$name($($arg),*)
        })*
    };
}

impl Host for ConfiguredNativeHost {
    fn supports_single_hop_fetch(&self) -> bool {
        true
    }

    fn fetch(&mut self, request: &FetchRequest<'_>) -> Result<FetchResponse> {
        native_fetch(self.network, request)
    }

    fn fetch_url(
        &mut self,
        url: &str,
        headers: &[(Text, Text)],
    ) -> Result<(Vec<u8>, Option<Text>)> {
        let response = self.fetch(&FetchRequest::new(url, headers))?;
        success_body(url, response)
    }

    fn show_log_message(&mut self, message: &LogMessage) {
        NativeHost.show_log_message(message);
    }

    native_methods! {
        fn random_bytes(&mut self, count: usize) -> Vec<u8>;
        fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>>;
        fn read_file_limited(&mut self, path: &str, max_bytes: usize) -> io::Result<Vec<u8>>;
        fn file_exists(&mut self, path: &str) -> bool;
        fn write_file(&mut self, path: &str, contents: &[u8]) -> io::Result<()>;
        fn write_media_file(&mut self, root_dir: &str, rel_path: &str, contents: &[u8]) -> io::Result<()>;
        fn current_time(&mut self) -> Timestamp;
        fn processor_time(&mut self) -> io::Result<std::time::Duration>;
        fn environment_variable(&mut self, name: &str) -> Option<Text>;
        fn list_directory(&mut self, path: &str) -> io::Result<Vec<Text>>;
        fn create_directory(&mut self, path: &str, parents: bool) -> io::Result<()>;
        fn remove_file(&mut self, path: &str) -> io::Result<()>;
        fn remove_directory(&mut self, path: &str, recursive: bool) -> io::Result<()>;
        fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;
        fn copy_file(&mut self, from: &str, to: &str) -> io::Result<()>;
        fn path_kind(&mut self, path: &str, follow_links: bool) -> io::Result<PathKind>;
        fn is_regular_file(&mut self, path: &str) -> io::Result<bool>;
        fn path_times(&mut self, path: &str) -> io::Result<PathTimes>;
        fn working_directory(&mut self) -> io::Result<Text>;
        fn canonical_path(&mut self, path: &str) -> io::Result<Text>;
        fn set_working_directory(&mut self, path: &str) -> io::Result<()>;
        fn environment(&mut self) -> io::Result<Vec<(Text, Text)>>;
        fn set_environment_variable(&mut self, name: &str, value: Option<&str>) -> io::Result<()>;
        fn run_process(&mut self, program: &str, arguments: &[Text], input: &[u8]) -> io::Result<ProcessOutput>;
        fn run_process_with(&mut self, request: &ProcessRequest<'_>) -> io::Result<ProcessOutput>;
        fn create_temporary_directory(&mut self, parent: &str, template: &str) -> io::Result<Text>;
    }
}
