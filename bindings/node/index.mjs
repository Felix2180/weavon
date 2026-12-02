// Weavon for Node.js and browsers. It converts documents in the process, with
// no subprocess and no npm dependency (ADR 29).
//
//   import { loadWeavon, walk } from "weavon";
//   const weavon = await loadWeavon();
//   const html = weavon.transform("# Hi", { to: "html", filter: { block: ... } });

import { createWeavon as createCoreWeavon, WeavonError, ResultCode } from "./core.mjs";
import { walk } from "./ast.mjs";

export * from "./ast.mjs";
export { WeavonError, ResultCode };

/** One loaded Weavon module, with the AST methods. Make it with `createWeavon` or `loadWeavon`. */
export class WeavonClient {
  #core;

  constructor(core) {
    this.#core = core;
  }

  /** Returns the version, the Pandoc version and the Cargo features. */
  version() {
    return this.#core.version();
  }

  /** Returns the input format of the bytes, or `null` when no signature matches. */
  sniffFormat(input) {
    return this.#core.sniffFormat(input);
  }

  /** Converts a document and returns the output text. */
  convert(options) {
    return this.#core.convert(options);
  }

  /** Converts a document and returns the output bytes. */
  convertBytes(options) {
    return this.#core.convertBytes(options);
  }

  /** Compares two documents. A PDF or DOCX diff gives bytes, other formats give text. */
  diff(options) {
    return this.#core.diff(options);
  }

  /** Splits a document into chunks for retrieval. */
  chunk(options) {
    return this.#core.chunk(options);
  }

  /** Checks a document. */
  lint(options) {
    return this.#core.lint(options);
  }

  /** Reads a document into the Pandoc JSON AST in the process. */
  parse(input, options = {}) {
    return JSON.parse(this.#core.convert({ ...options, input, to: "json" }));
  }

  /** Writes a Pandoc JSON AST document and returns the output text. */
  render(doc, options) {
    return this.#core.convert(renderRequest(doc, options));
  }

  /** Writes a Pandoc JSON AST document and returns the output bytes, for example PDF. */
  renderBytes(doc, options) {
    return this.#core.convertBytes(renderRequest(doc, options));
  }

  /**
   * Reads a document, applies a filter and writes the result, all in the
   * process. `filter` is a visitors object for `walk`, or an array of
   * visitors objects that run in order. The reader options (`from`,
   * `mainContent`, `clean` and `baseUrl`) go to `parse`. `compat` goes to
   * `parse` and `render`, so compat mode refuses the same input as
   * `convert`. The other options go to `render`.
   */
  transform(input, options) {
    const { from, filter, mainContent, clean, baseUrl, ...renderOptions } = options ?? {};
    const parseOptions = Object.fromEntries(
      Object.entries({ from, compat: renderOptions.compat, mainContent, clean, baseUrl }).filter(
        ([, value]) => value !== undefined,
      ),
    );
    let doc = this.parse(input, parseOptions);
    for (const visitors of filter === undefined ? [] : [filter].flat()) {
      doc = walk(doc, visitors);
    }
    return this.render(doc, renderOptions);
  }
}

function renderRequest(doc, options) {
  if (doc === null || typeof doc !== "object" || !Array.isArray(doc.blocks)) {
    throw new WeavonError("render needs a Pandoc document with a blocks array.", ResultCode.INVALID_ARG);
  }
  if (options === null || typeof options !== "object" || typeof options.to !== "string") {
    throw new WeavonError('render needs options with a "to" format.', ResultCode.INVALID_ARG);
  }
  if ("from" in options || "input" in options || "inputBase64" in options) {
    throw new WeavonError("render reads the document as JSON. Remove from, input and inputBase64.", ResultCode.INVALID_ARG);
  }
  return { ...options, input: JSON.stringify(doc), from: "json" };
}

/**
 * Loads the module and returns a `WeavonClient`.
 *
 * `source` is the bytes of the `.wasm` file, a compiled `WebAssembly.Module`,
 * a `Response`, or a promise of one of them. This function does not read
 * files, so it also runs in browsers.
 */
export async function createWeavon(source) {
  return new WeavonClient(await createCoreWeavon(source));
}

const DEV_WASM_PATHS = [
  "../../target/wasm32-unknown-unknown/dist/weavon_wasm.wasm",
  "../../target/wasm32-unknown-unknown/dist-wasm/weavon_wasm.wasm",
  "../../target/wasm32-unknown-unknown/release/weavon_wasm.wasm",
  "../../target/wasm32-unknown-unknown/debug/weavon_wasm.wasm",
];

async function resolveDefaultWasmPath() {
  const envPath = globalThis.process?.env?.WEAVON_WASM_PATH;
  if (envPath) {
    return envPath;
  }
  if (import.meta.url.startsWith("file:")) {
    const { stat } = await import("node:fs/promises");
    const candidates = [
      new URL("./weavon_wasm.wasm", import.meta.url),
      ...DEV_WASM_PATHS.map((relative) => new URL(relative, import.meta.url)),
    ];
    for (const candidate of candidates) {
      try {
        if ((await stat(candidate)).isFile()) {
          return candidate;
        }
      } catch {
        // Candidate does not exist; try the next location.
      }
    }
  }
  throw new WeavonError(
    "loadWeavon could not find weavon_wasm.wasm next to the package or in WEAVON_WASM_PATH. " +
      "Give the path, set WEAVON_WASM_PATH, or build the module with " +
      "`cargo build -p weavon-wasm --target wasm32-unknown-unknown --profile dist --features pdf`.",
    ResultCode.INVALID_ARG,
  );
}

/**
 * Loads the module in Node.js and returns a `WeavonClient`.
 *
 * `source` is a file path, a `file:` URL, or a value that `createWeavon`
 * accepts. With no `source`, the function checks `WEAVON_WASM_PATH`, then the
 * packaged `weavon_wasm.wasm` next to this module, then workspace build
 * outputs.
 */
export async function loadWeavon(source) {
  let resolved = await source;
  if (resolved === undefined || resolved === null) {
    resolved = await resolveDefaultWasmPath();
  }
  if (typeof resolved === "string" || resolved instanceof URL) {
    const { readFile } = await import("node:fs/promises");
    try {
      resolved = await readFile(resolved);
    } catch (error) {
      throw new WeavonError(`could not read the module at ${String(resolved)}: ${error.message}`, ResultCode.INVALID_ARG);
    }
  }
  return createWeavon(resolved);
}
