// Lazy client-side WebAssembly workbench for the homepage.
// Imported on first pointer, focus, touch, or file drop inside #workbench so
// zero WASM bytes load during initial page paint.

import { createWeavon } from "./wasm/weavon.mjs";
import { announce } from "./app.js";

const $ = (id) => document.getElementById(id);
const TEXT_EXT = { md: "markdown", markdown: "markdown", txt: "markdown", html: "html", htm: "html", json: "json" };

let initialized = false;
let weavon = null;
let loading = null;
let timer = 0;
let pdfBytes = null;
let runs = 0;

function previewStyle() {
  const dark = document.documentElement.dataset.theme === "dark";
  const fg = dark ? "#eee9e0" : "#161513";
  const muted = dark ? "#c4bdb1" : "#3f3b35";
  const thFg = dark ? "#a39c8f" : "#544f46";
  const bg = dark ? "#1c1b19" : "#ffffff";
  const border = dark ? "#2e2b27" : "#e4ddd1";
  const thBorder = dark ? "#45413b" : "#c5bdb0";
  const preBg = dark ? "#131211" : "#f7f4ee";
  const preBorder = dark ? "#2a2824" : "#e8e3d8";
  return (
    `<style>body{font:15px/1.65 -apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;margin:1.15rem 1.35rem;color:${fg};background:${bg};font-variant-numeric:tabular-nums}` +
    `h1{font:400 1.45rem/1.2 Georgia,'Iowan Old Style',serif;letter-spacing:-.02em;margin:0 0 .55rem}p{margin:0 0 .85rem;color:${muted}}` +
    `table{border-collapse:collapse;margin:.65rem 0 .9rem;font-size:.9rem;min-width:13rem}` +
    `th,td{border-bottom:1px solid ${border};padding:.35rem .85rem .35rem .25rem;text-align:left}` +
    `thead th{border-bottom:1.5px solid ${thBorder};color:${thFg};font-weight:600}` +
    `pre{background:${preBg};border:1px solid ${preBorder};padding:.7rem .9rem;border-radius:6px;overflow:auto;font:13px/1.55 ui-monospace,'SF Mono',Menlo,monospace;margin:.75rem 0 0}</style>`
  );
}

function activeView() {
  const tab = document.querySelector('#wb-out-tabs [aria-selected="true"]');
  return tab ? tab.dataset.wbOut : "preview";
}

const PREVIEW_CSP = "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;\">";

function updateCli(from, view) {
  const cli = $("wb-cli");
  if (!cli) {
    return;
  }
  const src = pdfBytes ? "input.pdf" : "input.md";
  if (view === "chunks") {
    cli.textContent = pdfBytes
      ? `weavon -f pdf -t markdown ${src} | weavon chunk --max-tokens 128`
      : `weavon chunk ${src} --max-tokens 128`;
  } else if (view === "lint") {
    cli.textContent = pdfBytes
      ? `weavon -f pdf -t markdown ${src} | weavon lint --diagnostics=sarif`
      : `weavon lint ${src} --diagnostics=sarif`;
  } else if (view === "json") {
    cli.textContent = `weavon -f ${pdfBytes ? "pdf" : from} -t json`;
  } else {
    cli.textContent = `weavon -f ${pdfBytes ? "pdf" : from} -t html`;
  }
}

async function ensureWasm(statusEl) {
  if (weavon) {
    return weavon;
  }
  if (loading) {
    return loading;
  }
  if (window.location.protocol === "file:") {
    statusEl.textContent = "Opened via file URL. Serve site/ over HTTP to run WebAssembly live. Pre-rendered output remains visible.";
    return null;
  }
  statusEl.textContent = "Loading weavon-wasm locally...";
  loading = (async () => {
    try {
      const response = await fetch("./wasm/weavon_wasm.wasm");
      if (!response.ok) {
        statusEl.textContent = `WebAssembly binary not built locally (HTTP ${response.status}). Pre-rendered output remains visible.`;
        loading = null;
        return null;
      }
      weavon = await createWeavon(response);
      return weavon;
    } catch (error) {
      statusEl.textContent = `WebAssembly unavailable (${error.message}). Pre-rendered output remains visible.`;
      loading = null;
      return null;
    }
  })();
  return loading;
}

