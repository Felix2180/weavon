//! The default abbreviations of the `smart` extension.
//! `tools/abbreviations.py` writes this file from the results of the oracle. Do not edit it.

use super::packed::{Span, text};

/// The number of default abbreviations.
pub(super) const ABBREVIATION_COUNT: usize = 77;

/// The text of `ABBREVIATIONS_SPANS`.
pub(super) const ABBREVIATIONS_TEXT: &str = concat!(
    "Bros.Capt.Corp.Pres.Prof.Sept.chap.fasc.fols.incl.s.vv.saec.univ.Apr.Aug.Dec.Feb.Gen.Gov",
    ".Hon.Inc.Jan.Jul.Jun.Ltd.M.A.Mar.Mrs.Nov.Oct.Rep.Rev.Sen.Sep.Sgt.aet.chs.col.e.g.eds.esp",
    ".fig.fol.i.e.ill.n.b.q.v.s.v.sec.viz.vol.Co.Dr.Fr.Jr.Mr.Ms.No.Sr.St.al.bk.cf.ch.cp.ed.ff",
    ".fl.nn.pp.vs.",
);

/// The kept candidates, sorted by bytes, as spans of `ABBREVIATIONS_TEXT`.
pub(super) static ABBREVIATIONS_SPANS: [Span; ABBREVIATION_COUNT] = [
    (65, 69),
    (69, 73),
    (0, 5),
    (5, 10),
    (217, 220),
    (10, 15),
    (73, 77),
    (220, 223),
    (77, 81),
    (223, 226),
    (81, 85),
    (85, 89),
    (89, 93),
    (93, 97),
    (97, 101),
    (226, 229),
    (101, 105),
    (105, 109),
    (109, 113),
    (113, 117),
    (117, 121),
    (229, 232),
    (121, 125),
    (232, 235),
    (235, 238),
    (125, 129),
    (129, 133),
    (15, 20),
    (20, 25),
    (133, 137),
    (137, 141),
    (141, 145),
    (145, 149),
    (25, 30),
    (149, 153),
    (238, 241),
    (241, 244),
    (153, 157),
    (244, 247),
    (247, 250),
    (38, 40),
    (250, 253),
    (253, 256),
    (30, 35),
    (157, 161),
    (161, 165),
    (256, 259),
    (111, 113),
    (165, 169),
    (259, 262),
    (169, 173),
    (173, 177),
    (23, 25),
    (35, 40),
    (262, 265),
    (177, 181),
    (265, 268),
    (181, 185),
    (40, 45),
    (185, 189),
    (189, 193),
    (45, 50),
    (83, 85),
    (193, 197),
    (268, 271),
    (13, 15),
    (271, 274),
    (7, 10),
    (197, 201),
    (201, 205),
    (50, 55),
    (55, 60),
    (205, 209),
    (60, 65),
    (209, 213),
    (213, 217),
    (274, 277),
];

/// Materializes the unpacked `&'static str` array on first access.
pub(super) fn unpack() -> [&'static str; ABBREVIATION_COUNT] {
    std::array::from_fn(|index| text(ABBREVIATIONS_TEXT, ABBREVIATIONS_SPANS[index]))
}
