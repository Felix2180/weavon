//! Installs the Git text conversion and Markdown check.

#![forbid(unsafe_code)]

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use weavon::{Error, Result};

use super::args::{Arg, Args};
use super::document::write_output;

pub(super) const USAGE: &str = "\
Usage: weavon git-setup [OPTIONS]

Configures Git textconv diffs for Office and PDF documents so `git diff`
renders readable text changes, and optionally installs a Markdown check hook.

Options:
      --global        Write configuration to the global Git config and attributes.
      --pre-commit    Install a pre-commit hook that checks staged Markdown with `weavon fmt --check`.
      --dry-run       Print the planned Git config and hook changes without writing files.
      --dir PATH      Target Git repository directory (default: current directory).
  -h, --help          Show this text.
";

const START: &str = "# weavon git-setup";
const END: &str = "# end weavon git-setup";
const PATTERNS: &[&str] = &["*.docx", "*.pptx", "*.xlsx", "*.pdf", "*.odt", "*.epub"];
const SETTINGS: &[(&str, &str)] = &[
    (
        "diff.weavon.textconv",
        "weavon extract --format markdown --",
    ),
    ("diff.weavon.cachetextconv", "true"),
];
const CHECK: &str = r#"# weavon git-setup
if command -v weavon >/dev/null 2>&1; then
    (
        tmp=$(mktemp -d) || exit 1
        trap 'rm -rf -- "$tmp"' EXIT
        git diff --cached --name-only --diff-filter=ACMR -z -- '*.md' > "$tmp/paths" || exit 1
        xargs -0 sh -c '
            tmp=$1
            shift
            for path do
                git cat-file blob ":$path" > "$tmp/content" || exit 1
                if ! weavon fmt --check < "$tmp/content" > /dev/null; then
                    printf "Check failed for staged Markdown: %s\n" "$path" >&2
                    exit 1
                fi
            done
        ' sh "$tmp" < "$tmp/paths"
    ) || exit 1
else
    echo "weavon not found on PATH; skipping markdown lint" >&2
fi
# end weavon git-setup
"#;
const ORIGINAL: &str = "pre-commit.weavon-original";

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new(
        "git-setup",
        &["global", "pre-commit", "dry-run", "dir"],
        arguments,
    );
    let (mut global, mut hook, mut dry) = (false, false, false);
    let mut dir = PathBuf::from(".");
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Positional(path) => return Err(args.extra(&path)),
            Arg::Option(name, value) => match name.as_str() {
                "--dir" => dir = PathBuf::from(args.value(&name, value)?),
                "--global" | "--pre-commit" | "--dry-run" => {
                    args.flag(&name, value)?;
                    match name.as_str() {
                        "--global" => global = true,
                        "--pre-commit" => hook = true,
                        _ => dry = true,
                    }
                }
                _ => return Err(args.unknown(&name)),
            },
        }
    }
    let scope = if global { "--global" } else { "--local" };
    let attributes = if global {
        global_attributes(&dir)?
    } else {
        PathBuf::from(git_text(&dir, &["rev-parse", "--show-toplevel"], false)?.unwrap_or_default())
            .join(".gitattributes")
    };
    let hook_path = if hook {
        Some(PathBuf::from(
            git_text(
                &dir,
                &["rev-parse", "--path-format=absolute", "--git-path", "hooks"],
                false,
            )?
            .unwrap_or_default(),
        ))
    } else {
        None
    };
    attributes_file(&attributes, dry)?;
    for &(key, value) in SETTINGS {
        if git_text(&dir, &["config", scope, "--get", key], true)?.as_deref() != Some(value) {
            if dry {
                report(&format!(
                    "git config {scope} --replace-all {key} \"{value}\"\n"
                ))?;
            } else {
                git_text(&dir, &["config", scope, "--replace-all", key, value], false)?;
            }
        }
    }
    if let Some(path) = hook_path {
        pre_commit(&path.join("pre-commit"), dry)?;
    }
    Ok(0)
}

fn report(text: &str) -> Result<()> {
    write_output(None, text.as_bytes())
}

fn git_text(dir: &Path, args: &[&str], optional: bool) -> Result<Option<String>> {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|err| weavon::error::io_error("git", "runProcess", &err))?;
    if status.success() {
        return String::from_utf8(stdout)
            .map(|text| Some(text.trim_end_matches(['\r', '\n']).to_owned()))
            .map_err(|_| Error::App("Git returned a path or setting that is not UTF-8.".into()));
    }
    if optional && status.code() == Some(1) {
        return Ok(None);
    }
    Err(Error::App(
        String::from_utf8_lossy(&stderr).trim_end().into(),
    ))
}

fn global_attributes(dir: &Path) -> Result<PathBuf> {
    if let Some(path) = git_text(
        dir,
        &[
            "config",
            "--global",
            "--path",
            "--get",
            "core.attributesFile",
        ],
        true,
    )? {
        return Ok(dir.join(path));
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|p| PathBuf::from(p).join(".config"))
        });
    config
        .map(|p| p.join("git/attributes"))
        .ok_or_else(|| Error::App("Git's global attributes directory is unavailable.".into()))
}

