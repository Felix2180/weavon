//! `weavon init`: a starter `weavon.yaml` for a project.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use weavon::{Error, Result};

use super::args::{Arg, Args};

pub(super) const USAGE: &str = "\
Usage: weavon init [--dir DIR] [--force]

Writes a starter weavon.yaml in the current folder. The file sets HTML
output and has the profiles web, pdf and llm, which --profile NAME selects.
An existing weavon.yaml stays unchanged unless you give --force.

Options:
      --dir DIR    Write the file in DIR. Weavon makes DIR when it is missing.
      --force      Replace an existing weavon.yaml.
  -h, --help       Show this text.
";

const KNOWN: &[&str] = &["dir", "force", "help"];

/// The name of the file that `weavon init` writes.
const FILE_NAME: &str = "weavon.yaml";

/// The starter project file. Each key is one that the project file applies
/// (see `weavon::config`), so each line has an effect.
pub(super) const STARTER: &str = "\
# Weavon project settings.
#
# Weavon reads this file when it converts a file in this folder or in a
# subfolder. An option on the command line wins over a value here.
# Run weavon --print-config to see each setting and where it comes from.

to: html
standalone: true
metadata:
  lang: en

# Pick a profile with --profile NAME.
profiles:
  # A complete web page.
  #   weavon notes.md --profile web -o notes.html
  web:
    to: html
    standalone: true

  # A PDF from the built-in engine, so TeX is not necessary.
  #   weavon notes.md --profile pdf --pdf-engine=embedded -o notes.pdf
  pdf:
    to: pdf

  # Clean Markdown for language models and retrieval.
  #   weavon page.html --profile llm -o page.md
  llm:
    to: llm-markdown
    standalone: false
    clean: true
";

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("init", KNOWN, arguments);
    let mut dir = None;
    let mut force = false;
    while let Some(arg) = args.next_arg() {
        match arg {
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
    let path = match &dir {
        Some(dir) => {
            std::fs::create_dir_all(dir).map_err(|error| {
                weavon::error::io_error(&dir.to_string_lossy(), "createDirectory", &error)
            })?;
            dir.join(FILE_NAME)
        }
        None => PathBuf::from(FILE_NAME),
    };
    write_starter(&path, force)?;
    let shown = path.display();
    crate::write_stdout(
        format!(
            "Created {shown} with the profiles web, pdf and llm.\n\
             \n\
             Try these next\n  \
             weavon notes.md --profile web -o notes.html\n  \
             weavon build docs --output-dir site\n  \
             weavon doctor\n"
        )
        .as_bytes(),
    )?;
    Ok(0)
}

/// Writes [`STARTER`] to `path`. Without `force`, an existing file stops
/// the command, and the check and the write are one step, so a file that
/// appears in between is not replaced.
fn write_starter(path: &Path, force: bool) -> Result<()> {
    let shown = path.to_string_lossy();
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::App(
                format!(
                    "weavon init: {shown} already exists, so weavon init left it unchanged.\n\
                 Use --force to replace it."
                )
                .into(),
            )
        } else {
            weavon::error::io_error(&shown, "withFile", &error)
        }
    })?;
    file.write_all(STARTER.as_bytes())
        .map_err(|error| weavon::error::io_error(&shown, "withFile", &error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_starter_parses_and_has_the_three_profiles() {
        let mut host = weavon::NativeHost;
        let dir = std::env::temp_dir().join(format!("weavon-init-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, STARTER).unwrap_or_default();
        let config =
            weavon::config::load_project_config(&path.to_string_lossy(), Some("llm"), &mut host);
        let _ = std::fs::remove_dir_all(&dir);
        let config = config.unwrap_or_default();
        assert_eq!(config.available_profiles, ["llm", "pdf", "web"]);
        assert_eq!(config.to.as_deref(), Some("llm-markdown"));
        assert_eq!(config.clean, Some(true));
        assert_eq!(config.standalone, Some(false));
        assert!(
            config.unknown_key_warnings.is_empty(),
            "{:?}",
            config.unknown_key_warnings
        );
    }

    #[test]
    fn the_starter_uses_no_key_that_needs_trust() {
        for key in weavon::config::UNSAFE_KEYS {
            assert!(
                !STARTER.contains(&format!("{key}:")),
                "{key} needs --trust-config"
            );
        }
    }

    #[test]
    fn a_second_write_needs_force() {
        let dir = std::env::temp_dir().join(format!("weavon-init-force-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, "to: docx\n").unwrap_or_default();
        let refused = write_starter(&path, false);
        let kept = std::fs::read_to_string(&path).unwrap_or_default();
        let replaced = write_starter(&path, true);
        let after = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(refused, Err(Error::App(_))), "{refused:?}");
        assert_eq!(kept, "to: docx\n");
        assert!(replaced.is_ok());
        assert_eq!(after, STARTER);
    }
}
