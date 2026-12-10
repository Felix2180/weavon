#![no_main]
//! Opens arbitrary bytes as a ZIP archive and reads each entry. The archive
//! returns data or an error, does not panic, and stays in its size limit.

use libfuzzer_sys::fuzz_target;
use weavon_archive::zip::{Archive, ArchiveLimits};
use weavon_core::Limits;

fuzz_target!(|data: &[u8]| {
    let limits = ArchiveLimits::from_limits(&Limits {
        max_archive_size: 16 << 20,
        ..Limits::restricted()
    });
    let Ok(mut archive) = Archive::open(data, limits) else {
        return;
    };
    for index in 0..archive.len() {
        let _ = archive.read_index(index);
    }
    assert!(archive.used_bytes() <= limits.max_total);
});
