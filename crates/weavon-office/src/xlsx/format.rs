use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum NumFmtKind {
    #[default]
    General,
    Date,
    Time {
        seconds: bool,
    },
    DateTime {
        seconds: bool,
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct Font {
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) num_fmt: NumFmtKind,
}

fn classify_format_code(code: &str) -> NumFmtKind {
    // Strip quoted text, escaped characters, and bracketed conditions/locales.
    let mut cleaned = String::new();
    let mut chars = code.chars().peekable();
    let mut in_quotes = false;
    let mut bracket_depth = 0usize;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        if bracket_depth > 0 {
            if ch == ']' {
                bracket_depth -= 1;
            }
            continue;
        }
        match ch {
            ';' => break,
            '"' => in_quotes = true,
            '[' => bracket_depth += 1,
            '\\' | '_' | '*' => {
                let _ = chars.next();
            }
            other => cleaned.push(other.to_ascii_lowercase()),
        }
    }
    let has_year = cleaned.contains('y');
    let has_day = cleaned.contains('d');
    let has_hour = cleaned.contains('h');
    let has_sec = cleaned.contains('s');
    let has_m = cleaned.contains('m');
    let has_date = has_year || has_day || (has_m && !has_hour && !has_sec);
    let has_time = has_hour || has_sec;
    match (has_date, has_time) {
        (true, true) => NumFmtKind::DateTime { seconds: has_sec },
        (true, false) => NumFmtKind::Date,
        (false, true) => NumFmtKind::Time { seconds: has_sec },
        (false, false) => NumFmtKind::General,
    }
}

fn classify_num_fmt_id(id: usize, custom: &[(usize, String)]) -> NumFmtKind {
    if let Some((_, code)) = custom.iter().find(|&&(k, _)| k == id) {
        return classify_format_code(code);
    }
    match id {
        14..=17 => NumFmtKind::Date,
        18 | 20 => NumFmtKind::Time { seconds: false },
        19 | 21 | 45..=47 => NumFmtKind::Time { seconds: true },
        22 => NumFmtKind::DateTime { seconds: false },
        _ => NumFmtKind::General,
    }
}

pub(super) fn font_styles(root: &XmlElement, ns: &str) -> Vec<Font> {
    let mut custom_fmts: Vec<(usize, String)> = Vec::new();
    if let Some(fmts) = root.child(ns, "numFmts") {
        for fmt in fmts.children_ns(ns, "numFmt") {
            if let (Some(id), Some(code)) =
                (index(fmt, "numFmtId"), fmt.attr_unqualified("formatCode"))
            {
                if let Some((_, slot)) = custom_fmts.iter_mut().find(|(k, _)| *k == id) {
                    *slot = code.to_owned();
                } else {
                    custom_fmts.push((id, code.to_owned()));
                }
            }
        }
    }
    let mut fonts: Vec<(bool, bool)> = Vec::new();
    if let Some(font_list) = root.child(ns, "fonts") {
        for font in font_list.children_ns(ns, "font") {
            let bold = font.child(ns, "b").is_some_and(|b| {
                b.attr_unqualified("val") != Some("0") && b.attr_unqualified("val") != Some("false")
            });
            let italic = font.child(ns, "i").is_some_and(|i| {
                i.attr_unqualified("val") != Some("0") && i.attr_unqualified("val") != Some("false")
            });
            fonts.push((bold, italic));
        }
    }
    let mut xfs: Vec<Font> = Vec::new();
    if let Some(xf_list) = root.child(ns, "cellXfs") {
        for xf in xf_list.children_ns(ns, "xf") {
            let (bold, italic) = index(xf, "fontId")
                .and_then(|id| fonts.get(id).copied())
                .unwrap_or((false, false));
            let num_fmt = index(xf, "numFmtId")
                .map(|id| classify_num_fmt_id(id, &custom_fmts))
                .unwrap_or(NumFmtKind::General);
            xfs.push(Font {
                bold,
                italic,
                num_fmt,
            });
        }
    }
    if xfs.is_empty() {
        fonts
            .into_iter()
            .map(|(bold, italic)| Font {
                bold,
                italic,
                num_fmt: NumFmtKind::General,
            })
            .collect()
    } else {
        xfs
    }
}

pub(super) fn format_excel_date_time(
    serial: f64,
    kind: NumFmtKind,
    date1904: bool,
) -> Option<String> {
    if matches!(kind, NumFmtKind::General)
        || !serial.is_finite()
        || !(0.0..=2_958_465.0).contains(&serial)
    {
        return None;
    }
    let whole_days = serial.floor() as i64;
    let mut total_secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    let extra_days = total_secs / 86_400;
    total_secs %= 86_400;
    let hh = total_secs / 3600;
    let mm = (total_secs % 3600) / 60;
    let ss = total_secs % 60;
    let days = whole_days + extra_days;
    // Unix epoch (1970-01-01) is serial 25569 in 1900 system and 24107 in 1904 system.
    let unix_days = if date1904 {
        days - 24_107
    } else if days < 60 {
        days - 25_568
    } else {
        days - 25_569
    };
    let (y, m, d) = if !date1904 && days == 60 {
        (1900, 2, 29)
    } else {
        weavon_core::shared::civil_date(unix_days)
    };
    let hms_secs = (hh as u64) * 3600 + (mm as u64) * 60 + (ss as u64);
    Some(match kind {
        NumFmtKind::Date => weavon_data::iso_date(y, m, d),
        NumFmtKind::Time { seconds } => weavon_data::iso_hms(hms_secs, seconds),
        NumFmtKind::DateTime { seconds } => {
            let mut out = weavon_data::iso_date(y, m, d);
            out.push(' ');
            out.push_str(&weavon_data::iso_hms(hms_secs, seconds));
            out
        }
        NumFmtKind::General => return None,
    })
}

pub(super) fn format_excel_general(number: f64) -> String {
    if !number.is_finite() {
        return show_double(number);
    }
    if number == 0.0 {
        return "0".to_owned();
    }
    let abs = number.abs();
    if !(1e-9..1e11).contains(&abs) {
        let raw = format!("{number:.10E}");
        if let Some((mantissa, exp)) = raw.split_once('E') {
            let trimmed = mantissa.trim_end_matches('0').trim_end_matches('.');
            let exp_val = weavon_data::parse_i32(exp).unwrap_or(0);
            let mut out = weavon_data::concat2(trimmed, if exp_val >= 0 { "E+" } else { "E-" });
            weavon_data::push_u64_padded(&mut out, u64::from(exp_val.unsigned_abs()), 2);
            return out;
        }
        return raw;
    }
    if number.fract() == 0.0 {
        return weavon_data::i64_str(number as i64);
    }
    // Use plain decimal without scientific notation for values in [1e-9, 1e11).
    let s = format!("{number}");
    if !s.contains(['e', 'E']) {
        return s;
    }
    let formatted = format!("{number:.15}");
    formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
