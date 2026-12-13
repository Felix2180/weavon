//! Haskell character classes from Unicode 16.0.0.

pub(crate) use weavon_ast::ucd::{
    is_alphanumeric as is_alpha_num, is_letter, is_lowercase as is_lower, is_punctuation,
    is_uppercase as is_upper,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_follow_the_general_category() {
        assert!(is_alpha_num('a') && is_alpha_num('\u{E9}') && is_alpha_num('\u{B2}'));
        assert!(!is_alpha_num('\u{93F}') && !is_alpha_num('\u{345}') && !is_alpha_num('\u{24B6}'));
        assert!(!is_alpha_num(' ') && !is_alpha_num('\''));
        assert!(is_lower('a') && is_lower('\u{DF}') && !is_lower('A'));
        assert!(!is_lower('\u{AA}') && !is_lower('\u{24D0}'));
        assert!(is_upper('A') && is_upper('\u{1C5}') && !is_upper('a') && !is_upper('1'));
        assert!(is_letter('\u{E9}') && !is_letter('\u{B2}') && !is_letter('_'));
        assert!(is_punctuation('_') && is_punctuation('\u{2014}') && !is_punctuation('$'));
        assert!(!is_punctuation('+') && is_punctuation('!') && !is_punctuation('\u{2C6}'));
    }
}
