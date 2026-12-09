//! Tests of `link` and `SceneDoc::new` with fixed cases, and random tests of
//! the alignment properties.

#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a test helper stops the test on a broken fixture"
)]

use std::num::{NonZeroU16, NonZeroU32};

use weavon_ast::{Attr, Block, Cell, Inline, ListAttributes, Row, Table, TableBody, Target, Text};
use weavon_core::hash_block;
use weavon_scene::{
    Align, Anchor, BlockHash, BlockRef, BodyNode, Columns, Extent, Family, Field, Indents, Length,
    ListLabel, Margins, Merge, NodeId, NodeKind, Offset, Orientation, Origin, PageSetup, ParaStyle,
    Placement, Revision, RevisionKind, Run, RunFlags, SceneDoc, SceneError, SceneNode, SceneParts,
    Section, Spacing, TableFormat, Wrap, link,
};

#[derive(Debug, PartialEq)]
enum Shape {
    Styled(usize, Vec<u64>),
    Default(usize),
    Loose(u64),
}

fn shapes(placements: &[Placement<'_>]) -> Vec<Shape> {
    placements
        .iter()
        .map(|placement| match placement {
            Placement::Styled { block, nodes } => {
                Shape::Styled(*block, nodes.iter().map(|node| node.id.0).collect())
            }
            Placement::Default { block } => Shape::Default(*block),
            Placement::Loose(node) => Shape::Loose(node.id.0),
        })
        .collect()
}

fn run(text: &str) -> Run {
    Run {
        text: Text::from(text),
        font: None,
        size: None,
        color: None,
        flags: RunFlags::default(),
        revision: None,
        field: None,
        comment_ids: Vec::new(),
    }
}

fn node(id: u64, kind: NodeKind) -> SceneNode {
    SceneNode {
        id: NodeId(id),
        frame: None,
        kind,
    }
}

fn para(id: u64, style: ParaStyle, runs: Vec<Run>) -> SceneNode {
    node(id, NodeKind::Para(style, runs))
}

fn text_para(id: u64, text: &str) -> SceneNode {
    para(id, ParaStyle::default(), vec![run(text)])
}

fn linked(ordinal: u32, node: SceneNode) -> BodyNode {
    BodyNode {
        block: Some(BlockRef { ordinal }),
        node,
    }
}

fn unlinked(node: SceneNode) -> BodyNode {
    BodyNode { block: None, node }
}

fn page(width: Length, height: Length) -> PageSetup {
    PageSetup {
        size: Extent { width, height },
        margins: Margins::default(),
        columns: Columns {
            count: NonZeroU16::MIN,
            gap: Length::ZERO,
        },
    }
}

fn section(nodes: Vec<BodyNode>) -> Section {
    Section {
        page: page(Length::twips(11_906), Length::twips(16_838)),
        header: Vec::new(),
        footer: Vec::new(),
        nodes,
    }
}

fn parts(family: Family, blocks: Vec<BlockHash>, sections: Vec<Section>) -> SceneParts {
    SceneParts {
        family,
        blocks,
        sections,
        styles: Vec::new(),
        comments: Vec::new(),
        fonts: Vec::new(),
    }
}

fn doc(family: Family, blocks: Vec<BlockHash>, sections: Vec<Section>) -> SceneDoc {
    SceneDoc::new(parts(family, blocks, sections)).expect("valid scene")
}

fn para_block(text: &str) -> Block {
    Block::Para(vec![Inline::Str(Text::from(text))])
}

fn tree(blocks: &[Block]) -> Vec<BlockHash> {
    blocks.iter().map(hash_block).collect()
}

fn anchor(wrap: Wrap) -> Anchor {
    Anchor {
        x: Offset {
            from: Origin::Margin,
            by: Length::ZERO,
        },
        y: Offset {
            from: Origin::Paragraph,
            by: Length::ZERO,
        },
        wrap,
        z: 1,
        extent: Extent {
            width: Length::emu(1_828_800),
            height: Length::emu(914_400),
        },
    }
}

fn runs_of<'a>(placement: &Placement<'a>, index: usize) -> &'a [Run] {
    let Placement::Styled { nodes, .. } = placement else {
        panic!("not styled: {placement:?}")
    };
    let NodeKind::Para(_, runs) = &nodes[index].kind else {
        panic!("not a paragraph")
    };
    runs
}

