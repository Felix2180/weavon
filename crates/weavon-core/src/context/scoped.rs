//! A real-system host whose working directory and environment changes
//! belong to the host value, not to the process.

use std::io::{self, Read, Write};
use std::path::{Component, Path};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use weavon_ast::Text;

use crate::logging::LogMessage;

use super::native::{check_environment_change, exit_code, os_text, path_text};
use super::{Host, NativeHost, PathKind, PathTimes, ProcessOutput, ProcessRequest, Timestamp};

/// A host with the real file system, clock and environment, for parallel
/// conversions in one process.
///
/// [`NativeHost`] keeps its environment changes in a table of the process,
/// and [`Host::set_working_directory`] changes the working directory of
/// the process. This host keeps both in the host value instead: it
/// resolves each relative path against its own working directory, and its
/// environment changes come before the process environment. So two
/// conversions on two threads do not change each other.
///
/// An optional deadline stops each child process that runs longer.
///
/// ```
/// use weavon_core::{Host, ScopedNativeHost};
///
/// let mut host = ScopedNativeHost::new();
/// host.set_environment_variable("WEAVON_EXAMPLE", Some("1")).unwrap();
/// assert_eq!(host.environment_variable("WEAVON_EXAMPLE").as_deref(), Some("1"));
/// assert!(std::env::var_os("WEAVON_EXAMPLE").is_none());
/// ```
#[derive(Debug, Clone, Default)]
pub struct ScopedNativeHost {
    /// The absolute working directory, or `None` for the directory of the
    /// process.
    working_dir: Option<Text>,
    /// The environment changes: a value, or `None` for a removed variable.
    env_overrides: Vec<(Text, Option<Text>)>,
    /// The time at which a child process stops.
    deadline: Option<Instant>,
}

impl ScopedNativeHost {
    /// Makes a host with the working directory and the environment of the
    /// process and no deadline.
    pub fn new() -> Self {
        ScopedNativeHost::default()
    }

    /// Returns the host with a deadline for each child process.
    #[must_use]
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.deadline = Some(deadline);
        self
    }

    /// Sets or clears the deadline for each child process. A process that
    /// runs past it stops with an error of the kind
    /// [`io::ErrorKind::TimedOut`].
    ///
    /// On Unix, with a deadline, each child process leads a new process
    /// group, and the stop kills the whole group. So a grandchild process
    /// also stops, and its pipes close. A terminal interrupt does not go to
    /// that group. Without a deadline, the child stays in the group of the
    /// terminal and gets a terminal interrupt. On Windows, the stop kills the
    /// direct child only, so a grandchild process can run after the deadline.
    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    /// Returns the deadline for each child process.
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Returns `path` against the working directory of the host.
    fn resolve(&self, path: &str) -> Text {
        match &self.working_dir {
            Some(directory) if !path.is_empty() && Path::new(path).is_relative() => {
                let joined = Path::new(directory).join(path);
                crate::shared::text_from(joined.to_str().unwrap_or(path))
            }
            _ => crate::shared::text_from(path),
        }
    }
}

impl Host for ScopedNativeHost {
    /// The host has no network, so it follows no redirect.
    fn supports_single_hop_fetch(&self) -> bool {
        true
    }

    fn random_bytes(&mut self, count: usize) -> Vec<u8> {
        NativeHost.random_bytes(count)
    }

    fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        NativeHost.read_file(&self.resolve(path))
    }

    fn read_file_limited(&mut self, path: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
        NativeHost.read_file_limited(&self.resolve(path), max_bytes)
    }

    fn file_exists(&mut self, path: &str) -> bool {
        NativeHost.file_exists(&self.resolve(path))
    }

    fn write_file(&mut self, path: &str, contents: &[u8]) -> io::Result<()> {
        NativeHost.write_file(&self.resolve(path), contents)
    }

    fn write_media_file(
        &mut self,
        root_dir: &str,
        rel_path: &str,
        contents: &[u8],
    ) -> io::Result<()> {
        NativeHost.write_media_file(&self.resolve(root_dir), rel_path, contents)
    }

    fn current_time(&mut self) -> Timestamp {
        NativeHost.current_time()
    }

    fn environment_variable(&mut self, name: &str) -> Option<Text> {
        match self.env_overrides.iter().find(|(k, _)| k == name) {
            Some((_, changed)) => changed.clone(),
            None => std::env::var_os(name).map(|value| os_text(&value)),
        }
    }

    fn show_log_message(&mut self, message: &LogMessage) {
        NativeHost.show_log_message(message);
    }

    fn list_directory(&mut self, path: &str) -> io::Result<Vec<Text>> {
        NativeHost.list_directory(&self.resolve(path))
    }

    fn create_directory(&mut self, path: &str, parents: bool) -> io::Result<()> {
        NativeHost.create_directory(&self.resolve(path), parents)
    }

    fn remove_file(&mut self, path: &str) -> io::Result<()> {
        NativeHost.remove_file(&self.resolve(path))
    }

    fn remove_directory(&mut self, path: &str, recursive: bool) -> io::Result<()> {
        NativeHost.remove_directory(&self.resolve(path), recursive)
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        NativeHost.rename(&self.resolve(from), &self.resolve(to))
    }

    fn copy_file(&mut self, from: &str, to: &str) -> io::Result<()> {
        NativeHost.copy_file(&self.resolve(from), &self.resolve(to))
    }

    fn path_kind(&mut self, path: &str, follow_links: bool) -> io::Result<PathKind> {
        NativeHost.path_kind(&self.resolve(path), follow_links)
    }

    fn is_regular_file(&mut self, path: &str) -> io::Result<bool> {
        NativeHost.is_regular_file(&self.resolve(path))
    }

    fn path_times(&mut self, path: &str) -> io::Result<PathTimes> {
        NativeHost.path_times(&self.resolve(path))
    }

    fn canonical_path(&mut self, path: &str) -> io::Result<Text> {
        NativeHost.canonical_path(&self.resolve(path))
    }

    fn working_directory(&mut self) -> io::Result<Text> {
        match &self.working_dir {
            Some(directory) => Ok(directory.clone()),
            None => NativeHost.working_directory(),
        }
    }

    /// Changes the working directory of the host. The working directory of
    /// the process stays unchanged. A Windows path with a drive and no
    /// root, such as `C:foo`, fails with [`io::ErrorKind::InvalidInput`].
    fn set_working_directory(&mut self, path: &str) -> io::Result<()> {
        let given = Path::new(path);
        if matches!(given.components().next(), Some(Component::Prefix(_))) && !given.has_root() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{path}: a path with a drive needs a root"),
            ));
        }
        // `absolute` keeps the plain form of a Windows path, without the
        // `\\?\` prefix that `canonicalize` adds.
        let absolute = std::path::absolute(self.resolve(path))?;
        if !absolute.is_dir() {
            let kind = if absolute.exists() {
                io::ErrorKind::NotADirectory
            } else {
                io::ErrorKind::NotFound
            };
            return Err(io::Error::new(kind, format!("{path}: not a directory")));
        }
        self.working_dir = Some(path_text(&absolute)?);
        Ok(())
    }

    fn environment(&mut self) -> io::Result<Vec<(Text, Text)>> {
        let mut variables: Vec<(Text, Text)> = std::env::vars_os()
            .map(|(name, value)| (os_text(&name), os_text(&value)))
            .filter(|(name, _)| !self.env_overrides.iter().any(|(k, _)| k == name))
            .collect();
        variables.extend(
            self.env_overrides
                .iter()
                .filter_map(|(name, value)| Some((name.clone(), value.clone()?))),
        );
        Ok(variables)
    }

    fn set_environment_variable(&mut self, name: &str, value: Option<&str>) -> io::Result<()> {
        check_environment_change(name, value)?;
        let val = value.map(crate::shared::text_from);
        if let Some((_, slot)) = self.env_overrides.iter_mut().find(|(k, _)| k == name) {
            *slot = val;
        } else {
            self.env_overrides
                .push((crate::shared::text_from(name), val));
        }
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
        // A program path with a separator is relative to the working
        // directory, as it is for a process that changed its directory.
        let program = if request.program.contains(['/', '\\']) {
            self.resolve(request.program)
        } else {
            crate::shared::text_from(request.program)
        };
        let mut command = Command::new(program);
        command
            .args(request.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let directory = request
            .working_directory
            .map(|directory| self.resolve(directory))
            .or_else(|| self.working_dir.clone());
        if let Some(directory) = directory {
            command.current_dir(directory);
        }
        // With a deadline, the child leads a new process group, so `stop`
        // can kill each grandchild process too.
        #[cfg(unix)]
        if self.deadline.is_some() {
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
        }
        let changes = self.env_overrides.iter().chain(request.environment.iter());
        for (name, value) in changes {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        run_command(command, request, self.deadline)
    }

    fn processor_time(&mut self) -> io::Result<Duration> {
        super::native::processor_time()
    }

    fn create_temporary_directory(&mut self, parent: &str, template: &str) -> io::Result<Text> {
        NativeHost.create_temporary_directory(&self.resolve(parent), template)
    }
}

/// Runs a prepared command until its end or the deadline.
///
/// The threads that write standard input and read the output own their
/// pipes. So at an error or at the deadline the function returns at once,
/// also when a grandchild process keeps a pipe open.
fn run_command(
    mut command: Command,
    request: &ProcessRequest<'_>,
    deadline: Option<Instant>,
) -> io::Result<ProcessOutput> {
    let mut child = command.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = request.input.to_vec();
        std::thread::spawn(move || {
            // The process can end before it reads all of its input.
            let _ = stdin.write_all(&input);
        });
    }
    let (sender, receiver) = mpsc::channel();
    read_pipe(
        0,
        child.stdout.take(),
        request.max_stdout_bytes,
        "Standard output",
        sender.clone(),
    );
    read_pipe(
        1,
        child.stderr.take(),
        request.max_stderr_bytes,
        "Standard error",
        sender,
    );
    let mut outputs: [Vec<u8>; 2] = Default::default();
    for _ in 0..2 {
        let received = match deadline {
            Some(deadline) => receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|error| match error {
                    mpsc::RecvTimeoutError::Timeout => timed_out(request.program),
                    mpsc::RecvTimeoutError::Disconnected => io::Error::other(error),
                }),
            None => receiver.recv().map_err(io::Error::other),
        };
        match received.and_then(|(index, result)| Ok((index, result?))) {
            Ok((index, bytes)) => {
                if let Some(slot) = outputs.get_mut(index) {
                    *slot = bytes;
                }
            }
            Err(error) => {
                stop(&mut child, deadline.is_some());
                return Err(error);
            }
        }
    }
    let status = wait_until(&mut child, deadline, request.program)?;
    let [stdout, stderr] = outputs;
    Ok(ProcessOutput {
        exit_code: exit_code(status),
        stdout,
        stderr,
    })
}

