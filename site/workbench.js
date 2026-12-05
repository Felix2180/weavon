// The live WebAssembly converter of the homepage. home.js imports this module
// on the first visit to the try section, so the first paint loads no
// WebAssembly bytes.

import { createWeavon } from "./wasm/weavon.mjs";

// The preview iframe has sandbox="" and this policy in a trusted head before
// the converted HTML, so converted content cannot run scripts or load files.
export const PREVIEW_CSP = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;";

let engine = null;
let loading = null;

// Returns the loaded converter, or null before loadWeavon resolves.
export function currentEngine() {
  return engine;
}

// Loads the WebAssembly module once. A failed load can try again later.
export function loadWeavon() {
  if (engine) {
    return Promise.resolve(engine);
  }
  if (!loading) {
    loading = (async () => {
      if (window.location.protocol === "file:") {
        throw new Error("serve the site over HTTP to run WebAssembly");
      }
      const response = await fetch("./wasm/weavon_wasm.wasm");
      if (!response.ok) {
        throw new Error(`HTTP ${response.status}`);
      }
      engine = await createWeavon(response);
      return engine;
    })().catch((error) => {
      loading = null;
      throw error;
    });
  }
  return loading;
}

// Returns the srcdoc of a sandboxed preview: the CSP and the theme styles come first.
export function previewDoc(html, css) {
  return `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${PREVIEW_CSP}"><style>${css}</style>${html}`;
}
