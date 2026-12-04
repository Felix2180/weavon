//! `weavon setup`: drop-in mode after any install method.
//!
//! Drop-in mode means that a program named `pandoc` runs Weavon, which then
//! selects Pandoc 3.13 mode from its name. `--as-pandoc` makes the `pandoc`
//! link, `--unlink` removes it, and no option prints the status. The
//! command never replaces or removes a `pandoc` that is another program,
//! except that `--as-pandoc --force` replaces one.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use weavon::{
    AddressPolicy, ConfiguredNativeHost, Error, FetchRequest, Host, NetworkPolicy, Result,
    WEAVON_VERSION, follow_redirects,
};
use weavon_data::fonts::{FONT_PACKS, FontPackSpec};

use super::args::{Arg, Args};
use super::doctor::{Pandoc, find_program, folder_of, is_this_program};

pub(super) const USAGE: &str = "\
Usage: weavon setup [--as-pandoc | --unlink | --fonts PACK] [--dir DIR] [--force]

Without an option, prints whether drop-in mode is on and the commands that
turn it on and install the shell completions. In drop-in mode a program
named pandoc runs Weavon, and the name pandoc selects Pandoc 3.13 mode.

Options:
      --as-pandoc  Make a pandoc link to weavon. The default folder is the
                   folder of weavon, or ~/.local/bin when that folder is
                   not writable.
      --unlink     Remove the pandoc link when it points to weavon. Another
                   pandoc program stays in place.
      --fonts PACK Download SHA-256 verified font packs into the Weavon data
                   folder (<data-dir>/fonts). PACK is cjk, arabic, math, all,
                   list, or a comma-separated list of pack names.
      --dir DIR    Use DIR for the link or font pack folder instead of the
                   default folder.
      --force      With --as-pandoc, replace a pandoc that is another
                   program. With --fonts, re-download installed packs.
  -h, --help       Show this text.
";

const KNOWN: &[&str] = &["as-pandoc", "unlink", "fonts", "dir", "force", "help"];

/// Maximum allowed size of a downloaded font pack file (64 MiB).
const MAX_FONT_PACK_BYTES: u64 = 64 << 20;

/// What `weavon setup` does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    Status,
    Link,
    Unlink,
    Fonts(String),
}

/// The file name of the link.
#[cfg(not(windows))]
const PANDOC_FILE: &str = "pandoc";
#[cfg(windows)]
const PANDOC_FILE: &str = "pandoc.exe";

/// What a folder holds under the name of the link.
#[derive(Debug, PartialEq, Eq)]
enum Existing {
    /// Nothing.
    Missing,
    /// A link, a hard link or a copy that runs this program.
    ThisProgram,
    /// A link to a program named `weavon` that is not this one, for example
    /// an older version or a removed one.
    OtherWeavon,
    /// Another program, or a file or a folder that is not a program.
    Other,
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("setup", KNOWN, arguments);
    let mut action = Action::Status;
    let mut dir = None;
    let mut force = false;
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) if name == "--as-pandoc" || name == "--unlink" => {
                args.flag(&name, value)?;
                let chosen = if name == "--as-pandoc" {
                    Action::Link
                } else {
                    Action::Unlink
                };
                if action != Action::Status && action != chosen {
                    return Err(usage_error(
                        "use only one of --as-pandoc, --unlink, or --fonts",
                    ));
                }
                action = chosen;
            }
            Arg::Option(name, value) if name == "--fonts" => {
                let pack = args.value(&name, value)?;
                if action != Action::Status {
                    return Err(usage_error(
                        "use only one of --as-pandoc, --unlink, or --fonts",
                    ));
                }
                action = Action::Fonts(pack);
            }
            Arg::Option(name, value) if name == "--dir" => {
                dir = Some(PathBuf::from(args.value(&name, value)?));
            }
            Arg::Option(name, value) if name == "--force" => {
                args.flag(&name, value)?;
                force = true;
            }
            Arg::Option(name, _) => return Err(args.unknown(&name)),
            Arg::Positional(path) => return Err(args.extra(&path)),
        }
    }
    let is_fonts = matches!(action, Action::Fonts(_));
    if force && action != Action::Link && !is_fonts {
        return Err(usage_error(
            "--force works only with --as-pandoc or --fonts",
        ));
    }
    if dir.is_some() && action == Action::Status {
        return Err(usage_error(
            "--dir works only with --as-pandoc, --unlink, or --fonts",
        ));
    }
    let text = match action {
        Action::Fonts(spec) => {
            let fonts_dir = dir.unwrap_or_else(default_fonts_dir);
            let offline = std::env::var("WEAVON_OFFLINE")
                .ok()
                .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "TRUE" | "yes"));
            let mut host = ConfiguredNativeHost::new(if offline {
                NetworkPolicy::Disabled
            } else {
                NetworkPolicy::Enabled
            });
            install_font_packs(&spec, &fonts_dir, force, &mut host)?
        }
        Action::Status => {
            let path_var = std::env::var_os("PATH").unwrap_or_default();
            let program = weavon_program(&path_var)?;
            status(&program, &path_var)
        }
        Action::Link => {
            let path_var = std::env::var_os("PATH").unwrap_or_default();
            let program = weavon_program(&path_var)?;
            let dir = match dir {
                Some(dir) => dir,
                None => default_dir(&program)?,
            };
            link(&program, &dir, force, &path_var)?
        }
        Action::Unlink => {
            let path_var = std::env::var_os("PATH").unwrap_or_default();
            let program = weavon_program(&path_var)?;
            let dir = match dir {
                Some(dir) => dir,
                None => default_dir(&program)?,
            };
            unlink(&dir)?
        }
    };
    crate::write_stdout(text.as_bytes())?;
    Ok(0)
}

