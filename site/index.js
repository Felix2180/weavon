// Home page interactions: OS-aware install tabs, dual-terminal speed race,
// and filterable feature comparison table.

import { placeSegPill, selectTab } from "./app.js";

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
  }
}

function initRace() {
  const widget = document.getElementById("race-widget");
  if (!widget || !widget.dataset.race) {
    return;
  }
  let modes;
  try {
    modes = JSON.parse(widget.dataset.race);
  } catch {
    return;
  }
  const seg = document.getElementById("race-modes");
  const replayBtn = document.getElementById("race-replay");
  const pandocCmd = document.getElementById("race-cmd-pandoc");
  const weavonCmd = document.getElementById("race-cmd-weavon");
  const pandocLines = document.getElementById("race-lines-pandoc");
  const weavonLines = document.getElementById("race-lines-weavon");
  const pandocBar = document.getElementById("race-bar-pandoc");
  const weavonBar = document.getElementById("race-bar-weavon");
  const caption = document.getElementById("race-caption");
  const buttons = [...seg.querySelectorAll("[data-race-mode]")];
  let current = buttons[0]?.dataset.raceMode || "md-html";
  let timer = 0;
  let raf = 0;

  const fmtMs = (v) =>
    v.toLocaleString("en-US", { minimumFractionDigits: 1, maximumFractionDigits: 1 }) + " ms";

  const stopTick = () => {
    if (raf) {
      cancelAnimationFrame(raf);
      raf = 0;
    }
  };

  const render = () => {
    const m = modes[current];
    if (!m) {
      return;
    }
    const ratio = Math.max(0.025, Math.min(1, m.weavonMs / m.pandocMs));
    const weavonDur = Math.max(180, Math.round(960 / Math.min(m.speedup, 8)));
    pandocCmd.innerHTML = `<span class="term-prompt">$ </span>${m.pandocCmd}`;
    weavonCmd.innerHTML = `<span class="term-prompt">$ </span>${m.weavonCmd}`;
    pandocLines.innerHTML = [
      `# ${m.size} input, quiet Apple M1`,
      `# Peak RSS ${m.pandocRss.toFixed(1)} MiB`,
      "# Reference output written",
    ]
      .map((line, i) => `<li style="--line-idx:${i}">${line}</li>`)
      .join("");
    weavonLines.innerHTML = [
      `# ${m.size} input, quiet Apple M1`,
      `# Peak RSS ${m.weavonRss.toFixed(1)} MiB`,
      '# Byte-equal output written<span class="race-cursor" aria-hidden="true"></span>',
    ]
      .map((line, i) => `<li style="--line-idx:${i}">${line}</li>`)
      .join("");
    pandocBar.innerHTML =
      `<div class="bar-track"><div class="bar-fill is-pandoc" style="--v:1;--bar-dur:960ms"></div></div>` +
      `<div class="race-bar-meta"><span class="dim">pandoc 3.13</span><span class="dim" data-race-ms="pandoc">${fmtMs(m.pandocMs)}</span></div>`;
    weavonBar.innerHTML =
      `<div class="bar-track"><div class="bar-fill is-weavon" style="--v:${ratio.toFixed(4)};--bar-dur:${weavonDur}ms"></div></div>` +
      `<div class="race-bar-meta"><span class="muted">weavon</span><span class="st-pass" data-race-ms="weavon">${fmtMs(m.weavonMs)} (${m.speedup.toFixed(1)}x faster)</span></div>`;
    caption.textContent = m.caption;
  };

  const startTick = (m) => {
    stopTick();
    const pEl = pandocBar.querySelector('[data-race-ms="pandoc"]');
    const wEl = weavonBar.querySelector('[data-race-ms="weavon"]');
    if (!pEl || !wEl) {
      return;
    }
    const pDur = 960;
    const wDur = Math.max(180, Math.round(960 / Math.min(m.speedup, 8)));
    const t0 = performance.now();
    const step = (now) => {
      if (reduceMotion.matches) {
        pEl.textContent = fmtMs(m.pandocMs);
        wEl.textContent = `${fmtMs(m.weavonMs)} (${m.speedup.toFixed(1)}x faster)`;
        raf = 0;
        return;
      }
      const elapsed = now - t0;
      const pt = Math.min(1, elapsed / pDur);
      const wt = Math.min(1, elapsed / wDur);
      const pe = pt === 1 ? 1 : 1 - Math.pow(1 - pt, 3);
      const we = wt === 1 ? 1 : 1 - Math.pow(1 - wt, 3);
      pEl.textContent = fmtMs(m.pandocMs * pe);
      wEl.textContent = wt >= 1 ? `${fmtMs(m.weavonMs)} (${m.speedup.toFixed(1)}x faster)` : fmtMs(m.weavonMs * we);
      if (pt < 1 || wt < 1) {
        raf = requestAnimationFrame(step);
      } else {
        raf = 0;
      }
    };
    raf = requestAnimationFrame(step);
  };

  const play = () => {
    clearTimeout(timer);
    stopTick();
    render();
    const m = modes[current];
    if (reduceMotion.matches) {
      widget.classList.add("is-playing", "is-bars");
      return;
    }
    widget.classList.remove("is-playing", "is-bars");
    void widget.offsetWidth;
    widget.classList.add("is-playing");
    timer = setTimeout(() => {
      widget.classList.add("is-bars");
      if (m) {
        startTick(m);
      }
    }, 340);
  };
  reduceMotion.addEventListener("change", () => {
    if (reduceMotion.matches) {
      clearTimeout(timer);
      stopTick();
      render();
      widget.classList.add("is-playing", "is-bars");
    }
  });

  for (const btn of buttons) {
    btn.addEventListener("click", () => {
      if (btn.dataset.raceMode === current) {
        return;
      }
      current = btn.dataset.raceMode;
      buttons.forEach((other) => other.setAttribute("aria-pressed", String(other === btn)));
      placeSegPill(seg);
      play();
    });
  }
  replayBtn?.addEventListener("click", play);
  widget.addEventListener("animatein", play);
  if (widget.classList.contains("is-in")) {
    play();
  }
}

function initCompareFilter() {
  const filter = document.getElementById("cmp-filter");
  const panel = document.getElementById("cmp-panel");
  if (!filter || !panel) {
    return;
  }
  const buttons = [...filter.querySelectorAll("[data-cmp-group]")];
  for (const btn of buttons) {
    btn.addEventListener("click", () => {
      const grp = btn.dataset.cmpGroup;
      buttons.forEach((other) => other.setAttribute("aria-pressed", String(other === btn)));
      placeSegPill(filter);
      if (panel.dataset.filter === grp) {
        return;
      }
      panel.dataset.filter = grp;
      if (reduceMotion.matches) {
        return;
      }
      const rows = [...panel.querySelectorAll("tbody tr")];
      rows.forEach((row, i) => {
        row.classList.remove("row-in");
        row.style.setProperty("--row-i", String(Math.min(i, 12)));
      });
      void panel.offsetWidth;
      rows.forEach((row) => row.classList.add("row-in"));
    });
  }
}

initInstall();
initRace();
initCompareFilter();
