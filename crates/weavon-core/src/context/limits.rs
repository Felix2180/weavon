//! The limits of one conversion.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Limits that protect the program from hostile input.
///
/// Pandoc has no such limits. The defaults are high enough that a normal
/// document does not reach them.
///
/// A reader or a writer can use recursion that is as deep as the document.
/// The default nesting limit is safe on a thread with a 2 MB stack. The
/// `weavon` program runs on a thread with a large stack and raises the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest nesting depth of blocks and inlines that a reader accepts.
    pub max_nesting_depth: usize,
    /// The largest total size, in bytes, of the entries that a reader extracts from one archive.
    pub max_archive_size: u64,
    /// The largest number of entries that a reader accepts in one archive.
    pub max_archive_entries: usize,
    /// The largest size, in bytes, of one fetched resource.
    pub max_resource_size: u64,
    /// The largest total size, in bytes, that resource embedding adds.
    pub max_embedded_size: u64,
    /// The largest number of table cells and columns that a reader makes for
    /// one document without input text for each one. One span attribute can
    /// ask for them; Pandoc has no limit.
    pub max_table_cells: usize,
    /// The largest size, in bytes, of one input that a reader accepts: a
    /// file, standard input, or an archive file before the reader opens it.
    pub max_input_size: u64,
    /// The largest permitted output size in bytes.
    pub max_output_size: u64,
    /// The base budget, in tokens, of all macro expansions of the LaTeX
    /// reader in one document. The reader adds 20 tokens to the budget for
    /// each token of the input, so that the work stays linear in the input.
    /// A document that uses the budget stops with a macro loop error.
    pub max_macro_expansions: usize,
    /// The largest number of Lua VM instructions that one Lua filter,
    /// custom reader or custom writer can run. The Lua runtime limits also
    /// apply. [`usize::MAX`] adds no limit.
    pub max_filter_steps: usize,
    /// The largest memory, in bytes, of the XML trees that the readers make
    /// for one document, summed over all of its parts. A reader charges each
    /// element, attribute and text node at its size in memory.
    pub max_xml_memory: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_nesting_depth: 128,
            max_archive_size: 4 << 30,
            max_archive_entries: 100_000,
            max_resource_size: 1 << 30,
            max_embedded_size: 4 << 30,
            max_table_cells: 200_000,
            max_input_size: 4 << 30,
            max_output_size: 4 << 30,
            max_macro_expansions: 1_000_000,
            max_filter_steps: usize::MAX,
            max_xml_memory: 1 << 30,
        }
    }
}

/// The default `max_input` of `weavon mcp`, which [`Limits::local_server`] takes.
pub const LOCAL_SERVER_INPUT: u64 = 64 << 20;

impl Limits {
    /// Returns strict limits for a server that converts input from the network.
    pub fn restricted() -> Self {
        Limits {
            max_nesting_depth: 64,
            max_archive_size: 256 << 20,
            max_archive_entries: 10_000,
            max_resource_size: 64 << 20,
            max_embedded_size: 256 << 20,
            max_table_cells: 20_000,
            max_input_size: 64 << 20,
            max_output_size: 64 << 20,
            // The same budget as the default, so that the server output in
            // compat mode does not change. A caller can set a lower budget.
            max_macro_expansions: 1_000_000,
            max_filter_steps: 500_000_000,
            max_xml_memory: 16 << 20,
        }
    }

    /// Returns the limits of a tool server that a program on the same
    /// computer starts for the files of its user (`weavon mcp`).
    ///
    /// The input and resource limits are `max_input`. The output and embedded
    /// limits are 2 times `max_input`, and the archive and XML memory limits
    /// are 4 times `max_input`. All other limits come from [`Limits::restricted`].
    pub fn local_server(max_input: u64) -> Self {
        let restricted = Limits::restricted();
        let max_output = max_input.saturating_mul(2);
        Limits {
            max_input_size: max_input,
            max_output_size: max_output,
            max_archive_size: max_input.saturating_mul(4),
            max_xml_memory: max_input.saturating_mul(4),
            max_resource_size: max_input,
            max_embedded_size: max_output,
            ..restricted
        }
    }
}

/// The bytes of XML trees that the readers of one conversion made. All
/// clones share one count, so that each part of a document uses the same
/// [`Limits::max_xml_memory`].
#[derive(Debug, Clone, Default)]
pub struct XmlMemory(Arc<AtomicU64>);

impl XmlMemory {
    /// Returns the bytes that all clones added.
    pub fn used(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    /// Adds `bytes` to the shared count.
    pub fn add(&self, bytes: u64) {
        self.0.fetch_add(bytes, Ordering::Relaxed);
    }
}
