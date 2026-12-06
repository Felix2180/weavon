//! `weavon completions`: shell completion scripts for native mode.
//!
//! The scripts come from the option tables, the subcommand list and the
//! format lists of this program, so a new option or format needs no change
//! here. Weavon writes its own scripts. The scripts of Pandoc are GPL text.
//! `--bash-completion` keeps its compat-mode script.

use std::fmt::Write as _;
use weavon::ast::SortCold as _;

use weavon::{Error, Result};

use super::Subcommand;
use super::args::{Arg, Args};
use super::document::write_output;
use crate::info::{input_formats, output_formats};

pub(super) const USAGE: &str = "\
Usage: weavon completions SHELL

Prints a completion script for SHELL. SHELL is bash, zsh, fish or
powershell. The script completes the subcommands, the options, the format
names and the PDF engines.

Install:
  bash        weavon completions bash > ~/.local/share/bash-completion/completions/weavon
  zsh         weavon completions zsh > \"${fpath[1]}/_weavon\"
  fish        weavon completions fish > ~/.config/fish/completions/weavon.fish
  powershell  weavon completions powershell >> $PROFILE

Open a new shell after the install.

Options:
  -h, --help    Show this text.
";

const KNOWN: &[&str] = &["help"];

/// The shells that have a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shell {
    Bash,
    Zsh,
    Fish,
    Powershell,
}

const SHELLS: [(&str, Shell); 4] = [
    ("bash", Shell::Bash),
    ("zsh", Shell::Zsh),
    ("fish", Shell::Fish),
    ("powershell", Shell::Powershell),
];

/// The command that installs the script of each shell, as [`USAGE`] shows
/// it. `weavon setup` prints the line of the current shell.
pub(super) const INSTALL: [(&str, &str); 4] = [
    (
        "bash",
        "weavon completions bash > ~/.local/share/bash-completion/completions/weavon",
    ),
    ("zsh", "weavon completions zsh > \"${fpath[1]}/_weavon\""),
    (
        "fish",
        "weavon completions fish > ~/.config/fish/completions/weavon.fish",
    ),
    ("powershell", "weavon completions powershell >> $PROFILE"),
];

/// What an option takes after its name.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    /// A flag, or an option whose value can only follow `=`.
    None,
    /// A file or a folder.
    Path,
    /// Text that the script cannot complete.
    Text,
    /// One word of a fixed list.
    Words(Vec<&'static str>),
}

/// One option with all its spellings (`-f`, `--from`, `-r`, `--read`).
#[derive(Debug)]
struct Flag {
    names: Vec<String>,
    value: Value,
}

/// The things that the scripts complete.
struct Model {
    commands: Vec<(&'static str, &'static str)>,
    flags: Vec<Flag>,
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("completions", KNOWN, arguments);
    let mut shell = None;
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, _) => return Err(args.unknown(&name)),
            Arg::Positional(word) if shell.is_none() => shell = Some(parse_shell(&word)?),
            Arg::Positional(word) => return Err(args.extra(&word)),
        }
    }
    let shell = shell.ok_or_else(|| {
        Error::Option(
            "weavon completions: a SHELL is necessary (bash, zsh, fish or powershell).\n\
             Try weavon completions --help for more information."
                .into(),
        )
    })?;
    write_output(None, script(shell, &model()).as_bytes())?;
    Ok(0)
}

fn parse_shell(word: &str) -> Result<Shell> {
    SHELLS
        .iter()
        .find(|(name, _)| *name == word)
        .map(|(_, shell)| *shell)
        .ok_or_else(|| {
            Error::Option(format!(
                "weavon completions: unknown shell '{word}'. Use bash, zsh, fish or powershell.\n\
                 Try weavon completions --help for more information."
            ).into())
        })
}

fn sorted(
    first: impl IntoIterator<Item = &'static str>,
    second: &[&'static str],
) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = first.into_iter().chain(second.iter().copied()).collect();
    names.sort_cold();
    names.dedup();
    names
}

/// Returns the completion of the value of an option.
fn value_of(long: &str, arg: Option<&'static str>) -> Value {
    match long {
        "from" => {
            return Value::Words(sorted(
                input_formats(),
                weavon::formats::native_reader_names(),
            ));
        }
        "to" => {
            return Value::Words(sorted(
                output_formats(),
                weavon::formats::native_writer_names(),
            ));
        }
        "pdf-engine" => {
            return Value::Words(sorted(
                weavon_pdf::PDF_ENGINES.iter().copied(),
                &[weavon_pdf::EMBEDDED_ENGINE],
            ));
        }
        _ => {}
    }
    match arg {
        None => Value::None,
        Some("FILE" | "PATH" | "SCRIPTPATH" | "STYLE|FILE" | "DIRECTORY" | "DIR") => Value::Path,
        Some(words)
            if words.contains('|')
                && words.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b"|-.".contains(&b)
                }) =>
        {
            Value::Words(words.split('|').collect())
        }
        Some(_) => Value::Text,
    }
}

