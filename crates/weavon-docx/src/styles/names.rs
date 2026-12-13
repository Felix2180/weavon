use super::*;

fn classify_heading(name: &str) -> u8 {
    let Some(rest) = strip_heading_prefix(name) else {
        return 0;
    };
    if rest.is_empty() {
        return 0;
    }
    let Ok(n) = rest.trim().parse::<i64>() else {
        return 0;
    };
    if n == 0 {
        HEADING_ZERO
    } else if (1..=6).contains(&n) {
        n as u8
    } else {
        HEADING_IGNORED
    }
}

fn classify_meta_key(name: &str) -> u8 {
    if name.eq_ignore_ascii_case("title") {
        1
    } else if name.eq_ignore_ascii_case("subtitle") {
        2
    } else if name.eq_ignore_ascii_case("author") {
        3
    } else if name.eq_ignore_ascii_case("date") {
        4
    } else if name.eq_ignore_ascii_case("abstract") {
        5
    } else {
        0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct StyleNameNode {
    pub(super) name: Arc<str>,
    pub(super) parent: Option<Arc<StyleNameNode>>,
    flags: u16,
    pub(super) own_heading: u8,
    pub(super) heading: u8,
    meta_key: u8,
}

/// Shared, cheaply cloneable style-name ancestry list (most specific first).
///
/// An empty ancestry holds `None` so constructing or cloning it performs zero
/// heap allocations. Derived styles share their parent's `Arc` tail directly,
/// keeping per-style resolution O(1) in allocations even over deep base chains.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StyleNames(pub(super) Option<Arc<StyleNameNode>>);

impl StyleNames {
    /// Creates an empty style-name ancestry without allocating.
    #[inline(always)]
    pub(crate) fn new() -> Self {
        Self(None)
    }

    /// Prepends `name` onto an existing shared parent ancestry in O(1).
    #[inline]
    pub(crate) fn cons(name: Arc<str>, parent: StyleNames) -> Self {
        let mut flags = parent
            .0
            .as_deref()
            .map_or(0, |p| p.flags & SF_INHERITED_MASK);
        let n = name.as_ref();
        if n.eq_ignore_ascii_case("Source Code")
            || n.eq_ignore_ascii_case("SourceCode")
            || n.eq_ignore_ascii_case("Block Quote Source Code")
            || n.eq_ignore_ascii_case("BlockQuoteSourceCode")
        {
            flags |= SF_SOURCE_CODE;
        }
        if n.eq_ignore_ascii_case("caption")
            || n.eq_ignore_ascii_case("table caption")
            || n.eq_ignore_ascii_case("image caption")
        {
            flags |= SF_CAPTION;
        }
        if n.eq_ignore_ascii_case("block text")
            || n.eq_ignore_ascii_case("quote")
            || n.eq_ignore_ascii_case("intense quote")
            || n.eq_ignore_ascii_case("quotation")
            || n.eq_ignore_ascii_case("blockquote")
            || n.eq_ignore_ascii_case("cita")
            || n.eq_ignore_ascii_case("block quote source code")
            || n.eq_ignore_ascii_case("blockquotesourcecode")
        {
            flags |= SF_BLOCKQUOTE;
        }
        if is_code_char_style(n) {
            flags |= SF_CODE_CHAR;
        }
        if is_hyperlink_style(n) {
            flags |= SF_HYPERLINK;
        }
        if n.eq_ignore_ascii_case("Compact") {
            flags |= SF_FIRST_COMPACT;
        }
        if n.eq_ignore_ascii_case("Definition Term") {
            flags |= SF_FIRST_DEF_TERM;
        }
        if n.eq_ignore_ascii_case("Definition") {
            flags |= SF_FIRST_DEF_BODY;
        }
        let own_heading = classify_heading(n);
        let heading = if own_heading != 0 {
            own_heading
        } else {
            parent.0.as_deref().map_or(0, |p| p.heading)
        };
        let own_meta = classify_meta_key(n);
        let meta_key = if own_meta != 0 {
            own_meta
        } else {
            parent.0.as_deref().map_or(0, |p| p.meta_key)
        };
        Self(Some(Arc::new(StyleNameNode {
            name,
            parent: parent.0,
            flags,
            own_heading,
            heading,
            meta_key,
        })))
    }

    /// Creates a shared ancestry from an owned vector of style names (most specific first).
    pub(crate) fn from_vec(names: Vec<Text>) -> Self {
        let mut out = Self::new();
        for name in names.into_iter().rev() {
            out = Self::cons(Arc::from(name), out);
        }
        out
    }

    /// Returns the most specific style name, if any.
    #[inline]
    pub(crate) fn first(&self) -> Option<&str> {
        self.0.as_deref().map(|node| node.name.as_ref())
    }

    /// Iterates style names from most specific to least specific.
    #[cfg(test)]
    #[inline]
    pub(crate) fn iter(&self) -> StyleNamesIter<'_> {
        StyleNamesIter(self.0.as_deref())
    }

    #[inline]
    fn flags(&self) -> u16 {
        self.0.as_deref().map_or(0, |n| n.flags)
    }

    /// Returns `true` if any ancestor is a source-code paragraph style.
    #[inline]
    pub(crate) fn is_source_code(&self) -> bool {
        self.flags() & SF_SOURCE_CODE != 0
    }

    /// Returns `true` if any ancestor is a caption paragraph style.
    #[inline]
    pub(crate) fn is_caption(&self) -> bool {
        self.flags() & SF_CAPTION != 0
    }

    /// Returns `true` if any ancestor is a blockquote paragraph style.
    #[inline]
    pub(crate) fn is_blockquote(&self) -> bool {
        self.flags() & SF_BLOCKQUOTE != 0
    }

    /// Returns `true` if any ancestor is an inline-code character style.
    #[inline]
    pub(crate) fn is_code_char(&self) -> bool {
        self.flags() & SF_CODE_CHAR != 0
    }

    /// Returns `true` if any ancestor is a hyperlink character style.
    #[inline]
    pub(crate) fn is_hyperlink(&self) -> bool {
        self.flags() & SF_HYPERLINK != 0
    }

    /// Returns `true` if the primary style name is `Compact`.
    #[inline]
    pub(crate) fn is_compact(&self) -> bool {
        self.flags() & SF_FIRST_COMPACT != 0
    }

    /// Returns `true` if the primary style name is `Definition Term`.
    #[inline]
    pub(crate) fn is_def_term(&self) -> bool {
        self.flags() & SF_FIRST_DEF_TERM != 0
    }

    /// Returns `true` if the primary style name is `Definition`.
    #[inline]
    pub(crate) fn is_def_body(&self) -> bool {
        self.flags() & SF_FIRST_DEF_BODY != 0
    }

    /// Returns the metadata style key (`title`, `subtitle`, `author`, `date`, `abstract`), if any.
    #[inline]
    pub(crate) fn meta_key(&self) -> Option<&'static str> {
        match self.0.as_deref().map_or(0, |n| n.meta_key) {
            1 => Some("title"),
            2 => Some("subtitle"),
            3 => Some("author"),
            4 => Some("date"),
            5 => Some("abstract"),
            _ => None,
        }
    }

    /// Returns `true` when [`heading_info`] would return `Some`.
    #[inline]
    pub(crate) fn is_heading(&self) -> bool {
        matches!(self.0.as_deref().map_or(0, |n| n.heading), 1..=HEADING_ZERO)
    }
}

/// Iterator over a [`StyleNames`] ancestry chain (most specific first).
#[cfg(test)]
pub(crate) struct StyleNamesIter<'a>(Option<&'a StyleNameNode>);

#[cfg(test)]
impl<'a> Iterator for StyleNamesIter<'a> {
    type Item = &'a str;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let node = self.0?;
        self.0 = node.parent.as_deref();
        Some(node.name.as_ref())
    }
}

impl From<Vec<Text>> for StyleNames {
    fn from(names: Vec<Text>) -> Self {
        Self::from_vec(names)
    }
}
