//! Reads each Org file that the arguments name and prints one line per file:
//! the path, the input bytes, and the error text or a hash of the document
//! tree. `tools/scaling.py` runs it under `/usr/bin/time -l` to count the
//! instructions of the reader.

use std::hash::{DefaultHasher, Hash, Hasher};

use weavon_core::{Context, Reader, ReaderOptions, Sources, default_extensions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(Reader::Text(reader)) = weavon_org::reader("org") else {
        return Err("Missing Org reader.".into());
    };
    let mut options = ReaderOptions::default();
    options.extensions = default_extensions("org");
    for path in std::env::args().skip(1) {
        let input = std::fs::read_to_string(&path)?;
        let sources = Sources::from_text(&input);
        let result = match reader.read(&sources, &options, &mut Context::pure()) {
            Ok(document) => {
                let mut hasher = DefaultHasher::new();
                format!("{document:?}").hash(&mut hasher);
                format!("ok {:016x}", hasher.finish())
            }
            Err(error) => format!("error {error}"),
        };
        println!("{path}\t{}\t{result}", input.len());
    }
    Ok(())
}
