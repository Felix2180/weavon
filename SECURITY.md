# Security policy

## Report a vulnerability

Use [GitHub private vulnerability reporting](https://github.com/weavon/weavon/security/advisories/new).
Include the Weavon version, the operating system, the affected command or
API, and the steps necessary to reproduce the problem. Remove credentials
and private data from attachments. Keep the report private while the
maintainers assess it.

## Security boundaries

- Weavon treats document input as untrusted. Conversion limits bound nesting,
  table size, input size, and archive expansion. The server uses
  `Limits::restricted()` for stricter limits on network input.
- The `--sandbox` option restricts file and network access during conversion. Filters
  and external PDF engines can run outside that boundary. Use only trusted
  filters and engines. Use operating system isolation for a public service.
- Generated HTML can contain scripts, event attributes, and active URLs from
  the input. Sanitize the HTML before serving it to other users, or display
  it in an isolated origin. Serve a public conversion API with request limits
  and a policy for which conversion options clients can use.
- Weavon forbids Rust `unsafe` code except at the audited Lua C foreign
  function interface in `weavon-lua`. See ADRs 11 and 19 in the
  [architecture decisions](docs/ADR.md).

## Planned multi-tenant hardening

Target 1.0 security work in [ADR 30](docs/ADR.md#adr-30-sandboxed-lua-virtual-filesystem-and-multi-tenant-resource-caps)
and [`docs/VISION.md`](docs/VISION.md) extends these boundaries for untrusted
multi-tenant services, edge workers, and browser WebAssembly tabs:

- Route Lua 5.4 and `lpeg` file, media, and OS operations (`io.open`,
  `io.lines`, `mediabag`, `os`, `package`) through the `Host` virtual
  filesystem with default-deny host file and network access.
- Enforce configurable Lua CPU instruction caps and custom allocator memory
  limits per conversion.
- Enforce bounded step limits on LaTeX macro expansion and filter loops so
  malicious macros cannot loop indefinitely and break linear-time conversion.
