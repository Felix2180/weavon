# Language bindings

Weavon embeds directly into C, Python, and Node.js processes through `libweavon_c` (C ABI and Python `ctypes`) and `weavon_wasm.wasm` (Node.js ES modules) with no subprocess spawning.

## Sub-features

- `c-abi-core` loads `libweavon_c` and verifies `weavon_version`, `weavon_convert` (HTML and embedded PDF), `weavon_convert_cancellable` returning `WEAVON_ERR_CANCELLED` (5), unknown format returning `WEAVON_ERR_CONVERT` (2), and compiling against `crates/weavon-c/include/weavon.h`.
- `python-api` loads `bindings/python/weavon` via `WEAVON_LIB_PATH` and verifies `convert`, `convert_bytes` (PDF and DOCX), `diff`, `chunk`, `lint`, in-process AST `parse`/`walk`/`render`, `weavon.compat` (`pypandoc` drop-in), `CancelToken`, and `WeavonConvertError`.
- `node-wasm-api` loads `bindings/node/index.mjs` with `WEAVON_WASM_PATH` on Node.js 22+ and verifies `loadWeavon`, `convert`, `convertBytes` (PDF), `sniffFormat`, `diff`, `chunk`, `lint`, AST `parse`/`walk`/`render`/`stringify`, `convertAsync` with `CancelToken` (`ResultCode.CANCELLED` = 5), and unknown format errors (`ResultCode.CONVERT` = 2).

## How to get to it (user POV)

- Link or `dlopen` `libweavon_c` against `crates/weavon-c/include/weavon.h`.
- Import `weavon` (or `from weavon import compat as pypandoc`) in Python 3 with `WEAVON_LIB_PATH` set or a prebuilt wheel installed.
- Import `{ loadWeavon, convertAsync, walk, CancelToken }` from `bindings/node/index.mjs` (or npm package `weavon`) in Node.js 22+ with `WEAVON_WASM_PATH` set or the packaged `.wasm` present.

## Driving it with verify-weavon

Preconditions:

- `WEAVON_LIB_PATH` points to `libweavon_c.dylib` (macOS), `libweavon_c.so` (Linux), or `weavon_c.dll` (Windows) for `c-abi` and `python`.
- `WEAVON_WASM_PATH` points to a compiled `weavon_wasm` `.wasm` module (built with `--features pdf` for PDF output) and `node` 22+ is on `PATH` for `node-wasm`.
- `.claude/skills/verify/scripts/verify-weavon doctor --require-all` exits 0.

- **Run C ABI suite.** Execute `.claude/skills/verify/scripts/verify-weavon drive c-abi`. Direct `ctypes` checks plus a `cc` header compile-and-run probe against `weavon.h` all report `PASS`, saving HTML, PDF, and compiler output under `<evidence-dir>/c-abi/`.
- **Run Python suite.** Execute `.claude/skills/verify/scripts/verify-weavon drive python`. All 4 checks report `PASS` (HTML/PDF/DOCX, diff/chunk/lint, AST walk + `pypandoc` compat, `CancelToken` = 5 and unknown format = 2), saving output to `<evidence-dir>/python/python-probe.json`.
- **Run Node/WASM suite.** Execute `.claude/skills/verify/scripts/verify-weavon drive node-wasm`. All 4 checks report `PASS` (HTML/PDF/sniffFormat, diff/chunk/lint, AST walk + stringify, `convertAsync` `CancelToken` = 5 and unknown format = 2), saving output to `<evidence-dir>/node-wasm/node-wasm-probe.json`.

## Gotchas

- A PDF-focused WASM build (`weavon_wasm_pdf.wasm`) compiles `["markdown", "html", "pdf"]` and does not include `docx`. Requesting `to: "docx"` against that build throws `WeavonError` with code `2` (`Unknown output format 'docx'`).
- In `bindings/node/index.mjs`, `CancelToken` is handled by top-level `convert()` and `convertAsync()`, not by `WeavonClient.convert()` returned from `loadWeavon()`. Passing `cancelToken` to `WeavonClient.convert()` fails with `ResultCode.INVALID_ARG` (`unknown field 'cancelToken'`).
- On macOS, a locally built `libweavon_c.dylib` copied out of `target/dist-lib/` keeps its original absolute Cargo path as its Mach-O `LC_ID_DYLIB` install name. Executables linked directly with `cc ... libweavon_c.dylib` need `DYLD_LIBRARY_PATH=<dir>` at runtime (while `ctypes.CDLL` and `dlopen` load the given path directly).
