//! Symbol spellings observed in Pandoc 3.13 output.

pub(crate) fn name(text: &str) -> Option<&'static str> {
    crate::symbols::eqn_name(text)
}

pub(crate) fn builtin_function(text: &str) -> bool {
    matches!(
        text,
        "cos"
            | "cosh"
            | "exp"
            | "lim"
            | "ln"
            | "log"
            | "max"
            | "min"
            | "sin"
            | "sinh"
            | "tan"
            | "tanh"
    )
}
