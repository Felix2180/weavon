//! Block elements.

use std::borrow::Cow;

use weavon_ast::{Attr, Block, Caption, Inline, ListAttributes, ListNumberDelim, ListNumberStyle};
use weavon_core::{Extension, LogMessage, Result, TopLevelDivision};
use weavon_layout::Tape;

use crate::LatexWriter;
use crate::escape::{StringContext, to_label};
use crate::highlight::highlight_escape;
use crate::inlines::{is_invalid_in_bookmark, is_plain_text};

/// A string of `LANGUAGE_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn language_text((start, end): Span) -> &'static str {
    LANGUAGE_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// The text of `LANGUAGES` and `LISTINGS_LANGUAGES`.
const LANGUAGE_TEXT: &str = concat!(
    "javascriptreactliteratehaskelldjangotemplaterelaxngcompactdebiancontrolliteratecurrysqlp",
    "ostgresqlsystemverilog{command.com}actionscriptfortranfixedgnuassemblerobjectivecppspdxc",
    "ommentsMathematicafortranfreemathematicaPostScriptcoldfusioncommonlispdockerfiledoxygenl",
    "uaelixirheexpostscriptpowershellpurescripttypescript{Modula-2}ACMscriptAssembleracmscrip",
    "tchangelogelixireexmediawikimodelinesmonobasicocamlyaccpurebasicrmarkdownterraformEuphor",
    "iaMetaPostPSTricksVBScriptasciidoceuphoriagdscriptlilypondmakefilemetafontmetapostmustac",
    "heocamllexprotobufpstrickssqlmysqlvbscriptFortranGnuplotHaskellMercuryMirandaNASTRANProm",
    "elaVerilogclojurecontextcrystaldefaultdesktopgnuplotgraphqljavadoclogfilemercurymermaidm",
    "irandamodula2modula3nastranorgmodepromelatexinfotextiletlaplusComsolDelphiEiffelMatlabOO",
    "RexxOctavePascalPrologPythonReduceSHELXLSPARQLScilabSimulaapachebibtexcoffeecomsoldelphi",
    "dosbateiffelerlangfsharpgroovyhamletinformisocppkotlinmandocmatlabmaximaoctaveoorexxopen",
    "clpascalpovrayprologpythonquartoracketreduceschemescilabshelxlsimulasparqlAlgolBasicClea",
    "nCobolJVMISLingoMizarMuPADPlasmScalaSwiftalgolcabalcleancmakecobolelispemailgleamhanslid",
    "risjinjajuliajvmislingomesonmizarmupadnginxninjanowebplasmrhtmlscalastataswifttypst{C++}",
    "ABAPACSLCamlElanHTMLJavaLLVMLispLogoPerlRubyVHDLVRMLXSLTabapabnfacslagdaasn1bashdartdiff",
    "elanfasmglslhaxejirajsonllvmlogomipsnasmodinperlpikerakurdocrestroffrubyrustsassscsssgml",
    "stantcshtodotomlvhdlvrmlxorgxsltyamlAdaAntAwkCILGAPGCLIDLLuaOCLPHPPOVRSLSASSQLTeXXMLabca",
    "daatsawkbooc++csvdtdelmgapgccgpridlinijspkshnimnixphpqmlrslrtfsedsmltclvuexmlxulzigzshGo",
    "Ozm4oz",
);

/// The language names that the highlighter of the oracle knows
/// (`pandoc --list-highlight-languages`), sorted in byte order.
static LANGUAGES: [Span; 194] = [
    (1492, 1495),
    (1292, 1296),
    (123, 135),
    (1495, 1498),
    (1300, 1304),
    (850, 856),
    (466, 474),
    (1304, 1308),
    (1035, 1038),
    (1498, 1501),
    (1501, 1504),
    (1308, 1312),
    (856, 862),
    (1504, 1507),
    (5, 6),
    (1102, 1107),
    (353, 362),
    (626, 633),
    (1112, 1117),
    (1117, 1122),
    (862, 868),
    (226, 236),
    (175, 183),
    (236, 246),
    (633, 640),
    (168, 171),
    (640, 647),
    (1297, 1299),
    (1401, 1404),
    (1510, 1513),
    (79, 84),
    (30, 31),
    (1312, 1316),
    (58, 71),
    (647, 654),
    (654, 661),
    (1316, 1320),
    (30, 44),
    (246, 256),
    (880, 886),
    (1418, 1421),
    (256, 263),
    (256, 266),
    (1513, 1516),
    (886, 892),
    (266, 272),
    (362, 371),
    (266, 276),
    (1516, 1519),
    (1127, 1132),
    (892, 898),
    (1324, 1328),
    (135, 147),
    (194, 205),
    (898, 904),
    (1519, 1522),
    (1522, 1525),
    (482, 490),
    (1132, 1137),
    (1328, 1332),
    (147, 159),
    (34, 36),
    (1525, 1528),
    (668, 675),
    (904, 910),
    (910, 914),
    (910, 916),
    (23, 30),
    (1332, 1336),
    (1203, 1207),
    (1528, 1531),
    (1142, 1147),
    (1531, 1534),
    (922, 928),
    (0, 1),
    (0, 4),
    (675, 682),
    (0, 10),
    (0, 15),
    (1147, 1152),
    (1336, 1340),
    (1340, 1344),
    (1534, 1537),
    (1152, 1157),
    (26, 27),
    (928, 934),
    (743, 748),
    (535, 538),
    (490, 498),
    (71, 84),
    (15, 30),
    (1344, 1348),
    (682, 689),
    (263, 266),
    (1586, 1588),
    (498, 506),
    (934, 940),
    (417, 425),
    (205, 216),
    (940, 946),
    (946, 952),
    (371, 380),
    (696, 703),
    (1167, 1172),
    (506, 514),
    (1352, 1356),
    (380, 389),
    (710, 717),
    (717, 724),
    (389, 398),
    (522, 530),
    (1356, 1360),
    (1182, 1187),
    (1540, 1543),
    (1187, 1192),
    (1543, 1546),
    (1192, 1197),
    (159, 169),
    (159, 171),
    (398, 403),
    (530, 538),
    (398, 407),
    (952, 958),
    (1360, 1364),
    (964, 970),
    (731, 738),
    (970, 976),
    (1364, 1368),
    (1546, 1549),
    (1368, 1372),
    (276, 286),
    (976, 982),
    (286, 296),
    (982, 988),
    (538, 546),
    (296, 300),
    (407, 416),
    (296, 306),
    (988, 994),
    (85, 86),
    (1549, 1552),
    (994, 1000),
    (6, 7),
    (1000, 1006),
    (1372, 1376),
    (1376, 1380),
    (44, 51),
    (44, 58),
    (1380, 1384),
    (1202, 1207),
    (416, 425),
    (1384, 1388),
    (1555, 1558),
    (1388, 1392),
    (1392, 1396),
    (1396, 1399),
    (1396, 1400),
    (1207, 1212),
    (1012, 1018),
    (467, 470),
    (1400, 1404),
    (1558, 1561),
    (1404, 1408),
    (1561, 1564),
    (1036, 1042),
    (171, 183),
    (84, 87),
    (554, 562),
    (84, 97),
    (1408, 1412),
    (1212, 1217),
    (1217, 1222),
    (97, 110),
    (1564, 1567),
    (1412, 1416),
    (425, 434),
    (745, 752),
    (752, 759),
    (759, 766),
    (1416, 1420),
    (1420, 1424),
    (306, 316),
    (1222, 1227),
    (103, 110),
    (1424, 1428),
    (1567, 1570),
    (1570, 1573),
    (1432, 1436),
    (1436, 1440),
    (1573, 1576),
    (403, 407),
    (1440, 1444),
    (1576, 1579),
    (1579, 1582),
];

