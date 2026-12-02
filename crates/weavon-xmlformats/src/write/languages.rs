//! The language of a TEI code block, as Pandoc 3.13 chooses it.
//!
//! Each class gives a language: a highlighting language name stays as
//! written, and a file extension gives the lower-case name of its language.
//! The first language wins, and a block without one has an empty language.
//! For example, `{.numberLines .py}` gives `python`.
//!
//! The tables come from oracle probes: one TEI code block for each language
//! of `pandoc --list-highlight-languages`, each file extension of the
//! `weavon-highlight` definitions and common extensions, in lower case and
//! with a capital first letter. An extension outside these probes has no
//! language here.

/// Returns the TEI language of the first class that has one.
pub(super) fn tei_language(classes: &[weavon_ast::Text]) -> &str {
    classes
        .iter()
        .find_map(|class| {
            let lower = class.to_ascii_lowercase();
            if NAMES
                .binary_search_by(|&span| text(span).cmp(lower.as_str()))
                .is_ok()
            {
                return Some(class.as_str());
            }
            EXTENSIONS
                .binary_search_by(|&(extension, _)| text(extension).cmp(lower.as_str()))
                .ok()
                .map(|index| text(EXTENSIONS[index].1))
        })
        .unwrap_or("")
}

/// A string of `LANGUAGE_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn text((start, end): Span) -> &'static str {
    LANGUAGE_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// The text of `NAMES` and `EXTENSIONS`.
const LANGUAGE_TEXT: &str = concat!(
    "mustache/handlebars (html)objective caml ocamlyaccobjective caml ocamllexfortran (fixed ",
    "format)javascript react (jsx)fortran (free format)log file (simplified)django html templ",
    "atenginx configurationmetapost/metafontintel x86 (fasm)literate haskellrestructuredtextr",
    "ich text formatruby/rails/rhtmlrelaxng-compactliterate currygnu assemblerobjective-c++sp",
    "dx-commentsstanfunctionssystemverilogcoffeescriptms-dos batchcommon lispelixir/heexmathe",
    "maticacoldfusiondockerfiledoxygenluaelixir/eexkwinscriptpostscriptpowershellpurescriptr ",
    "markdowntypescriptyacc/bisonchangelogini filesmediawikimodelinesmonobasicpurebasicterraf",
    "orm.desktopasciidocgprbuildlex/flexlilypondmakefilemodula-2modula-3org modeprotobufqmlty",
    "pesr scriptrakutestrelax ngchickenclojurecontextcrystaldefaultgraphqliso c++javadocmerma",
    "idpov-rayractiverakudocrakumodtexinfotextilealertsbibtexeiffelerlangfsharpgnu m4gradlegr",
    "oovyhamletjinja2juliuskotlinlcurrymatlabmaximanimbleoctaveopenclpascalprologpythonquarto",
    "racketschemescilabsparqltcl/tktfvarsasn.1cabalcmakecobolemailgleamguilehoganidrisjuliala",
    "texmesonninjanowebpatchscalascrblshtmlstataswifttypstabnfagdaasn1aspxbashcljccljscococop",
    "ycsondartdatsdiffemlxfragglslhaxehulkjirajsonllvmmboxnimsodinperlpikepod6psd1psm1pursrof",
    "frustsasssatsscsssgmltcshtla+tomlvertvhdlxsltyamlabcadaadbadsawkboocblcfgcjsclscmdcppcpy",
    "csvctscuhcxxdotdtdelmepserbexsf03f08f90f95fppfsifsxgapgvyhbshpphxxidlincjspktslhslspltxm",
    "acmbxmjsmlimmdmtsnixpbipcopl6pm6ps1pyipywrejrktrmdrncrngrssrstrtfsbtscbscesedsqbsqlstysv",
    "gsvhtxtvuexmlxsdxulymlzigzshc#hhi3j2jlm3mfmknbnwp6vbyy",
);

