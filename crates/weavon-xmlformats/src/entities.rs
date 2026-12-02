// Entity mappings from the W3C combined XML entity set.
// https://www.w3.org/2003/entities/2007/w3centities-f.ent
// Copyright 1998–2011 W3C. Distributed under the second grant in that file,
// which permits use, reproduction, and creation of derivative works.

// The shared HTML entity table resolves the names common to both sets.
pub(crate) fn docbook_entity(name: &str) -> Option<&'static str> {
    ENTITIES
        .binary_search_by(|&(key, _)| text(key).cmp(name))
        .ok()
        .map(|index| text(ENTITIES[index].1))
}

/// A string of `ENTITY_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn text((start, end): Span) -> &'static str {
    ENTITY_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// The text of `ENTITIES`.
const ENTITY_TEXT: &str = concat!(
    "b.Gammadb.Lambdab.gammadb.kappavb.lambdab.sigmavb.thetasb.thetavb.Deltab.Omegab.Sigmab.T",
    "hetab.alphab.deltab.epsivb.omegaEEacgrOHacgrb.betab.iotab.phivb.rhovb.upsib.zetaeeacgrid",
    "iagrohacgrudiagrAacgrIacgrIdigrOacgraacgrb.Phib.Psib.chib.etab.pivb.psib.tauiacgridigroa",
    "cgruacgrudigrEEgrKHgrOHgrPHgrPSgrTHgrb.Pib.Xib.mub.nub.xieegrkhgrohgrphgrpsgrsfgrthgr",
    "\u{1D6AA}\u{1D6AB}\u{1D6AF}\u{1D6B2}\u{1D6B5}\u{1D6B7}\u{1D6BA}\u{1D6BD}\u{1D6BF}",
    "\u{1D6C0}\u{1D6C2}\u{1D6C3}\u{1D6C4}\u{1D6C5}\u{1D6C6}\u{1D6C7}\u{1D6C8}\u{1D6C9}",
    "\u{1D6CA}\u{1D6CB}\u{1D6CC}\u{1D6CD}\u{1D6CE}\u{1D6CF}\u{1D6D1}\u{1D6D2}\u{1D6D3}",
    "\u{1D6D4}\u{1D6D5}\u{1D6D6}\u{1D6D7}\u{1D6D8}\u{1D6D9}\u{1D6DA}\u{1D6DC}\u{1D6DD}",
    "\u{1D6DE}\u{1D6DF}\u{1D6E0}\u{1D6E1}\u{1D7CA}\u{1D7CB}AgrBgrDgrGgrIgrKgrLgrMgrNgrOgrPgrR",
    "grTgrXgrZgrbgrdgrggrkgrlgrmgrngrogrpgrrgrtgrugrxgrzgr\u{386}\u{388}\u{389}\u{38A}\u{38C}",
    "\u{38F}\u{390}\u{391}\u{392}\u{393}\u{394}\u{395}\u{396}\u{397}\u{398}\u{399}\u{39A}",
    "\u{39B}\u{39C}\u{39D}\u{39E}\u{39F}\u{3A0}\u{3A1}\u{3A3}\u{3A4}\u{3A6}\u{3A7}\u{3A8}",
    "\u{3A9}\u{3AA}\u{3AC}\u{3AD}\u{3AE}\u{3AF}\u{3B0}\u{3B1}\u{3B2}\u{3B3}\u{3B4}\u{3B5}",
    "\u{3B6}\u{3B7}\u{3B8}\u{3B9}\u{3BA}\u{3BB}\u{3BC}\u{3BD}\u{3BE}\u{3BF}\u{3C0}\u{3C1}",
    "\u{3C2}\u{3C3}\u{3C4}\u{3C5}\u{3C6}\u{3C7}\u{3C8}\u{3C9}\u{3CA}\u{3CB}\u{3CC}\u{3CD}",
    "\u{3CE}",
);