fn default_fonts_dir() -> PathBuf {
    PathBuf::from(crate::default_user_data_dir()).join("fonts")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = weavon::shared::sha256(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn select_font_packs(spec: &str) -> Result<Vec<&'static FontPackSpec>> {
    let trimmed = spec.trim();
    if trimmed.eq_ignore_ascii_case("all") {
        return Ok(FONT_PACKS.iter().collect());
    }
    let mut selected = Vec::new();
    for raw in trimmed.split(',') {
        let id = raw.trim().to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        let Some(pack) = FONT_PACKS.iter().find(|p| p.id == id) else {
            return Err(usage_error(&format!(
                "unknown font pack '{id}' (choose cjk, arabic, math, all, or list)"
            )));
        };
        if !selected
            .iter()
            .any(|existing: &&FontPackSpec| existing.id == pack.id)
        {
            selected.push(pack);
        }
    }
    if selected.is_empty() {
        return Err(usage_error(
            "expected a font pack name (cjk, arabic, math, all, or list)",
        ));
    }
    Ok(selected)
}

fn install_font_packs(
    spec: &str,
    fonts_dir: &Path,
    force: bool,
    host: &mut dyn Host,
) -> Result<String> {
    if spec.trim().eq_ignore_ascii_case("list") {
        let mut out = format!("Font pack folder: {}\n", fonts_dir.display());
        for pack in FONT_PACKS {
            let path = fonts_dir.join(pack.filename);
            let installed = std::fs::read(&path)
                .ok()
                .is_some_and(|bytes| sha256_hex(&bytes) == pack.sha256);
            let state = if installed {
                "installed"
            } else {
                "not installed"
            };
            let _ = writeln!(
                out,
                "  {:<8} {:<24} [{}] ({}) - {}",
                pack.id, pack.filename, state, pack.license, pack.description
            );
        }
        return Ok(out);
    }

    let packs = select_font_packs(spec)?;
    std::fs::create_dir_all(fonts_dir).map_err(|error| {
        weavon::error::io_error(&fonts_dir.to_string_lossy(), "createDirectory", &error)
    })?;

    let mut out = String::new();
    for pack in packs {
        let dest = fonts_dir.join(pack.filename);
        if !force
            && let Ok(existing) = std::fs::read(&dest)
            && sha256_hex(&existing) == pack.sha256
        {
            let _ = writeln!(out, "{}: already installed ({})", pack.id, dest.display());
            continue;
        }
        let request = FetchRequest {
            max_bytes: MAX_FONT_PACK_BYTES,
            addresses: AddressPolicy::Public,
            ..FetchRequest::new(pack.url, &[])
        };
        let response = follow_redirects(
            &request,
            |hop| host.fetch(&hop.with_addresses(AddressPolicy::Public)),
            |url| {
                if url.starts_with("https://") {
                    Ok(())
                } else {
                    Err(Error::Http {
                        url: url.into(),
                        message: "font packs require https:// URLs".into(),
                    })
                }
            },
        )?;
        if !response.is_success() {
            return Err(Error::Http {
                url: pack.url.into(),
                message: format!(
                    "HTTP {} while downloading font pack '{}'",
                    response.status, pack.id
                )
                .into(),
            });
        }
        let actual = sha256_hex(&response.body);
        if actual != pack.sha256 {
            return Err(Error::App(
                format!(
                    "weavon setup --fonts {}: SHA-256 mismatch (expected {}, got {})",
                    pack.id, pack.sha256, actual
                )
                .into(),
            ));
        }
        let tmp =
            write_private_temp(fonts_dir, pack.filename, &response.body).map_err(|error| {
                weavon::error::io_error(&fonts_dir.to_string_lossy(), "writeFile", &error)
            })?;
        std::fs::rename(&tmp, &dest).map_err(|error| {
            let _ = std::fs::remove_file(&tmp);
            weavon::error::io_error(&dest.to_string_lossy(), "renameFile", &error)
        })?;
        let _ = writeln!(
            out,
            "{}: installed {} ({} bytes, {}, SHA-256 verified)",
            pack.id,
            dest.display(),
            response.body.len(),
            pack.license
        );
    }
    Ok(out)
}

/// Creates a new file at `path` that only the owner can read and write.
/// The call fails when anything, also a symbolic link, is at `path`, so it
/// never follows a link or overwrites a file.
fn create_private_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Writes `bytes` to a new private file in `dir` with a name that no other
/// process or call uses (`.NAME.part-PID-COUNTER`), and returns its path.
/// A write error removes the file.
fn write_private_temp(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    const ATTEMPTS: usize = 64;
    for _ in 0..ATTEMPTS {
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(".{name}.part-{}-{count}", std::process::id()));
        let mut file = match create_private_file(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        return match file.write_all(bytes).and_then(|()| file.sync_all()) {
            Ok(()) => Ok(path),
            Err(error) => {
                drop(file);
                let _ = std::fs::remove_file(&path);
                Err(error)
            }
        };
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no free temporary file name",
    ))
}

