use super::*;

/// Prohibited PDF/A-2 action `/S` subtypes per ISO 19005-2 §6.6.1.
pub(super) const PROHIBITED_PDFA_ACTIONS: &str =
    "Launch Sound Movie ResetForm ImportData JavaScript SetOCGState Rendition Trans GoTo3DView";

pub(super) fn check_no_forbidden_actions(
    doc: &mut Document<'_>,
    catalog: &Dict,
    pages: &[Page],
) -> (bool, String) {
    let mut found: Vec<String> = Vec::new();
    let mut visited: HashSet<u32> = HashSet::new();
    let mut work = 0usize;
    let mut truncated = false;

    // Catalog /Names /JavaScript name tree
    if let Ok(names_obj) = doc.lookup(catalog, "Names")
        && let Some(names) = names_obj.as_dict()
        && let Ok(js_tree) = doc.lookup(names, "JavaScript")
        && !js_tree.is_null()
    {
        found.push("Catalog /Names /JavaScript".to_owned());
    }

    let mut stack: Vec<(String, Object)> = Vec::new();
    for key in ["OpenAction", "AA"] {
        if let Some(val) = catalog.get(key) {
            stack.push((format!("Catalog /{key}"), val.clone()));
        }
    }
    if let Some(outlines) = catalog.get("Outlines") {
        stack.push(("Outlines".to_owned(), outlines.clone()));
    }
    if let Ok(acro_obj) = doc.lookup(catalog, "AcroForm")
        && let Some(acro) = acro_obj.as_dict()
        && let Some(fields) = acro.get("Fields")
    {
        stack.push(("AcroForm /Fields".to_owned(), fields.clone()));
    }
    for (idx, page) in pages.iter().enumerate() {
        if let Some(aa) = page.dict.get("AA") {
            stack.push((format!("Page {} /AA", idx + 1), aa.clone()));
        }
        if let Ok(annots_obj) = doc.lookup(&page.dict, "Annots")
            && let Some(annots) = annots_obj.as_array()
        {
            for (aidx, annot) in annots.iter().enumerate() {
                stack.push((
                    format!("Page {} Annot {}", idx + 1, aidx + 1),
                    annot.clone(),
                ));
            }
        }
    }

    while let Some((loc, obj)) = stack.pop() {
        work += 1;
        if work > MAX_ACTION_NODES {
            truncated = true;
            break;
        }
        if let Some(id) = obj.ref_id()
            && !visited.insert(id)
        {
            continue;
        }
        let Ok(resolved) = doc.resolve(&obj) else {
            continue;
        };
        match resolved {
            Object::Dict(dict) => {
                if let Some(s) = dict.get("S").and_then(Object::as_name)
                    && PROHIBITED_PDFA_ACTIONS.split(' ').any(|a| a == s)
                {
                    found.push(format!("{loc} (/S /{s})"));
                }
                if dict.contains_key("JS") {
                    found.push(format!("{loc} (/JS)"));
                }
                for key in [
                    "A", "AA", "Next", "First", "Kids", "O", "C", "D", "U", "E", "X", "K", "F",
                    "V", "Fo", "Bl", "PO", "PC", "PV", "PI",
                ] {
                    if let Some(child) = dict.get(key) {
                        stack.push((format!("{loc}/{key}"), child.clone()));
                    }
                }
            }
            Object::Array(items) => {
                for item in items.iter() {
                    stack.push((loc.clone(), item.clone()));
                }
            }
            _ => {}
        }
    }

    if truncated {
        return (
            false,
            format!(
                "Action traversal exceeded {MAX_ACTION_NODES}-node limit; forbidden-action audit is incomplete."
            ),
        );
    }

    if found.is_empty() {
        (true, "No prohibited PDF/A-2 actions detected.".to_owned())
    } else {
        (
            false,
            format!(
                "Forbidden action(s) found: {}.",
                found.into_iter().take(6).collect::<Vec<_>>().join(", ")
            ),
        )
    }
}

pub(super) fn check_mark_info(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    let Ok(mi) = doc.lookup(catalog, "MarkInfo") else {
        return (false, "Catalog /MarkInfo could not be resolved.".to_owned());
    };
    let Some(dict) = mi.as_dict() else {
        return (
            false,
            "Catalog is missing /MarkInfo << /Marked true >>.".to_owned(),
        );
    };
    if matches!(doc.lookup(dict, "Marked"), Ok(Object::Bool(true))) {
        (true, "Catalog has /MarkInfo << /Marked true >>.".to_owned())
    } else {
        (
            false,
            "Catalog /MarkInfo does not set /Marked true.".to_owned(),
        )
    }
}

