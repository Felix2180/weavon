//! The errors of the style and locale parsers.

use std::fmt;

/// A CSL error, with the text of `prettyCiteprocError` of the upstream code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CiteprocError {
    /// An XML error: the text after `CiteprocXMLError: `.
    Xml(String),
    /// A style or locale error: the text after `CiteprocParseError: `.
    Parse(String),
}

impl fmt::Display for CiteprocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CiteprocError::Xml(text) => write!(f, "CiteprocXMLError: {text}"),
            CiteprocError::Parse(text) => write!(f, "CiteprocParseError: {text}"),
        }
    }
}

impl std::error::Error for CiteprocError {}

/// The oracle exits with code 4 for a broken style, which is `Error::App`.
impl From<CiteprocError> for weavon_core::Error {
    #[cold]
    #[inline(never)]
    fn from(error: CiteprocError) -> Self {
        weavon_core::Error::App(weavon_core::shared::text_owned(error.to_string()))
    }
}

/// Compact 8-byte boxed [`CiteprocError`] for internal parsers.
#[derive(Debug)]
pub(crate) struct BoxCiteErr(pub(crate) Box<CiteprocError>);

pub(crate) type CiteResult<T> = std::result::Result<T, BoxCiteErr>;

impl From<CiteprocError> for BoxCiteErr {
    #[cold]
    #[inline(never)]
    fn from(error: CiteprocError) -> Self {
        Self(Box::new(error))
    }
}

impl From<BoxCiteErr> for CiteprocError {
    #[cold]
    #[inline(never)]
    fn from(error: BoxCiteErr) -> Self {
        *error.0
    }
}

/// Compact 8-byte boxed [`weavon_core::Error`] for internal filter and loader code.
#[derive(Debug)]
pub(crate) struct BoxCoreErr(pub(crate) Box<weavon_core::Error>);

pub(crate) type CoreResult<T> = std::result::Result<T, BoxCoreErr>;

impl From<weavon_core::Error> for BoxCoreErr {
    #[cold]
    #[inline(never)]
    fn from(error: weavon_core::Error) -> Self {
        Self(Box::new(error))
    }
}

impl From<BoxCoreErr> for weavon_core::Error {
    #[cold]
    #[inline(never)]
    fn from(error: BoxCoreErr) -> Self {
        *error.0
    }
}

impl From<CiteprocError> for BoxCoreErr {
    #[cold]
    #[inline(never)]
    fn from(error: CiteprocError) -> Self {
        Self(Box::new(weavon_core::Error::from(error)))
    }
}
