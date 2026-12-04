// Homepage and install page interactions: OS-aware install tabs with
// --as-pandoc toggle, hero real-speed race chart replay, benchmark ledger
// switcher and click-to-replay, press desk tabs, and lazy WASM workbench boot.

import { selectTab } from "./app.js";

const KEY = "weavon-install-tab";
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");

function savedKey() {
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

function isWindows() {
  const platform = navigator.userAgentData?.platform ?? navigator.platform ?? "";
  return /^win/i.test(platform) || /\bWindows\b/.test(navigator.userAgent);
}

function tabKey(tab) {
  return tab.id.slice(tab.id.lastIndexOf("-tab-") + 5);
}

function initInstall() {
  for (const widget of document.querySelectorAll("[data-install]")) {
    const list = widget.querySelector('[role="tablist"]');
    if (!list) {
      continue;
    }
    const saved = savedKey();
    const tab =
      (saved && document.getElementById(`${widget.id}-tab-${saved}`)) ||
      list.querySelector(`[data-os="${isWindows() ? "windows" : "unix"}"]`);
    if (tab && list.contains(tab)) {
      selectTab(tab);
    }
    list.addEventListener("tabchange", (event) => {
      try {
        localStorage.setItem(KEY, tabKey(event.detail.tab));
      } catch {
        // Storage is unavailable.
      }
    });

    const toggle = widget.querySelector("[data-as-pandoc]");
    if (toggle) {
      const syncCommands = () => {
        const asPandoc = toggle.checked;
        for (const cmd of widget.querySelectorAll(".install-cmd")) {
          const code = cmd.querySelector("pre code");
          const target = asPandoc ? cmd.dataset.pandocCmd : cmd.dataset.baseCmd;
          if (code && target) {
            code.textContent = target;
          }
        }
      };
      toggle.addEventListener("change", syncCommands);
      syncCommands();
    }
  }
}

// Hero real-speed race chart. Starts at its full final state so static renders
// and no-JS readers see every bar immediately. Replay runs only on click.
function initHeroRace() {
  const race = document.getElementById("hero-race");
  const button = document.getElementById("hero-race-replay");
  const watch = document.getElementById("hero-race-watch");
  const list = document.getElementById("hero-race-bars");
  if (!race || !button || !watch || !list) {
    return;
  }
  const rows = [...list.querySelectorAll(".race-row")].map((el) => ({
    el,
    ms: Number(el.dataset.ms) || 0,
  }));
  const maxMs = Math.max(...rows.map((r) => r.ms), 1);
  let raf = 0;

  const setFinal = () => {
    for (const row of rows) {
      row.el.style.setProperty("--v", Math.max(row.ms / maxMs, 0.008).toFixed(4));
      row.el.classList.remove("is-running");
    }
    watch.textContent = `${(maxMs / 1000).toFixed(3)} s`;
  };

  button.addEventListener("click", () => {
    cancelAnimationFrame(raf);
    if (reduceMotion.matches) {
      setFinal();
      return;
    }
    for (const row of rows) {
      row.el.style.setProperty("--v", "0");
      row.el.classList.add("is-running");
    }
    const start = performance.now();
    const frame = (now) => {
      const elapsed = Math.min(maxMs, now - start);
      for (const row of rows) {
        const shown = Math.min(elapsed, row.ms);
        row.el.style.setProperty("--v", Math.max(shown / maxMs, shown > 0 ? 0.008 : 0).toFixed(4));
        if (elapsed >= row.ms) {
          row.el.classList.remove("is-running");
        }
      }
      watch.textContent = `${(elapsed / 1000).toFixed(3)} s`;
      if (elapsed < maxMs) {
        raf = requestAnimationFrame(frame);
      } else {
        setFinal();
      }
    };
    raf = requestAnimationFrame(frame);
  });
}

// The benchmark ledger. Renders its full static bars immediately and replays
// only when the visitor clicks Replay or switches metric or workload.
function initLedger() {
  const ledger = document.getElementById("ledger");
  if (!ledger) {
    return;
  }
  let data;
  let marks;
  try {
    data = JSON.parse(ledger.dataset.ledger);
    marks = JSON.parse(ledger.dataset.marks);
  } catch {
    return;
  }
  const MARK_TEXT = { exact: "Same bytes", differs: "Differs", reference: "Reference", none: "Not run", scope: "", ghost: "v0.1.0" };
  const REAL_TIME_MS = 2400;
  const state = { metric: "time", kase: "md-html" };
  const rowsEl = document.getElementById("lg-rows");
  const claimEl = document.getElementById("lg-claim");
  const speedEl = document.getElementById("lg-speed");
  const footEl = document.getElementById("lg-foot");
  const watchEl = document.getElementById("lg-watch");
  const caseSelect = document.getElementById("lg-case-select");
  let raf = 0;

  function model() {
    if (state.metric === "size") {
      return {
        claim: data.size.claim,
        foot: data.size.foot,
        timed: false,
        rows: data.size.rows.map((r) => ({ ...r, v: r.size, label: r.sizeLabel })),
      };
    }
    const c = data.cases[state.kase];
    const mem = state.metric === "mem";
    return {
      claim: mem ? c.claimMem : c.claimTime,
      foot: c.foot || data.foot,
      timed: !mem,
      rows: c.rows.map((r) => ({ ...r, v: mem ? r.mem : r.time, label: mem ? r.memLabel : r.timeLabel, ext: null, note: r.note || null })),
    };
  }

  function rowElement(row, max) {
    const li = document.createElement("li");
    li.className = "lg-row" + (row.win ? " is-win" : "") + (row.ghost ? " is-ghost" : "") + (row.v == null ? " is-none" : "");
    const tool = document.createElement("span");
    tool.className = "lg-tool";
    tool.textContent = row.tool;
    const track = document.createElement("span");
    track.className = "lg-track";
    if (row.ext) {
      const ext = document.createElement("span");
      ext.className = "lg-ext";
      ext.style.setProperty("--e", String(row.ext / max));
      track.append(ext);
    }
    const bar = document.createElement("span");
    bar.className = "lg-bar";
    track.append(bar);
    const val = document.createElement("span");
    val.className = "lg-val";
    val.textContent = row.label;
    const mark = document.createElement("span");
    mark.className = `lg-mark is-${row.mark}`;
    mark.innerHTML = marks[row.mark] || "";
    const text = document.createElement("span");
    text.textContent = row.note || MARK_TEXT[row.mark] || "";
    mark.append(text);
    li.append(tool, track, val, mark);
    return li;
  }

  function render(animate) {
    cancelAnimationFrame(raf);
    const m = model();
    claimEl.textContent = m.claim;
    footEl.textContent = m.foot;
    caseSelect.disabled = state.metric === "size";
    const max = Math.max(0, ...m.rows.map((r) => Math.max(r.ext || 0, r.v || 0)));
    const items = m.rows.map((r) => rowElement(r, max));
    rowsEl.replaceChildren(...items);
    const share = (v) => (max ? Math.max(v / max, v ? 0.008 : 0) : 0);
    const factor = m.timed && max > REAL_TIME_MS ? max / REAL_TIME_MS : 1;
    watchEl.hidden = !m.timed;
    speedEl.textContent = m.timed
      ? factor > 1
        ? `Replay runs ${Math.round(factor)}x faster than real time`
        : "Replay runs in real time"
      : "";

    const finish = () => {
      items.forEach((li, i) => {
        li.style.setProperty("--v", share(m.rows[i].v || 0).toFixed(4));
        li.classList.remove("is-pending");
      });
      if (m.timed) {
        watchEl.textContent = `${(max / 1000).toFixed(3)} s`;
      }
    };
    if (!animate || reduceMotion.matches || !max) {
      finish();
      return;
    }
    const duration = m.timed ? max / factor : 600;
    items.forEach((li, i) => {
      li.style.setProperty("--v", "0");
      if (m.rows[i].v) {
        li.classList.add("is-pending");
      }
    });
    const start = performance.now();
    const frame = (now) => {
      const t = Math.min(1, (now - start) / duration);
      const sim = m.timed ? t * max : max * (1 - Math.pow(1 - t, 3));
      items.forEach((li, i) => {
        const v = m.rows[i].v || 0;
        li.style.setProperty("--v", share(Math.min(sim, v)).toFixed(4));
        if (v && sim >= v && li.classList.contains("is-pending")) {
          li.classList.remove("is-pending");
          li.classList.add("is-done");
        }
      });
      if (m.timed) {
        watchEl.textContent = `${(sim / 1000).toFixed(3)} s`;
      }
      raf = t < 1 ? requestAnimationFrame(frame) : 0;
      if (t === 1) {
        finish();
      }
    };
    raf = requestAnimationFrame(frame);
  }

  function radioGroup(group, attr, onPick) {
    const radios = [...group.querySelectorAll('[role="radio"]')];
    const pick = (radio, focus) => {
      for (const other of radios) {
        const on = other === radio;
        other.setAttribute("aria-checked", String(on));
        other.tabIndex = on ? 0 : -1;
      }
      if (focus) {
        radio.focus();
      }
      onPick(radio.getAttribute(attr));
    };
    for (const radio of radios) {
      radio.addEventListener("click", () => pick(radio, false));
    }
    group.addEventListener("keydown", (event) => {
      const index = radios.indexOf(document.activeElement);
      if (index < 0) {
        return;
      }
      const moves = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };
      let next = null;
      if (event.key in moves) {
        next = radios[(index + moves[event.key] + radios.length) % radios.length];
      } else if (event.key === "Home") {
        next = radios[0];
      } else if (event.key === "End") {
        next = radios[radios.length - 1];
      }
      if (next) {
        event.preventDefault();
        pick(next, true);
      }
    });
  }

  radioGroup(document.getElementById("lg-metric"), "data-metric", (value) => {
    state.metric = value;
    render(true);
  });
  caseSelect.value = state.kase;
  caseSelect.addEventListener("change", () => {
    state.kase = caseSelect.value;
    render(true);
  });
  document.getElementById("lg-replay").addEventListener("click", () => {
    render(true);
  });
  render(false);
}

