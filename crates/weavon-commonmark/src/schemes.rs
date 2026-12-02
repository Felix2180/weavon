//! The URI schemes that `rebase_relative_paths` takes as absolute.
//!
//! Matches the 267 schemes of `Commonmark/Extensions/RebaseRelativePaths.hs`
//! (`commonmark-extensions` 0.2.7.3, BSD-3-Clause), backed by the shared
//! packed table in `weavon_core::shared::is_uri_scheme` (which holds those
//! exact 267 schemes plus `gemini`).

/// Returns `true` when `scheme` is one of the 267 `commonmark-extensions`
/// URI schemes, matching ASCII letters without regard to case.
pub(crate) fn is_scheme(scheme: &str) -> bool {
    !scheme.eq_ignore_ascii_case("gemini") && weavon_core::shared::is_uri_scheme(scheme)
}
