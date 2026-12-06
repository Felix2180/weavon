---
name: verify
description: Drive and verify Weavon end to end across its CLI, embedded PDF engine, DOCX writer and diff, HTTP server, MCP server, LSP server, live preview, C ABI, Python package, and Node.js WebAssembly package. Use when proving a change against real compiled artifacts instead of unit tests alone.
---

# Verify Weavon

Weavon ships one native CLI binary (`weavon`) plus a C shared library (`libweavon_c`) and a WebAssembly module (`weavon_wasm.wasm`). The primary user entry point is the CLI, which also runs the HTTP server, MCP server, LSP server, and live preview server. The secondary entry points are the C ABI, the Python package in `bindings/python`, and the Node.js package in `bindings/node`.

All verification runs go through the executable helper `.claude/skills/verify/scripts/verify-weavon`. Read the feature map in [features/README.md](features/README.md) before driving a specific user workflow.

## Launch

Point the driver at compiled artifacts before running checks. If you have prebuilt artifacts, set their paths through environment variables or flags.

```sh
export WEAVON_BIN="$PWD/target/dist/weavon"
export WEAVON_LIB_PATH="$PWD/target/dist-lib/libweavon_c.dylib"
export WEAVON_WASM_PATH="$PWD/target/wasm32-unknown-unknown/dist/weavon_wasm.wasm"
export WEAVON_VERIFY_WORK_DIR="/tmp/weavon-verify-work/my-run"
export WEAVON_VERIFY_EVIDENCE_DIR="/tmp/weavon-verify-evidence/my-run"
```

When building from a clean checkout, compile the artifacts you need once.

```sh
cargo build --profile dist -p weavon-cli
cargo build --profile dist-lib -p weavon-c
cargo build --profile dist -p weavon-wasm --target wasm32-unknown-unknown --features pdf
```

CLI commands (`convert`, `lint`, `fmt`, `audit`, `chunk`, `extract`, `redact`, `diff`, `build`, `merge`) are short-lived processes with no server to keep alive. Each run isolates temporary files under `--work-dir` and persists proof artifacts under `--evidence-dir`.

To start a long-lived service (`server`, `mcp-http`, or `preview`) for manual or scripted driving, run `launch`. Each call picks a free loopback port on `127.0.0.1`, waits until a real functional request returns HTTP 200, and records its PID under `<work-dir>/services/<name>.json`.

```sh
.claude/skills/verify/scripts/verify-weavon launch --service server
.claude/skills/verify/scripts/verify-weavon launch --service mcp-http --token my-secret
.claude/skills/verify/scripts/verify-weavon launch --service preview --doc /path/to/doc.md --preview-format html
```

Readiness checks verify usability rather than open sockets.

- `server` waits for `GET /healthz` returning HTTP 200.
- `mcp-http` waits for `POST /mcp` accepting an authenticated JSON-RPC `initialize` request.
- `preview` reads the announced `http://127.0.0.1:<port>` URL from its log and waits for `GET /content` (or `GET /document.pdf` when `--preview-format pdf`) returning HTTP 200.

Concurrent verification runs stay isolated as long as each run uses a distinct `--work-dir` and `--evidence-dir`. If a service with the same name is already alive in `--work-dir`, `launch` refuses to start a second instance and instructs you to run `cleanup` first.

## Doctor

Run `doctor` first whenever an artifact path, runtime version, or leftover process looks wrong. This command is read-only and never modifies files or kills processes.

```sh
.claude/skills/verify/scripts/verify-weavon doctor
.claude/skills/verify/scripts/verify-weavon doctor --require-all
```

`doctor` reports five facts as JSON.

1. Resolved paths and file existence for `WEAVON_BIN`, `WEAVON_LIB_PATH`, and `WEAVON_WASM_PATH`.
2. `weavon --version` and `weavon doctor --json` output, confirming `mode`, `lua`, `server`, and the built-in PDF engine.
3. `weavon_version()` loaded directly from `libweavon_c` via `ctypes`.
4. Local runtime versions for `python3`, `node` (major version 22 or newer required for `bindings/node`), and `cc`.
5. Live or stale PIDs currently recorded in `<work-dir>/services/`.

## Drive

Run one suite matching the feature you changed, or run `all` to verify every user entry point.

```sh
.claude/skills/verify/scripts/verify-weavon drive cli
.claude/skills/verify/scripts/verify-weavon drive pdf
.claude/skills/verify/scripts/verify-weavon drive docx
.claude/skills/verify/scripts/verify-weavon drive server
.claude/skills/verify/scripts/verify-weavon drive mcp
.claude/skills/verify/scripts/verify-weavon drive lsp
.claude/skills/verify/scripts/verify-weavon drive preview
.claude/skills/verify/scripts/verify-weavon drive c-abi
.claude/skills/verify/scripts/verify-weavon drive python
.claude/skills/verify/scripts/verify-weavon drive node-wasm
.claude/skills/verify/scripts/verify-weavon drive all
```

Every suite launches any needed server on a free loopback port, exercises real user inputs and error paths, writes proof artifacts into `<evidence-dir>/<suite>/`, and tears down every process it started before returning.

## Evidence

Proof artifacts go to `--evidence-dir` (default `/tmp/weavon-verify-evidence/run-<pid>`). Each suite writes `<evidence-dir>/<suite>/result.json` plus raw outputs (HTML, PDF, DOCX XML, JSON-RPC transcripts, HTTP responses, and CLI transcripts). `drive` also writes `<evidence-dir>/summary.json`.

Every check follows four proof rules.

- Exercise the real user entry point (CLI command, HTTP route, JSON-RPC message, C ABI call, or language package API), not internal test hooks.
- Capture both the action and the resulting observable output, exit code, or error status code.
- Verify real side effects independently, such as inspecting `word/document.xml` inside generated DOCX archives, checking `%PDF-1.7` and `%%EOF` bytes, and confirming `--dry-run` leaves no output file behind while `--verify` removes PII from the written file.
- Include negative boundary checks (lint exit 1 on heading skip, MCP HTTP 401 without bearer token, compat PDF exit 47 when `pdflatex` is absent, unknown `/v1/` route 404, cancelled token status 5, and unknown format status 2).

## Cleanup

Stop every background service started by the current run and remove `--work-dir`.

```sh
.claude/skills/verify/scripts/verify-weavon cleanup
```

`cleanup` sends `SIGTERM` (then `SIGKILL` after 3 seconds) strictly to PIDs recorded under `<work-dir>/services/*.json`. It never kills processes by name. It deletes `--work-dir` and never deletes `--evidence-dir`, so proof artifacts survive teardown. Running `cleanup` more than once is safe.

## Helpers

`.claude/skills/verify/scripts/verify-weavon` is an executable Python 3 script that uses only the standard library. Global options go before the subcommand.

```sh
.claude/skills/verify/scripts/verify-weavon \
  [--bin PATH] [--lib PATH] [--wasm PATH] \
  [--work-dir DIR] [--evidence-dir DIR] \
  <doctor | launch | drive | cleanup> [SUBCOMMAND_ARGS]
```

Run `.claude/skills/verify/scripts/verify-weavon --help` or `<subcommand> --help` for the full option list.