fn usage_error(message: &str) -> Error {
    Error::Option(
        format!("weavon setup: {message}.\nTry weavon setup --help for more information.").into(),
    )
}

/// Returns the `weavon` program that a link points to. A `weavon` on the
/// PATH that runs this program comes first: a package manager such as
/// Homebrew keeps that path across upgrades, while the file it points to
/// changes with each version.
fn weavon_program(path_var: &OsStr) -> Result<PathBuf> {
    if let Some(found) = find_program("weavon", path_var)
        && is_this_program(&found)
    {
        return Ok(absolute(&program_file(found)));
    }
    std::env::current_exe()
        .map(|path| absolute(&path))
        .map_err(|error| weavon::error::io_error("weavon", "getExecutablePath", &error))
}

/// Returns the file of a program that the PATH search found. On Windows
/// the search gives the name without `.exe`.
fn program_file(path: PathBuf) -> PathBuf {
    if path.is_file() {
        path
    } else {
        path.with_extension("exe")
    }
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Returns the default folder of the link: the folder of `program` when the
/// user can write to it, else the per-user program folder, which the
/// command makes when it is missing.
fn default_dir(program: &Path) -> Result<PathBuf> {
    let own = folder_of(program);
    if is_writable(own) {
        return Ok(own.to_path_buf());
    }
    let fallback = user_bin_dir().ok_or_else(|| {
        Error::App(
            format!(
                "weavon setup: {} is not writable and the home folder is not known.\n\
             Use --dir DIR to choose the folder of the link.",
                own.display()
            )
            .into(),
        )
    })?;
    std::fs::create_dir_all(&fallback).map_err(|error| {
        weavon::error::io_error(&fallback.to_string_lossy(), "createDirectory", &error)
    })?;
    Ok(fallback)
}

/// Returns the per-user program folder, the folder that the installers use.
#[cfg(not(windows))]
fn user_bin_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".local").join("bin"))
}

#[cfg(windows)]
fn user_bin_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| {
            PathBuf::from(dir)
                .join("Programs")
                .join("Weavon")
                .join("bin")
        })
}

/// Returns whether the user can make a file in `dir`. The check makes and
/// removes a probe file, because the permission bits do not show an
/// access control list or a read-only file system.
fn is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".weavon-setup-probe-{}", std::process::id()));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    if made {
        let _ = std::fs::remove_file(&probe);
    }
    made
}

/// Returns whether `path` has the exact file name of the Weavon binary
/// (`weavon` on Unix, `weavon.exe` case-insensitively on Windows), rejecting
/// unrelated scripts such as `weavon.sh`.
#[cfg(not(windows))]
fn is_weavon_binary_name(path: &Path) -> bool {
    path.file_name() == Some(OsStr::new("weavon"))
}

#[cfg(windows)]
fn is_weavon_binary_name(path: &Path) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.eq_ignore_ascii_case("weavon.exe"))
}

/// Embedded ASCII marker present in every debug and stripped `weavon` binary.
const WEAVON_BINARY_MARKER: &[u8] = b"weavon setup --as-pandoc";

/// Upper bound on bytes scanned when verifying a native `weavon` binary.
const MAX_IDENTITY_SCAN_BYTES: u64 = 256 * 1024 * 1024;

