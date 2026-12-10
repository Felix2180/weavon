#![no_main]
//! Parses arbitrary text as XML and reads it as an OPC relationships part.
//! The first byte selects the HTML entity option. The parser returns a tree
//! or an error and does not panic.

use libfuzzer_sys::fuzz_target;
use weavon_archive::opc::parse_relationships;
use weavon_archive::xml::{XmlLimits, XmlOptions, parse};
use weavon_core::Limits;

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let options = XmlOptions {
        html_entities: first & 1 == 1,
        ..XmlOptions::default()
    };
    let limits = XmlLimits::from_limits(&Limits::restricted());
    if let Ok(doc) = parse(text, &limits, options) {
        let _ = parse_relationships(&doc);
    }
});
