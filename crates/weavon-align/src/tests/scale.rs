//! Step counts of the link: four times the input takes at most five times
//! the steps, for each input kind that the reviews named.

use super::*;
use crate::link;

fn steps(src: &[S], filtered: &[S]) -> usize {
    let fixture = source(src);
    let filtered = tree(filtered);
    link(&fixture.built.scene, &filtered, u64::MAX).steps
}

fn words(keys: impl IntoIterator<Item = String>) -> Vec<S> {
    keys.into_iter().map(|k| p(&k)).collect()
}

fn check_scaling(name: &str, sizes: [usize; 4], make: impl Fn(usize) -> (Vec<S>, Vec<S>)) {
    let counts: Vec<usize> = sizes
        .iter()
        .map(|&n| {
            let (src, filtered) = make(n);
            steps(&src, &filtered)
        })
        .collect();
    for pair in counts.windows(2) {
        let ratio = pair[1] as f64 / pair[0] as f64;
        assert!(ratio <= 5.0, "{name}: steps {counts:?}, ratio {ratio:.2}");
    }
    eprintln!("{name}: sizes {sizes:?} steps {counts:?}");
}

const SIZES: [usize; 4] = [250, 1000, 4000, 16000];

#[test]
fn half_removed_scales_linearly() {
    check_scaling("half_removed_unique", SIZES, |n| {
        (
            words((0..n).map(|i| format!("w{i}"))),
            words((0..n).step_by(2).map(|i| format!("w{i}"))),
        )
    });
}

#[test]
fn all_changed_scales_linearly() {
    check_scaling("all_changed_unique", SIZES, |n| {
        (
            words((0..n).map(|i| format!("w{i}"))),
            words((n..2 * n).map(|i| format!("w{i}"))),
        )
    });
}

#[test]
fn alternating_with_the_first_removed_scales_linearly() {
    check_scaling("alternating_first_removed", SIZES, |n| {
        (
            words((0..n).map(|i| format!("w{}", i % 2))),
            words((1..n).map(|i| format!("w{}", i % 2))),
        )
    });
}

#[test]
fn first_and_last_changed_scales_linearly() {
    check_scaling("first_and_last_changed", SIZES, |n| {
        let mut tree: Vec<String> = vec!["first".into()];
        tree.extend((1..n - 1).map(|i| format!("w{i}")));
        tree.push("last".into());
        (words((0..n).map(|i| format!("w{i}"))), words(tree))
    });
}

#[test]
fn the_reviewers_quadratic_input_scales_linearly() {
    check_scaling("reviewer", [62, 250, 1000, 4000], |k| {
        let mut src = Vec::new();
        for i in 0..k {
            src.push(format!("u{}", i + 1));
            src.push(format!("u{i}"));
        }
        src.push(format!("u{k}"));
        let mut tree = vec!["S0".to_string()];
        tree.extend((0..=k).map(|i| format!("u{i}")));
        tree.push("Send".into());
        (words(src), words(tree))
    });
}

#[test]
fn a_join_of_many_sources_scales_linearly() {
    check_scaling("join_fanin", [100, 400, 1600, 6400], |n| {
        let mut src = vec![p("AnchorStart")];
        src.extend((0..n).map(|i| p(&format!("tok{i}"))));
        src.push(p("AnchorEnd"));
        let joined: Vec<String> = (0..n).map(|i| format!("tok{i}")).collect();
        let tree = vec![p("AnchorStart"), p(&joined.join(" ")), p("AnchorEnd")];
        (src, tree)
    });
}

#[test]
fn many_parts_of_two_sources_scale_linearly() {
    check_scaling("join_fanout", [200, 800, 3200, 12800], |n| {
        let all: Vec<String> = (0..n).map(|i| format!("tok{i}")).collect();
        let all = all.join(" ");
        let src = vec![
            p("AnchorStart"),
            p(&format!("{all} uniqA")),
            p(&format!("{all} uniqB")),
            p("AnchorEnd"),
        ];
        let mut tree = vec![p("AnchorStart")];
        tree.extend((0..n).map(|i| p(&format!("tok{i}"))));
        tree.push(p("AnchorEnd"));
        (src, tree)
    });
}

#[test]
fn the_join_of_many_sources_takes_the_last_one() {
    let mut src = vec![p("AnchorStart")];
    src.extend((0..50).map(|i| p(&format!("tok{i}"))));
    src.push(p("AnchorEnd"));
    let joined: Vec<String> = (0..50).map(|i| format!("tok{i}")).collect();
    let rows = run(
        &src,
        &[p("AnchorStart"), p(&joined.join(" ")), p("AnchorEnd")],
    );
    assert_eq!((rows[1].kind, rows[1].fmt.as_str()), ("Edited", "tok49"));
}

#[test]
fn a_token_in_each_source_costs_no_more_steps() {
    check_scaling("shared_token", [100, 400, 1600, 6400], |n| {
        (
            words((0..n).map(|i| format!("shared w{i}"))),
            words((0..=n).map(|i| format!("shared v{i}"))),
        )
    });
}
