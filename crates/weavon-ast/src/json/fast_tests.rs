use super::fast::decode_pandoc;
use crate::Pandoc;
use crate::json::decode::Decode;
use crate::json::{from_json, parse, to_json};

const H: &str = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":"#;

/// The document from the tape path, which the one-pass decoder must match.
fn tape(text: &str) -> Option<Pandoc> {
    let (tree, _) = parse::parse(text, 1024).ok()?;
    Pandoc::decode(tree.root()).ok()
}

#[test]
fn reads_the_oracle_outputs_in_one_pass() {
    // The outputs of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> for the JSON cases of the conformance suite.
    let files = [
        include_str!("../../../../conformance/expected/json/nodes.json"),
        include_str!("../../../../conformance/expected/json/roundtrip.json"),
        include_str!("../../../../conformance/expected/json/strings.json"),
        include_str!("../../../../conformance/expected/json/numbers.json"),
        include_str!("../../../../conformance/expected/json/keys.json"),
    ];
    let mut checked = 0;
    for file in files {
        let (tree, _) = parse::parse(file, 16).unwrap();
        let units = tree.root().lookup("units").unwrap();
        for (name, unit) in units.entries() {
            let Some(stdout) = unit.lookup("stdout").and_then(|v| v.as_str()) else {
                continue;
            };
            if !stdout.starts_with("{\"pandoc-api-version\"") {
                continue;
            }
            let doc = decode_pandoc(stdout, 1024).unwrap_or_else(|| panic!("unit {name}"));
            assert_eq!(
                to_json(&doc),
                to_json(&tape(stdout).unwrap()),
                "unit {name}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 550, "only {checked} units");
}

#[test]
fn white_space_and_escapes_take_the_general_paths() {
    let text = " {\"pandoc-api-version\" : [ 1 , 23 ] ,\n \"blocks\" : [ { \"t\" : \"Para\" , \"c\" : [ {\"t\":\"Str\",\"c\":\"a\\u00e9\\n\"} , { \"t\" : \"Space\" } , {\"t\":\"S\\u0074r\",\"c\":\"b\"} ] } ] , \"meta\" : { \"k\" : { \"t\" : \"MetaBool\" , \"c\" : true } } }\n ";
    let doc = decode_pandoc(text, 1024).unwrap();
    assert_eq!(to_json(&doc), to_json(&tape(text).unwrap()));
    assert_eq!(
        to_json(&doc),
        r#"{"pandoc-api-version":[1,23,1,2],"meta":{"k":{"t":"MetaBool","c":true}},"blocks":[{"t":"Para","c":[{"t":"Str","c":"aé\n"},{"t":"Space"},{"t":"Str","c":"b"}]}]}"#
    );
}

#[test]
fn other_forms_go_to_the_tape_path() {
    // Each text is valid for Pandoc. The one-pass decoder refuses it, and
    // the tape path reads it.
    let valid = [
        format!(r#"{H}[{{"c":[],"t":"Para"}}]}}"#),
        format!(r#"{H}[{{"t":"Para","c":[],"x":1}}]}}"#),
        format!(r#"{H}[{{"t":"Para","c":[],"c":5}}]}}"#),
        format!(r#"{H}[{{"t":"Para","t":"Plain","c":[]}}]}}"#),
        format!(r#"{H}[{{"t":"HorizontalRule","c":5}}]}}"#),
        format!(r#"{H}[{{"t":"Para","c":[{{"t":"Space","c":[]}}]}}]}}"#),
        format!(
            r#"{H}[{{"t":"Table","c":[["",[],[]],[null,[]],[[{{"t":"AlignDefault","c":1}},{{"t":"ColWidthDefault"}}]],[["",[],[]],[]],[],[["",[],[]],[]]]}}]}}"#
        ),
        format!(r#"{H}[]}}"#).replacen('{', r#"{"x":1,"#, 1),
        format!(r#"{H}[],"meta":{{}}}}"#),
        r#"{"pandoc-api-version":[1,23],"meta":{"a":{"t":"MetaBool","c":true},"a":5},"blocks":[]}"#
            .to_owned(),
        format!(
            r#"{H}[{{"t":"Para","c":[{{"t":"Cite","c":[[{{"citationId":"k","citationId":"j","citationPrefix":[],"citationSuffix":[],"citationMode":{{"t":"NormalCitation"}},"citationNoteNum":1,"citationHash":0}}],[]]}}]}}]}}"#
        ),
        format!(
            r#"{H}[{{"t":"Para","c":[{{"t":"Cite","c":[[{{"citationId":"k","citationPrefix":[],"citationSuffix":[],"citationMode":{{"t":"NormalCitation"}},"citationNoteNum":1,"citationHash":0,"x":1}}],[]]}}]}}]}}"#
        ),
    ];
    for text in &valid {
        assert!(decode_pandoc(text, 1024).is_none(), "{text}");
        let doc = from_json(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(to_json(&doc), to_json(&tape(text).unwrap()), "{text}");
    }
}

#[test]
fn invalid_text_goes_to_the_tape_path() {
    let invalid = [
        format!(r#"{H}[]}} x"#),
        format!(r#"{H}[]"#),
        format!(r#"{H}[{{"t":"Para","c":[]}},]}}"#),
        format!(r#"{H}[{{"t":"Para"}}]}}"#),
        format!(r#"{H}[{{"t":"Nonsense","c":[]}}]}}"#),
        format!(r#"{H}[{{"t":"Header","c":[1,["",[],[]]]}}]}}"#),
        format!(r#"{H}[{{"t":"Header","c":[1.5,["",[],[]],[]]}}]}}"#),
        format!(r#"{H}[{{"t":"Header","c":[01,["",[],[]],[]]}}]}}"#),
        format!(r#"{H}[{{"t":"Para","c":[{{"t":"Str","c":"a\qb"}}]}}]}}"#),
        format!("{H}[{{\"t\":\"Para\",\"c\":[{{\"t\":\"Str\",\"c\":\"a\u{1}\"}}]}}]}}"),
        format!(r#"{H}[{{"t":"Para","c":[{{"t":"Str","c":"\ud83d"}}]}}]}}"#),
        r#"{"pandoc-api-version":[1,22],"meta":{},"blocks":[]}"#.to_owned(),
        r#"{"pandoc-api-version":[1],"meta":{},"blocks":[]}"#.to_owned(),
        r#"{"pandoc-api-version":null,"meta":{},"blocks":[]}"#.to_owned(),
        r#"{"pandoc-api-version":[1,23],"blocks":[]}"#.to_owned(),
        r#"{"meta":{},"blocks":[]}"#.to_owned(),
        r#"{"pandoc-api-version":[1,23],"meta":[],"blocks":[]}"#.to_owned(),
        "[]".to_owned(),
        String::new(),
    ];
    for text in &invalid {
        assert!(decode_pandoc(text, 1024).is_none(), "{text}");
        assert!(from_json(text).is_err(), "{text}");
    }
}

#[test]
fn the_depth_limit_sends_deep_text_to_the_tape_path() {
    let nested = |levels: usize| {
        format!(
            "{H}[{}{{\"t\":\"HorizontalRule\"}}{}]}}",
            r#"{"t":"BlockQuote","c":["#.repeat(levels),
            "]}".repeat(levels)
        )
    };
    // Each level adds an object and an array; the document adds two levels.
    assert!(decode_pandoc(&nested(62), 1024).is_some());
    assert!(decode_pandoc(&nested(63), 1024).is_none());
    assert!(from_json(&nested(63)).is_ok());
    assert!(decode_pandoc(&nested(2), 6).is_none());
    assert!(decode_pandoc(&nested(2), 7).is_some());
}

#[test]
fn malformed_str_prefix_matches_tape_error() {
    let malformed = format!(r#"{H}[{{"t":"Para","c":[{{"t":"Str,"c": "x"}}]}}]}}"#);
    assert!(decode_pandoc(&malformed, 1024).is_none());

    let via_from_json = from_json(&malformed).unwrap_err();
    let via_tape = crate::json::JsonError::from_parse(parse::parse(&malformed, 1024).unwrap_err());
    assert_eq!(via_from_json, via_tape);

    let valid = format!(r#"{H}[{{"t":"Para","c":[{{"t":"Str","c":"x"}}]}}]}}"#);
    let fast_doc = decode_pandoc(&valid, 1024).expect("valid Str uses fast path");
    assert_eq!(to_json(&fast_doc), to_json(&tape(&valid).unwrap()));
}