/// The `listings` names of languages, from black-box tests of the oracle
/// with `--listings`. `tools/listings.py` makes this table.
static LISTINGS_LANGUAGES: [(Span, Span); 100] = [
    ((1288, 1292), (1232, 1236)),
    ((344, 347), (326, 329)),
    ((344, 353), (326, 335)),
    ((1296, 1300), (1236, 1240)),
    ((1495, 1498), (1444, 1447)),
    ((1097, 1102), (1042, 1047)),
    ((1410, 1413), (1447, 1450)),
    ((150, 159), (335, 344)),
    ((1501, 1504), (1450, 1453)),
    ((1308, 1312), (1308, 1312)),
    ((5, 6), (327, 328)),
    ((1507, 1510), (1227, 1232)),
    ((839, 842), (1453, 1456)),
    ((1107, 1112), (1052, 1057)),
    ((1117, 1122), (1057, 1062)),
    ((111, 122), (110, 123)),
    ((236, 246), (1260, 1264)),
    ((868, 874), (766, 772)),
    ((168, 171), (1227, 1232)),
    ((1297, 1299), (327, 328)),
    ((1413, 1416), (1413, 1416)),
    ((874, 880), (772, 778)),
    ((886, 892), (778, 784)),
    ((1320, 1324), (1244, 1248)),
    ((1122, 1127), (1122, 1127)),
    ((892, 898), (892, 898)),
    ((474, 482), (434, 442)),
    ((135, 142), (570, 577)),
    ((1519, 1522), (1456, 1459)),
    ((625, 628), (1459, 1462)),
    ((147, 159), (335, 344)),
    ((661, 668), (577, 584)),
    ((34, 36), (1582, 1584)),
    ((1137, 1142), (1137, 1142)),
    ((23, 30), (584, 591)),
    ((1203, 1207), (1248, 1252)),
    ((1528, 1531), (1462, 1465)),
    ((916, 922), (916, 922)),
    ((0, 4), (1252, 1256)),
    ((1157, 1162), (1062, 1067)),
    ((1537, 1540), (1537, 1540)),
    ((743, 748), (1486, 1489)),
    ((1162, 1167), (1067, 1072)),
    ((242, 246), (1260, 1264)),
    ((1344, 1348), (1256, 1260)),
    ((1348, 1352), (1264, 1268)),
    ((263, 266), (1465, 1468)),
    ((498, 502), (498, 502)),
    ((498, 506), (498, 502)),
    ((205, 216), (183, 194)),
    ((940, 946), (784, 790)),
    ((689, 696), (591, 598)),
    ((514, 522), (442, 450)),
    ((703, 710), (598, 605)),
    ((1172, 1177), (1072, 1077)),
    ((401, 403), (1250, 1252)),
    ((710, 717), (316, 326)),
    ((389, 398), (1047, 1052)),
    ((1177, 1182), (1077, 1082)),
    ((724, 731), (605, 612)),
    ((159, 169), (327, 328)),
    ((398, 403), (1240, 1244)),
    ((680, 683), (1468, 1471)),
    ((952, 958), (796, 802)),
    ((958, 964), (790, 796)),
    ((1588, 1590), (1584, 1586)),
    ((970, 976), (802, 808)),
    ((1364, 1368), (1268, 1272)),
    ((1546, 1549), (1471, 1474)),
    ((1197, 1202), (1082, 1087)),
    ((276, 286), (216, 226)),
    ((976, 979), (1474, 1477)),
    ((982, 988), (808, 814)),
    ((738, 745), (612, 619)),
    ((546, 554), (450, 458)),
    ((407, 416), (1047, 1052)),
    ((988, 994), (814, 820)),
    ((6, 7), (609, 610)),
    ((1006, 1012), (820, 826)),
    ((960, 964), (792, 796)),
    ((1552, 1555), (1477, 1480)),
    ((1388, 1392), (1272, 1276)),
    ((4, 5), (220, 221)),
    ((1396, 1399), (1480, 1483)),
    ((1207, 1212), (1087, 1092)),
    ((1018, 1024), (838, 844)),
    ((291, 293), (291, 293)),
    ((1024, 1030), (826, 832)),
    ((1030, 1036), (844, 850)),
    ((1036, 1042), (832, 838)),
    ((84, 87), (1483, 1486)),
    ((1217, 1222), (1092, 1097)),
    ((1564, 1567), (1564, 1567)),
    ((636, 639), (1486, 1489)),
    ((562, 570), (458, 466)),
    ((103, 110), (619, 626)),
    ((1424, 1428), (1276, 1280)),
    ((1428, 1432), (1280, 1284)),
    ((1570, 1573), (1489, 1492)),
    ((1436, 1440), (1284, 1288)),
];

/// Returns the `listings` language of the first class that has one.
pub(crate) fn listings_language(attr: &Attr) -> Option<&'static str> {
    attr.classes.iter().find_map(|class| {
        let lower = class.to_ascii_lowercase();
        LISTINGS_LANGUAGES
            .binary_search_by(|&(name, _)| language_text(name).cmp(lower.as_str()))
            .ok()
            .map(|index| language_text(LISTINGS_LANGUAGES[index].1))
    })
}

pub(crate) fn listings_attributes(attr: &Attr) -> impl Iterator<Item = (&str, &str)> {
    attr.attributes.iter().filter_map(|(key, value)| {
        (!matches!(key.as_str(), "exports" | "tangle" | "results"))
            .then_some((key.as_str(), value.as_str()))
    })
}

/// A line break that joins lines of a line block or paragraphs of a caption.
static LINE_BREAK: Inline = Inline::LineBreak;
static SPACE: Inline = Inline::Space;

/// Splits code into lines. A final newline gives no empty line.
fn code_lines(code: &str) -> impl Iterator<Item = &str> {
    code.strip_suffix('\n').unwrap_or(code).split('\n')
}

/// Returns `true` for the classes that ask for line numbers.
pub(crate) fn has_number_lines(attr: &Attr) -> bool {
    attr.has_class("numberLines") || attr.has_class("number-lines")
}

/// Returns `true` when the highlighter knows the language name.
pub(crate) fn is_known_language(name: &str) -> bool {
    LANGUAGES
        .binary_search_by(|&span| {
            language_text(span)
                .bytes()
                .cmp(name.bytes().map(|b| b.to_ascii_lowercase()))
        })
        .is_ok()
}

