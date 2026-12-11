use super::*;

pub(super) fn scan_dirs(context: &mut Context, roots: &[(String, usize)]) -> FontIndex {
    let mut index = FontIndex {
        roots: roots.iter().map(|(d, _)| d.clone()).collect(),
        watched: Vec::new(),
        paths: Vec::new(),
        faces: Vec::new(),
    };
    let mut seen_dirs = HashSet::new();
    let mut seen_files = HashSet::new();
    let mut remaining = MAX_SCAN_ENTRIES;
    let limits = FontLimits::default();

    for (dir, depth) in roots {
        scan_dir_rec(
            context,
            dir,
            *depth,
            &limits,
            &mut seen_dirs,
            &mut seen_files,
            &mut remaining,
            &mut index,
        );
    }
    index
}

#[expect(
    clippy::too_many_arguments,
    reason = "recursive directory scan carries limits, dedup sets, budget, and output index"
)]
pub(super) fn scan_dir_rec(
    context: &mut Context,
    dir: &str,
    depth: usize,
    limits: &FontLimits,
    seen_dirs: &mut HashSet<String>,
    seen_files: &mut HashSet<String>,
    remaining: &mut usize,
    index: &mut FontIndex,
) {
    if depth == 0 || *remaining == 0 || !seen_dirs.insert(dir.to_owned()) {
        return;
    }
    let Ok(mut names) = context.host().list_directory(dir) else {
        return;
    };
    if let Some(stamp) = dir_stamp(context, dir) {
        index.watched.push(stamp);
    }
    names.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    let prefix = dir.trim_end_matches('/');
    for entry in names {
        if *remaining == 0 {
            return;
        }
        *remaining -= 1;
        let name = entry.as_str();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let path = format!("{prefix}/{name}");
        let lower = normalize_nfc(name).to_lowercase();
        if is_font_extension(&lower) {
            if is_skipped_non_vector_file(&lower) || !seen_files.insert(path.clone()) {
                continue;
            }
            index_font_file(context, &path, limits, index);
        } else if depth > 1
            && context.host().path_kind(&path, true).ok() == Some(PathKind::Directory)
        {
            scan_dir_rec(
                context,
                &path,
                depth - 1,
                limits,
                seen_dirs,
                seen_files,
                remaining,
                index,
            );
        }
    }
}