pub(super) fn check_viewer_preferences(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    let Ok(vp) = doc.lookup(catalog, "ViewerPreferences") else {
        return (
            false,
            "Catalog /ViewerPreferences could not be resolved.".to_owned(),
        );
    };
    let Some(dict) = vp.as_dict() else {
        return (
            false,
            "Catalog is missing /ViewerPreferences << /DisplayDocTitle true >>.".to_owned(),
        );
    };
    if matches!(doc.lookup(dict, "DisplayDocTitle"), Ok(Object::Bool(true))) {
        (
            true,
            "Catalog has /ViewerPreferences << /DisplayDocTitle true >>.".to_owned(),
        )
    } else {
        (
            false,
            "Catalog /ViewerPreferences does not set /DisplayDocTitle true.".to_owned(),
        )
    }
}

pub(super) fn check_catalog_lang(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    match doc.lookup(catalog, "Lang") {
        Ok(Object::Str(bytes)) => {
            let lang = text_string(&bytes);
            if !lang.trim().is_empty() {
                (true, format!("Catalog sets /Lang ({}).", lang.trim()))
            } else {
                (false, "Catalog /Lang is empty.".to_owned())
            }
        }
        _ => (false, "Catalog is missing /Lang entry.".to_owned()),
    }
}

pub(super) fn check_link_annotations(doc: &mut Document<'_>, pages: &[Page]) -> (bool, String) {
    let mut total_links = 0usize;
    let mut bad_links: Vec<String> = Vec::new();
    for (page_idx, page) in pages.iter().enumerate() {
        let Ok(annots_obj) = doc.lookup(&page.dict, "Annots") else {
            continue;
        };
        let Some(annots) = annots_obj.as_array() else {
            continue;
        };
        for (aidx, annot) in annots.iter().enumerate() {
            let Ok(resolved) = doc.resolve(annot) else {
                continue;
            };
            let Some(dict) = resolved.as_dict() else {
                continue;
            };
            let is_link = doc
                .lookup(dict, "Subtype")
                .ok()
                .and_then(|o| o.as_name().map(str::to_owned))
                .as_deref()
                == Some("Link");
            if !is_link {
                continue;
            }
            total_links += 1;
            let has_contents = has_non_empty_pdf_string(doc, dict, "Contents");
            let has_struct_parent = matches!(doc.lookup(dict, "StructParent"), Ok(Object::Int(_)));
            if !has_contents || !has_struct_parent {
                let mut missing = Vec::new();
                if !has_contents {
                    missing.push("/Contents");
                }
                if !has_struct_parent {
                    missing.push("/StructParent");
                }
                bad_links.push(format!(
                    "page {} link {} missing {}",
                    page_idx + 1,
                    aidx + 1,
                    missing.join(" and ")
                ));
            }
        }
    }
    if bad_links.is_empty() {
        (
            true,
            format!("All {total_links} /Link annotation(s) have /Contents and /StructParent."),
        )
    } else {
        (
            false,
            format!(
                "Non-compliant /Link annotation(s): {}.",
                bad_links.into_iter().take(6).collect::<Vec<_>>().join("; ")
            ),
        )
    }
}

pub(super) fn check_page_tabs(doc: &mut Document<'_>, pages: &[Page]) -> (bool, String) {
    let mut annotated_pages = 0usize;
    let mut bad_pages: Vec<String> = Vec::new();
    for (page_idx, page) in pages.iter().enumerate() {
        let Ok(annots_obj) = doc.lookup(&page.dict, "Annots") else {
            continue;
        };
        let Some(annots) = annots_obj.as_array() else {
            continue;
        };
        if annots.is_empty() {
            continue;
        }
        annotated_pages += 1;
        let tabs_s = doc
            .lookup(&page.dict, "Tabs")
            .ok()
            .and_then(|o| o.as_name().map(str::to_owned))
            .as_deref()
            == Some("S");
        if !tabs_s {
            bad_pages.push(format!("page {}", page_idx + 1));
        }
    }
    if bad_pages.is_empty() {
        (
            true,
            format!("All {annotated_pages} annotated page(s) set /Tabs /S."),
        )
    } else {
        (
            false,
            format!(
                "Page(s) with /Annots missing required /Tabs /S: {}.",
                bad_pages.into_iter().take(6).collect::<Vec<_>>().join(", ")
            ),
        )
    }
}