fn style_of<'a>(placement: &Placement<'a>, index: usize) -> &'a ParaStyle {
    let Placement::Styled { nodes, .. } = placement else {
        panic!("not styled: {placement:?}")
    };
    let NodeKind::Para(style, _) = &nodes[index].kind else {
        panic!("not a paragraph")
    };
    style
}

mod type_sketch_cases {
    use super::*;

    #[test]
    fn case_01_paragraph_with_tracked_change() {
        let revision = |kind| Revision {
            kind,
            author: Text::from("Ana"),
            date: None,
        };
        let accepted = para_block("Hello big");
        let scene = doc(
            Family::Docx,
            tree(std::slice::from_ref(&accepted)),
            vec![section(vec![
                linked(
                    0,
                    para(
                        1,
                        ParaStyle::default(),
                        vec![
                            run("Hello "),
                            Run {
                                revision: Some(revision(RevisionKind::Insert)),
                                ..run("big ")
                            },
                            Run {
                                revision: Some(revision(RevisionKind::Delete)),
                                ..run("old")
                            },
                        ],
                    ),
                ),
                unlinked(para(
                    2,
                    ParaStyle::default(),
                    vec![Run {
                        revision: Some(revision(RevisionKind::Delete)),
                        ..run("gone")
                    }],
                )),
            ])],
        );
        let placed = link(Some(&scene), &tree(&[accepted]));
        assert_eq!(
            shapes(&placed),
            [Shape::Styled(0, vec![1]), Shape::Loose(2)]
        );
        let kinds: Vec<_> = runs_of(&placed[0], 0)
            .iter()
            .map(|r| r.revision.as_ref().map(|r| r.kind))
            .collect();
        assert_eq!(
            kinds,
            [None, Some(RevisionKind::Insert), Some(RevisionKind::Delete)]
        );
    }

    #[test]
    fn case_02_floating_image_with_wrap() {
        let image = Inline::image(
            Attr::default(),
            Vec::new(),
            Target {
                url: Text::from("media/image1.png"),
                title: Text::default(),
            },
        );
        let anchor_para = Block::Para(vec![image, Inline::Space, Inline::Str(Text::from("See"))]);
        let next = para_block("Next");
        let scene = doc(
            Family::Docx,
            tree(&[anchor_para.clone(), next.clone()]),
            vec![section(vec![
                linked(0, text_para(1, "See")),
                linked(0, node(2, NodeKind::Float(anchor(Wrap::Square)))),
                linked(1, text_para(3, "Next")),
            ])],
        );
        let placed = link(Some(&scene), &tree(&[anchor_para, next]));
        assert_eq!(
            shapes(&placed),
            [Shape::Styled(0, vec![1, 2]), Shape::Styled(1, vec![3])]
        );
        let Placement::Styled { nodes, .. } = &placed[0] else {
            panic!()
        };
        assert_eq!(nodes[1].kind, NodeKind::Float(anchor(Wrap::Square)));
    }