pub(super) fn is_font_extension(lower: &str) -> bool {
    [".ttf", ".otf", ".ttc", ".otc"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Skips known bitmap-only emoji collections and placeholder-box LastResort
/// fonts during cold scans so indexing does not read 180+ MiB files that can
/// never be embedded.
pub(super) fn is_skipped_non_vector_file(lower: &str) -> bool {
    matches!(
        lower,
        "lastresort.otf"
            | "lastresort.ttf"
            | "apple color emoji.ttc"
            | "apple color emoji.ttf"
            | "noto color emoji.ttf"
            | "notocoloremoji.ttf"
            | "notocoloremoji-regular.ttf"
    )
}

pub(super) fn index_font_file(
    context: &mut Context,
    path: &str,
    limits: &FontLimits,
    index: &mut FontIndex,
) {
    let Ok(bytes) = context.host().read_font(path, MAX_INDEX_FILE_BYTES) else {
        return;
    };
    let Ok(collection) = Collection::parse(&bytes, limits) else {
        return;
    };
    let mut path_id: Option<u32> = None;
    for face_idx in 0..collection.len() {
        let Ok(face) = collection.face(face_idx) else {
            continue;
        };
        if face.is_bitmap_only() || face.is_many_to_one_cmap() {
            continue;
        }
        if face.is_cid_keyed_cff() && face.cid_map().is_none() {
            continue;
        }
        let family = face
            .family_name()
            .or_else(|| face.postscript_name())
            .unwrap_or_default();
        let postscript = face.postscript_name().unwrap_or_else(|| family.clone());
        let ps_lower = postscript.to_ascii_lowercase();
        let fam_lower = family.to_ascii_lowercase();
        if fam_lower.contains("lastresort") || ps_lower.contains("lastresort") {
            continue;
        }
        let coverage = face.coverage_summary();
        if coverage.bmp_pages == [0; 4] && coverage.smp_pages == 0 {
            continue;
        }
        let pid = match path_id {
            Some(id) => id,
            None => {
                let Ok(id) = u32::try_from(index.paths.len()) else {
                    return;
                };
                index.paths.push(path.to_owned());
                path_id = Some(id);
                id
            }
        };
        let Ok(face_index) = u16::try_from(face_idx) else {
            continue;
        };
        let metrics = face.metrics();
        let class = classify_indexed_face(&postscript, &family, &face, metrics.is_fixed_pitch);
        let is_hidden_ui = family.starts_with('.') || postscript.starts_with('.');
        let is_pan_unicode = is_pan_unicode_name(&fam_lower) || is_pan_unicode_name(&ps_lower);
        index.faces.push(IndexedFace {
            path_id: pid,
            face_index,
            family,
            postscript,
            style: face.style(),
            class,
            is_cff: face.outline_format() == weavon_font::OutlineFormat::Cff,
            is_hidden_ui,
            is_pan_unicode,
            units_per_em: face.units_per_em(),
            x_height: face.measured_x_height().unwrap_or(0),
            cap_height: metrics.cap_height,
            ideo_height: face.measured_ideographic_height().unwrap_or(0),
            coverage,
        });
    }
}

pub(super) fn classify_indexed_face(
    ps: &str,
    family: &str,
    face: &weavon_font::Face<'_>,
    is_fixed_pitch: bool,
) -> IndexedClass {
    let lower_fam = family.to_ascii_lowercase();
    let lower_ps = ps.to_ascii_lowercase();
    if is_fixed_pitch
        || lower_fam.contains("mono")
        || lower_fam.contains("courier")
        || lower_fam.contains("menlo")
        || lower_fam.contains("consolas")
        || lower_fam.contains("cousine")
        || lower_ps.contains("mono")
    {
        return IndexedClass::Mono;
    }
    for name in [ps, family] {
        if let Some(c) = classify_font_name(name) {
            return match c {
                FontClass::Sans => IndexedClass::Sans,
                FontClass::Serif => IndexedClass::Serif,
            };
        }
    }
    // Additional script-specific serif markers (Arabic Naskh/Geeza, Indic MT,
    // Hebrew Frank/David, STIX math/text, DejaVu Serif, Liberation Serif).
    for name in [&lower_fam, &lower_ps] {
        if [
            "naskh",
            "amiri",
            "al nile",
            "alnile",
            "devanagarimt",
            "devanagari mt",
            "itfdevanagari",
            "stix",
            "david",
            "frank",
            "sylfaen",
            "mshtakan",
            "angsana",
            "cordia",
            "browallia",
            "freeserif",
        ]
        .iter()
        .any(|tok| name.contains(tok))
        {
            return IndexedClass::Serif;
        }
        if [
            "kohinoor",
            "sangam",
            "thonburi",
            "ayuthaya",
            "krungthep",
            "sathu",
            "silom",
            "sukhumvit",
            "damascus",
            "sfarabic",
            "sfhebrew",
            "sfarmenian",
            "sfgeorgian",
            "tahoma",
            "segoe",
            "calibri",
            "dejavu sans",
            "liberation sans",
            "freesans",
            "geneva",
        ]
        .iter()
        .any(|tok| name.contains(tok))
        {
            return IndexedClass::Sans;
        }
    }
    match face.os2_is_serif() {
        Some(true) => IndexedClass::Serif,
        Some(false) | None => IndexedClass::Sans,
    }
}

pub(super) fn is_pan_unicode_name(lower: &str) -> bool {
    [
        "arial unicode",
        "arialunicode",
        "unifont",
        "code2000",
        "symbola",
        "apple symbols",
        "applesymbols",
        "noto sans symbols",
        "notosanssymbols",
        "seguisym",
    ]
    .iter()
    .any(|tok| lower.contains(tok))
}

pub(super) fn is_ornamental_or_calligraphic(lower: &str) -> bool {
    [
        "nastaliq",
        "nastaleeq",
        "thuluth",
        "kufi",
        "ruqaa",
        "diwan",
        "mishafi",
        "farah",
        "waseem",
        "sana",
        "muna",
        "papyrus",
        "zapfino",
        "snell",
        "chalk",
        "marker",
        "bradley",
        "trattatello",
        "luminari",
        "herculanum",
        "braille",
        "wingdings",
        "webdings",
        "keyboard",
        "comic",
        "party",
        "savoye",
        "signpainter",
        "noteworthy",
    ]
    .iter()
    .any(|tok| lower.contains(tok))
}

/// Curated clean text-family preference score for `script` (`0..=50` for
/// preferred clean families, `500` for normal neutral faces, `900` for
/// ornamental/calligraphic/display faces).
pub(super) fn script_preference(
    script: ScriptId,
    doc_lang: Option<CjkLang>,
    body_class: FontClass,
    lower_fam: &str,
    lower_ps: &str,
) -> u16 {
    if is_ornamental_or_calligraphic(lower_fam) || is_ornamental_or_calligraphic(lower_ps) {
        return 900;
    }
    let preferred: &[&str] = match script {
        ScriptId::Arabic => match body_class {
            FontClass::Serif => &[
                "geeza pro",
                "geezapro",
                "noto naskh arabic",
                "notonaskharabic",
                "amiri",
                "times new roman",
                "al nile",
                "damascus",
                "arial",
            ],
            FontClass::Sans => &[
                "sf arabic",
                "sfarabic",
                "geeza pro",
                "geezapro",
                "damascus",
                "noto sans arabic",
                "notosansarabic",
                "arial",
                "tahoma",
                "segoe ui",
            ],
        },
        ScriptId::Hebrew => match body_class {
            FontClass::Serif => &[
                "times new roman",
                "noto serif hebrew",
                "frank ruehl",
                "david",
                "arial hebrew",
                "arialhb",
                "sf hebrew",
                "sfhebrew",
            ],
            FontClass::Sans => &[
                "arial hebrew",
                "arialhb",
                "sf hebrew",
                "sfhebrew",
                "noto sans hebrew",
                "notosanshebrew",
                "arial",
                "tahoma",
                "segoe ui",
            ],
        },
        ScriptId::Devanagari => match body_class {
            FontClass::Serif => &[
                "devanagari mt",
                "devanagarimt",
                "itf devanagari",
                "itfdevanagari",
                "noto serif devanagari",
                "kohinoor devanagari",
                "kohinoor",
            ],
            FontClass::Sans => &[
                "kohinoor devanagari",
                "kohinoor",
                "devanagari sangam",
                "noto sans devanagari",
                "notosansdevanagari",
                "nirmala ui",
                "mangal",
            ],
        },
        ScriptId::Thai => match body_class {
            FontClass::Serif => &[
                "angsana",
                "cordia",
                "noto serif thai",
                "thonburi",
                "sathu",
                "ayuthaya",
            ],
            FontClass::Sans => &[
                "thonburi",
                "noto sans thai",
                "notosansthai",
                "sukhumvit",
                "ayuthaya",
                "krungthep",
                "sathu",
                "tahoma",
                "leelawadee",
            ],
        },
        ScriptId::Armenian => match body_class {
            FontClass::Serif => &[
                "mshtakan",
                "noto serif armenian",
                "sylfaen",
                "noto sans armenian",
                "sf armenian",
                "sfarmenian",
            ],
            FontClass::Sans => &[
                "noto sans armenian",
                "notosansarmenian",
                "sf armenian",
                "sfarmenian",
                "mshtakan",
                "dejavu sans",
                "segoe ui",
            ],
        },
        ScriptId::Georgian => match body_class {
            FontClass::Serif => &[
                "noto serif georgian",
                "sylfaen",
                "sf georgian",
                "sfgeorgian",
                "noto sans georgian",
                "dejavu serif",
            ],
            FontClass::Sans => &[
                "sf georgian",
                "sfgeorgian",
                "noto sans georgian",
                "notosansgeorgian",
                "dejavu sans",
                "segoe ui",
                "menlo",
            ],
        },
        ScriptId::Hangul => match body_class {
            FontClass::Serif => &[
                "applemyungjo",
                "myungjo",
                "myeongjo",
                "batang",
                "noto serif kr",
                "noto serif cjk kr",
                "nanum myeongjo",
            ],
            FontClass::Sans => &[
                "apple sd gothic",
                "applesdgothic",
                "malgun",
                "nanum gothic",
                "nanumgothic",
                "noto sans kr",
                "noto sans cjk kr",
                "applegothic",
                "gulim",
                "dotum",
            ],
        },
        ScriptId::Kana => match body_class {
            FontClass::Serif => &[
                "hiragino mincho",
                "hiramin",
                "yu mincho",
                "yumin",
                "ms mincho",
                "noto serif jp",
                "noto serif cjk jp",
                "ipam",
            ],
            FontClass::Sans => &[
                "hiragino sans",
                "hiragino kaku",
                "hirakaku",
                "meiryo",
                "yu gothic",
                "yugoth",
                "noto sans jp",
                "noto sans cjk jp",
                "aquakana",
                "ipag",
                "stheiti",
            ],
        },
        ScriptId::Han | ScriptId::FullwidthPunct => {
            if let Some(lang) = doc_lang
                && let Some(score) =
                    language_score(lower_fam, lang).or_else(|| language_score(lower_ps, lang))
            {
                return u16::try_from(score).unwrap_or(50);
            }
            match body_class {
                FontClass::Serif => &[
                    "songti",
                    "simsun",
                    "mingliu",
                    "hiragino mincho",
                    "noto serif cjk",
                    "noto serif sc",
                ],
                FontClass::Sans => &[
                    "stheiti",
                    "pingfang",
                    "msyh",
                    "microsoft yahei",
                    "hiragino sans",
                    "apple sd gothic",
                    "applesdgothic",
                    "noto sans cjk",
                    "noto sans sc",
                ],
            }
        }
        ScriptId::Math => &[
            "stix two math",
            "stixtwomath",
            "stixgeneral",
            "stix general",
            "cambria math",
            "latin modern math",
            "dejavu math",
            "apple symbols",
        ],
        ScriptId::Symbols => &[
            "apple symbols",
            "applesymbols",
            "dejavu sans",
            "noto sans symbols",
            "segoe ui symbol",
            "menlo",
            "arial unicode",
        ],
        ScriptId::Emoji => &[
            "noto emoji",
            "notoemoji",
            "segoe ui emoji",
            "symbola",
            "apple symbols",
        ],
        ScriptId::Greek | ScriptId::Cyrillic | ScriptId::Latin => match body_class {
            FontClass::Serif => &[
                "times new roman",
                "georgia",
                "stix two text",
                "liberation serif",
                "dejavu serif",
                "noto serif",
                "pt serif",
                "cambria",
            ],
            FontClass::Sans => &[
                "arial",
                "helvetica",
                "liberation sans",
                "dejavu sans",
                "noto sans",
                "segoe ui",
                "geneva",
                "avenir",
            ],
        },
        _ => &[],
    };
    preferred
        .iter()
        .position(|tok| lower_fam.contains(tok) || lower_ps.contains(tok))
        .map_or(500, |pos| u16::try_from(pos).unwrap_or(50))
}