/// The language names, in lower case and in byte order.
static NAMES: [Span; 140] = [
    (1281, 1284),
    (1109, 1113),
    (1284, 1287),
    (1113, 1117),
    (836, 842),
    (627, 635),
    (1121, 1124),
    (1154, 1157),
    (1293, 1296),
    (1125, 1129),
    (842, 848),
    (1296, 1299),
    (5, 6),
    (1009, 1014),
    (556, 565),
    (738, 745),
    (1014, 1019),
    (1019, 1024),
    (389, 401),
    (446, 456),
    (355, 363),
    (745, 752),
    (752, 759),
    (1246, 1249),
    (1320, 1323),
    (319, 324),
    (12, 13),
    (1149, 1153),
    (759, 766),
    (1157, 1161),
    (456, 466),
    (1332, 1335),
    (466, 473),
    (466, 476),
    (1335, 1338),
    (848, 854),
    (424, 430),
    (1338, 1341),
    (1024, 1029),
    (854, 860),
    (860, 866),
    (1371, 1374),
    (1029, 1034),
    (1169, 1173),
    (163, 165),
    (635, 643),
    (766, 773),
    (878, 884),
    (884, 888),
    (884, 890),
    (240, 247),
    (1173, 1177),
    (21, 25),
    (1386, 1389),
    (1044, 1049),
    (28, 29),
    (95, 99),
    (780, 787),
    (95, 105),
    (890, 895),
    (1181, 1185),
    (1185, 1189),
    (1392, 1395),
    (1049, 1054),
    (243, 244),
    (902, 908),
    (1054, 1059),
    (651, 659),
    (1189, 1193),
    (473, 476),
    (659, 667),
    (528, 536),
    (435, 446),
    (914, 920),
    (920, 926),
    (574, 583),
    (787, 794),
    (1059, 1064),
    (583, 592),
    (667, 675),
    (592, 601),
    (926, 929),
    (1064, 1069),
    (1425, 1428),
    (1069, 1074),
    (337, 348),
    (932, 938),
    (1201, 1205),
    (938, 944),
    (944, 950),
    (1205, 1209),
    (1209, 1213),
    (496, 506),
    (506, 516),
    (950, 956),
    (691, 699),
    (516, 520),
    (601, 610),
    (516, 526),
    (956, 962),
    (699, 700),
    (699, 702),
    (962, 968),
    (968, 974),
    (715, 719),
    (1229, 1233),
    (279, 283),
    (1233, 1237),
    (1003, 1006),
    (1237, 1241),
    (1079, 1084),
    (974, 980),
    (980, 986),
    (1245, 1249),
    (1482, 1485),
    (1249, 1253),
    (1415, 1418),
    (986, 992),
    (350, 363),
    (1488, 1491),
    (363, 367),
    (1094, 1099),
    (1099, 1104),
    (376, 389),
    (1253, 1257),
    (610, 619),
    (822, 829),
    (829, 836),
    (1261, 1265),
    (536, 546),
    (1104, 1109),
    (382, 389),
    (1269, 1273),
    (1503, 1506),
    (1506, 1509),
    (1273, 1277),
    (1512, 1515),
    (1277, 1281),
    (1518, 1521),
    (1521, 1524),
];