    #[test]
    fn case_03_pptx_slide_text_box() {
        let title = Block::header(1, Attr::default(), vec![Inline::Str(Text::from("Results"))]);
        let body = para_block("Up 4%");
        let in_frame = |id, frame, text| SceneNode {
            frame: Some(NodeId(frame)),
            ..text_para(id, text)
        };
        let slide = Section {
            page: page(Length::emu(12_192_000), Length::emu(6_858_000)),
            ..section(vec![
                unlinked(node(1, NodeKind::TextBox(anchor(Wrap::InFront)))),
                linked(0, in_frame(2, 1, "Results")),
                unlinked(node(3, NodeKind::TextBox(anchor(Wrap::InFront)))),
                linked(1, in_frame(4, 3, "Up 4%")),
            ])
        };
        assert_eq!(slide.page.orientation(), Orientation::Landscape);
        let source = tree(&[title.clone(), body.clone()]);
        let scene = doc(Family::Pptx, source.clone(), vec![slide.clone()]);
        let placed = link(Some(&scene), &tree(&[title, body]));
        assert_eq!(
            shapes(&placed),
            [
                Shape::Loose(1),
                Shape::Styled(0, vec![2]),
                Shape::Loose(3),
                Shape::Styled(1, vec![4])
            ]
        );

        let mut early = slide;
        early.nodes.swap(2, 3);
        assert_eq!(
            SceneDoc::new(parts(Family::Pptx, source, vec![early])),
            Err(SceneError::Frame(NodeId(4)))
        );
    }

    #[test]
    fn case_04_xlsx_sheet_with_merged_cells() {
        let cell = |text: &str, col_span| Cell {
            col_span,
            content: vec![Block::Plain(vec![Inline::Str(Text::from(text))])],
            ..Cell::default()
        };
        let grid = Block::Table(Box::new(Table {
            bodies: vec![TableBody {
                body: vec![
                    Row {
                        cells: vec![cell("Q1 and Q2", 2), cell("Q3", 1)],
                        ..Row::default()
                    },
                    Row {
                        cells: vec![cell("4", 1), cell("5", 1), cell("6", 1)],
                        ..Row::default()
                    },
                ],
                ..TableBody::default()
            }],
            ..Table::default()
        }));
        let name = Block::header(2, Attr::default(), vec![Inline::Str(Text::from("Sheet1"))]);
        let merge = Merge {
            row: 0,
            col: 0,
            rows: NonZeroU32::MIN,
            cols: NonZeroU32::MIN.saturating_add(1),
        };
        let format = TableFormat {
            columns: vec![Length::emu(1_000_000); 3],
            rows: vec![None, None],
            merges: vec![merge],
        };
        let scene = doc(
            Family::Xlsx,
            tree(&[name.clone(), grid.clone()]),
            vec![section(vec![linked(
                1,
                node(1, NodeKind::Table(format.clone())),
            )])],
        );
        let placed = link(Some(&scene), &tree(&[name, grid]));
        assert_eq!(
            shapes(&placed),
            [Shape::Default(0), Shape::Styled(1, vec![1])]
        );
        let Placement::Styled { nodes, .. } = &placed[1] else {
            panic!()
        };
        assert_eq!(nodes[0].kind, NodeKind::Table(format));
    }

    #[test]
    fn case_05_markdown_source_with_no_scene() {
        let blocks = [para_block("One"), para_block("Two")];
        let placed = link(None, &tree(&blocks));
        assert_eq!(shapes(&placed), [Shape::Default(0), Shape::Default(1)]);
    }

    #[test]
    fn case_06_header_with_page_number_field() {
        let body = para_block("Body");
        let number = Run {
            field: Some(Field::PageNumber),
            ..run("3")
        };
        let page_header = para(1, ParaStyle::default(), vec![run("Page "), number.clone()]);
        let mut first = section(vec![linked(0, text_para(2, "Body"))]);
        first.header.push(page_header.clone());
        let scene = doc(Family::Docx, tree(std::slice::from_ref(&body)), vec![first]);
        let placed = link(Some(&scene), &tree(&[body]));
        assert_eq!(shapes(&placed), [Shape::Styled(0, vec![2])]);
        assert_eq!(scene.sections()[0].header, [page_header]);
        let NodeKind::Para(_, runs) = &scene.sections()[0].header[0].kind else {
            panic!()
        };
        assert_eq!(runs[1], number);
    }

