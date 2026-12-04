//! Unicode 16.0.0 character classes for CommonMark.

pub(crate) use weavon_ast::ucd::{is_lowercase as is_lower, is_mark, is_uppercase as is_upper};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_of_several_scripts() {
        assert!(is_mark('\u{301}'));
        assert!(is_mark('\u{BCD}'));
        assert!(is_mark('\u{20DD}'));
        assert!(!is_mark('a'));
        assert!(!is_mark('\u{BA4}'));
    }

    #[test]
    fn letter_cases_follow_the_general_category() {
        assert!(is_lower('é') && is_lower('α') && is_lower('ĸ'));
        assert!(!is_lower('ª') && !is_lower('ⓐ') && !is_lower('A'));
        assert!(is_upper('Ｂ') && is_upper('ǅ') && is_upper('Ä'));
        assert!(!is_upper('Ⅳ') && !is_upper('a'));
    }
}