/// Returns whether `header` begins with a native executable binary header
/// (ELF, Mach-O / fat Mach-O, or Windows PE `MZ`).
fn has_native_executable_magic(header: &[u8]) -> bool {
    if header.len() >= 2 && header[0] == b'M' && header[1] == b'Z' {
        return true;
    }
    let Some(magic) = header.get(..4) else {
        return false;
    };
    matches!(
        magic,
        [0x7f, b'E', b'L', b'F']
            | [0xfe, 0xed, 0xfa, 0xcf]
            | [0xcf, 0xfa, 0xed, 0xfe]
            | [0xfe, 0xed, 0xfa, 0xce]
            | [0xce, 0xfa, 0xed, 0xfe]
            | [0xca, 0xfe, 0xba, 0xbe]
            | [0xbe, 0xba, 0xfe, 0xca]
            | [0xca, 0xfe, 0xba, 0xbf]
            | [0xbf, 0xba, 0xfe, 0xca]
    )
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    let mut offset = 0usize;
    while let Some(pos) = haystack[offset..].iter().position(|&b| b == first) {
        let after = offset + pos + 1;
        if haystack.get(after..after + rest.len()) == Some(rest) {
            return true;
        }
        offset = after;
    }
    false
}

/// Returns whether `path` is a native executable binary (ELF, Mach-O / fat
/// Mach-O, or Windows PE `MZ`) that contains Weavon's embedded identity bytes.
///
/// Rejects `#!` scripts, plain text files, and unrelated native executables
/// without executing them, using a bounded streaming chunk scan.
fn is_weavon_binary(path: &Path) -> bool {
    use std::io::Read;

    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file() || meta.len() > MAX_IDENTITY_SCAN_BYTES {
        return false;
    }

    const CHUNK_SIZE: usize = 64 * 1024;
    let overlap = WEAVON_BINARY_MARKER.len().saturating_sub(1);
    let mut buf = vec![0u8; overlap + CHUNK_SIZE];
    let mut carry = 0usize;
    let mut checked_magic = false;
    let mut total_read = 0u64;

    loop {
        if total_read >= MAX_IDENTITY_SCAN_BYTES {
            return false;
        }
        let remaining = usize::try_from(MAX_IDENTITY_SCAN_BYTES - total_read)
            .unwrap_or(CHUNK_SIZE)
            .min(CHUNK_SIZE);
        let n = match file.read(&mut buf[carry..carry + remaining]) {
            Ok(0) => return false,
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        };
        total_read = total_read.saturating_add(n as u64);
        let window_len = carry + n;
        let window = &buf[..window_len];
        if !checked_magic {
            if window_len < 4 && !has_native_executable_magic(window) {
                carry = window_len;
                continue;
            }
            if !has_native_executable_magic(window) {
                return false;
            }
            checked_magic = true;
        }
        if contains_subslice(window, WEAVON_BINARY_MARKER) {
            return true;
        }
        if window_len >= overlap {
            buf.copy_within(window_len - overlap..window_len, 0);
            carry = overlap;
        } else {
            carry = window_len;
        }
    }
}

/// Returns what `path` is, without following a link for the check of its
/// existence.
fn classify(path: &Path) -> Existing {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Existing::Missing;
    };
    if is_this_program(path) {
        return Existing::ThisProgram;
    }
    let names_weavon = if meta.is_symlink() {
        match std::fs::canonicalize(path) {
            Ok(resolved) => {
                resolved.is_file()
                    && is_weavon_binary_name(&resolved)
                    && is_weavon_binary(&resolved)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => std::fs::read_link(path)
                .is_ok_and(|target| {
                    !target.to_string_lossy().ends_with(['/', '\\'])
                        && is_weavon_binary_name(&target)
                }),
            Err(_) => false,
        }
    } else if meta.is_file() {
        // A regular file (for example a Windows hard link or copy left behind
        // after `weavon.exe` was upgraded) is still Weavon-owned when it has
        // native executable magic and Weavon's embedded identity marker.
        is_weavon_binary(path)
    } else {
        false
    };
    if names_weavon {
        Existing::OtherWeavon
    } else {
        Existing::Other
    }
}