    #[test]
    fn case_07_identical_paragraphs_one_changed_by_filter() {
        let same = para_block("Same");
        let changed = para_block("SAME");
        let spaced = |before| ParaStyle {
            spacing: Spacing {
                before: Length::twips(before),
                ..Spacing::default()
            },
            ..ParaStyle::default()
        };
        let scene = doc(
            Family::Docx,
            tree(&[same.clone(), same.clone()]),
            vec![section(vec![
                linked(0, para(1, spaced(0), vec![run("Same")])),
                linked(1, para(2, spaced(240), vec![run("Same")])),
            ])],
        );

        let second_changed = link(Some(&scene), &tree(&[same.clone(), changed.clone()]));
        assert_eq!(
            shapes(&second_changed),
            [Shape::Styled(0, vec![1]), Shape::Default(1)]
        );
        assert_eq!(style_of(&second_changed[0], 0).spacing.before, Length::ZERO);

        let first_changed = link(Some(&scene), &tree(&[changed, same]));
        assert_eq!(
            shapes(&first_changed),
            [Shape::Default(0), Shape::Styled(1, vec![2])]
        );
        assert_eq!(
            style_of(&first_changed[1], 0).spacing.before,
            Length::twips(240)
        );
    }

    #[test]
    fn case_08_spacer_whose_neighbour_a_filter_removed() {
        let a = para_block("A");
        let b = para_block("B");
        let scene = doc(
            Family::Docx,
            tree(&[a.clone(), b.clone()]),
            vec![section(vec![
                linked(0, text_para(1, "A")),
                unlinked(para(2, ParaStyle::default(), Vec::new())),
                linked(1, text_para(3, "B")),
            ])],
        );
        let after_removed = link(Some(&scene), &tree(&[a]));
        assert_eq!(
            shapes(&after_removed),
            [Shape::Styled(0, vec![1]), Shape::Loose(2)]
        );
        let before_removed = link(Some(&scene), &tree(&[b]));
        assert_eq!(
            shapes(&before_removed),
            [Shape::Loose(2), Shape::Styled(0, vec![3])]
        );
    }

    #[test]
    fn case_09_numbered_list_becomes_one_ordered_list() {
        let list = Block::ordered_list(
            ListAttributes::default(),
            ["One", "Two", "Three"]
                .iter()
                .map(|text| vec![Block::Plain(vec![Inline::Str(Text::from(*text))])])
                .collect(),
        );
        let item = |id, indent: i64, label: &str, text| {
            let style = ParaStyle {
                indents: Indents {
                    start: Length::twips(indent),
                    first_line: Length::twips(-360),
                    ..Indents::default()
                },
                list_label: Some(ListLabel {
                    text: Text::from(label),
                    level: 0,
                }),
                ..ParaStyle::default()
            };
            linked(0, para(id, style, vec![run(text)]))
        };
        let scene = doc(
            Family::Docx,
            tree(std::slice::from_ref(&list)),
            vec![section(vec![
                item(1, 720, "1.", "One"),
                item(2, 1080, "2.", "Two"),
                item(3, 1440, "3.", "Three"),
            ])],
        );
        let placed = link(Some(&scene), &tree(&[list]));
        assert_eq!(shapes(&placed), [Shape::Styled(0, vec![1, 2, 3])]);
        let starts: Vec<_> = (0..3)
            .map(|i| style_of(&placed[0], i).indents.start)
            .collect();
        assert_eq!(
            starts,
            [Length::twips(720), Length::twips(1080), Length::twips(1440)]
        );
        let labels: Vec<_> = (0..3)
            .map(|i| {
                style_of(&placed[0], i)
                    .list_label
                    .as_ref()
                    .map(|label| label.text.clone())
            })
            .collect();
        assert_eq!(
            labels,
            [
                Some(Text::from("1.")),
                Some(Text::from("2.")),
                Some(Text::from("3."))
            ]
        );
        assert_eq!(style_of(&placed[0], 0).align, Align::Start);
    }

