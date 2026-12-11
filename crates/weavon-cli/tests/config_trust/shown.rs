//! The text of `weavon trust` shows each control character of a path as
//! one visible character, so that a name in the project cannot hide a line
//! of the text.

#![cfg(unix)]

use super::Work;

const NAME: &str = "a\u{1b}]0;x\u{7}\u{1b}[2K\u{1b}[8m";

const SHOWN: &str = "a\u{241b}]0;x\u{2407}\u{241b}[2K\u{241b}[8m";

fn controls(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        .collect()
}

#[test]
fn weavon_trust_shows_each_control_character_of_a_path_as_one_visible_character() {
    let work = Work::new("shown");
    let project = format!("{NAME}/p");
    work.write(&format!("{project}/weavon.yaml"), "lua-filters: [f.lua]\n");
    work.write(&format!("{project}/f.lua"), "return {}\n");
    work.write(&format!("{project}/{NAME}.lua"), "return {}\n");
    let trust = work.run(&project, &["trust"]);
    let list = work.run("", &["trust", "--list"]);
    let config = format!("{project}/weavon.yaml");
    let remove = work.run("", &["trust", "--remove", &config]);
    for (name, run) in [("trust", &trust), ("list", &list), ("remove", &remove)] {
        assert_eq!(run.code, 0, "{name}: {}", run.stderr);
        assert_eq!(controls(&run.stdout), [], "{name}: {:?}", run.stdout);
        assert!(run.stdout.contains(SHOWN), "{name}: {:?}", run.stdout);
    }
    assert!(
        trust.stdout.contains(&format!("Lua file: {SHOWN}.lua\n")),
        "{:?}",
        trust.stdout
    );
}