fn model() -> Model {
    let mut commands: Vec<(&'static str, &'static str)> = Subcommand::ALL
        .iter()
        .map(|command| (command.name(), command.summary()))
        .collect();
    if cfg!(feature = "server") {
        commands.push(super::SERVER);
    }
    let mut flags = vec![Flag {
        names: vec!["--compat".to_owned()],
        value: Value::Words(vec!["native", "pandoc-3.14", "pandoc-3.13"]),
    }];
    for def in crate::opts::OPTIONS {
        let arg = match def.arg() {
            crate::opts::Arg::Required(name) => Some(name),
            crate::opts::Arg::None | crate::opts::Arg::Optional(_) => None,
        };
        let names = def
            .short()
            .chars()
            .map(|c| format!("-{c}"))
            .chain(def.long_names().map(|name| format!("--{name}")))
            .collect();
        let value = value_of(def.first_long(), arg);
        flags.push(Flag { names, value });
    }
    for def in crate::native::NATIVE_OPTIONS {
        let names = def
            .short
            .map(|c| format!("-{c}"))
            .into_iter()
            .chain(std::iter::once(format!("--{}", def.long)))
            .collect();
        // An optional argument comes only after `=`, so the next word is
        // not its value.
        let value = if def.optional {
            Value::None
        } else {
            value_of(def.long, def.value)
        };
        flags.push(Flag { names, value });
    }
    Model { commands, flags }
}

fn script(shell: Shell, model: &Model) -> String {
    match shell {
        Shell::Bash => bash(model),
        Shell::Zsh => zsh(model),
        Shell::Fish => fish(model),
        Shell::Powershell => powershell(model),
    }
}

fn shell_names() -> String {
    SHELLS.map(|(name, _)| name).join(" ")
}

fn all_names(model: &Model) -> String {
    let names: Vec<&str> = model
        .flags
        .iter()
        .flat_map(|flag| flag.names.iter().map(String::as_str))
        .collect();
    names.join(" ")
}

fn command_names(model: &Model) -> String {
    let names: Vec<&str> = model.commands.iter().map(|(name, _)| *name).collect();
    names.join(" ")
}

fn bash(model: &Model) -> String {
    let mut cases = String::new();
    let mut takes_value = Vec::new();
    for flag in &model.flags {
        match &flag.value {
            Value::None => {}
            Value::Path | Value::Text => takes_value.extend(flag.names.iter().map(String::as_str)),
            Value::Words(words) => {
                let _ = writeln!(
                    cases,
                    "        {}) words=\"{}\" ;;",
                    flag.names.join("|"),
                    words.join(" ")
                );
            }
        }
    }
    let _ = writeln!(cases, "        {}) return 0 ;;", takes_value.join("|"));
    format!(
        r#"# Bash completion for weavon. Generated by `weavon completions bash`.
_weavon() {{
    local cur="${{COMP_WORDS[COMP_CWORD]}}"
    local prev=""
    local option=""
    local prefix=""
    local inline=0
    local words=""
    if (( COMP_CWORD > 0 )); then
        prev="${{COMP_WORDS[COMP_CWORD-1]}}"
    fi
    if [[ "$cur" == "=" ]]; then
        option="$prev"
        cur=""
        inline=1
    elif [[ "$prev" == "=" ]] && (( COMP_CWORD > 1 )); then
        option="${{COMP_WORDS[COMP_CWORD-2]}}"
        inline=1
    elif [[ "$cur" == --*=* ]]; then
        option="${{cur%%=*}}"
        prefix="$option="
        cur="${{cur#*=}}"
        inline=1
    else
        option="$prev"
    fi
    COMPREPLY=()
    case "$option" in
{cases}    esac
    if [[ -n "$words" ]]; then
        COMPREPLY=( $(compgen -P "$prefix" -W "$words" -- "$cur") )
        return 0
    fi
    if (( inline )); then
        return 0
    fi
    if [[ "$cur" == -* ]]; then
        COMPREPLY=( $(compgen -W "{options}" -- "$cur") )
        return 0
    fi
    if (( COMP_CWORD == 1 )); then
        COMPREPLY=( $(compgen -W "{commands}" -- "$cur") )
    elif (( COMP_CWORD == 2 )) && [[ "${{COMP_WORDS[1]}}" == completions ]]; then
        COMPREPLY=( $(compgen -W "{shells}" -- "$cur") )
    fi
    return 0
}}
complete -o default -F _weavon weavon
"#,
        options = all_names(model),
        commands = command_names(model),
        shells = shell_names(),
    )
}