    #[test]
    fn case_10_list_with_empty_paragraph_between_items() {
        let list = Block::BulletList(vec![
            vec![Block::Plain(vec![Inline::Str(Text::from("Tea"))])],
            vec![Block::Plain(vec![Inline::Str(Text::from("Milk"))])],
        ]);
        let after = para_block("After");
        let scene = doc(
            Family::Docx,
            tree(&[list.clone(), after.clone()]),
            vec![section(vec![
                linked(0, text_para(1, "Tea")),
                unlinked(para(2, ParaStyle::default(), Vec::new())),
                linked(0, text_para(3, "Milk")),
                unlinked(para(4, ParaStyle::default(), Vec::new())),
                linked(1, text_para(5, "After")),
            ])],
        );
        let placed = link(Some(&scene), &tree(&[list, after]));
        assert_eq!(
            shapes(&placed),
            [
                Shape::Styled(0, vec![1, 2, 3]),
                Shape::Loose(4),
                Shape::Styled(1, vec![5])
            ]
        );
    }
}

#[test]
fn scene_rejects_broken_links() {
    let source = tree(&[para_block("A"), para_block("B")]);
    let check = |section| SceneDoc::new(parts(Family::Docx, source.clone(), vec![section]));
    let backwards = section(vec![
        linked(1, text_para(1, "A")),
        linked(0, text_para(2, "B")),
    ]);
    assert_eq!(check(backwards), Err(SceneError::OrdinalOrder(NodeId(2))));
    let outside = section(vec![
        linked(0, text_para(1, "A")),
        linked(2, text_para(2, "C")),
    ]);
    assert_eq!(check(outside), Err(SceneError::OrdinalRange(NodeId(2))));
    let mut repeated = section(vec![linked(0, text_para(1, "A"))]);
    repeated.footer.push(text_para(1, "Footer"));
    assert_eq!(check(repeated), Err(SceneError::DuplicateNode(NodeId(1))));
}

#[test]
fn no_filter_keeps_a_span_after_an_equal_block_with_no_node() {
    let same = para_block("Same");
    let source = tree(&[same.clone(), same]);
    let scene = doc(
        Family::Docx,
        source.clone(),
        vec![section(vec![linked(1, text_para(1, "Same"))])],
    );
    let placed = link(Some(&scene), &source);
    assert_eq!(
        shapes(&placed),
        [Shape::Default(0), Shape::Styled(1, vec![1])]
    );
}

#[test]
fn changed_block_takes_the_place_of_its_span() {
    let (a, b, c) = (para_block("A"), para_block("B"), para_block("C"));
    let scene = doc(
        Family::Docx,
        tree(&[a.clone(), b, c.clone()]),
        vec![section(vec![
            linked(0, text_para(1, "A")),
            linked(1, text_para(2, "B")),
            unlinked(para(3, ParaStyle::default(), Vec::new())),
            linked(2, text_para(4, "C")),
        ])],
    );
    let placed = link(Some(&scene), &tree(&[a, para_block("b"), c]));
    assert_eq!(
        shapes(&placed),
        [
            Shape::Styled(0, vec![1]),
            Shape::Default(1),
            Shape::Loose(3),
            Shape::Styled(2, vec![4])
        ]
    );
}

#[test]
fn unchanged_blocks_at_the_end_match_one_to_one() {
    let (a, same) = (para_block("A"), para_block("Same"));
    let scene = doc(
        Family::Docx,
        tree(&[a, same.clone(), same.clone()]),
        vec![section(vec![
            linked(0, text_para(1, "A")),
            linked(1, text_para(2, "Same")),
            linked(2, text_para(3, "Same")),
        ])],
    );
    let placed = link(Some(&scene), &tree(&[same]));
    assert_eq!(shapes(&placed), [Shape::Styled(0, vec![3])]);
}