async function runConvert() {
  const inputEl = $("wb-input");
  const fromEl = $("wb-from");
  const previewEl = $("wb-preview");
  const codeWrap = $("wb-code-wrap");
  const codeEl = $("wb-code");
  const statusEl = $("wb-status");
  if (!inputEl || !fromEl || !statusEl) {
    return;
  }
  const from = fromEl.value;
  const view = activeView();
  updateCli(from, view);

  const engine = await ensureWasm(statusEl);
  if (!engine) {
    previewEl.hidden = view !== "preview";
    codeWrap.hidden = view === "preview";
    if (view !== "preview" && codeEl) {
      codeEl.textContent = `Live WebAssembly is required for the ${view} view. Serve site/ over HTTP with weavon_wasm.wasm built.`;
    }
    return;
  }

  const start = performance.now();
  try {
    const activeFrom = pdfBytes ? "pdf" : from;
    const input = pdfBytes ?? inputEl.value;
    let text = "";
    if (view === "chunks") {
      const md = activeFrom === "markdown" ? inputEl.value : engine.convert({ input, from: activeFrom, to: "markdown" });
      const chunks = engine.chunk({ input: md, maxTokens: 128, overlapTokens: 0 });
      text = chunks.map((chunk) => JSON.stringify(chunk)).join("\n") + "\n";
    } else if (view === "lint") {
      const md = activeFrom === "markdown" ? inputEl.value : engine.convert({ input, from: activeFrom, to: "markdown" });
      const res = engine.lint({ input: md, format: "sarif" });
      text = JSON.stringify(res, null, 2) + "\n";
    } else if (view === "json") {
      text = engine.convert({ input, from: activeFrom, to: "json" });
    } else {
      text = engine.convert({ input, from: activeFrom, to: "html" });
    }
    const ms = performance.now() - start;
    runs += 1;
    const info = engine.version();
    if (view === "preview") {
      previewEl.hidden = false;
      codeWrap.hidden = true;
      previewEl.srcdoc = `<!doctype html><meta charset="utf-8">${PREVIEW_CSP}${previewStyle()}${text}`;
    } else {
      previewEl.hidden = true;
      codeWrap.hidden = false;
      codeEl.textContent = text;
    }
    const note = runs === 1 ? "first run, includes setup" : "offline in this tab";
    statusEl.textContent = `${ms.toFixed(1)} ms on your device, weavon-wasm ${info.version}, ${note}`;
  } catch (error) {
    previewEl.hidden = true;
    codeWrap.hidden = false;
    codeEl.textContent = error.message || String(error);
    statusEl.textContent = "Conversion error in WebAssembly.";
  }
}

async function openFile(file) {
  const inputEl = $("wb-input");
  const fromEl = $("wb-from");
  const statusEl = $("wb-status");
  const name = file.name;
  const ext = name.includes(".") ? name.slice(name.lastIndexOf(".") + 1).toLowerCase() : "";
  if (ext === "pdf") {
    pdfBytes = new Uint8Array(await file.arrayBuffer());
    inputEl.value = `${name}\n${pdfBytes.length.toLocaleString("en-US")} bytes of PDF loaded locally in this tab.`;
    inputEl.readOnly = true;
  } else {
    pdfBytes = null;
    inputEl.readOnly = false;
    inputEl.value = await file.text();
    if (TEXT_EXT[ext]) {
      fromEl.value = TEXT_EXT[ext];
    }
  }
  statusEl.textContent = `Loaded ${name}. Your file stays in this tab.`;
  announce(`Opened ${name}`);
  runConvert();
}

export function initWorkbench() {
  if (initialized) {
    return;
  }
  const inputEl = $("wb-input");
  const fromEl = $("wb-from");
  const tabsEl = $("wb-out-tabs");
  const openBtn = $("wb-open");
  const fileEl = $("wb-file");
  const dropZone = document.querySelector("[data-wb-drop]");
  if (!inputEl || !fromEl || !tabsEl) {
    return;
  }
  initialized = true;
  const initialSampleHtml = $("wb-code")?.textContent ?? "";

  const schedule = () => {
    clearTimeout(timer);
    const delay = inputEl.value.length > 50000 ? 120 : 0;
    if (delay === 0) {
      runConvert();
    } else {
      timer = setTimeout(runConvert, delay);
    }
  };

  inputEl.addEventListener("input", () => {
    pdfBytes = null;
    schedule();
  });
  fromEl.addEventListener("change", () => {
    pdfBytes = null;
    inputEl.readOnly = false;
    runConvert();
  });
  tabsEl.addEventListener("tabchange", runConvert);
  window.addEventListener("weavon:theme", () => {
    if (activeView() !== "preview") {
      return;
    }
    if (weavon) {
      runConvert();
    } else {
      const previewEl = $("wb-preview");
      if (previewEl) {
        previewEl.srcdoc = `<!doctype html><meta charset="utf-8">${PREVIEW_CSP}${previewStyle()}${initialSampleHtml}`;
      }
    }
  });

  if (openBtn && fileEl) {
    openBtn.addEventListener("click", () => fileEl.click());
    fileEl.addEventListener("change", () => {
      const [file] = fileEl.files;
      if (file) {
        openFile(file);
      }
      fileEl.value = "";
    });
  }
  if (dropZone) {
    let depth = 0;
    dropZone.addEventListener("dragenter", (event) => {
      if ([...event.dataTransfer.types].includes("Files")) {
        event.preventDefault();
        depth += 1;
        dropZone.classList.add("is-dragover");
      }
    });
    dropZone.addEventListener("dragover", (event) => {
      if ([...event.dataTransfer.types].includes("Files")) {
        event.preventDefault();
        event.dataTransfer.dropEffect = "copy";
      }
    });
    dropZone.addEventListener("dragleave", () => {
      depth = Math.max(0, depth - 1);
      if (depth === 0) {
        dropZone.classList.remove("is-dragover");
      }
    });
    dropZone.addEventListener("drop", (event) => {
      event.preventDefault();
      depth = 0;
      dropZone.classList.remove("is-dragover");
      const [file] = event.dataTransfer.files;
      if (file) {
        openFile(file);
      }
    });
  }

  runConvert();
}