impl LatexWriter<'_> {
    /// Wraps the output of `body` in the environments of `attr`'s `lang` and `dir`.
    pub(crate) fn write_language_and_direction(
        &mut self,
        attr: &Attr,
        body: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let dir = match attr.get("dir") {
            Some("rtl") => Some("RTL"),
            Some("ltr") => Some("LTR"),
            _ => None,
        };
        let lang = attr.get("lang").and_then(crate::lang::babel_name);
        if let Some(dir) = dir {
            self.out.text_parts(&["\\begin{", dir, "}"]);
            self.out.cr();
        }
        if let Some(name) = lang {
            self.out.text_parts(&["\\begin{otherlanguage}{", name, "}"]);
            self.out.blankline();
        }
        let result = body(self);
        if lang.is_some() {
            self.out.blankline();
            self.out.text("\\end{otherlanguage}");
        }
        if let Some(dir) = dir {
            self.out.cr();
            self.out.text_parts(&["\\end{", dir, "}"]);
        }
        result
    }

    /// Writes one item of a `vsep` sequence into `self.out`.
    ///
    /// Streams directly without temporary tapes by deferring the separating
    /// blank line in [`LatexSink`] until the first event that emits output.
    pub(crate) fn write_vsep_item(
        &mut self,
        wrote: &mut bool,
        render: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        if !*wrote {
            let mark = self.out.mark();
            render(self)?;
            if self.out.wrote_since(mark) {
                *wrote = true;
            }
            return Ok(());
        }
        let sep = self.out.defer_blankline();
        let result = render(self);
        self.out.end_deferred_sep(sep);
        result
    }

    /// Renders a slice of blocks into `self.out`, separated by blank lines.
    pub(crate) fn write_blocks(&mut self, blocks: &[Block]) -> Result<()> {
        let mut wrote = false;
        self.write_blocks_after(&mut wrote, blocks)
    }

    /// Renders an iterator of blocks into `self.out`, separated by blank lines.
    pub(crate) fn write_blocks_iter<'b>(
        &mut self,
        blocks: impl IntoIterator<Item = &'b Block>,
    ) -> Result<()> {
        let mut wrote = false;
        self.write_blocks_after(&mut wrote, blocks)
    }

    /// Appends blocks to a `vsep` sequence already tracked by `wrote`.
    pub(crate) fn write_blocks_after<'b>(
        &mut self,
        wrote: &mut bool,
        blocks: impl IntoIterator<Item = &'b Block>,
    ) -> Result<()> {
        for block in blocks {
            self.write_vsep_item(wrote, |w| w.write_block_with_notes(block))?;
        }
        Ok(())
    }

    /// Renders one block of a list of blocks, with the texts of notes in notes after it.
    pub(crate) fn write_block_with_notes(&mut self, block: &Block) -> Result<()> {
        self.empty_line = true;
        let mark = self.out.mark();
        let after_hfill =
            self.in_definition && matches!(block, Block::BulletList(_) | Block::OrderedList(..));
        if after_hfill {
            self.out.text("\\hfill");
            let deferred = self.out.defer_cr();
            let result = self.write_block(block);
            self.out.end_deferred_cr(deferred);
            result?;
        } else {
            self.write_block(block)?;
        }
        if !self.in_note && !self.block_notes.is_empty() {
            let notes = std::mem::take(&mut self.block_notes);
            if self.out.wrote_since(mark) {
                self.out.cr();
            }
            self.write_footnote_texts(notes);
        }
        Ok(())
    }

    pub(crate) fn write_block(&mut self, block: &Block) -> Result<()> {
        self.enter()?;
        let result = self.write_block_inner(block);
        self.leave();
        result
    }

    fn write_block_inner(&mut self, block: &Block) -> Result<()> {
        match block {
            Block::Plain(inlines) => self.write_inlines(inlines),
            Block::Para(inlines)
                if inlines.is_empty()
                    && self.options.extensions.contains(Extension::EmptyParagraphs) =>
            {
                self.out.text("\\hfill\\par");
                Ok(())
            }
            Block::Para(inlines) => {
                if self.beamer && is_pause(inlines) {
                    self.out.text("\\pause");
                    Ok(())
                } else {
                    self.write_inlines(inlines)
                }
            }
            Block::LineBlock(lines) => {
                let mut inlines: Vec<&Inline> = Vec::new();
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        inlines.push(&LINE_BREAK);
                    }
                    inlines.extend(line);
                }
                self.write_inline_seq(inlines.into_iter())
            }
            Block::CodeBlock(b) => {
                let (attr, code) = &**b;
                self.write_code_block(attr, code);
                Ok(())
            }
            Block::RawBlock(b) => {
                let (format, text) = &**b;
                if self.is_raw_tex(format) {
                    self.out.text(text);
                } else {
                    self.warnings
                        .push(LogMessage::BlockNotRendered(weavon_native::show_block(
                            block,
                            self.max_depth,
                        )));
                }
                Ok(())
            }
            // In Beamer, a block quote that holds only a list switches the
            // incremental display of the list.
            Block::BlockQuote(blocks)
                if self.beamer
                    && matches!(
                        blocks.as_slice(),
                        [
                            Block::BulletList(_)
                                | Block::OrderedList(..)
                                | Block::DefinitionList(_)
                        ]
                    ) =>
            {
                self.incremental = !self.incremental;
                let result = self.write_blocks(blocks);
                self.incremental = !self.incremental;
                result
            }
            Block::BlockQuote(blocks) => {
                self.out.ascii("\\begin{quote}");
                self.out.cr();
                let was_in_quote = self.in_quote;
                self.in_quote = true;
                let result = self.write_blocks(blocks);
                self.in_quote = was_in_quote;
                result?;
                self.out.cr();
                self.out.ascii("\\end{quote}");
                Ok(())
            }
            Block::BulletList(items) => self.write_bullet_list(items),
            Block::OrderedList(b) => {
                let (attributes, items) = &**b;
                self.write_ordered_list(attributes, items)
            }
            Block::DefinitionList(items) => self.write_definition_list(items),
            Block::Header(b) => {
                let (level, attr, inlines) = &**b;
                self.write_header(*level, attr, inlines)
            }
            Block::HorizontalRule => {
                self.out
                    .ascii("\\begin{center}\\rule{0.5\\linewidth}{0.5pt}\\end{center}");
                Ok(())
            }
            Block::Table(table) => self.write_table(table),
            Block::Figure(b) => {
                let (attr, caption, blocks) = &**b;
                self.write_figure(attr, caption, blocks)
            }
            Block::Div(b) => {
                let (attr, blocks) = &**b;
                self.write_div(attr, blocks)
            }
        }
    }

    pub(crate) fn write_block_anchor(&mut self, identifier: &str) {
        if !identifier.is_empty() {
            let label = crate::escape::to_label_cow(identifier);
            if label.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
                self.out
                    .ascii_parts(&["\\protect\\phantomsection\\label{", &label, "}"]);
            } else {
                self.out
                    .text_parts(&["\\protect\\phantomsection\\label{", &label, "}"]);
            }
        }
    }

    fn listings_block_option(&self, key: &str, value: &str) -> String {
        if value.chars().all(char::is_alphanumeric) {
            format!("{key}={value}")
        } else {
            format!("{key}={{{}}}", self.escape(StringContext::Text, value))
        }
    }

    fn write_code_block(&mut self, attr: &Attr, code: &str) {
        self.saw_code = true;
        // A note needs the environment of `fancyvrb`. Code that holds the
        // end of the environment gets the highlighting environment.
        let verbatim = if self.in_note { "Verbatim" } else { "verbatim" };
        let literate = self.options.extensions.contains(Extension::LiterateHaskell)
            && attr.has_class("literate")
            && attr.has_class("haskell");
        if !self.options.listings {
            self.usage.verbatim_in_note |= self.in_note;
        }
        // Pandoc ends each code block except a `verbatim` environment with
        // a line end inside the flushed block. A template keeps it, because
        // it removes only a final line end outside the block.
        let mut inner_line_end = true;
        self.out.open_flush();
        if !attr.id.is_empty() && !self.options.listings {
            self.write_block_anchor(&attr.id);
            self.out.ascii("%");
            self.out.cr();
        }
        if literate {
            self.usage.lhs = true;
            self.out.text("\\begin{code}");
            self.out.cr();
            self.out.text(code);
            self.out.cr();
            self.out.text("\\end{code}");
        } else if self.options.listings {
            let mut options: Vec<String> = Vec::new();
            if let Some(language) = listings_language(attr) {
                options.push(format!("language={language}"));
            }
            if attr.has_class("numberLines") {
                options.push("numbers=left".into());
            }
            options.extend(listings_attributes(attr).map(|(key, value)| {
                let key = if key == "startFrom" {
                    "firstnumber"
                } else {
                    key
                };
                self.listings_block_option(key, value)
            }));
            if !attr.id.is_empty() {
                options.push(format!("label={}", to_label(&attr.id)));
            }
            if options.is_empty() {
                self.out.text("\\begin{lstlisting}");
            } else {
                let joined = options.join(", ");
                self.out.text_parts(&["\\begin{lstlisting}[", &joined, "]"]);
            }
            self.out.cr();
            self.out.text(code);
            self.out.cr();
            self.out.text("\\end{lstlisting}");
        } else if let Some(outcome) = self.highlight_into(attr, code, false) {
            match outcome {
                crate::highlight::HighlightOutcome::Written => {
                    self.usage.highlighting = true;
                    self.emit_highlighted_block();
                }
                crate::highlight::HighlightOutcome::Failed => {
                    inner_line_end = false;
                    self.out.text_parts(&["\\begin{", verbatim, "}"]);
                    self.out.cr();
                    self.write_raw_code_body(code);
                    self.out.cr();
                    self.out.text_parts(&["\\end{", verbatim, "}"]);
                }
            }
        } else if code.contains(if self.in_note {
            "\\end{Verbatim}"
        } else {
            "\\end{verbatim}"
        }) || (!attr.classes.is_empty() && self.options.highlight_style.is_some())
        {
            self.usage.highlighting = true;
            let mut options = String::new();
            if has_number_lines(attr) {
                options.push_str("numbers=left,,");
                if let Some(start) = attr.get("startFrom") {
                    options.push_str("firstnumber=");
                    options.push_str(start);
                    options.push(',');
                }
            }
            self.out.text("\\begin{Shaded}");
            self.out.newline();
            self.out
                .text_parts(&["\\begin{Highlighting}[", &options, "]"]);
            self.out.newline();
            for (index, line) in code_lines(code).enumerate() {
                if index > 0 {
                    self.out.newline();
                }
                if !line.is_empty() {
                    let escaped = highlight_escape(line);
                    self.out.text_parts(&["\\NormalTok{", &escaped, "}"]);
                }
            }
            self.out.newline();
            self.out.text("\\end{Highlighting}");
            self.out.cr();
            self.out.text("\\end{Shaded}");
        } else {
            inner_line_end = false;
            self.out.ascii_parts(&["\\begin{", verbatim, "}"]);
            self.out.cr();
            self.write_raw_code_body(code);
            self.out.cr();
            self.out.ascii_parts(&["\\end{", verbatim, "}"]);
        }
        if inner_line_end {
            self.out.cr();
        }
        self.out.close();
        if !self.options.listings {
            self.out.cr();
        }
    }

    fn write_raw_code_body(&mut self, code: &str) {
        let bytes = code.as_bytes();
        if !bytes.is_empty() && bytes[0] != b'\n' && bytes[bytes.len() - 1] != b'\n' {
            let mut last_nl = None;
            let mut all_printable = true;
            for (i, &b) in bytes.iter().enumerate() {
                if b == b'\n' {
                    last_nl = Some(i);
                } else if !(0x20..=0x7e).contains(&b) {
                    all_printable = false;
                    break;
                }
            }
            if all_printable && let Some(nl) = last_nl {
                self.out.text_ascii_multiline(code, bytes.len() - nl - 1);
                return;
            }
        }
        self.out.text(code);
    }

    fn write_list_item(&mut self, blocks: &[Block], task_list: bool) -> Result<()> {
        let task = match blocks.split_first() {
            Some((Block::Plain(inlines) | Block::Para(inlines), tail)) if task_list => {
                task_marker(inlines).map(|(marker, remaining)| (marker, remaining, tail))
            }
            _ => None,
        };
        if let Some((marker, remaining, tail)) = task {
            let remaining = match remaining.split_first() {
                Some((Inline::Space, rest)) => rest,
                _ => remaining,
            };
            self.out.text_parts(&["\\item[", marker, "]"]);
            let deferred = self.out.defer_cr();
            self.out.open_nest(2);
            let mut wrote = false;
            let mark = self.out.mark();
            self.empty_line = true;
            let result = self
                .enter()
                .and_then(|()| {
                    let res = self.write_inlines(remaining);
                    self.leave();
                    res
                })
                .and_then(|()| {
                    if self.out.wrote_since(mark) {
                        wrote = true;
                    }
                    self.write_blocks_after(&mut wrote, tail)
                });
            self.out.close();
            self.out.end_deferred_cr(deferred);
            return result;
        }
        let label = if matches!(blocks.first(), Some(Block::Header(..))) {
            "\\item ~"
        } else {
            "\\item"
        };
        self.out.ascii(label);
        let guaranteed_non_empty = matches!(
            blocks.first(),
            Some(Block::Plain(inlines) | Block::Para(inlines))
                if matches!(inlines.first(), Some(Inline::Str(s)) if !s.is_empty())
        );
        if guaranteed_non_empty {
            self.out.cr();
            self.out.open_nest(2);
            let result = self.write_blocks(blocks);
            self.out.close();
            return result;
        }
        let deferred = self.out.defer_cr();
        self.out.open_nest(2);
        let result = self.write_blocks(blocks);
        self.out.close();
        self.out.end_deferred_cr(deferred);
        result
    }

    fn write_bullet_list(&mut self, items: &[Vec<Block>]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let begin = if self.beamer && self.incremental {
            "\\begin{itemize}[<+->]"
        } else {
            "\\begin{itemize}"
        };
        self.out.ascii(begin);
        if is_tight(items, self.max_depth) {
            self.out.cr();
            self.out.ascii("\\tightlist");
        }
        for item in items {
            self.out.cr();
            self.write_list_item(item, true)?;
        }
        self.out.cr();
        self.out.ascii("\\end{itemize}");
        Ok(())
    }

    fn write_ordered_list(
        &mut self,
        attributes: &ListAttributes,
        items: &[Vec<Block>],
    ) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        self.enum_level += 1;
        let level = self.enum_level;
        let counter: std::borrow::Cow<'static, str> = match level {
            1 => std::borrow::Cow::Borrowed("enumi"),
            2 => std::borrow::Cow::Borrowed("enumii"),
            3 => std::borrow::Cow::Borrowed("enumiii"),
            4 => std::borrow::Cow::Borrowed("enumiv"),
            _ => std::borrow::Cow::Owned(format!("enum{}", roman(level))),
        };
        let style = attributes.style;
        let delim = attributes.delim;
        let begin = if self.beamer && self.incremental {
            "\\begin{enumerate}[<+->]"
        } else {
            "\\begin{enumerate}"
        };
        self.out.ascii(begin);
        if !((style == ListNumberStyle::DefaultStyle && delim == ListNumberDelim::DefaultDelim)
            || (self.beamer
                && style == ListNumberStyle::Decimal
                && delim == ListNumberDelim::Period))
        {
            self.out.cr();
            if self.beamer {
                let number = match style {
                    ListNumberStyle::LowerRoman => "i",
                    ListNumberStyle::UpperRoman => "I",
                    ListNumberStyle::LowerAlpha => "a",
                    ListNumberStyle::UpperAlpha => "A",
                    ListNumberStyle::DefaultStyle
                    | ListNumberStyle::Example
                    | ListNumberStyle::Decimal => "1",
                };
                match delim {
                    ListNumberDelim::OneParen => self.out.ascii_parts(&["[", number, ")]"]),
                    ListNumberDelim::TwoParens => self.out.ascii_parts(&["[(", number, ")]"]),
                    ListNumberDelim::Period | ListNumberDelim::DefaultDelim => {
                        self.out.ascii_parts(&["[", number, ".]"]);
                    }
                }
            } else {
                let number = match style {
                    ListNumberStyle::LowerRoman => "\\roman",
                    ListNumberStyle::UpperRoman => "\\Roman",
                    ListNumberStyle::LowerAlpha => "\\alph",
                    ListNumberStyle::UpperAlpha => "\\Alph",
                    ListNumberStyle::DefaultStyle
                    | ListNumberStyle::Example
                    | ListNumberStyle::Decimal => "\\arabic",
                };
                match delim {
                    ListNumberDelim::OneParen => {
                        self.out.ascii_parts(&[
                            "\\def\\label",
                            &counter,
                            "{",
                            number,
                            "{",
                            &counter,
                            "})}",
                        ]);
                    }
                    ListNumberDelim::TwoParens => {
                        self.out.ascii_parts(&[
                            "\\def\\label",
                            &counter,
                            "{(",
                            number,
                            "{",
                            &counter,
                            "})}",
                        ]);
                    }
                    ListNumberDelim::Period | ListNumberDelim::DefaultDelim => {
                        self.out.ascii_parts(&[
                            "\\def\\label",
                            &counter,
                            "{",
                            number,
                            "{",
                            &counter,
                            "}.}",
                        ]);
                    }
                }
            }
        }
        if attributes.start != 1 && level <= 4 {
            self.out.cr();
            self.out.text(&format!(
                "\\setcounter{{{counter}}}{{{}}}",
                attributes.start.wrapping_sub(1)
            ));
        }
        if is_tight(items, self.max_depth) {
            self.out.cr();
            self.out.ascii("\\tightlist");
        }
        let mut failure = None;
        for item in items {
            self.out.cr();
            if let Err(error) = self.write_list_item(item, false) {
                failure = Some(error);
                break;
            }
        }
        self.enum_level -= 1;
        if let Some(error) = failure {
            return Err(error);
        }
        self.out.cr();
        self.out.ascii("\\end{enumerate}");
        Ok(())
    }

    fn write_definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let tight = items.iter().all(|(_, definitions)| {
            definitions
                .iter()
                .all(|definition| is_tight(std::slice::from_ref(definition), self.max_depth))
        });
        let begin = if self.beamer && self.incremental {
            "\\begin{description}[<+->]"
        } else {
            "\\begin{description}"
        };
        self.out.ascii(begin);
        if tight {
            self.out.cr();
            self.out.ascii("\\tightlist");
        }
        let mut notes: Vec<Vec<(usize, Tape)>> = Vec::new();
        for (term, definitions) in items {
            let plain_term =
                !self.options.prefer_ascii && self.depth < self.max_depth && is_plain_term(term);
            self.out.cr();
            if plain_term {
                let was_in_term = std::mem::replace(&mut self.in_term, true);
                self.out.ascii("\\item[");
                let res = self.write_inlines(term);
                self.in_term = was_in_term;
                res?;
                self.out.ascii("]");
            } else {
                let has_equals = term
                    .iter()
                    .any(|inline| matches!(inline, Inline::Str(text) if text.contains('=')));
                let was_in_term = std::mem::replace(&mut self.in_term, true);
                let term = self.with_note_marks(|writer| writer.record(|w| w.write_inlines(term)));
                self.in_term = was_in_term;
                let (term_tape, term_notes) = term?;
                if !term_notes.is_empty() {
                    notes.push(term_notes);
                }
                // A closing bracket or an equals sign can change how LaTeX reads the label.
                let braced = has_equals || has_unescaped_close_bracket(&term_tape.render(None));
                if braced {
                    self.out.text("\\item[{");
                    self.emit(term_tape);
                    self.out.text("}]");
                } else {
                    self.out.text("\\item[");
                    self.emit(term_tape);
                    self.out.text("]");
                }
            }
            let first = definitions.first().and_then(|blocks| blocks.first());
            if matches!(first, Some(Block::Header(..) | Block::CodeBlock(..))) {
                self.out.text(" ~ ");
            }
            let deferred = self.out.defer_cr();
            let mut wrote = false;
            let was_in_definition = self.in_definition;
            for (index, definition) in definitions.iter().enumerate() {
                // Each list in the first block of the first definition follows `\\hfill`.
                let split = usize::from(!definition.is_empty());
                self.in_definition = index == 0;
                let first_res = self.write_blocks_after(&mut wrote, &definition[..split]);
                self.in_definition = false;
                let rest_res = first_res
                    .and_then(|()| self.write_blocks_after(&mut wrote, &definition[split..]));
                if let Err(err) = rest_res {
                    self.in_definition = was_in_definition;
                    self.out.end_deferred_cr(deferred);
                    return Err(err);
                }
            }
            self.in_definition = was_in_definition;
            self.out.end_deferred_cr(deferred);
        }
        self.out.cr();
        self.out.ascii("\\end{description}");
        for term_notes in notes {
            self.out.cr();
            self.write_footnote_texts(term_notes);
        }
        Ok(())
    }

    fn adjusted_header_level(&self, level: i64) -> i64 {
        let mut level = level
            .saturating_sub(1)
            .saturating_add(self.top_level_offset());
        // Beamer has no chapters: the levels below a part move up by one.
        if self.beamer
            && level >= 0
            && matches!(
                self.options.top_level_division,
                TopLevelDivision::TopLevelPart | TopLevelDivision::TopLevelChapter
            )
        {
            level = level.saturating_add(1);
        }
        level
    }

    pub(crate) fn write_header(
        &mut self,
        level: i64,
        attr: &Attr,
        inlines: &[Inline],
    ) -> Result<()> {
        self.write_language_and_direction(attr, |w| w.write_header_command(level, attr, inlines))
    }

    /// Renders a heading with no language or direction environment.
    pub(crate) fn write_header_command(
        &mut self,
        level: i64,
        attr: &Attr,
        inlines: &[Inline],
    ) -> Result<()> {
        let was_in_heading = self.in_heading;
        self.in_heading = true;
        let result = self.write_header_inner(level, attr, inlines);
        self.in_heading = was_in_heading;
        result
    }

    fn write_header_inner(&mut self, level: i64, attr: &Attr, inlines: &[Inline]) -> Result<()> {
        let level = self.adjusted_header_level(level);
        let section = match level {
            ..-1 => "",
            -1 => "part",
            0 => "chapter",
            1 => "section",
            2 => "subsection",
            3 => "subsubsection",
            4 => "paragraph",
            5 => "subparagraph",
            _ => {
                return self.write_inlines(inlines);
            }
        };
        let unnumbered = attr.has_class("unnumbered");
        let unlisted = attr.has_class("unlisted");
        let star = if unnumbered { "*" } else { "" };
        if !self.options.prefer_ascii
            && self.options.wrap_text != weavon_core::WrapOption::WrapPreserve
            && self.depth < self.max_depth
            && is_plain_heading_inlines(inlines)
        {
            if self.in_quote {
                self.out.ascii("\\mbox{}%");
                self.out.cr();
            }
            let wraps = self.options.wrap_text == weavon_core::WrapOption::WrapAuto;
            let label = (!attr.id.is_empty()).then(|| crate::escape::to_label_cow(&attr.id));
            let label_ascii = label
                .as_deref()
                .filter(|lbl| lbl.bytes().all(|b| (0x20..=0x7e).contains(&b)));
            weavon_latex_core::write_plain_heading_fast(
                self.out.flush_and_sink_mut(),
                section,
                star,
                inlines,
                label_ascii,
                wraps,
            );
            if !inlines.is_empty() {
                self.empty_line = false;
            }
            if let Some(lbl) = label.as_deref()
                && label_ascii.is_none()
            {
                self.out.text_parts(&["\\label{", lbl, "}"]);
            }
            if unnumbered && !unlisted {
                self.out.cr();
                self.out
                    .ascii_parts(&["\\addcontentsline{toc}{", section, "}{"]);
                self.write_inlines(inlines)?;
                self.out.ascii("}");
            }
            return Ok(());
        }
        let outer_saw_invalid = std::mem::replace(&mut self.saw_invalid, false);
        let text = self.record(|w| w.write_inlines(inlines));
        let invalid = self.saw_invalid;
        self.saw_invalid |= outer_saw_invalid;
        let text = text?;
        let only_invalid = inlines.iter().all(is_invalid_in_bookmark);
        let optional = if !unnumbered && invalid && !only_invalid {
            let cleaned = self.without_invalid(|w| w.record(|w| w.write_inlines(inlines)))?;
            if cleaned.is_empty() {
                self.out.recycle(cleaned);
                None
            } else {
                Some(cleaned)
            }
        } else {
            None
        };
        let plain = self.escape(
            StringContext::Text,
            &weavon_core::shared::stringify(inlines),
        );
        let is_plain = text.render(None) == plain;
        if self.in_quote {
            self.out.text("\\mbox{}%");
            self.out.cr();
        }
        self.out.text_parts(&["\\", section, star]);
        if let Some(opt) = optional {
            self.out.text("[");
            self.emit(opt);
            self.out.text("]");
        }
        if is_plain {
            self.out.text("{");
            self.emit(text);
            self.out.text("}");
        } else {
            self.out.text("{\\texorpdfstring{");
            self.emit(text);
            self.out.text("}{");
            self.out.text(&plain);
            self.out.text("}}");
        }
        if !attr.id.is_empty() {
            let label = crate::escape::to_label_cow(&attr.id);
            self.out.text_parts(&["\\label{", &label, "}"]);
        }
        if unnumbered && !unlisted {
            self.out.cr();
            self.out
                .text_parts(&["\\addcontentsline{toc}{", section, "}{"]);
            // The entry of the table of contents has no links.
            let was_plain = std::mem::replace(&mut self.links_as_groups, true);
            let result = self.without_invalid(|w| w.write_inlines(inlines));
            self.links_as_groups = was_plain;
            result?;
            self.out.text("}");
        }
        Ok(())
    }

    fn write_figure(&mut self, attr: &Attr, caption: &Caption, blocks: &[Block]) -> Result<()> {
        if let [table @ Block::Table(_)] = blocks {
            // A figure that holds only a table is the table.
            return self.write_block(table);
        }
        if blocks.iter().any(|block| matches!(block, Block::Table(_))) {
            // A table is a float itself: the figure gives no float around it.
            return if blocks.len() > 1 {
                self.write_subfigures(blocks)
            } else {
                self.write_blocks(blocks)
            };
        }
        if self.in_minipage_env {
            // A float cannot be in a minipage: the figure is centered text.
            self.out.text("\\begin{center}");
            self.out.cr();
            let mut wrote = false;
            self.write_vsep_item(&mut wrote, |w| w.write_blocks(blocks))?;
            self.write_vsep_item(&mut wrote, |w| w.write_caption_text(&caption.long))?;
            self.out.cr();
            self.out.text("\\end{center}");
            return Ok(());
        }
        let nested = self.in_figure_body;
        let caption_above =
            self.options.figure_caption_position == weavon_core::CaptionPosition::CaptionAbove;
        let render_contents = |w: &mut Self| -> Result<()> {
            if blocks.len() > 1 {
                w.write_subfigures(blocks)
            } else {
                let was_in_body = w.in_figure_body;
                w.in_figure_body = true;
                let res = w.write_blocks(blocks);
                w.in_figure_body = was_in_body;
                res
            }
        };
        if caption_above {
            // Render body before caption so warnings and usage match Pandoc order.
            let contents = self.record(render_contents)?;
            if nested {
                self.out.text("\\centering");
            } else {
                self.out.cr();
                self.out.text("\\begin{figure}");
                self.out.cr();
                self.out.text("\\centering");
            }
            let ((), notes) = self.with_note_marks(|w| {
                w.out.cr();
                w.write_caption(caption, &attr.id)
            })?;
            if !contents.is_empty() {
                self.out.cr();
                self.emit(contents);
            } else {
                self.out.recycle(contents);
            }
            if !nested {
                self.out.cr();
                self.out.text("\\end{figure}");
            }
            if !notes.is_empty() {
                self.out.cr();
                self.write_footnote_texts(notes);
            }
            return Ok(());
        }
        // A float starts on a new line, also after the text of a note.
        if nested {
            self.out.text("\\centering");
        } else {
            self.out.cr();
            self.out.text("\\begin{figure}");
            self.out.cr();
            self.out.text("\\centering");
        }
        self.out.cr();
        render_contents(self)?;
        let ((), notes) = self.with_note_marks(|w| {
            w.out.cr();
            w.write_caption(caption, &attr.id)
        })?;
        if !nested {
            self.out.cr();
            self.out.text("\\end{figure}");
        }
        if !notes.is_empty() {
            self.out.cr();
            self.write_footnote_texts(notes);
        }
        Ok(())
    }

    /// Renders the blocks of a figure that holds figures side by side.
    fn write_subfigures(&mut self, blocks: &[Block]) -> Result<()> {
        let width = crate::shared::show_fl(0.9 / blocks.len() as f64);
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                self.out.cr();
                self.out.text("\\hfill");
                self.out.cr();
            }
            let is_figure = matches!(block, Block::Figure(..));
            let environment = if is_figure { "subfigure" } else { "minipage" };
            self.out
                .text_parts(&["\\begin{", environment, "}[t]{", &width, "\\linewidth}"]);
            self.out.cr();
            if is_figure {
                let was_in_body = self.in_figure_body;
                self.in_figure_body = true;
                let res = self.write_block(block);
                self.in_figure_body = was_in_body;
                self.usage.subfigure = true;
                res?;
            } else {
                self.write_block(block)?;
            }
            self.out.cr();
            self.out.text_parts(&["\\end{", environment, "}"]);
        }
        Ok(())
    }

    /// Renders `\caption[short]{long}\label{id}`.
    pub(crate) fn write_caption(&mut self, caption: &Caption, identifier: &str) -> Result<()> {
        let was_in_caption = std::mem::replace(&mut self.in_caption, true);
        let outer_saw_note = std::mem::replace(&mut self.saw_note, false);
        // A caption starts a line, so a line break after code gets a strut.
        self.empty_line = true;
        let long = self.record(|w| w.write_caption_text(&caption.long));
        let has_note = self.saw_note;
        self.saw_note |= outer_saw_note;
        let long = match long {
            Ok(tape) => tape,
            Err(err) => {
                self.in_caption = was_in_caption;
                return Err(err);
            }
        };
        self.out.text("\\caption");
        let short_result = match &caption.short {
            Some(short) => {
                self.out.text("[");
                let res = self.write_inlines(short);
                self.out.text("]");
                res
            }
            None if has_note => {
                self.out.text("[");
                let res = self.without_notes(|w| w.write_caption_text(&caption.long));
                self.out.text("]");
                res
            }
            None => Ok(()),
        };
        self.in_caption = was_in_caption;
        if let Err(err) = short_result {
            self.out.recycle(long);
            return Err(err);
        }
        self.out.text("{");
        self.emit(long);
        self.out.text("}");
        if !identifier.is_empty() {
            let label = to_label(identifier);
            self.out.text_parts(&["\\label{", &label, "}"]);
        }
        Ok(())
    }

    /// Renders a repeated longtable caption `\caption[]{long}` with notes omitted.
    pub(crate) fn write_repeated_caption(&mut self, caption: &Caption) -> Result<()> {
        let was_in_caption = std::mem::replace(&mut self.in_caption, true);
        self.empty_line = true;
        self.out.text("\\caption[]{");
        let result = self.without_notes(|w| w.write_caption_text(&caption.long));
        self.in_caption = was_in_caption;
        result?;
        self.out.text("}");
        Ok(())
    }

    pub(crate) fn write_caption_text(&mut self, blocks: &[Block]) -> Result<()> {
        let mut inlines: Vec<Cow<'_, Inline>> = Vec::new();
        let budget = self.max_depth.saturating_sub(self.depth);
        caption_blocks(blocks, &mut inlines, budget)?;
        self.write_inline_seq(inlines.iter().map(AsRef::as_ref))
    }

    /// Renders with notes left out, for a short caption.
    pub(crate) fn without_notes<T>(
        &mut self,
        render: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let was_skipping = std::mem::replace(&mut self.skip_notes, true);
        let result = render(self);
        self.skip_notes = was_skipping;
        result
    }

    /// Renders with notes, images and spans with an identifier left out.
    pub(crate) fn without_invalid<T>(
        &mut self,
        render: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let was_skipping = std::mem::replace(&mut self.skip_invalid, true);
        let result = render(self);
        self.skip_invalid = was_skipping;
        result
    }

    fn write_div(&mut self, attr: &Attr, blocks: &[Block]) -> Result<()> {
        let was_incremental = self.incremental;
        if self.beamer {
            if attr.has_class("incremental") {
                self.incremental = true;
            } else if attr.has_class("nonincremental") {
                self.incremental = false;
            }
        }
        let references = attr.id == "refs";
        let was_in_references = self.in_references;
        self.in_references = references;
        if was_in_references && attr.has_class("csl-entry") {
            self.out
                .text_parts(&["\\bibitem[\\citeproctext]{", &attr.id, "}"]);
            let deferred = self.out.defer_cr();
            let result = self.write_blocks(blocks);
            self.out.end_deferred_cr(deferred);
            self.in_references = was_in_references;
            self.incremental = was_incremental;
            return result;
        }
        let moved_id = matches!(
            (attr.id.is_empty(), blocks.split_first()),
            (false, Some((Block::Header(b), _))) if b.1.id.is_empty()
        );
        let write_anchor =
            !moved_id && !(self.beamer && attr.has_class("notes")) && !attr.id.is_empty();
        let anchor_deferred = if write_anchor {
            self.write_block_anchor(&attr.id);
            Some(self.out.defer_cr())
        } else {
            None
        };
        let wrap_csl = references && !blocks.is_empty();
        if wrap_csl {
            self.usage.csl_refs = true;
        }
        let render_body = |w: &mut Self| -> Result<()> {
            let render_blocks = |w: &mut Self| -> Result<()> {
                if moved_id && let Some((Block::Header(b), rest)) = blocks.split_first() {
                    let (level, heading, title) = &**b;
                    // A heading with no identifier takes the identifier of its div.
                    let mut heading = heading.clone();
                    heading.id.clone_from(&attr.id);
                    let mut wrote = false;
                    let mark = w.out.mark();
                    w.enter()?;
                    let first = w.write_header(*level, &heading, title);
                    w.leave();
                    first?;
                    if w.out.wrote_since(mark) {
                        wrote = true;
                    }
                    w.write_blocks_after(&mut wrote, rest)
                } else {
                    w.write_blocks(blocks)
                }
            };
            if wrap_csl {
                let hanging = if attr.has_class("hanging-indent") {
                    "1"
                } else {
                    "0"
                };
                let spacing = attr.get("entry-spacing").unwrap_or("1");
                w.out
                    .text_parts(&["\\begin{CSLReferences}{", hanging, "}{", spacing, "}"]);
                w.out.cr();
                let res = render_blocks(w);
                w.out.blankline();
                w.out.text("\\end{CSLReferences}");
                res
            } else {
                render_blocks(w)
            }
        };
        let result = if self.beamer {
            self.write_beamer_div(attr, |w| w.write_language_and_direction(attr, render_body))
        } else {
            self.write_language_and_direction(attr, render_body)
        };
        self.in_references = was_in_references;
        self.incremental = was_incremental;
        if let Some(deferred) = anchor_deferred {
            self.out.end_deferred_cr(deferred);
        }
        result
    }
}