#[test]
fn length_holds_each_office_unit_exactly() {
    assert_eq!(Length::points(1), Length::twips(20));
    assert_eq!(Length::points(1), Length::emu(12_700));
    assert_eq!(Length::eighth_points(8), Length::points(1));
    assert_eq!(Length::eighth_points(1).half_emu(), 3_175);
    assert_eq!(Length::emu(i64::MAX).half_emu(), i64::MAX);
}

mod properties {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    fn hash(value: u64) -> BlockHash {
        let mut bytes = [0; 32];
        bytes[..8].copy_from_slice(&value.to_le_bytes());
        BlockHash(bytes)
    }

    struct Case {
        scene: SceneDoc,
        tree: Vec<BlockHash>,
        identity: Vec<Shape>,
        span_of_block: Vec<Option<Vec<u64>>>,
        loose: Vec<u64>,
    }

    #[derive(Clone, Copy)]
    enum Hashes {
        Unique,
        Among(u64),
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Blocks {
        AllLinked,
        SomeUnlinked,
    }

    fn case(rng: &mut Rng, hashes: Hashes, blocks: Blocks) -> Case {
        let gaps = u64::from(blocks == Blocks::SomeUnlinked);
        let mut nodes = Vec::new();
        let mut tree = Vec::new();
        let mut identity = Vec::new();
        let mut span_of_block = Vec::new();
        let mut loose = Vec::new();
        let mut next_id = 0;
        let mut fresh = |nodes: &mut Vec<BodyNode>, block: Option<BlockRef>| {
            next_id += 1;
            nodes.push(BodyNode {
                block,
                node: text_para(next_id, "x"),
            });
            next_id
        };
        let push_block = |tree: &mut Vec<BlockHash>, rng: &mut Rng| {
            let value = match hashes {
                Hashes::Among(n) => rng.below(n),
                Hashes::Unique => tree.len() as u64,
            };
            tree.push(hash(value));
            BlockRef {
                ordinal: (tree.len() - 1) as u32,
            }
        };
        for _ in 0..rng.below(12) {
            for _ in 0..rng.below(3) {
                let id = fresh(&mut nodes, None);
                identity.push(Shape::Loose(id));
                loose.push(id);
            }
            for _ in 0..rng.below(2) * gaps {
                push_block(&mut tree, rng);
                identity.push(Shape::Default(tree.len() - 1));
                span_of_block.push(None);
            }
            let block = push_block(&mut tree, rng);
            let mut members = vec![fresh(&mut nodes, Some(block))];
            for _ in 0..rng.below(3) {
                for _ in 0..rng.below(2) {
                    members.push(fresh(&mut nodes, None));
                }
                members.push(fresh(&mut nodes, Some(block)));
            }
            identity.push(Shape::Styled(tree.len() - 1, members.clone()));
            span_of_block.push(Some(members));
        }
        for _ in 0..rng.below(2) {
            let id = fresh(&mut nodes, None);
            identity.push(Shape::Loose(id));
            loose.push(id);
        }
        for _ in 0..rng.below(2) * gaps {
            push_block(&mut tree, rng);
            identity.push(Shape::Default(tree.len() - 1));
            span_of_block.push(None);
        }
        let split = rng.below(nodes.len() as u64 + 1) as usize;
        let tail = nodes.split_off(split);
        let scene = doc(
            Family::Docx,
            tree.clone(),
            vec![section(nodes), section(tail)],
        );
        Case {
            scene,
            tree,
            identity,
            span_of_block,
            loose,
        }
    }