type PipeResult = (usize, io::Result<Vec<u8>>);

/// Reads one pipe on a thread of its own and sends the bytes with `index`.
fn read_pipe<R: Read + Send + 'static>(
    index: usize,
    pipe: Option<R>,
    limit: Option<u64>,
    name: &'static str,
    sender: mpsc::Sender<PipeResult>,
) {
    std::thread::spawn(move || {
        let read = || -> io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            let Some(pipe) = pipe else {
                return Ok(bytes);
            };
            match limit {
                Some(limit) => {
                    pipe.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
                    if bytes.len() as u64 > limit {
                        return Err(io::Error::new(
                            io::ErrorKind::FileTooLarge,
                            format!("{name} exceeds {limit} bytes."),
                        ));
                    }
                }
                None => {
                    let mut pipe = pipe;
                    pipe.read_to_end(&mut bytes)?;
                }
            }
            Ok(bytes)
        };
        let _ = sender.send((index, read()));
    });
}

/// Waits for the end of `child`, and stops it at the deadline.
fn wait_until(
    child: &mut Child,
    deadline: Option<Instant>,
    program: &str,
) -> io::Result<ExitStatus> {
    let Some(deadline) = deadline else {
        return child.wait();
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => {
                stop(child, true);
                return Err(error);
            }
        }
        if Instant::now() >= deadline {
            stop(child, true);
            return Err(timed_out(program));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Kills `child` and waits for its end. On Unix, when `child` leads its
/// own process group, the kill goes to that group first. The child is not
/// reaped yet, so its id still names its group.
fn stop(child: &mut Child, group_leader: bool) {
    #[cfg(unix)]
    if group_leader {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    let _ = group_leader;
    let _ = child.kill();
    let _ = child.wait();
}

fn timed_out(program: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!("{program}: the process did not end before the deadline"),
    )
}

#[cfg(test)]
mod tests {
    use weavon_ast::sort::SortCold;

    use super::*;

    /// A new empty directory for one test, in canonical form.
    fn scratch(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!(
            "weavon-scoped-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn two_hosts_on_two_threads_keep_their_own_directory_and_environment() {
        const NAME: &str = "WEAVON_SCOPED_HOST_TEST";
        let run = |label: &'static str| {
            std::thread::spawn(move || {
                let dir = scratch(label);
                std::fs::write(Path::new(&dir).join("x.txt"), label).unwrap();
                let mut host = ScopedNativeHost::new();
                host.set_working_directory(&dir).unwrap();
                host.set_environment_variable(NAME, Some(label)).unwrap();
                for _ in 0..200 {
                    assert_eq!(host.read_file("x.txt").unwrap(), label.as_bytes());
                    assert_eq!(host.environment_variable(NAME).as_deref(), Some(label));
                    assert_eq!(host.working_directory().unwrap(), dir);
                    assert!(host.file_exists("x.txt"));
                    std::thread::yield_now();
                }
                let listed = host
                    .environment()
                    .unwrap()
                    .into_iter()
                    .filter(|(name, _)| name == NAME)
                    .collect::<Vec<_>>();
                assert_eq!(listed, [(Text::from(NAME), Text::from(label))]);
                std::fs::remove_dir_all(&dir).unwrap();
            })
        };
        let first = run("a");
        let second = run("b");
        first.join().unwrap();
        second.join().unwrap();
        assert!(std::env::var_os(NAME).is_none());
        assert_eq!(NativeHost.environment_variable(NAME), None);
    }

    #[test]
    fn relative_paths_use_the_directory_of_the_host() {
        let dir = scratch("relative");
        let mut host = ScopedNativeHost::new();
        host.set_working_directory(&dir).unwrap();
        host.create_directory("sub/deep", true).unwrap();
        host.write_file("sub/a.txt", b"a").unwrap();
        host.copy_file("sub/a.txt", "sub/b.txt").unwrap();
        host.rename("sub/b.txt", "c.txt").unwrap();
        assert_eq!(std::fs::read(Path::new(&dir).join("c.txt")).unwrap(), b"a");
        assert_eq!(host.path_kind("sub", true).unwrap(), PathKind::Directory);
        assert!(host.is_regular_file("c.txt").unwrap());
        let mut names = host.list_directory("sub").unwrap();
        // exFAT on macOS adds `._` files.
        names.retain(|name| !name.starts_with("._"));
        names.sort_cold();
        assert_eq!(names, ["a.txt", "deep"]);
        host.set_working_directory("sub").unwrap();
        assert_eq!(host.read_file("a.txt").unwrap(), b"a");
        assert_eq!(host.read_file("../c.txt").unwrap(), b"a");
        assert!(host.set_working_directory("a.txt").is_err());
        assert!(host.set_working_directory("missing").is_err());
        #[cfg(windows)]
        assert_eq!(
            host.set_working_directory("C:sub").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        host.remove_file("../c.txt").unwrap();
        assert!(!Path::new(&dir).join("c.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_removed_variable_is_absent_and_an_invalid_name_fails() {
        let mut host = ScopedNativeHost::new();
        host.set_environment_variable("PATH", None).unwrap();
        assert_eq!(host.environment_variable("PATH"), None);
        assert!(
            host.environment()
                .unwrap()
                .iter()
                .all(|(name, _)| name != "PATH")
        );
        assert!(host.set_environment_variable("A=B", Some("1")).is_err());
        assert!(host.set_environment_variable("", Some("1")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_child_process_gets_the_directory_and_the_environment_of_the_host() {
        let dir = scratch("child");
        let mut host = ScopedNativeHost::new();
        host.set_working_directory(&dir).unwrap();
        host.set_environment_variable("WEAVON_SCOPED_CHILD", Some("v"))
            .unwrap();
        let arguments = [
            Text::from("-c"),
            Text::from("pwd; printf %s \"$WEAVON_SCOPED_CHILD\""),
        ];
        let output = host.run_process("sh", &arguments, b"").unwrap();
        assert_eq!(output.exit_code, 0);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{dir}\nv")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_deadline_stops_a_long_process_and_its_grandchild_pipe() {
        let dir = scratch("deadline");
        let pid_file = format!("{dir}/grandchild.pid");
        let mut host =
            ScopedNativeHost::new().with_deadline(Instant::now() + Duration::from_millis(500));
        let start = Instant::now();
        let script = format!("sleep 30 & echo $! > '{pid_file}'; sleep 30");
        let arguments = [Text::from("-c"), Text::from(script)];
        let error = host.run_process("sh", &arguments, b"").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        // The group kill also stops the background grandchild.
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let alive = || {
            Command::new("kill")
                .args(["-0", pid.trim()])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        let waited = Instant::now();
        while alive() && waited.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(), "the grandchild {} still runs", pid.trim());
        std::fs::remove_dir_all(&dir).unwrap();
        // Without a deadline, a short process ends normally.
        host.set_deadline(None);
        let output = host.run_process("sh", &["-c".into(), "echo x".into()], b"");
        assert_eq!(output.unwrap().stdout, b"x\n");
    }

    #[cfg(unix)]
    #[test]
    fn an_output_limit_stops_the_process() {
        let mut host = ScopedNativeHost::new();
        let arguments = [Text::from("-c"), Text::from("yes")];
        let error = host
            .run_process_with(&ProcessRequest {
                program: "sh",
                arguments: &arguments,
                input: b"",
                working_directory: None,
                environment: &[],
                max_stdout_bytes: Some(10),
                max_stderr_bytes: None,
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    }
}
