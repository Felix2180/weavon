#![no_main]

use libfuzzer_sys::fuzz_target;
use weavon_core::{Context, ConversionLimits, Limits, ReaderOptions};

fuzz_target!(|data: &[u8]| {
    let mut context = Context::pure();
    context.set_conversion_limits(ConversionLimits::new(Limits {
        max_archive_size: 16 << 20,
        ..Limits::restricted()
    }));
    let _ = weavon_pdf::read_pdf(data, &ReaderOptions::default(), &mut context);
});
