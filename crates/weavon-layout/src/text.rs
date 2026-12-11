//! The text of a text node. Short text is kept in the node, so it needs no
//! allocation.

/// The longest text that a node keeps without an allocation. With 14 bytes a
/// `NodeText` is 24 bytes and a `Doc` is 40 bytes.
pub(crate) const INLINE_BYTES: usize = 14;

#[derive(Clone)]
pub(crate) enum NodeText {
    Static(&'static str),
    /// The text of [`crate::Doc::placeholder`].
    Placeholder(&'static str),
    Inline(u8, [u8; INLINE_BYTES]),
    Owned(String),
}

impl NodeText {
    /// Copies the text. Short text needs no allocation.
    pub(crate) fn copy(text: &str) -> NodeText {
        match u8::try_from(text.len()) {
            Ok(len) if text.len() <= INLINE_BYTES => {
                let mut bytes = [0; INLINE_BYTES];
                bytes[..text.len()].copy_from_slice(text.as_bytes());
                NodeText::Inline(len, bytes)
            }
            _ => NodeText::Owned(text.to_owned()),
        }
    }

    /// Joins the parts in the node. `None` when the text is too long.
    pub(crate) fn join(parts: &[&str]) -> Option<NodeText> {
        let mut bytes = [0; INLINE_BYTES];
        let mut len = 0usize;
        for part in parts {
            let end = len.checked_add(part.len())?;
            bytes.get_mut(len..end)?.copy_from_slice(part.as_bytes());
            len = end;
        }
        Some(NodeText::Inline(u8::try_from(len).ok()?, bytes))
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            NodeText::Static(text) | NodeText::Placeholder(text) => text,
            // The bytes are a copy of a whole `str`, so they are valid UTF-8.
            NodeText::Inline(len, bytes) => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or_default()
            }
            NodeText::Owned(text) => text,
        }
    }

    /// The bytes on the heap.
    pub(crate) fn heap_bytes(&self) -> usize {
        match self {
            NodeText::Owned(text) => text.capacity(),
            NodeText::Static(_) | NodeText::Placeholder(_) | NodeText::Inline(..) => 0,
        }
    }
}

impl PartialEq for NodeText {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl std::fmt::Debug for NodeText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(f)
    }
}