/// The file extensions and the lower-case names of their languages, in
/// byte order.
static EXTENSIONS: [(Span, Span); 212] = [
    ((783, 785), (627, 635)),
    ((1287, 1290), (1284, 1287)),
    ((783, 786), (1094, 1099)),
    ((783, 787), (627, 635)),
    ((1290, 1293), (1284, 1287)),
    ((227, 230), (215, 231)),
    ((1004, 1007), (1004, 1009)),
    ((1117, 1121), (1004, 1009)),
    ((1121, 1125), (21, 25)),
    ((408, 411), (401, 413)),
    ((842, 845), (842, 848)),
    ((1299, 1302), (1019, 1024)),
    ((48, 50), (347, 350)),
    ((1302, 1305), (565, 574)),
    ((731, 738), (974, 980)),
    ((1305, 1308), (95, 105)),
    ((738, 740), (413, 424)),
    ((1129, 1132), (738, 745)),
    ((1129, 1133), (738, 745)),
    ((1133, 1137), (738, 745)),
    ((1308, 1311), (1054, 1059)),
    ((1311, 1314), (401, 413)),
    ((49, 52), (1019, 1024)),
    ((1137, 1141), (389, 401)),
    ((389, 395), (389, 401)),
    ((185, 189), (1261, 1265)),
    ((1141, 1145), (1019, 1024)),
    ((1314, 1317), (347, 350)),
    ((1317, 1320), (1019, 1024)),
    ((100, 102), (752, 759)),
    ((1145, 1147), (1524, 1526)),
    ((1254, 1257), (1253, 1257)),
    ((1145, 1149), (389, 401)),
    ((1323, 1326), (536, 546)),
    ((319, 321), (773, 780)),
    ((1326, 1329), (773, 780)),
    ((1329, 1332), (347, 350)),
    ((1153, 1157), (1154, 1157)),
    ((759, 762), (667, 675)),
    ((620, 627), (619, 627)),
    ((576, 578), (12, 13)),
    ((404, 406), (1094, 1099)),
    ((466, 469), (466, 473)),
    ((7, 8), (848, 854)),
    ((432, 435), (476, 486)),
    ((218, 220), (413, 424)),
    ((1161, 1164), (1024, 1029)),
    ((1161, 1165), (1024, 1029)),
    ((1341, 1344), (496, 506)),
    ((1344, 1347), (279, 295)),
    ((854, 857), (854, 860)),
    ((71, 73), (424, 430)),
    ((1347, 1350), (424, 430)),
    ((73, 74), (73, 95)),
    ((1350, 1353), (117, 138)),
    ((1353, 1356), (117, 138)),
    ((1356, 1359), (117, 138)),
    ((1359, 1362), (117, 138)),
    ((226, 230), (215, 231)),
    ((73, 76), (73, 95)),
    ((1362, 1365), (73, 95)),
    ((1165, 1169), (1169, 1173)),
    ((860, 862), (860, 866)),
    ((1365, 1368), (860, 866)),
    ((1368, 1371), (860, 866)),
    ((140, 141), (1371, 1374)),
    ((1114, 1116), (1371, 1374)),
    ((635, 638), (635, 643)),
    ((872, 878), (878, 884)),
    ((1034, 1039), (974, 980)),
    ((1374, 1377), (878, 884)),
    ((6, 7), (5, 6)),
    ((9, 19), (0, 26)),
    ((1377, 1380), (0, 26)),
    ((431, 435), (424, 435)),
    ((1526, 1528), (347, 350)),
    ((1039, 1044), (0, 26)),
    ((1380, 1383), (347, 350)),
    ((1078, 1080), (240, 247)),
    ((21, 24), (159, 179)),
    ((1177, 1181), (0, 26)),
    ((1383, 1385), (1173, 1177)),
    ((1383, 1386), (347, 350)),
    ((1528, 1530), (675, 683)),
    ((1044, 1047), (1044, 1049)),
    ((652, 655), (651, 659)),
    ((1389, 1392), (215, 231)),
    ((565, 568), (565, 574)),
    ((1530, 1532), (890, 895)),
    ((890, 896), (890, 895)),
    ((1532, 1534), (1049, 1054)),
    ((113, 115), (95, 105)),
    ((113, 116), (95, 117)),
    ((896, 902), (95, 105)),
    ((623, 625), (902, 908)),
    ((1395, 1398), (902, 908)),
    ((486, 496), (95, 105)),
    ((13, 14), (643, 651)),
    ((908, 914), (310, 324)),
    ((70, 73), (643, 651)),
    ((1398, 1401), (231, 247)),
    ((420, 424), (413, 424)),
    ((69, 71), (1189, 1193)),
    ((138, 141), (138, 159)),
    ((1401, 1404), (413, 424)),
    ((1093, 1096), (1019, 1024)),
    ((1404, 1407), (1054, 1059)),
    ((45, 47), (651, 659)),
    ((0, 1), (914, 920)),
    ((1534, 1536), (675, 683)),
    ((870, 872), (866, 872)),
    ((1407, 1410), (920, 926)),
    ((1193, 1197), (1024, 1029)),
    ((1410, 1413), (1024, 1029)),
    ((1312, 1314), (528, 536)),
    ((198, 202), (974, 980)),
    ((1536, 1538), (198, 215)),
    ((1413, 1416), (95, 105)),
    ((1538, 1540), (659, 667)),
    ((23, 25), (26, 40)),
    ((1416, 1419), (26, 40)),
    ((68, 71), (50, 73)),
    ((44, 47), (26, 50)),
    ((357, 359), (337, 350)),
    ((1419, 1422), (528, 536)),
    ((583, 586), (667, 675)),
    ((150, 152), (198, 215)),
    ((1422, 1425), (536, 546)),
    ((0, 8), (0, 26)),
    ((1540, 1542), (435, 446)),
    ((179, 184), (179, 198)),
    ((926, 932), (926, 929)),
    ((1197, 1201), (926, 929)),
    ((1542, 1544), (1069, 1074)),
    ((683, 686), (683, 691)),
    ((1544, 1546), (715, 719)),
    ((626, 629), (944, 950)),
    ((1074, 1079), (1157, 1161)),
    ((1428, 1430), (601, 610)),
    ((1428, 1431), (601, 610)),
    ((1431, 1434), (1019, 1024)),
    ((151, 153), (1205, 1209)),
    ((1434, 1437), (715, 719)),
    ((1437, 1439), (1205, 1209)),
    ((1437, 1440), (715, 719)),
    ((1213, 1217), (715, 719)),
    ((794, 797), (794, 801)),
    ((1315, 1317), (944, 950)),
    ((691, 694), (950, 956)),
    ((691, 696), (691, 699)),
    ((1106, 1108), (496, 506)),
    ((1440, 1443), (506, 516)),
    ((1217, 1221), (506, 516)),
    ((1221, 1225), (506, 516)),
    ((1225, 1229), (516, 526)),
    ((956, 958), (956, 962)),
    ((1443, 1446), (956, 962)),
    ((1446, 1449), (956, 962)),
    ((699, 707), (699, 702)),
    ((17, 18), (707, 715)),
    ((801, 808), (0, 26)),
    ((808, 815), (715, 719)),
    ((815, 822), (715, 719)),
    ((715, 723), (715, 719)),
    ((637, 639), (279, 283)),
    ((1449, 1452), (1157, 1161)),
    ((290, 295), (279, 295)),
    ((1452, 1455), (968, 974)),
    ((1455, 1458), (526, 536)),
    ((1458, 1461), (295, 310)),
    ((1461, 1464), (723, 731)),
    ((989, 991), (986, 992)),
    ((17, 19), (1233, 1237)),
    ((1464, 1467), (1506, 1509)),
    ((1467, 1470), (247, 263)),
    ((1470, 1473), (263, 279)),
    ((2, 3), (324, 337)),
    ((1241, 1245), (1154, 1157)),
    ((1473, 1476), (1079, 1084)),
    ((1476, 1479), (1019, 1024)),
    ((1479, 1482), (980, 986)),
    ((628, 631), (980, 986)),
    ((1310, 1313), (974, 980)),
    ((1084, 1089), (968, 974)),
    ((511, 513), (1125, 1129)),
    ((1089, 1094), (21, 25)),
    ((1485, 1488), (1019, 1024)),
    ((329, 331), (974, 980)),
    ((363, 376), (363, 367)),
    ((1491, 1494), (1054, 1059)),
    ((1321, 1323), (376, 389)),
    ((1494, 1497), (1506, 1509)),
    ((1497, 1500), (376, 389)),
    ((992, 995), (992, 998)),
    ((259, 262), (1054, 1059)),
    ((822, 826), (822, 829)),
    ((998, 1000), (610, 619)),
    ((998, 1004), (610, 619)),
    ((996, 998), (992, 998)),
    ((916, 919), (1257, 1261)),
    ((361, 363), (536, 546)),
    ((1500, 1503), (759, 766)),
    ((536, 539), (1104, 1109)),
    ((33, 34), (382, 389)),
    ((1546, 1548), (592, 601)),
    ((1265, 1269), (1169, 1173)),
    ((1269, 1272), (1269, 1273)),
    ((1509, 1512), (1506, 1509)),
    ((1273, 1276), (1273, 1277)),
    ((46, 47), (546, 556)),
    ((1515, 1518), (1277, 1281)),
    ((1548, 1550), (546, 556)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_sorted_and_names_win_in_class_order() {
        assert!(NAMES.windows(2).all(|pair| text(pair[0]) < text(pair[1])));
        assert!(
            EXTENSIONS
                .windows(2)
                .all(|pair| text(pair[0].0) < text(pair[1].0))
        );
        let mut nfp: u64 = 0xcbf2_9ce4_8422_2325;
        for &span in &NAMES {
            let s = LANGUAGE_TEXT
                .get(usize::from(span.0)..usize::from(span.1))
                .expect("valid span");
            assert_eq!(tei_language(&[weavon_ast::Text::new(s)]), s);
            for byte in s.bytes().chain([0xFF]) {
                nfp = (nfp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(nfp, 0x1ce1_0bdf_423f_af3b);
        let mut efp: u64 = 0xcbf2_9ce4_8422_2325;
        for &(k, v) in &EXTENSIONS {
            let ks = LANGUAGE_TEXT
                .get(usize::from(k.0)..usize::from(k.1))
                .expect("span");
            let vs = LANGUAGE_TEXT
                .get(usize::from(v.0)..usize::from(v.1))
                .expect("span");
            assert_eq!(tei_language(&[weavon_ast::Text::new(ks)]), vs);
            for byte in ks.bytes().chain([0xFF]).chain(vs.bytes()).chain([0xFF]) {
                efp = (efp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(efp, 0x6b3c_244a_5f99_3c38);
        let classes = |items: &[&str]| {
            items
                .iter()
                .map(|&item| weavon_ast::Text::new(item))
                .collect::<Vec<_>>()
        };
        assert_eq!(tei_language(&classes(&["numberLines", "python"])), "python");
        assert_eq!(tei_language(&classes(&["Python"])), "Python");
        assert_eq!(tei_language(&classes(&["py", "rust"])), "python");
        assert_eq!(tei_language(&classes(&["cpp"])), "c++");
        assert_eq!(tei_language(&classes(&["foo"])), "");
        assert_eq!(tei_language(&[]), "");
    }
}
