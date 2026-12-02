//! `weavon build` and `--output-dir`: a parallel batch conversion (ADR 34
//! items 5 and 6).
//!
//! The inputs are files, folders and glob patterns (`*`, `?` and `**`). A
//! folder gives each document file in it and in its subfolders. The batch
//! mirrors the tree of each input under the output folder, gives each output
//! the file extension of the output format, and converts the files on
//! `--jobs` threads. Each file has the full conversion of the command line.
//!
//! The workers share one [`BatchCache`], so a template, a CSL style or a
//! bibliography that each file uses is read from the disk one time.
//!
//! The folder walk does not follow a link to a folder, so a link loop
//! cannot stop it. Two inputs with one output path stop the batch before
//! any conversion starts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use weavon::ast::{Block, MetaValue, Pandoc};
use weavon::cache::{BatchCache, CachedHost};
use weavon::rag::{LlmsEntry, clean_ast_for_llm, render_llms_txt};
use weavon::{
    CompatMode, Error, FormatSpec, Output, Result, ScopedNativeHost, WriterOptions,
    default_extensions, formats, shared::stringify,
};

use super::document::{native_context, note};
use crate::settings::Settings;

pub(super) const USAGE: &str = "\
Usage: weavon build [INPUTS...] --output-dir DIR [OPTIONS]

Converts files, folders and glob patterns (*, ?, **) in parallel. The
output folder mirrors the input tree, and each output file gets the
extension of the output format. `weavon INPUTS --output-dir DIR` does the
same. Each conversion option of weavon applies to each file.

Options:
      --output-dir DIR     The output folder.
  -f, --from FORMAT        The input format. The default comes from each
                           file extension.
  -t, --to FORMAT          The output format. The default is html.
  -j, --jobs N             The number of threads. The default is the number
                           of processors, up to 8.
      --keep-going         Convert the other files after a failure.
      --emit-llms-txt      Write llms.txt and llms-full.txt in DIR.
      --profile NAME       Use a profile of weavon.yaml.
      --clean              Remove raw HTML, attributes and wrappers.
      --main-content       Keep only the main article of HTML input.
      --base-url URL       Resolve relative links and images against URL.
  -s, --standalone         Write complete documents.
  -h, --help               Show this text.
";

/// The largest default number of threads.
const MAX_DEFAULT_JOBS: usize = 8;

/// Returns `true` for file extensions that a folder walk takes as documents.
fn is_document_extension(ext: &str) -> bool {
    matches!(
        ext,
        "adoc"
            | "asciidoc"
            | "dj"
            | "docx"
            | "dokuwiki"
            | "epub"
            | "fb2"
            | "htm"
            | "html"
            | "ipynb"
            | "latex"
            | "ltx"
            | "markdown"
            | "md"
            | "mdown"
            | "mdwn"
            | "mkd"
            | "mkdn"
            | "muse"
            | "odt"
            | "opml"
            | "org"
            | "rst"
            | "rtf"
            | "t2t"
            | "tex"
            | "textile"
            | "typ"
            | "wiki"
            | "xhtml"
    )
}

/// One file of the batch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    /// The input path.
    input: String,
    /// The path of the input below its root, with `/` separators.
    relative: String,
}

/// The result of one file.
struct Done {
    error: Option<String>,
    llms: Option<LlmsEntry>,
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let has_output_dir = arguments
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--output-dir" || arg.starts_with("--output-dir="));
    if !has_output_dir {
        return Err(Error::Option(
            "weavon build: give the output folder with --output-dir DIR.\nTry weavon build --help for more information."
                .into(),
        ));
    }
    crate::run_native("weavon", arguments)
}

