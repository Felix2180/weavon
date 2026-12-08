//! The default abbreviations of the `smart` extension.
//! `tools/abbreviations.py` writes this file from the results of the oracle. Do not edit it.

use super::packed::{Span, text};

/// The number of default abbreviations.
pub(super) const ABBREVIATION_COUNT: usize = 80;

/// The text of `ABBREVIATIONS_SPANS`.
pub(super) const ABBREVIATIONS_TEXT: &str = concat!(
    "aetat.Bros.Capt.Corp.Ph.D.Pres.Prof.Sept.chap.fasc.fols.incl.s.vv.saec.univ.Apr.Aug.Dec",
    ".Feb.Gen.Gov.Hon.Inc.Jan.Jul.Jun.Ltd.M.A.M.D.Mar.Mrs.Nov.Oct.Rep.Rev.Sen.Sep.Sgt.aet.",
    "chs.col.e.g.eds.esp.fig.fol.i.e.ill.n.b.q.v.s.v.sec.viz.vol.Co.Dr.Fr.Jr.Mr.Ms.No.Sr.",
    "St.al.bk.cf.ch.cp.ed.ff.fl.nn.pp.vs.",
);

/// The kept candidates, sorted by bytes, as spans of `ABBREVIATIONS_TEXT`.
pub(super) static ABBREVIATIONS_SPANS: [Span; ABBREVIATION_COUNT] = [
    (76, 80),
    (80, 84),
    (6, 11),
    (11, 16),
    (232, 235),
    (16, 21),
    (84, 88),
    (235, 238),
    (88, 92),
    (238, 241),
    (92, 96),
    (96, 100),
    (100, 104),
    (104, 108),
    (108, 112),
    (241, 244),
    (112, 116),
    (116, 120),
    (120, 124),
    (124, 128),
    (128, 132),
    (132, 136),
    (244, 247),
    (136, 140),
    (247, 250),
    (250, 253),
    (140, 144),
    (144, 148),
    (21, 26),
    (26, 31),
    (31, 36),
    (148, 152),
    (152, 156),
    (156, 160),
    (160, 164),
    (36, 41),
    (164, 168),
    (253, 256),
    (256, 259),
    (168, 172),
    (0, 6),
    (259, 262),
    (262, 265),
    (49, 51),
    (265, 268),
    (268, 271),
    (41, 46),
    (172, 176),
    (176, 180),
    (271, 274),
    (122, 124),
    (180, 184),
    (274, 277),
    (184, 188),
    (188, 192),
    (34, 36),
    (46, 51),
    (277, 280),
    (192, 196),
    (280, 283),
    (196, 200),
    (51, 56),
    (200, 204),
    (204, 208),
    (56, 61),
    (94, 96),
    (208, 212),
    (283, 286),
    (19, 21),
    (286, 289),
    (13, 16),
    (212, 216),
    (216, 220),
    (61, 66),
    (66, 71),
    (220, 224),
    (71, 76),
    (224, 228),
    (228, 232),
    (289, 292),
];

/// Materializes the unpacked `&'static str` array on first access.
pub(super) fn unpack() -> [&'static str; ABBREVIATION_COUNT] {
    std::array::from_fn(|index| text(ABBREVIATIONS_TEXT, ABBREVIATIONS_SPANS[index]))
}
