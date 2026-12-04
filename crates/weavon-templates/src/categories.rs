//! Unicode 15.1.0 character classes for template identifiers.

use weavon_ast::ucd::general_category_15_1;

/// Returns `true` for a Unicode letter.
pub(super) fn is_letter(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic();
    }
    general_category_15_1(c).is_letter()
}

/// Returns `true` for a Unicode letter or number.
pub(super) fn is_alphanumeric(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric();
    }
    general_category_15_1(c).is_alphanumeric()
}