/// Converts each input of a batch with the settings of the command line.
/// `settings.native.output_dir` is the output folder.
///
/// # Errors
///
/// An input that does not exist, or no input, gives [`Error::Option`]. A
/// failed file does not give an error: it gives exit code 1.
pub fn run_conversion_batch(settings: Settings, inputs: Vec<String>) -> Result<i32> {
    let started = Instant::now();
    let output_dir = settings.native.output_dir.clone().unwrap_or_default();
    let mut inputs = inputs;
    if let Some(files) = &settings.input_files {
        inputs.splice(0..0, files.iter().cloned());
    }
    let jobs = expand_inputs(&inputs, Path::new(&output_dir))?;
    if jobs.is_empty() {
        return Err(Error::Option(
            "weavon: the batch has no input files.".into(),
        ));
    }
    let to = settings.to.clone().unwrap_or_else(|| "html".to_owned());
    let format = crate::convert::native_format_spec(&to)
        .unwrap_or_else(|| FormatSpec::parse(&to))
        .name;
    let extension = output_extension(&format);
    let outputs: Vec<String> = jobs
        .iter()
        .map(|job| output_path(&output_dir, &job.relative, extension))
        .collect();
    check_collisions(&jobs, &outputs)?;
    let threads = settings
        .native
        .jobs
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(1, std::num::NonZeroUsize::get)
                .min(MAX_DEFAULT_JOBS)
        })
        .clamp(1, jobs.len());
    // The workers share each file that more than one conversion reads,
    // such as a template, a CSL style or a bibliography (ADR 32).
    let cache = BatchCache::new();
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let results: Vec<Mutex<Option<Done>>> = jobs.iter().map(|_| Mutex::new(None)).collect();
    let worker = || {
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(index) else {
                return;
            };
            let done = convert_one(&settings, job, &to, &outputs[index], &cache);
            if done.error.is_some() && !settings.native.keep_going {
                stop.store(true, Ordering::Relaxed);
            }
            if let Ok(mut slot) = results[index].lock() {
                *slot = Some(done);
            }
        }
    };
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .stack_size(crate::CONVERSION_STACK_BYTES)
                    .spawn_scoped(scope, worker)
                    .ok()
            })
            .collect();
        for handle in handles {
            let _ = handle.join();
        }
    });
    let mut converted = 0;
    let mut failed = 0;
    let mut entries = Vec::new();
    for (job, slot) in jobs.iter().zip(results) {
        match slot.into_inner().ok().flatten() {
            Some(Done { error: None, llms }) => {
                converted += 1;
                entries.extend(llms);
            }
            Some(Done {
                error: Some(error), ..
            }) => {
                failed += 1;
                note(&format!("{}: {}", job.input, error.trim_end()));
            }
            None => {}
        }
    }
    if settings.native.emit_llms_txt {
        write_llms_txt(&output_dir, &entries)?;
    }
    note(&format!(
        "Converted {converted}/{} files ({failed} failed) in {} ms",
        jobs.len(),
        started.elapsed().as_millis()
    ));
    Ok(i32::from(failed > 0 || converted < jobs.len()))
}

fn convert_one(
    settings: &Settings,
    job: &Job,
    to: &str,
    output: &str,
    cache: &Arc<BatchCache>,
) -> Done {
    let mut file_settings = settings.clone();
    file_settings.input_files = None;
    file_settings.output_file = Some(output.to_owned());
    file_settings.to = Some(to.to_owned());
    file_settings.native.output_dir = None;
    let mut document = None;
    let capture = settings.native.emit_llms_txt.then_some(&mut document);
    let hooks = crate::convert::RunHooks {
        capture,
        output: None,
        // Each worker has its own working directory and environment, so a
        // filter of one worker does not change the paths of another worker.
        host: Some(Box::new(CachedHost::new(
            ScopedNativeHost::new(),
            Arc::clone(cache),
        ))),
        process_exits: false,
    };
    if let Err(error) = crate::convert::run_with(file_settings, vec![job.input.clone()], hooks) {
        return Done {
            error: Some(error.to_string()),
            llms: None,
        };
    }
    let llms = match document {
        Some(document) => match llms_entry(settings, job, output, document) {
            Ok(entry) => Some(entry),
            Err(error) => {
                return Done {
                    error: Some(error.to_string()),
                    llms: None,
                };
            }
        },
        None => None,
    };
    Done { error: None, llms }
}