// Lazy-load the WebAssembly workbench module on first intent inside #workbench.
function initWorkbenchTrigger() {
  const sheet = document.querySelector("[data-workbench]");
  if (!sheet) {
    return;
  }
  let booted = false;
  const PREVIEW_CSP =
    '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'; img-src data:; font-src data:;">';
  const syncStaticPreviewTheme = () => {
    if (booted) {
      return;
    }
    const frame = document.getElementById("wb-preview");
    const code = document.getElementById("wb-code");
    if (!frame || !code) {
      return;
    }
    const dark = document.documentElement.dataset.theme === "dark";
    const fg = dark ? "#eee9e0" : "#161513";
    const muted = dark ? "#c4bdb1" : "#3f3b35";
    const thFg = dark ? "#a39c8f" : "#544f46";
    const bg = dark ? "#1c1b19" : "#ffffff";
    const border = dark ? "#2e2b27" : "#e4ddd1";
    const thBorder = dark ? "#45413b" : "#c5bdb0";
    const preBg = dark ? "#131211" : "#f7f4ee";
    const preBorder = dark ? "#2a2824" : "#e8e3d8";
    frame.srcdoc =
      `<!doctype html><meta charset="utf-8">${PREVIEW_CSP}` +
      `<style>body{font:15px/1.65 -apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;margin:1.15rem 1.35rem;color:${fg};background:${bg};font-variant-numeric:tabular-nums}` +
      `h1{font:400 1.45rem/1.2 Georgia,'Iowan Old Style',serif;letter-spacing:-.02em;margin:0 0 .55rem}p{margin:0 0 .85rem;color:${muted}}` +
      `table{border-collapse:collapse;margin:.65rem 0 .9rem;font-size:.9rem;min-width:13rem}` +
      `th,td{border-bottom:1px solid ${border};padding:.35rem .85rem .35rem .25rem;text-align:left}` +
      `thead th{border-bottom:1.5px solid ${thBorder};color:${thFg};font-weight:600}` +
      `pre{background:${preBg};border:1px solid ${preBorder};padding:.7rem .9rem;border-radius:6px;overflow:auto;font:13px/1.55 ui-monospace,'SF Mono',Menlo,monospace;margin:.75rem 0 0}</style>` +
      code.textContent;
  };
  syncStaticPreviewTheme();
  window.addEventListener("weavon:theme", syncStaticPreviewTheme);

  const boot = () => {
    if (booted) {
      return;
    }
    booted = true;
    import("./workbench.js").then((mod) => mod.initWorkbench()).catch(() => {
      // Pre-rendered output remains intact.
    });
  };
  for (const evt of ["pointerenter", "focusin", "touchstart", "click", "dragenter"]) {
    sheet.addEventListener(evt, boot, { once: true, passive: true });
  }
  // Clicking the hero "Try it on this page" button focuses the workbench editor and boots WASM.
  const heroCta = document.querySelector('.hero-cta[href="#workbench"]');
  if (heroCta) {
    heroCta.addEventListener("click", () => {
      boot();
      requestAnimationFrame(() => document.getElementById("wb-input")?.focus({ preventScroll: true }));
    });
  }
}

initInstall();
initHeroRace();
initLedger();
initWorkbenchTrigger();
