//! The memory limit of one conversion process.
//!
//! The `weavon` program counts its live heap and stops a conversion above
//! the limit (see `weavon-cli`). This module holds only the value of the
//! limit and the text of its error, so that each entry point gives the same
//! error.

use std::num::NonZeroU64;

const MIB: u64 = 1 << 20;

/// The exit code of a process that a memory limit stopped. Pandoc uses the
/// same code when its heap limit (`+RTS -M`) stops it.
pub const MEMORY_EXIT_CODE: i32 = 251;

/// The start of the message of the Rust standard library when the allocator
/// refuses an allocation. Above two times the limit the allocator refuses
/// each allocation, so a child process that writes this line and then ends
/// stopped at its memory limit.
pub const ALLOCATION_FAILURE: &str = "memory allocation of";

/// The largest live heap of one conversion process, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryLimit(NonZeroU64);

/// The options that change a memory limit, as one entry point names them
/// in its error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitOptions {
    /// `--max-memory` and `--max-input` (`weavon mcp`).
    MemoryAndInput,
    /// Only `--max-memory` (the command line and the log of `weavon server`).
    Memory,
    /// No option (a reply of a server, and CGI).
    None,
}

impl MemoryLimit {
    /// The live heap of one input byte. The default limit is this factor
    /// times the input limit.
    pub const FACTOR: u64 = 32;

    /// Returns the default limit for the input limit `max_input`, in bytes.
    pub fn for_input(max_input: u64) -> Self {
        Self::from_bytes(max_input.saturating_mul(Self::FACTOR))
    }

    /// Returns the limit of `--max-memory MIB`.
    pub fn from_mib(mib: NonZeroU64) -> Self {
        Self::from_bytes(mib.get().saturating_mul(MIB))
    }

    /// Parses the value of `--max-memory`, a whole number of MiB from 1.
    ///
    /// # Errors
    ///
    /// The error is the message for a value that is not such a number.
    pub fn parse_mib(value: &str) -> Result<Self, String> {
        value
            .parse()
            .ok()
            .and_then(NonZeroU64::new)
            .map(Self::from_mib)
            .ok_or_else(|| {
                format!("--max-memory must be a whole number of MiB from 1, not '{value}'")
            })
    }

    /// Returns a limit of `bytes`. Zero gives one byte.
    pub fn from_bytes(bytes: u64) -> Self {
        Self(NonZeroU64::new(bytes).unwrap_or(NonZeroU64::MIN))
    }

    /// Returns the limit in bytes.
    pub fn bytes(self) -> u64 {
        self.0.get()
    }

    /// Returns the ceiling of the allocator, two times the limit. The
    /// watcher stops a conversion at the limit. The ceiling stops an
    /// allocation that is too fast for the watcher.
    pub fn ceiling(self) -> u64 {
        self.bytes().saturating_mul(2)
    }

    /// Returns the error of a conversion that the limit stopped.
    pub fn message(self, options: LimitOptions) -> String {
        let mib = self.bytes() / MIB;
        let advice = match options {
            LimitOptions::MemoryAndInput => {
                " Raise the limit with --max-memory, or raise --max-input."
            }
            LimitOptions::Memory => " Raise the limit with --max-memory.",
            LimitOptions::None => "",
        };
        format!("The conversion needs more than {mib} MiB of memory.{advice}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_limit_is_the_factor_times_the_input_limit() {
        assert_eq!(MemoryLimit::for_input(64 * MIB).bytes(), 2048 * MIB);
        assert_eq!(MemoryLimit::for_input(16 * MIB).bytes(), 512 * MIB);
        assert_eq!(MemoryLimit::for_input(u64::MAX).bytes(), u64::MAX);
        assert_eq!(MemoryLimit::for_input(0).bytes(), 1);
    }

    #[test]
    fn the_ceiling_is_two_times_the_limit() {
        let limit = MemoryLimit::from_mib(NonZeroU64::new(512).unwrap());
        assert_eq!(limit.ceiling(), 1024 * MIB);
        assert_eq!(MemoryLimit::from_bytes(u64::MAX).ceiling(), u64::MAX);
    }

    #[test]
    fn the_error_names_the_limit_and_each_option_of_the_entry_point() {
        let limit = MemoryLimit::for_input(64 * MIB);
        assert_eq!(
            limit.message(LimitOptions::MemoryAndInput),
            "The conversion needs more than 2048 MiB of memory. Raise the limit with --max-memory, or raise --max-input."
        );
        assert_eq!(
            limit.message(LimitOptions::Memory),
            "The conversion needs more than 2048 MiB of memory. Raise the limit with --max-memory."
        );
        assert_eq!(
            limit.message(LimitOptions::None),
            "The conversion needs more than 2048 MiB of memory."
        );
    }
}
