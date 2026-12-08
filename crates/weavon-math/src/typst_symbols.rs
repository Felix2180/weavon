//! Symbol spellings observed in Pandoc 3.14 output.

pub(crate) fn name(text: &str) -> Option<&'static str> {
    crate::symbols::typst_name(text)
}