    fn blocks_in_order(shapes: &[Shape], len: usize) {
        let blocks: Vec<usize> = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Styled(block, _) | Shape::Default(block) => Some(*block),
                Shape::Loose(_) => None,
            })
            .collect();
        assert_eq!(blocks, (0..len).collect::<Vec<_>>());
    }

    fn loose_kept(shapes: &[Shape], loose: &[u64]) {
        let drawn: Vec<u64> = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Loose(id) => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(drawn, loose);
    }

    fn lcs_len(a: &[BlockHash], b: &[BlockHash]) -> usize {
        let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
        for i in 0..a.len() {
            for j in 0..b.len() {
                table[i + 1][j + 1] = if a[i] == b[j] {
                    table[i][j] + 1
                } else {
                    table[i][j + 1].max(table[i + 1][j])
                };
            }
        }
        table[a.len()][b.len()]
    }

    #[test]
    fn no_filter_gives_the_identity() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for hashes in [Hashes::Unique, Hashes::Among(2), Hashes::Among(4)] {
            for _ in 0..400 {
                let case = case(&mut rng, hashes, Blocks::SomeUnlinked);
                let placed = shapes(&link(Some(&case.scene), &case.tree));
                assert_eq!(placed, case.identity);
            }
        }
    }

    #[test]
    fn removing_one_block_removes_exactly_its_span() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for _ in 0..600 {
            let case = case(&mut rng, Hashes::Unique, Blocks::SomeUnlinked);
            if case.tree.is_empty() {
                continue;
            }
            let removed = rng.below(case.tree.len() as u64) as usize;
            let mut filtered = case.tree.clone();
            filtered.remove(removed);
            let placed = shapes(&link(Some(&case.scene), &filtered));
            blocks_in_order(&placed, filtered.len());
            loose_kept(&placed, &case.loose);
            for (ordinal, span) in case.span_of_block.iter().enumerate() {
                let Some(members) = span else { continue };
                let expected = match ordinal.cmp(&removed) {
                    std::cmp::Ordering::Less => Some(ordinal),
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some(ordinal - 1),
                };
                let found = placed.iter().find_map(|shape| match shape {
                    Shape::Styled(block, ids) if ids == members => Some(*block),
                    _ => None,
                });
                assert_eq!(
                    found, expected,
                    "span of ordinal {ordinal}, removed {removed}"
                );
            }
        }
    }

    #[test]
    fn any_filter_matches_a_longest_common_subsequence() {
        let mut rng = Rng(0xd1b5_4a32_d192_ed03);
        for (hashes, blocks) in [
            (Hashes::Among(2), Blocks::AllLinked),
            (Hashes::Among(3), Blocks::AllLinked),
            (Hashes::Among(6), Blocks::AllLinked),
            (Hashes::Among(3), Blocks::SomeUnlinked),
        ] {
            for _ in 0..600 {
                let case = case(&mut rng, hashes, blocks);
                let mut filtered = case.tree.clone();
                for _ in 0..rng.below(4) {
                    let at = rng.below(filtered.len() as u64 + 1) as usize;
                    match rng.below(3) {
                        0 if at < filtered.len() => {
                            filtered.remove(at);
                        }
                        1 if at < filtered.len() => filtered[at] = hash(100 + rng.below(3)),
                        _ => filtered.insert(at, hash(rng.below(8))),
                    }
                }
                let placed = shapes(&link(Some(&case.scene), &filtered));
                blocks_in_order(&placed, filtered.len());
                loose_kept(&placed, &case.loose);

                for (ordinal, span) in case.span_of_block.iter().enumerate() {
                    if let Some(members) = span {
                        let drawn = placed.iter().find_map(|shape| match shape {
                            Shape::Styled(block, ids) if ids == members => Some(*block),
                            _ => None,
                        });
                        if let Some(block) = drawn {
                            assert_eq!(filtered[block], case.tree[ordinal]);
                        }
                    }
                }
                if blocks == Blocks::AllLinked {
                    let styled = placed
                        .iter()
                        .filter(|shape| matches!(shape, Shape::Styled(..)))
                        .count();
                    assert_eq!(styled, lcs_len(&case.tree, &filtered));
                }
            }
        }
    }
}