/// Returns the target of a new link in `dir`. A link next to the program
/// uses the bare file name, as `install.sh` does, so the pair can move as
/// one folder.
fn link_target(program: &Path, dir: &Path) -> PathBuf {
    let same_folder = match (
        std::fs::canonicalize(folder_of(program)),
        std::fs::canonicalize(dir),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    match program.file_name() {
        Some(name) if same_folder => PathBuf::from(name),
        _ => program.to_path_buf(),
    }
}

#[cfg(not(windows))]
fn make_link(program: &Path, dir: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(link_target(program, dir), link)
}

/// Windows needs a special right for a symbolic link, so the command makes
/// a hard link, or a copy when the link is on another drive.
#[cfg(windows)]
fn make_link(program: &Path, _dir: &Path, link: &Path) -> std::io::Result<()> {
    std::fs::hard_link(program, link).or_else(|_| std::fs::copy(program, link).map(|_| ()))
}

fn link(program: &Path, dir: &Path, force: bool, path_var: &OsStr) -> Result<String> {
    let link = dir.join(PANDOC_FILE);
    let shown = link.display();
    let io = |operation: &str, error: std::io::Error| {
        weavon::error::io_error(&link.to_string_lossy(), operation, &error)
    };
    let mut out = String::new();
    match classify(&link) {
        Existing::ThisProgram => {
            let _ = writeln!(out, "{shown} already runs weavon. Nothing changed.");
        }
        existing => {
            if existing == Existing::Other && !force {
                return Err(Error::App(format!(
                    "weavon setup: {shown} is another program, so weavon setup left it in place.\n\
                     Use --force to replace it, or --dir DIR to make the link in another folder."
                ).into()));
            }
            if !dir.is_dir() {
                return Err(Error::App(
                    format!("weavon setup: {} is not a folder.", dir.display()).into(),
                ));
            }
            if existing != Existing::Missing {
                std::fs::remove_file(&link).map_err(|error| io("removeFile", error))?;
            }
            make_link(program, dir, &link).map_err(|error| io("createLink", error))?;
            let _ = writeln!(out, "Created {shown}, which runs weavon as pandoc.");
        }
    }
    let _ = writeln!(out, "{}", path_note(dir, path_var));
    Ok(out)
}

/// Returns one line that says whether the PATH finds the link.
fn path_note(dir: &Path, path_var: &OsStr) -> String {
    let same = |found: &Path| match (std::fs::canonicalize(folder_of(found)), dir.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    match Pandoc::find(path_var) {
        Pandoc::Weavon(found) if same(&found) => {
            "Drop-in mode is on. The command pandoc now runs Weavon in Pandoc 3.13 mode.".to_owned()
        }
        Pandoc::Weavon(found) => format!(
            "Drop-in mode is on, through the link {} that comes first on the PATH.",
            found.display()
        ),
        Pandoc::Other(found) => format!(
            "The PATH finds {} first. Put {} before {} on the PATH to turn drop-in mode on.",
            found.display(),
            dir.display(),
            folder_of(&found).display()
        ),
        Pandoc::Missing => format!(
            "{} is not on the PATH. Add it to the PATH to turn drop-in mode on.",
            dir.display()
        ),
    }
}

fn unlink(dir: &Path) -> Result<String> {
    let link = dir.join(PANDOC_FILE);
    let shown = link.display();
    match classify(&link) {
        Existing::Missing => Ok(format!(
            "{} has no pandoc link. Nothing changed.\n",
            dir.display()
        )),
        Existing::ThisProgram | Existing::OtherWeavon => {
            std::fs::remove_file(&link).map_err(|error| {
                weavon::error::io_error(&link.to_string_lossy(), "removeFile", &error)
            })?;
            Ok(format!(
                "Removed {shown}. Drop-in mode is off in {}.\n",
                dir.display()
            ))
        }
        Existing::Other => Err(Error::App(
            format!("weavon setup: {shown} is another program, so weavon setup left it in place.")
                .into(),
        )),
    }
}

fn status(program: &Path, path_var: &OsStr) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "weavon {WEAVON_VERSION} at {}", program.display());
    out.push('\n');
    match Pandoc::find(path_var) {
        Pandoc::Weavon(found) => {
            let _ = writeln!(
                out,
                "Drop-in mode is on. The pandoc at {} runs weavon.",
                found.display()
            );
            row(
                &mut out,
                "Turn it off",
                &format!("weavon setup --unlink --dir {}", quote(folder_of(&found))),
            );
        }
        Pandoc::Other(found) => {
            let _ = writeln!(
                out,
                "Drop-in mode is off. The pandoc at {} is another program.",
                found.display()
            );
            row(&mut out, "Turn it on", "weavon setup --as-pandoc --dir DIR");
            let _ = writeln!(
                out,
                "  Pick a folder DIR that comes before {} on the PATH.",
                folder_of(&found).display()
            );
        }
        Pandoc::Missing => {
            out.push_str("Drop-in mode is off. No pandoc is on the PATH.\n");
            row(&mut out, "Turn it on", "weavon setup --as-pandoc");
        }
    }
    out.push_str("\nShell completions\n");
    let shell = std::env::var_os("SHELL").and_then(|shell| {
        Path::new(&shell)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    let lines: Vec<(&str, &str)> = super::completions::INSTALL
        .into_iter()
        .filter(|(name, _)| shell.as_deref().is_none_or(|shell| shell == *name))
        .collect();
    let lines = if lines.is_empty() {
        super::completions::INSTALL.to_vec()
    } else {
        lines
    };
    for (name, command) in lines {
        row(&mut out, name, command);
    }
    out
}

fn row(out: &mut String, label: &str, command: &str) {
    let _ = writeln!(out, "  {label:<14}{command}");
}

/// Returns `path` in a form that a shell reads as one word.
pub(super) fn quote(path: &Path) -> String {
    let text = path.display().to_string();
    let plain = !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-~+:\\".contains(&b));
    if plain {
        text
    } else if cfg!(windows) {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private folder that `Drop` removes.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir()
                .join(format!("weavon-setup-unit-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap_or_default();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_link_next_to_the_program_uses_the_bare_name() {
        let dir = Dir::new("target");
        let program = dir.0.join("weavon");
        std::fs::write(&program, "x").unwrap_or_default();
        assert_eq!(link_target(&program, &dir.0), PathBuf::from("weavon"));
        let other = dir.0.join("other");
        std::fs::create_dir_all(&other).unwrap_or_default();
        assert_eq!(link_target(&program, &other), program);
    }

    #[cfg(unix)]
    #[test]
    fn classify_tells_a_weavon_link_from_another_program() {
        let dir = Dir::new("classify");
        let pandoc = dir.0.join("pandoc");
        assert_eq!(classify(&pandoc), Existing::Missing);
        std::os::unix::fs::symlink("/nowhere/weavon", &pandoc).unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::OtherWeavon);
        std::fs::remove_file(&pandoc).unwrap_or_default();
        std::os::unix::fs::symlink("/nowhere/weavon.sh", &pandoc).unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::Other);
        std::fs::remove_file(&pandoc).unwrap_or_default();
        std::os::unix::fs::symlink("/usr/bin/true", &pandoc).unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::Other);
        std::fs::remove_file(&pandoc).unwrap_or_default();
        std::fs::write(&pandoc, "#!/bin/sh\n").unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::Other);
        let this = std::env::current_exe().unwrap_or_default();
        std::fs::remove_file(&pandoc).unwrap_or_default();
        std::os::unix::fs::symlink(&this, &pandoc).unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::ThisProgram);
    }

    #[cfg(unix)]
    #[test]
    fn setup_refuses_symlink_to_weavon_script_but_accepts_weavon_binary() {
        let dir = Dir::new("script-refuse");
        let script = dir.0.join("weavon.sh");
        std::fs::write(&script, "#!/bin/sh\necho custom\n").unwrap_or_default();
        let pandoc = dir.0.join("pandoc");
        std::os::unix::fs::symlink(&script, &pandoc).unwrap_or_default();

        assert_eq!(classify(&pandoc), Existing::Other);
        let this = std::env::current_exe().unwrap_or_default();
        assert!(matches!(
            link(&this, &dir.0, false, OsStr::new("")),
            Err(Error::App(_))
        ));
        assert_eq!(std::fs::read_link(&pandoc).ok(), Some(script.clone()));
        assert!(matches!(unlink(&dir.0), Err(Error::App(_))));
        assert_eq!(std::fs::read_link(&pandoc).ok(), Some(script));

        // A symlink pointing to an actual native `weavon` binary containing Weavon's
        // embedded identity marker succeeds for both link and unlink.
        std::fs::remove_file(&pandoc).unwrap_or_default();
        let other_bin = dir.0.join("other");
        std::fs::create_dir_all(&other_bin).unwrap_or_default();
        let other_weavon = other_bin.join("weavon");
        let mut fake_binary = b"\xcf\xfa\xed\xfe\x00\x00\x00\x00".to_vec();
        fake_binary.extend_from_slice(WEAVON_BINARY_MARKER);
        std::fs::write(&other_weavon, &fake_binary).unwrap_or_default();
        std::os::unix::fs::symlink(&other_weavon, &pandoc).unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::OtherWeavon);
        assert!(link(&this, &dir.0, false, OsStr::new("")).is_ok());
        assert_eq!(classify(&pandoc), Existing::ThisProgram);
        assert!(unlink(&dir.0).is_ok());
        assert_eq!(classify(&pandoc), Existing::Missing);
    }

    #[cfg(unix)]
    #[test]
    fn setup_refuses_symlink_to_shell_script_or_unrelated_binary_named_weavon() {
        let dir = Dir::new("script-named-weavon");
        let other_bin = dir.0.join("other");
        std::fs::create_dir_all(&other_bin).unwrap_or_default();
        let fake_weavon = other_bin.join("weavon");
        let pandoc = dir.0.join("pandoc");
        std::os::unix::fs::symlink(&fake_weavon, &pandoc).unwrap_or_default();
        let this = std::env::current_exe().unwrap_or_default();

        // A shell script literally named `weavon` (even if it mentions the marker text)
        // must be rejected by both link (without --force) and unlink.
        std::fs::write(&fake_weavon, "#!/bin/sh\necho 'weavon setup --as-pandoc'\n")
            .unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::Other);
        assert!(matches!(
            link(&this, &dir.0, false, OsStr::new("")),
            Err(Error::App(_))
        ));
        assert_eq!(std::fs::read_link(&pandoc).ok(), Some(fake_weavon.clone()));
        assert!(matches!(unlink(&dir.0), Err(Error::App(_))));
        assert_eq!(std::fs::read_link(&pandoc).ok(), Some(fake_weavon.clone()));

        // A dummy native executable containing ONLY ELF, Mach-O, or PE magic bytes
        // without Weavon's embedded identity marker must be refused by both link and unlink.
        for magic in [
            &b"\x7fELF\x02\x01\x01\x00unrelated binary"[..],
            &b"\xcf\xfa\xed\xfe\x00\x00\x00\x00unrelated binary"[..],
            &b"MZ\x90\x00unrelated binary"[..],
        ] {
            std::fs::write(&fake_weavon, magic).unwrap_or_default();
            assert_eq!(classify(&pandoc), Existing::Other);
            assert!(matches!(
                link(&this, &dir.0, false, OsStr::new("")),
                Err(Error::App(_))
            ));
            assert_eq!(std::fs::read_link(&pandoc).ok(), Some(fake_weavon.clone()));
            assert!(matches!(unlink(&dir.0), Err(Error::App(_))));
            assert_eq!(std::fs::read_link(&pandoc).ok(), Some(fake_weavon.clone()));
        }

        // A native executable binary containing Weavon's identity marker (including
        // when the marker straddles the 64 KiB streaming chunk boundary) is accepted.
        for magic in [
            &b"\x7fELF\x02\x01\x01\x00"[..],
            &b"\xcf\xfa\xed\xfe\x00\x00\x00\x00"[..],
            &b"MZ\x90\x00"[..],
        ] {
            let mut bytes = Vec::with_capacity(64 * 1024 + 64);
            bytes.extend_from_slice(magic);
            bytes.resize(64 * 1024 - 5, 0);
            bytes.extend_from_slice(WEAVON_BINARY_MARKER);
            std::fs::write(&fake_weavon, &bytes).unwrap_or_default();
            assert_eq!(classify(&pandoc), Existing::OtherWeavon);
        }
        assert!(unlink(&dir.0).is_ok());
        assert_eq!(classify(&pandoc), Existing::Missing);

        // `current_exe()` itself carries Weavon's identity marker and succeeds.
        assert!(is_weavon_binary(&this));
        std::os::unix::fs::symlink(&this, &pandoc).unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::ThisProgram);
        assert!(unlink(&dir.0).is_ok());
        assert_eq!(classify(&pandoc), Existing::Missing);
    }

    #[test]
    fn regular_file_with_weavon_binary_marker_is_recognized_as_weavon_owned() {
        let dir = Dir::new("regular-file-weavon");
        let pandoc = dir.0.join(PANDOC_FILE);
        let this = std::env::current_exe().unwrap_or_default();

        // A shell script at `pandoc` (even containing the marker text) is refused.
        std::fs::write(&pandoc, "#!/bin/sh\necho 'weavon setup --as-pandoc'\n").unwrap_or_default();
        assert_eq!(classify(&pandoc), Existing::Other);
        assert!(matches!(
            link(&this, &dir.0, false, OsStr::new("")),
            Err(Error::App(_))
        ));
        assert!(matches!(unlink(&dir.0), Err(Error::App(_))));
        assert!(pandoc.exists());

        // An unrelated native executable (magic only, no Weavon marker) is refused.
        for magic in [
            &b"\x7fELF\x02\x01\x01\x00unrelated pandoc"[..],
            &b"\xcf\xfa\xed\xfe\x00\x00\x00\x00unrelated pandoc"[..],
            &b"MZ\x90\x00unrelated pandoc"[..],
        ] {
            std::fs::write(&pandoc, magic).unwrap_or_default();
            assert_eq!(classify(&pandoc), Existing::Other);
            assert!(matches!(
                link(&this, &dir.0, false, OsStr::new("")),
                Err(Error::App(_))
            ));
            assert!(matches!(unlink(&dir.0), Err(Error::App(_))));
            assert!(pandoc.exists());
        }

        // An older/different regular Weavon binary (native magic + embedded marker,
        // such as a Windows hard link or copy after upgrading `weavon.exe`) is
        // recognized as Weavon-owned and accepted by both `unlink` and `link`.
        for magic in [
            &b"\x7fELF\x02\x01\x01\x00"[..],
            &b"\xcf\xfa\xed\xfe\x00\x00\x00\x00"[..],
            &b"MZ\x90\x00"[..],
        ] {
            let mut old_weavon = magic.to_vec();
            old_weavon.extend_from_slice(b"older weavon build\0");
            old_weavon.extend_from_slice(WEAVON_BINARY_MARKER);
            std::fs::write(&pandoc, &old_weavon).unwrap_or_default();
            assert_eq!(classify(&pandoc), Existing::OtherWeavon);
            assert!(unlink(&dir.0).is_ok());
            assert_eq!(classify(&pandoc), Existing::Missing);

            std::fs::write(&pandoc, &old_weavon).unwrap_or_default();
            assert_eq!(classify(&pandoc), Existing::OtherWeavon);
            assert!(link(&this, &dir.0, false, OsStr::new("")).is_ok());
            assert_eq!(classify(&pandoc), Existing::ThisProgram);
            assert!(unlink(&dir.0).is_ok());
            assert_eq!(classify(&pandoc), Existing::Missing);
        }
    }

    #[test]
    fn unlink_leaves_another_program_in_place() {
        let dir = Dir::new("unlink");
        let pandoc = dir.0.join(PANDOC_FILE);
        std::fs::write(&pandoc, "not weavon").unwrap_or_default();
        assert!(matches!(unlink(&dir.0), Err(Error::App(_))));
        assert!(pandoc.exists());
        let empty = Dir::new("unlink-empty");
        assert!(
            unlink(&empty.0)
                .unwrap_or_default()
                .ends_with("has no pandoc link. Nothing changed.\n")
        );
    }

    #[test]
    fn a_probe_tells_a_writable_folder() {
        let dir = Dir::new("probe");
        assert!(is_writable(&dir.0));
        assert!(!is_writable(&dir.0.join("missing")));
        assert_eq!(std::fs::read_dir(&dir.0).map(Iterator::count).ok(), Some(0));
    }

    #[test]
    fn quote_keeps_a_plain_path_and_quotes_a_space() {
        assert_eq!(quote(Path::new("/usr/local/bin")), "/usr/local/bin");
        #[cfg(unix)]
        {
            assert_eq!(quote(Path::new("/a b/it's")), "'/a b/it'\\''s'");
        }
    }

    #[test]
    fn font_temp_files_are_new_private_and_unique() {
        let dir = Dir::new("fonts-temp");
        let first = write_private_temp(&dir.0, "a.ttf", b"one").unwrap();
        let second = write_private_temp(&dir.0, "a.ttf", b"two").unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            // Some file systems, for example exFAT, do not keep modes.
            let probe = dir.0.join("probe");
            std::fs::write(&probe, b"").unwrap();
            std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o640)).unwrap();
            let keeps_modes =
                std::fs::metadata(&probe).unwrap().permissions().mode() & 0o777 == 0o640;
            let mode = std::fs::metadata(&first).unwrap().permissions().mode();
            if keeps_modes {
                assert_eq!(mode & 0o777, 0o600);
            }
        }
        // An existing file at the path stays as it is.
        assert_eq!(
            create_private_file(&first).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
    }

    #[cfg(unix)]
    #[test]
    fn a_planted_symlink_is_never_followed() {
        let dir = Dir::new("fonts-symlink");
        let victim = dir.0.join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        let planted = dir.0.join(".a.ttf.part-planted");
        std::os::unix::fs::symlink(&victim, &planted).unwrap();
        assert_eq!(
            create_private_file(&planted).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        // Plant links at the next names that the installer can pick.
        let pid = std::process::id();
        for count in 0..256 {
            let _ = std::os::unix::fs::symlink(
                &victim,
                dir.0.join(format!(".b.ttf.part-{pid}-{count}")),
            );
        }
        let written = write_private_temp(&dir.0, "b.ttf", b"font");
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        if let Ok(path) = written {
            assert!(!std::fs::symlink_metadata(&path).unwrap().is_symlink());
            assert_eq!(std::fs::read(&path).unwrap(), b"font");
        }
    }

    #[test]
    fn font_pack_install_verifies_sha256_and_rejects_tampered_payload() {
        struct TamperedHost;
        impl Host for TamperedHost {
            fn supports_single_hop_fetch(&self) -> bool {
                true
            }
            fn fetch(&mut self, request: &FetchRequest<'_>) -> Result<weavon::FetchResponse> {
                Ok(weavon::FetchResponse {
                    status: 200,
                    final_url: request.url.into(),
                    content_type: Some("font/ttf".into()),
                    body: b"corrupted font bytes".to_vec(),
                    location: None,
                })
            }
        }
        let dir = Dir::new("fonts-tamper");
        let mut host = TamperedHost;
        let err = install_font_packs("arabic", &dir.0, false, &mut host).unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");
        assert!(!dir.0.join("DroidNaskh-Regular.ttf").exists());

        let listed = install_font_packs("list", &dir.0, false, &mut host).unwrap();
        assert!(listed.contains("cjk") && listed.contains("arabic") && listed.contains("math"));
        assert!(listed.contains("not installed"));
    }
}
