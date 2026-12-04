//! Math symbol classes.

/// The class of a symbol. The class decides the MathML element and the
/// spaces in the inline list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// An identifier in italic: `<mi>`, and `Emph` in the inline list.
    Ident,
    /// An upright identifier (capital Greek): `<mi mathvariant="normal">`.
    IdentUpright,
    /// An ordinary symbol: `<mi>`, plain text in the inline list.
    Ord,
    /// A binary operator. It becomes `Ord` where it has no left operand.
    Bin,
    /// A relation.
    Rel,
    /// A punctuation mark: a space after it in the inline list.
    Punct,
    /// An operator with no spaces, for example a large operator.
    Op,
    /// An opening delimiter.
    Open,
    /// A closing delimiter.
    Close,
    /// A function name in upright letters, for example `sin`.
    Func,
    /// A function name that takes its scripts above and below in display
    /// math, for example `lim`.
    FuncLimits,
    /// A text character, for example `\AA`: `<mtext>`.
    Text,
}

impl Class {
    /// Symbol class tags in the compressed table.
    pub(crate) const ALL: [Self; 12] = [
        Self::Ident,
        Self::IdentUpright,
        Self::Ord,
        Self::Bin,
        Self::Rel,
        Self::Punct,
        Self::Op,
        Self::Open,
        Self::Close,
        Self::Func,
        Self::FuncLimits,
        Self::Text,
    ];
}