/// Writes the document of the conversion again as clean Markdown for
/// `llms-full.txt`. The file is not read a second time.
fn llms_entry(
    settings: &Settings,
    job: &Job,
    output: &str,
    mut document: Pandoc,
) -> Result<LlmsEntry> {
    clean_ast_for_llm(&mut document, settings.native.base_url.as_deref());
    let writer = formats::writer_with_mode("llm-markdown", CompatMode::Native)
        .ok_or_else(|| Error::UnknownWriter("llm-markdown".into()))?;
    let mut options = WriterOptions::default();
    options.extensions = default_extensions("llm-markdown");
    options.native_features = true;
    let markdown = match writer.write(&document, &options, &mut native_context())? {
        Output::Text(text) => text.into_string(),
        Output::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let title = match document.meta.0.get("title") {
        Some(MetaValue::MetaInlines(inlines)) => stringify(inlines).into_string(),
        Some(MetaValue::MetaString(text)) => text.to_string(),
        _ => document
            .blocks
            .iter()
            .find_map(|block| match block {
                Block::Header(b) => {
                    let (_, _, inlines) = &**b;
                    Some(stringify(inlines).into_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| file_stem(&job.relative).to_owned()),
    };
    let url = Path::new(output)
        .strip_prefix(settings.native.output_dir.as_deref().unwrap_or_default())
        .map_or_else(|_| output.to_owned(), slash_path);
    Ok(LlmsEntry {
        title,
        url,
        description: None,
        markdown,
    })
}

/// Fails when two inputs have one output path. The check ignores the case
/// of letters, because many file systems do.
fn check_collisions(jobs: &[Job], outputs: &[String]) -> Result<()> {
    let mut seen: HashMap<String, &Job> = HashMap::new();
    for (job, output) in jobs.iter().zip(outputs) {
        if let Some(first) = seen.insert(output.to_lowercase(), job) {
            return Err(Error::Option(format!(
                "weavon: the inputs '{}' and '{}' both give the output '{output}'. Rename one input or convert them in two runs.",
                first.input, job.input
            ).into()));
        }
    }
    Ok(())
}

fn write_llms_txt(output_dir: &str, entries: &[LlmsEntry]) -> Result<()> {
    let site = Path::new(output_dir).file_name().map_or_else(
        || "Documentation".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let (index, full) = render_llms_txt(&site, None, entries);
    for (name, text) in [("llms.txt", index), ("llms-full.txt", full)] {
        let path = Path::new(output_dir).join(name);
        std::fs::create_dir_all(output_dir)
            .and_then(|()| std::fs::write(&path, text))
            .map_err(|error| {
                weavon::error::io_error(&path.to_string_lossy(), "withFile", &error)
            })?;
    }
    Ok(())
}

fn file_stem(relative: &str) -> &str {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn slash_path(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Returns the output path of a file: the output folder, the relative path,
/// and the extension of the output format in place of the input extension.
/// The path uses `/` on every platform, as the relative paths do.
fn output_path(output_dir: &str, relative: &str, extension: &str) -> String {
    let stem = match relative.rsplit_once('.') {
        Some((stem, _)) if !stem.ends_with('/') && !stem.is_empty() => stem,
        _ => relative,
    };
    join(output_dir, &format!("{stem}.{extension}"))
}

/// Returns the file extension for an output format.
fn output_extension(format: &str) -> &str {
    match format {
        "html" | "html4" | "html5" | "revealjs" | "s5" | "slidy" | "slideous" | "dzslides"
        | "chunkedhtml" => "html",
        "markdown" | "markdown_strict" | "markdown_phpextra" | "markdown_github"
        | "markdown_mmd" | "gfm" | "commonmark" | "commonmark_x" | "llm-markdown" | "mkdocs-md"
        | "hugo-md" | "starlight-md" | "myst-md" | "markua" => "md",
        "docusaurus-mdx" => "mdx",
        "latex" | "beamer" | "context" => "tex",
        "plain" | "ansi" => "txt",
        "epub" | "epub2" | "epub3" => "epub",
        "typst" => "typ",
        "asciidoc" | "asciidoctor" | "asciidoc_legacy" => "adoc",
        "mediawiki" => "wiki",
        "man" => "1",
        "texinfo" => "texi",
        "docbook"
        | "docbook4"
        | "docbook5"
        | "jats"
        | "jats_archiving"
        | "jats_articleauthoring"
        | "jats_publishing"
        | "tei" => "xml",
        other => other,
    }
}

/// Expands the inputs to files. A folder gives its document files; a glob
/// pattern gives the files that match it.
fn expand_inputs(inputs: &[String], output_dir: &Path) -> Result<Vec<Job>> {
    let skip = std::fs::canonicalize(output_dir).ok();
    let mut jobs = Vec::new();
    // The file inputs, by job index. They keep their path below the
    // longest common folder of all file inputs.
    let mut files: Vec<(usize, String)> = Vec::new();
    for input in inputs {
        if input.contains(['*', '?']) {
            let (base, pattern) = split_glob(input);
            let mut found = Vec::new();
            walk(Path::new(&base), "", skip.as_deref(), &mut found);
            let pattern: Vec<&str> = pattern.split('/').filter(|part| !part.is_empty()).collect();
            for relative in found {
                let parts: Vec<&str> = relative.split('/').collect();
                if glob_match(&pattern, &parts) {
                    jobs.push(Job {
                        input: join(&base, &relative),
                        relative,
                    });
                }
            }
            continue;
        }
        let path = Path::new(input);
        if path.is_dir() {
            let mut found = Vec::new();
            walk(path, "", skip.as_deref(), &mut found);
            for relative in found {
                if has_document_extension(&relative) {
                    jobs.push(Job {
                        input: join(input, &relative),
                        relative,
                    });
                }
            }
        } else if path.is_file() {
            files.push((jobs.len(), input.clone()));
            jobs.push(Job {
                input: input.clone(),
                relative: String::new(),
            });
        } else {
            return Err(Error::Option(format!(
                "weavon: the input '{input}' is not a file, a folder or a glob pattern that matches files."
            ).into()));
        }
    }
    for ((index, _), relative) in files.iter().zip(relative_paths(&files)) {
        jobs[*index].relative = relative;
    }
    let mut unique = std::collections::HashSet::new();
    jobs.retain(|job| unique.insert(lexical_path(&job.input)));
    Ok(jobs)
}

/// Returns an absolute path with no `.` or `..` parts and `/` separators.
fn lexical_path(path: &str) -> Vec<String> {
    let path = Path::new(path);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut parts: Vec<String> = Vec::new();
    for component in absolute.components() {
        match component {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    parts
}

/// Returns the path of each file below the longest common folder of the
/// files, for example `sub1/x.md` and `sub2/x.md` for the inputs
/// `docs/sub1/x.md` and `docs/sub2/x.md`.
fn relative_paths(files: &[(usize, String)]) -> Vec<String> {
    let paths: Vec<Vec<String>> = files.iter().map(|(_, input)| lexical_path(input)).collect();
    let common = paths.first().map_or(0, |first| {
        let folder = &first[..first.len().saturating_sub(1)];
        paths.iter().fold(folder.len(), |count, path| {
            folder
                .iter()
                .zip(path.iter().take(path.len().saturating_sub(1)))
                .take(count)
                .take_while(|(a, b)| a == b)
                .count()
        })
    });
    paths
        .iter()
        .map(|path| path.get(common..).unwrap_or_default().join("/"))
        .collect()
}

fn join(base: &str, relative: &str) -> String {
    if base.is_empty() || base == "." {
        relative.to_owned()
    } else {
        format!("{}/{relative}", base.trim_end_matches('/'))
    }
}

fn has_document_extension(relative: &str) -> bool {
    file_extension(relative)
        .is_some_and(|extension| is_document_extension(&extension.to_ascii_lowercase()))
}

fn file_extension(relative: &str) -> Option<&str> {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    name.rsplit_once('.').map(|(_, extension)| extension)
}

/// Splits a glob pattern into the folder before the first wildcard and the
/// pattern after it.
fn split_glob(input: &str) -> (String, String) {
    let parts: Vec<&str> = input.split('/').collect();
    let first = parts
        .iter()
        .position(|part| part.contains(['*', '?']))
        .unwrap_or(parts.len());
    let base = parts[..first].join("/");
    let base = if base.is_empty() && input.starts_with('/') {
        "/".to_owned()
    } else if base.is_empty() {
        ".".to_owned()
    } else {
        base
    };
    (base, parts[first..].join("/"))
}

/// Adds the relative path of each file below `dir`, sorted, to `found`.
/// Hidden entries, the output folder and links to folders are skipped.
fn walk(dir: &Path, prefix: &str, skip: Option<&Path>, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(String, PathBuf, std::fs::FileType)> = entries
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            // `file_type` does not follow a symbolic link.
            let kind = entry.file_type().ok()?;
            Some((
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
                kind,
            ))
        })
        .filter(|(name, _, _)| !name.starts_with('.'))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path, kind) in entries {
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if kind.is_symlink() {
            // A link to a file counts. A link to a folder is skipped, so a
            // loop such as `sub/up -> ..` cannot stop the walk.
            if path.is_file() {
                found.push(relative);
            }
        } else if kind.is_dir() {
            let is_output = skip
                .is_some_and(|skip| std::fs::canonicalize(&path).is_ok_and(|path| path == skip));
            if !is_output {
                walk(&path, &relative, skip, found);
            }
        } else if kind.is_file() {
            found.push(relative);
        }
    }
}

/// Matches path segments against pattern segments. `**` matches zero or
/// more segments.
fn glob_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| glob_match(rest, &path[skip..])),
        Some((first, rest)) => path
            .split_first()
            .is_some_and(|(segment, tail)| segment_match(first, segment) && glob_match(rest, tail)),
    }
}

/// Matches one segment: `*` matches any characters and `?` one character.
fn segment_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_segments_and_double_stars() {
        let matches = |pattern: &str, path: &str| {
            let pattern: Vec<&str> = pattern.split('/').collect();
            let path: Vec<&str> = path.split('/').collect();
            glob_match(&pattern, &path)
        };
        assert!(matches("*.md", "a.md"));
        assert!(!matches("*.md", "sub/a.md"));
        assert!(matches("**/*.md", "a.md"));
        assert!(matches("**/*.md", "x/y/a.md"));
        assert!(matches("x/**", "x/y/z"));
        assert!(matches("a?c.md", "abc.md"));
        assert!(!matches("a?c.md", "ac.md"));
        assert!(!matches("*.md", "a.html"));
        assert!(segment_match("*a*b*", "xaybz"));
        assert!(!segment_match("*a*b", "xaybz"));
    }

    #[test]
    fn globs_split_at_the_first_wildcard() {
        assert_eq!(
            split_glob("docs/**/*.md"),
            ("docs".to_owned(), "**/*.md".to_owned())
        );
        assert_eq!(split_glob("*.md"), (".".to_owned(), "*.md".to_owned()));
        assert_eq!(split_glob("/a/*"), ("/a".to_owned(), "*".to_owned()));
    }

    #[test]
    fn outputs_mirror_the_tree_with_the_format_extension() {
        assert_eq!(output_path("out", "sub/a.md", "html"), "out/sub/a.html");
        assert_eq!(output_path("out", "README", "md"), "out/README.md");
        assert_eq!(output_extension("docusaurus-mdx"), "mdx");
        assert_eq!(output_extension("latex"), "tex");
        assert_eq!(output_extension("docx"), "docx");
        assert_eq!(output_extension("gfm"), "md");
    }
}
