// A Vite and Rollup plugin that turns documents into ES modules with Weavon.
// It runs the WebAssembly module in the build process and needs no npm package.
//
//   // vite.config.js
//   import { weavonPlugin } from "weavon/vite";
//   export default { plugins: [weavonPlugin()] };
//
//   // app.js
//   import { html, meta } from "./post.md";
//
// Each document module exports `html`, `meta` and `source`, and a default
// object with the same three values.

import { loadWeavon, ResultCode, stringify, WeavonError } from "../index.mjs";

/** The input format of each default extension. */
export const DEFAULT_FORMATS = Object.freeze({
  ".md": "markdown",
  ".markdown": "markdown",
  ".html": "html",
});

/** Turns a Pandoc metadata value into plain JSON. Text values become strings. */
export function metaToJson(value) {
  switch (value?.t) {
    case "MetaMap":
      return Object.fromEntries(Object.entries(value.c).map(([key, item]) => [key, metaToJson(item)]));
    case "MetaList":
      return value.c.map(metaToJson);
    case "MetaBool":
      return value.c;
    default:
      return stringify(value);
  }
}

function extensionOf(file) {
  const slash = Math.max(file.lastIndexOf("/"), file.lastIndexOf("\\"));
  const dot = file.lastIndexOf(".");
  return dot > slash ? file.slice(dot).toLowerCase() : "";
}

function isPoisonedError(error) {
  return (
    (error instanceof WeavonError && error.code === ResultCode.PANIC) ||
    error?.code === ResultCode.PANIC ||
    error instanceof WebAssembly.RuntimeError
  );
}

/**
 * Makes the plugin.
 *
 * `formats` maps a file extension to its Weavon input format and replaces the
 * default map. `wasm` is the path or the bytes of `weavon_wasm.wasm`, and the
 * default checks `WEAVON_WASM_PATH`, the packaged `weavon_wasm.wasm`, and
 * workspace build outputs. `render` holds the writer options of the HTML
 * output, for example `{ math: "svg" }`.
 */
export function weavonPlugin(options = {}) {
  const formats = { ...(options.formats ?? DEFAULT_FORMATS) };
  for (const key of Object.keys(formats)) {
    if (!key.startsWith(".") || key !== key.toLowerCase()) {
      throw new TypeError(`weavonPlugin formats keys are lower case extensions such as ".md", not ${JSON.stringify(key)}.`);
    }
  }
  const render = { ...(options.render ?? {}) };
  for (const key of ["input", "inputBase64", "from", "to"]) {
    if (key in render) throw new TypeError(`weavonPlugin render options cannot set ${key}.`);
  }
  let enginePromise = null;

  function acquireEngine() {
    if (enginePromise === null) {
      const pending = loadWeavon(options.wasm);
      enginePromise = pending;
      pending.catch(() => {
        if (enginePromise === pending) {
          enginePromise = null;
        }
      });
    }
    return enginePromise;
  }

  return {
    name: "weavon",
    // Run before the HTML step of Vite, so an imported .html file becomes a module.
    enforce: "pre",

    async transform(code, id) {
      const [file, query = ""] = id.split("?", 2);
      // A query such as ?raw or ?url belongs to Vite, so keep those imports as they are.
      if (query !== "" && query !== "weavon") return null;
      const from = formats[extensionOf(file)];
      if (from === undefined) return null;
      // An HTML page that is an entry point of the build stays a page.
      if (from === "html" && this?.getModuleInfo?.(id)?.isEntry) return null;

      const pending = acquireEngine();
      const weavon = await pending;
      let doc;
      let html;
      try {
        doc = weavon.parse(code, { from });
        html = weavon.render(doc, { ...render, to: "html" });
      } catch (error) {
        if (isPoisonedError(error) && enginePromise === pending) {
          enginePromise = null;
        }
        throw error;
      }
      const meta = metaToJson({ t: "MetaMap", c: doc.meta ?? {} });
      return {
        code:
          `export const html = ${JSON.stringify(html)};\n` +
          `export const meta = ${JSON.stringify(meta)};\n` +
          `export const source = ${JSON.stringify(code)};\n` +
          "export default { html, meta, source };\n",
        map: { mappings: "" },
      };
    },
  };
}

export default weavonPlugin;