/// Appends the inlines of caption blocks, with a line break between two
/// blocks. A list adds the inlines of its items with no break between them.
/// The oracle gave each rule.
fn caption_blocks<'b>(
    blocks: &'b [Block],
    out: &mut Vec<Cow<'b, Inline>>,
    budget: usize,
) -> Result<()> {
    let budget = budget.checked_sub(1).ok_or_else(crate::too_deep)?;
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            out.push(Cow::Borrowed(&LINE_BREAK));
        }
        caption_block(block, out, budget)?;
    }
    Ok(())
}

fn caption_block<'b>(
    block: &'b Block,
    out: &mut Vec<Cow<'b, Inline>>,
    budget: usize,
) -> Result<()> {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => {
            out.extend(inlines.iter().map(Cow::Borrowed));
        }
        Block::Header(b) => {
            let (_, _, inlines) = &**b;
            out.extend(inlines.iter().map(Cow::Borrowed));
        }
        Block::LineBlock(lines) => {
            for (index, line) in lines.iter().enumerate() {
                if index > 0 {
                    out.push(Cow::Borrowed(&LINE_BREAK));
                }
                out.extend(line.iter().map(Cow::Borrowed));
            }
        }
        Block::CodeBlock(b) => {
            let (attr, code) = &**b;
            out.push(Cow::Owned(Inline::code(attr.clone(), code.clone())));
        }
        Block::RawBlock(b) => {
            let (format, text) = &**b;
            out.push(Cow::Owned(Inline::raw_inline(format.clone(), text.clone())));
        }
        Block::BlockQuote(blocks) => {
            caption_blocks(blocks, out, budget)?;
        }
        Block::Div(b) => {
            let (_, blocks) = &**b;
            caption_blocks(blocks, out, budget)?;
        }
        Block::Figure(b) => {
            let (_, _, blocks) = &**b;
            caption_blocks(blocks, out, budget)?;
        }
        Block::BulletList(items) => {
            for item in items {
                caption_blocks(item, out, budget)?;
            }
        }
        Block::OrderedList(b) => {
            let (_, items) = &**b;
            for item in items {
                caption_blocks(item, out, budget)?;
            }
        }
        Block::DefinitionList(items) => {
            for (term, definitions) in items {
                out.extend(term.iter().map(Cow::Borrowed));
                out.push(Cow::Owned(Inline::Str(":".into())));
                out.push(Cow::Borrowed(&SPACE));
                for definition in definitions {
                    caption_blocks(definition, out, budget)?;
                }
            }
        }
        Block::Table(table) => {
            let rows = table
                .head
                .rows
                .iter()
                .chain(
                    table
                        .bodies
                        .iter()
                        .flat_map(|body| body.head.iter().chain(&body.body)),
                )
                .chain(&table.foot.rows);
            for (index, row) in rows.enumerate() {
                if index > 0 {
                    out.push(Cow::Borrowed(&LINE_BREAK));
                }
                for cell in &row.cells {
                    caption_blocks(&cell.content, out, budget)?;
                }
            }
        }
        Block::HorizontalRule => {}
    }
    Ok(())
}