fn read_existing(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(path_error(path, &err)),
    }
}

fn attributes_file(path: &Path, dry: bool) -> Result<()> {
    let text = read_existing(path)?;
    let missing = PATTERNS
        .iter()
        .filter(|&&pattern| !text.lines().any(|line| diff_attr(line, pattern).is_some()))
        .map(|p| format!("{p} diff=weavon\n"))
        .collect::<String>();
    if missing.is_empty() {
        return Ok(());
    }
    let block = format!("{START}\n{missing}{END}\n");
    if dry {
        return report(&format!(
            "Add default rules at the start of {}\n{block}",
            path.display()
        ));
    }
    // Later rules can override these defaults for specific files and directories.
    let permissions = fs::metadata(path).ok().map(|meta| meta.permissions());
    replace(path, &(block + &text), permissions)
}

fn diff_attr<'a>(line: &'a str, pattern: &str) -> Option<&'a str> {
    let mut fields = line.split_whitespace();
    let field = fields.next()?;
    if field
        .strip_prefix('"')
        .and_then(|f| f.strip_suffix('"'))
        .unwrap_or(field)
        != pattern
    {
        return None;
    }
    fields
        .rev()
        .find(|attr| attr.starts_with("diff=") || matches!(*attr, "diff" | "-diff" | "!diff"))
}

fn pre_commit(path: &Path, dry: bool) -> Result<()> {
    if dry {
        return install_hook(path, true);
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| path_error(dir, &err))?;
    }
    let lock_path = path.with_extension("weavon-lock");
    let lock = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
        .map_err(|err| path_error(&lock_path, &err))?;
    let result = install_hook(path, false);
    drop(lock);
    let unlock = fs::remove_file(&lock_path).map_err(|err| path_error(&lock_path, &err));
    result.and(unlock)
}

fn hook_metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(path_error(path, &err)),
    }
}

fn install_hook(path: &Path, dry: bool) -> Result<()> {
    let original = hook_metadata(path)?;
    let mut updated = String::from("#!/bin/sh\n");
    updated.push_str(CHECK);
    let mut backup = None;
    if let Some(meta) = &original {
        if meta.is_file() {
            let bytes = fs::read(path).map_err(|err| path_error(path, &err))?;
            if let Ok(text) = std::str::from_utf8(&bytes)
                && let Some((before, check)) = text.split_once(&format!("{START}\n"))
                && let Some((_, after)) = check.split_once(&format!("{END}\n"))
                && before.starts_with("#!")
            {
                updated = format!("{before}{CHECK}{after}");
                if updated == text {
                    return Ok(());
                }
            } else {
                backup = Some(path.with_file_name(ORIGINAL));
            }
        } else if meta.is_symlink() {
            backup = Some(path.with_file_name(ORIGINAL));
        } else {
            return Err(Error::App(
                format!(
                    "The hook at {} must be a file or a symbolic link.",
                    path.display()
                )
                .into(),
            ));
        }
    }
    if let Some(backup) = &backup {
        if hook_metadata(backup)?.is_some() {
            return Err(Error::App(
                format!(
                    "Cannot preserve the hook because {} already exists.",
                    backup.display()
                )
                .into(),
            ));
        }
        updated.push_str("exec \"$(dirname -- \"$0\")/pre-commit.weavon-original\" \"$@\"\n");
        if dry {
            report(&format!(
                "Move {} to {}\n",
                path.display(),
                backup.display()
            ))?;
        }
    }
    if dry {
        return report(&format!("Install check in {}\n{CHECK}", path.display()));
    }
    let permissions = match original {
        Some(meta) if meta.is_symlink() => {
            fs::metadata(path).ok().map(|target| target.permissions())
        }
        Some(meta) => Some(meta.permissions()),
        None => None,
    };
    #[cfg(unix)]
    let permissions = permissions.or_else(|| {
        use std::os::unix::fs::PermissionsExt;
        Some(fs::Permissions::from_mode(0o755))
    });
    if let Some(backup) = &backup {
        fs::rename(path, backup).map_err(|err| path_error(path, &err))?;
    }
    if let Err(error) = replace(path, &updated, permissions) {
        if let Some(backup) = backup {
            fs::rename(backup, path).map_err(|err| path_error(path, &err))?;
        }
        return Err(error);
    }
    Ok(())
}

fn replace(path: &Path, text: &str, permissions: Option<fs::Permissions>) -> Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|err| path_error(dir, &err))?;
    }
    let tmp = path.with_extension(format!("weavon-{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|err| path_error(&tmp, &err))?;
    let result = (|| {
        file.write_all(text.as_bytes())
            .map_err(|err| path_error(&tmp, &err))?;
        drop(file);
        if let Some(permissions) = permissions {
            fs::set_permissions(&tmp, permissions).map_err(|err| path_error(&tmp, &err))?;
        }
        fs::rename(&tmp, path).map_err(|err| path_error(path, &err))
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn path_error(path: &Path, error: &io::Error) -> Error {
    weavon::error::io_error(&path.to_string_lossy(), "withFile", error)
}