static ENTITIES: [(Span, Span); 108] = [
    ((192, 197), (604, 606)),
    ((517, 520), (618, 620)),
    ((520, 523), (620, 622)),
    ((523, 526), (624, 626)),
    ((120, 126), (608, 610)),
    ((277, 281), (630, 632)),
    ((121, 126), (606, 608)),
    ((278, 281), (626, 628)),
    ((526, 529), (622, 624)),
    ((197, 202), (610, 612)),
    ((202, 207), (664, 666)),
    ((529, 532), (634, 636)),
    ((281, 285), (658, 660)),
    ((532, 535), (636, 638)),
    ((535, 538), (638, 640)),
    ((538, 541), (640, 642)),
    ((541, 544), (642, 644)),
    ((126, 132), (614, 616)),
    ((285, 289), (662, 664)),
    ((207, 212), (612, 614)),
    ((544, 547), (646, 648)),
    ((289, 293), (656, 658)),
    ((293, 297), (660, 662)),
    ((547, 550), (648, 650)),
    ((550, 553), (650, 652)),
    ((294, 297), (652, 654)),
    ((297, 301), (632, 634)),
    ((553, 556), (654, 656)),
    ((556, 559), (644, 646)),
    ((559, 562), (628, 630)),
    ((212, 217), (666, 668)),
    ((177, 180), (676, 678)),
    ((64, 71), (353, 357)),
    ((0, 7), (349, 353)),
    ((0, 8), (509, 513)),
    ((8, 16), (361, 365)),
    ((71, 78), (385, 389)),
    ((217, 222), (377, 381)),
    ((301, 305), (369, 373)),
    ((222, 227), (381, 385)),
    ((78, 85), (373, 377)),
    ((85, 92), (357, 361)),
    ((305, 309), (365, 369)),
    ((92, 99), (389, 393)),
    ((132, 138), (393, 397)),
    ((227, 232), (473, 477)),
    ((99, 106), (401, 405)),
    ((106, 112), (405, 409)),
    ((106, 113), (485, 489)),
    ((232, 237), (413, 417)),
    ((16, 23), (397, 401)),
    ((16, 24), (513, 517)),
    ((138, 144), (421, 425)),
    ((24, 31), (425, 429)),
    ((24, 32), (493, 497)),
    ((32, 40), (429, 433)),
    ((309, 313), (433, 437)),
    ((313, 317), (437, 441)),
    ((113, 120), (481, 485)),
    ((144, 149), (469, 473)),
    ((144, 150), (497, 501)),
    ((237, 241), (445, 449)),
    ((237, 242), (505, 509)),
    ((242, 247), (477, 481)),
    ((150, 155), (449, 453)),
    ((150, 156), (501, 505)),
    ((40, 47), (457, 461)),
    ((40, 48), (453, 457)),
    ((247, 252), (461, 465)),
    ((48, 56), (417, 421)),
    ((56, 64), (489, 493)),
    ((156, 162), (465, 469)),
    ((317, 321), (441, 445)),
    ((162, 168), (409, 413)),
    ((562, 565), (678, 680)),
    ((565, 568), (682, 684)),
    ((169, 174), (668, 670)),
    ((168, 174), (670, 672)),
    ((321, 325), (688, 690)),
    ((322, 325), (684, 686)),
    ((568, 571), (680, 682)),
    ((252, 257), (672, 674)),
    ((174, 180), (616, 618)),
    ((257, 262), (726, 728)),
    ((204, 207), (692, 694)),
    ((571, 574), (694, 696)),
    ((325, 329), (720, 722)),
    ((574, 577), (696, 698)),
    ((577, 580), (698, 700)),
    ((580, 583), (700, 702)),
    ((262, 267), (730, 732)),
    ((583, 586), (704, 706)),
    ((180, 186), (734, 736)),
    ((329, 333), (724, 726)),
    ((586, 589), (706, 708)),
    ((333, 337), (718, 720)),
    ((337, 341), (722, 724)),
    ((589, 592), (708, 710)),
    ((341, 345), (710, 712)),
    ((338, 341), (712, 714)),
    ((592, 595), (714, 716)),
    ((345, 349), (690, 692)),
    ((267, 272), (732, 734)),
    ((186, 192), (674, 676)),
    ((272, 277), (728, 730)),
    ((595, 598), (716, 718)),
    ((598, 601), (702, 704)),
    ((601, 604), (686, 688)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_table_matches_pre_pack_fingerprint() {
        assert!(ENTITIES.windows(2).all(|w| text(w[0].0) < text(w[1].0)));
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for &(k, v) in &ENTITIES {
            let ks = ENTITY_TEXT
                .get(usize::from(k.0)..usize::from(k.1))
                .expect("span");
            let vs = ENTITY_TEXT
                .get(usize::from(v.0)..usize::from(v.1))
                .expect("span");
            assert_eq!(docbook_entity(ks), Some(vs));
            for byte in ks.bytes().chain([0xFF]).chain(vs.bytes()).chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0x5e12_a6f0_b655_e7d4);
        assert_eq!(docbook_entity(""), None);
        assert_eq!(docbook_entity("unknown"), None);
    }
}