fn is_pause(inlines: &[Inline]) -> bool {
    let dot = |inline: &Inline| matches!(inline, Inline::Str(text) if text == ".");
    matches!(inlines, [a, Inline::Space, b, Inline::Space, c] if dot(a) && dot(b) && dot(c))
}

/// A list is tight when each item starts with a `Plain` block or holds only
/// a tight list.
fn is_plain_heading_inlines(inlines: &[Inline]) -> bool {
    let mut prev_space = true;
    for inline in inlines {
        match inline {
            Inline::Str(text) => {
                if !prev_space
                    || text.is_empty()
                    || !is_plain_text(text)
                    || text.starts_with(' ')
                    || text.ends_with(' ')
                    || text.contains("  ")
                {
                    return false;
                }
                prev_space = false;
            }
            Inline::Space | Inline::SoftBreak => {
                if prev_space {
                    return false;
                }
                prev_space = true;
            }
            _ => return false,
        }
    }
    inlines.is_empty() || !prev_space
}

fn is_plain_term(inlines: &[Inline]) -> bool {
    inlines.iter().all(|inline| match inline {
        Inline::Str(text) => is_plain_text(text) && !text.contains('='),
        Inline::Space | Inline::SoftBreak => true,
        _ => false,
    })
}

fn has_unescaped_close_bracket(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b']' {
            let is_braced =
                i > 0 && i + 1 < bytes.len() && bytes[i - 1] == b'{' && bytes[i + 1] == b'}';
            let is_escaped = i > 0 && bytes[i - 1] == b'\\';
            if !is_braced && !is_escaped {
                return true;
            }
        }
    }
    false
}