fn zsh(model: &Model) -> String {
    let mut commands = String::new();
    for (name, summary) in &model.commands {
        let _ = writeln!(commands, "    '{name}:{summary}'");
    }
    let mut cases = String::new();
    let mut paths = Vec::new();
    let mut texts = Vec::new();
    for flag in &model.flags {
        match &flag.value {
            Value::None => {}
            Value::Path => paths.extend(flag.names.iter().map(String::as_str)),
            Value::Text => texts.extend(flag.names.iter().map(String::as_str)),
            Value::Words(words) => {
                let _ = writeln!(
                    cases,
                    "    ({}) compadd -- {}; return ;;",
                    flag.names.join("|"),
                    words.join(" ")
                );
            }
        }
    }
    let _ = writeln!(cases, "    ({}) _files; return ;;", paths.join("|"));
    let _ = writeln!(cases, "    ({}) return 0 ;;", texts.join("|"));
    format!(
        r#"#compdef weavon
# Zsh completion for weavon. Generated by `weavon completions zsh`.

_weavon() {{
  local -a commands
  commands=(
{commands}  )
  local option=${{words[CURRENT-1]}}
  if [[ $PREFIX == --*=* ]]; then
    option=${{PREFIX%%=*}}
    compset -P '*='
  fi
  case $option in
{cases}  esac
  if [[ $PREFIX == -* ]]; then
    compadd -- {options}
    return
  fi
  if (( CURRENT == 2 )); then
    _describe -t commands 'weavon command' commands
  elif (( CURRENT == 3 )) && [[ ${{words[2]}} == completions ]]; then
    compadd -- {shells}
    return
  fi
  _files
}}

if [[ ${{funcstack[1]}} == _weavon ]]; then
  _weavon "$@"
else
  compdef _weavon weavon
fi
"#,
        options = all_names(model),
        shells = shell_names(),
    )
}

fn fish(model: &Model) -> String {
    let mut text =
        String::from("# Fish completion for weavon. Generated by `weavon completions fish`.\n");
    for (name, summary) in &model.commands {
        let _ = writeln!(
            text,
            "complete -c weavon -n __fish_use_subcommand -a {name} -d '{summary}'"
        );
    }
    let _ = writeln!(
        text,
        "complete -c weavon -n '__fish_seen_subcommand_from completions' -f -a '{}'",
        shell_names()
    );
    for flag in &model.flags {
        text.push_str("complete -c weavon");
        for name in &flag.names {
            match name.strip_prefix("--") {
                Some(long) => {
                    let _ = write!(text, " -l {long}");
                }
                None => {
                    let _ = write!(text, " -s {}", &name[1..]);
                }
            }
        }
        match &flag.value {
            Value::None => {}
            Value::Path => text.push_str(" -r -F"),
            Value::Text => text.push_str(" -x"),
            Value::Words(words) => {
                let _ = write!(text, " -x -a '{}'", words.join(" "));
            }
        }
        text.push('\n');
    }
    text
}

fn powershell_list(words: &[&str]) -> String {
    let quoted: Vec<String> = words.iter().map(|word| format!("'{word}'")).collect();
    format!("@({})", quoted.join(", "))
}