fn is_tight(items: &[Vec<Block>], max_depth: usize) -> bool {
    let Some(depth) = max_depth.checked_sub(1) else {
        return false;
    };
    items.iter().all(|item| match item.as_slice() {
        [] | [Block::Plain(_), ..] => true,
        [Block::BulletList(inner)] => is_tight(inner, depth),
        [Block::OrderedList(b)] => is_tight(&b.1, depth),
        _ => false,
    })
}

fn task_marker(inlines: &[Inline]) -> Option<(&'static str, &[Inline])> {
    match inlines.split_first() {
        Some((Inline::Str(text), rest)) if text == "\u{2610}" => Some(("$\\square$", rest)),
        Some((Inline::Str(text), rest)) if text == "\u{2612}" => Some(("$\\boxtimes$", rest)),
        _ => None,
    }
}

/// Writes a number in lower-case Roman numerals, for LaTeX counter names.
fn roman(mut number: usize) -> String {
    const NUMERALS: [(usize, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while number >= value {
            out.push_str(numeral);
            number -= value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_list_is_sorted_for_binary_search() {
        assert!(
            LANGUAGES
                .windows(2)
                .all(|pair| language_text(pair[0]) < language_text(pair[1]))
        );
        assert!(
            LISTINGS_LANGUAGES
                .windows(2)
                .all(|pair| language_text(pair[0].0) < language_text(pair[1].0))
        );
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for &span in &LANGUAGES {
            let s = LANGUAGE_TEXT
                .get(usize::from(span.0)..usize::from(span.1))
                .expect("span");
            assert!(is_known_language(s), "{s}");
            for byte in s.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0xc01e_7ec8_9366_7429);
        let mut lfp: u64 = 0xcbf2_9ce4_8422_2325;
        for &(k, v) in &LISTINGS_LANGUAGES {
            let ks = LANGUAGE_TEXT
                .get(usize::from(k.0)..usize::from(k.1))
                .expect("span");
            let vs = LANGUAGE_TEXT
                .get(usize::from(v.0)..usize::from(v.1))
                .expect("span");
            let attr = Attr::new("", vec![weavon_ast::Text::new(ks)], vec![]);
            assert_eq!(listings_language(&attr), Some(vs));
            for byte in ks.bytes().chain([0xFF]).chain(vs.bytes()).chain([0xFF]) {
                lfp = (lfp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(lfp, 0x0124_1fd0_ecc2_63a8);
        assert!(is_known_language("Python"));
        assert!(!is_known_language("zzzz"));
    }

    #[test]
    fn highlight_escape_matches_the_oracle() {
        // Oracle: a code block with an unknown language class.
        assert_eq!(
            highlight_escape("a & b {x} \\y $ - '"),
            "a \\& b \\{x\\} \\textbackslash{}y $ {-} \\textquotesingle{}"
        );
        assert_eq!(
            highlight_escape("% # _ ^ ~ < > | \" ` -- … é"),
            "\\% \\# \\_ \\^{} \\textasciitilde{} \\textless{} \\textgreater{} | \" \\textasciigrave{} {-}{-} … é"
        );
    }

    fn latex(blocks: Vec<Block>, options: &weavon_core::WriterOptions) -> String {
        let doc = weavon_ast::Pandoc {
            meta: Default::default(),
            blocks,
        };
        (crate::write_latex(&doc, options, &mut weavon_core::Context::pure()).unwrap())
            .into_string()
    }

    fn code(classes: &[&str], attributes: &[(&str, &str)], code: &str) -> Block {
        let classes = classes.iter().map(|c| weavon_ast::Text::new(c)).collect();
        let attributes = attributes
            .iter()
            .map(|(k, v)| (weavon_ast::Text::new(k), weavon_ast::Text::new(v)))
            .collect();
        Block::code_block(Attr::new("", classes, attributes), code.into())
    }

    #[test]
    fn highlighted_code_has_the_tokens_of_the_language() {
        // The bytes of `pandoc -t latex` for these blocks.
        let options = weavon_core::WriterOptions::default();
        let block = code(&["rust", "numberLines"], &[("startFrom", "3")], "fn x(){}");
        assert_eq!(
            latex(vec![block], &options),
            "\\begin{Shaded}\n\\begin{Highlighting}[numbers=left,,firstnumber=3,]\n\
             \\KeywordTok{fn}\\NormalTok{ x()}\\OperatorTok{\\{\\}}\n\
             \\end{Highlighting}\n\\end{Shaded}\n"
        );
        let inline = Block::Para(vec![Inline::code(
            Attr::new("", vec!["rust".into()], Vec::new()),
            "fn".into(),
        )]);
        assert_eq!(latex(vec![inline], &options), "\\VERB|\\KeywordTok{fn}|");
        // An unknown class gives one `\NormalTok` per line.
        assert_eq!(
            latex(vec![code(&["foo"], &[], "x")], &options),
            "\\begin{Shaded}\n\\begin{Highlighting}[]\n\\NormalTok{x}\n\\end{Highlighting}\n\\end{Shaded}\n"
        );
    }

    #[test]
    fn listings_and_no_highlighting_give_no_tokens() {
        let mut options = weavon_core::WriterOptions::default();
        options.highlight_style = None;
        // `listings` has no Rust language.
        let block = || code(&["rust"], &[], "fn x");
        assert_eq!(
            latex(vec![block()], &options),
            "\\begin{verbatim}\nfn x\n\\end{verbatim}\n"
        );
        options.listings = true;
        assert_eq!(
            latex(vec![block()], &options),
            "\\begin{lstlisting}\nfn x\n\\end{lstlisting}\n"
        );
    }

    /// `pandoc -t latex --syntax-definition=nosuch.xml` for a definition
    /// whose rules include an undefined context: a warning for each code
    /// element, and plain `verbatim` and `\texttt` code, also for a code
    /// block with `\end{verbatim}` in it.
    #[test]
    fn a_highlighter_error_gives_plain_verbatim_code() {
        const NOSUCH: &str = r###"<language name="Tiny" extensions="*.tiny"><highlighting>
<contexts><context name="Normal" attribute="Normal Text"><IncludeRules context="##NoSuch"/></context></contexts>
<itemDatas><itemData name="Normal Text" defStyleNum="dsNormal"/></itemDatas>
</highlighting></language>"###;
        let mut options = weavon_core::WriterOptions::default();
        options.syntax_definitions = vec![weavon_core::LoadedFile {
            path: "nosuch.xml".into(),
            bytes: NOSUCH.as_bytes().into(),
        }];
        let inline = Block::Para(vec![Inline::code(
            Attr::new("", vec!["tiny".into()], Vec::new()),
            "y".into(),
        )]);
        let blocks = vec![
            code(&["tiny"], &[], "x"),
            inline,
            code(&["tiny", "numberLines"], &[], "z \\end{verbatim}"),
        ];
        let doc = weavon_ast::Pandoc {
            blocks,
            ..Default::default()
        };
        for write in [crate::write_latex, crate::write_beamer] {
            let mut context = weavon_core::Context::pure();
            let text = write(&doc, &options, &mut context).unwrap_or_default();
            assert!(
                text.contains(
                    "\\begin{verbatim}\nx\n\\end{verbatim}\n\n\\texttt{y}\n\n\
                     \\begin{verbatim}\nz \\end{verbatim}\n\\end{verbatim}"
                ),
                "{text}"
            );
            assert_eq!(context.log().len(), 3);
        }
    }
}