fn powershell(model: &Model) -> String {
    let mut commands = String::new();
    for (name, summary) in &model.commands {
        let _ = writeln!(commands, "        '{name}' = '{summary}'");
    }
    let names: Vec<&str> = model
        .flags
        .iter()
        .flat_map(|flag| flag.names.iter().map(String::as_str))
        .collect();
    let mut cases = String::new();
    for flag in &model.flags {
        let names = powershell_list(&flag.names.iter().map(String::as_str).collect::<Vec<_>>());
        match &flag.value {
            Value::None => {}
            Value::Path | Value::Text => {
                let _ = writeln!(cases, "        {{ $_ -cin {names} }} {{ return }}");
            }
            Value::Words(words) => {
                let _ = writeln!(
                    cases,
                    "        {{ $_ -cin {names} }} {{ $candidates = {}; break }}",
                    powershell_list(words)
                );
            }
        }
    }
    format!(
        r#"# PowerShell completion for weavon. Generated by `weavon completions powershell`.
Register-ArgumentCompleter -Native -CommandName 'weavon', 'weavon.exe' -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $commands = [ordered]@{{
{commands}    }}
    $options = {options}
    $elements = @($commandAst.CommandElements |
        Where-Object {{ $_.Extent.EndOffset -le $cursorPosition }} |
        ForEach-Object {{ $_.ToString() }})
    if ($wordToComplete -ne '' -and $elements.Count -gt 1) {{
        $elements = @($elements | Select-Object -SkipLast 1)
    }}
    $previous = if ($elements.Count -gt 0) {{ $elements[-1] }} else {{ '' }}
    $current = $wordToComplete
    $prefix = ''
    $inline = $false
    if ($wordToComplete -match '^(--[^=]+)=(.*)$') {{
        $previous = $Matches[1]
        $prefix = "$($Matches[1])="
        $current = $Matches[2]
        $inline = $true
    }}
    $candidates = $null
    switch -CaseSensitive ($previous) {{
{cases}    }}
    if ($null -eq $candidates) {{
        if ($inline) {{ return }}
        if ($current.StartsWith('-')) {{
            $candidates = $options
        }} elseif ($elements.Count -eq 1) {{
            $candidates = @($commands.Keys)
        }} elseif ($elements.Count -eq 2 -and $elements[1] -ceq 'completions') {{
            $candidates = {shells}
        }} else {{
            return
        }}
    }}
    $candidates | Where-Object {{ $_ -clike "$current*" }} | ForEach-Object {{
        $tip = if ($commands.Contains($_)) {{ $commands[$_] }} else {{ $_ }}
        [System.Management.Automation.CompletionResult]::new("$prefix$_", $_, 'ParameterValue', $tip)
    }}
}}
"#,
        options = powershell_list(&names),
        shells = powershell_list(&SHELLS.map(|(name, _)| name)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag<'a>(model: &'a Model, name: &str) -> &'a Flag {
        model
            .flags
            .iter()
            .find(|flag| flag.names.iter().any(|n| n == name))
            .unwrap_or_else(|| panic!("{name} is in the model"))
    }

    #[test]
    fn the_model_maps_option_values_to_completions() {
        let model = model();
        let Value::Words(inputs) = &flag(&model, "--from").value else {
            panic!("--from completes words");
        };
        assert!(inputs.contains(&"markdown") && inputs.contains(&"obsidian"));
        let Value::Words(outputs) = &flag(&model, "-t").value else {
            panic!("-t completes words");
        };
        assert!(outputs.contains(&"html5") && outputs.contains(&"llm-markdown"));
        let Value::Words(engines) = &flag(&model, "--pdf-engine").value else {
            panic!("--pdf-engine completes words");
        };
        assert!(engines.contains(&"embedded") && engines.contains(&"typst"));
        assert_eq!(
            flag(&model, "--compat").value,
            Value::Words(vec!["native", "pandoc-3.14", "pandoc-3.13"])
        );
        assert_eq!(
            flag(&model, "--diagnostics").value,
            Value::Words(vec!["human", "json", "sarif"])
        );
        assert_eq!(flag(&model, "-o").value, Value::Path);
        assert_eq!(flag(&model, "--lua-filter").value, Value::Path);
        assert_eq!(flag(&model, "-M").value, Value::Text);
        for name in [
            "--clean",
            "--main-content",
            "--math-svg",
            "-C",
            "--citeproc",
            "--sandbox",
        ] {
            assert_eq!(flag(&model, name).value, Value::None, "{name}");
        }
        assert_eq!(flag(&model, "-f").names, ["-f", "-r", "--from", "--read"]);
    }

    #[test]
    fn each_script_names_each_command_and_option() {
        let model = model();
        for (_, shell) in SHELLS {
            let text = script(shell, &model);
            for word in [
                "build",
                "watch",
                "doctor",
                "completions",
                "from",
                "pdf-engine",
            ] {
                assert!(text.contains(word), "{shell:?}: {word}");
            }
            assert!(text.contains("markdown_strict"), "{shell:?}");
            assert!(
                !text.contains("pandoc ") && !text.contains("_pandoc"),
                "{shell:?}"
            );
        }
        assert_eq!(parse_shell("zsh").ok(), Some(Shell::Zsh));
        assert!(parse_shell("tcsh").is_err());
    }

    #[test]
    fn the_usage_shows_each_install_command() {
        for (shell, command) in INSTALL {
            assert!(parse_shell(shell).is_ok(), "{shell}");
            assert!(
                USAGE.contains(&format!("  {shell:<12}{command}\n")),
                "{shell}"
            );
        }
    }
}
