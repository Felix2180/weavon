// Home page interactions: OS-aware install tabs, the speed race on one
// real-time clock, the wires of the architecture diagram, and the filterable
// feature comparison table.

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
  const field = document.getElementById("race-field");
  const fieldRows = document.getElementById("race-rows");
  const clock = document.getElementById("race-clock");
  let fieldRaf = 0;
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
    renderField(m);
  };

  const longestOf = (m) => Math.max(...m.field.filter((row) => row.ms !== null).map((row) => row.ms));

  const renderField = (m) => {
    if (!fieldRows) {
      return;
    }
    const longest = longestOf(m);
    fieldRows.innerHTML = m.field
      .map((row) => {
        const share = row.ms === null ? 0 : Math.max(row.ms / longest, 0.004);
        return (
          `<li class="race-row race-row-${row.key}" data-ms="${row.ms ?? ""}" style="--v:${share.toFixed(4)}">` +
          `<span class="race-row-name">${row.name}</span>` +
          '<span class="race-row-track"><span class="race-row-fill"></span></span>' +
          `<span class="race-row-ms">${row.ms === null ? "None" : fmtMs(row.ms)}</span>` +
          `<span class="race-row-mark is-${row.mark}">${row.markHtml}</span></li>`
        );
      })
      .join("");
    clock.textContent = fmtMs(longest);
  };

  const stopField = () => {
    if (fieldRaf) {
      cancelAnimationFrame(fieldRaf);
      fieldRaf = 0;
    }
    field?.classList.remove("is-running");
  };

  // Replays the four runs in real time: a run of 53.6 ms ends after 53.6 ms.
  const runField = (m) => {
    if (!fieldRows) {
      return;
    }
    stopField();
    const longest = longestOf(m);
    const rows = [...fieldRows.children].map((li) => ({
      li,
      ms: li.dataset.ms === "" ? null : Number(li.dataset.ms),
      fill: li.querySelector(".race-row-fill"),
      text: li.querySelector(".race-row-ms"),
    }));
    if (reduceMotion.matches) {
      return;
    }
    field.classList.add("is-running");
    for (const row of rows) {
      row.li.classList.toggle("is-done", row.ms === null);
      if (row.ms !== null) {
        row.fill.style.transform = "scaleX(0)";
        row.text.textContent = fmtMs(0);
      }
    }
    const t0 = performance.now();
    const step = (now) => {
      if (reduceMotion.matches) {
        finishField();
        return;
      }
      const t = now - t0;
      clock.textContent = fmtMs(Math.min(t, longest));
      for (const row of rows) {
        if (row.ms === null || row.li.classList.contains("is-done")) {
          continue;
        }
        const e = Math.min(t, row.ms);
        row.fill.style.transform = `scaleX(${(e / longest).toFixed(4)})`;
        row.text.textContent = fmtMs(e);
        if (t >= row.ms) {
          row.fill.style.transform = "";
          row.text.textContent = fmtMs(row.ms);
          row.li.classList.add("is-done");
        }
      }
      if (t < longest) {
        fieldRaf = requestAnimationFrame(step);
      } else {
        fieldRaf = 0;
        field.classList.remove("is-running");
      }
    };
    fieldRaf = requestAnimationFrame(step);
  };

  const finishField = () => {
    stopField();
    renderField(modes[current]);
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
    stopField();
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
        runField(m);
      }
    }, 340);
  };
  reduceMotion.addEventListener("change", () => {
    if (reduceMotion.matches) {
      clearTimeout(timer);
      stopTick();
      stopField();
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

const SVG_NS = "http://www.w3.org/2000/svg";
const PIPE_CYCLE = 5.6;

/** Draws the wires of the architecture diagram between its HTML nodes. */
function initPipeline() {
  const fig = document.getElementById("pipeline-widget");
  const svg = fig?.querySelector(".pipe-wires");
  const core = fig?.querySelector("[data-pipe-core]");
  if (!fig || !svg || !core) {
    return;
  }
  const inCol = fig.querySelector(".pipe-in");
  const outCol = fig.querySelector(".pipe-out");
  const ins = [...fig.querySelectorAll("[data-pipe-in]")];
  const outs = [...fig.querySelectorAll("[data-pipe-out]")];
  fig.style.setProperty("--cycle", `${PIPE_CYCLE}s`);
  const wires = new Map();

  // Offsets ignore CSS transforms, so the reveal animation cannot skew the wires.
  const box = (el) => {
    let x = 0;
    let y = 0;
    for (let node = el; node && node !== fig; node = node.offsetParent) {
      x += node.offsetLeft;
      y += node.offsetTop;
    }
    return { x, y, w: el.offsetWidth, h: el.offsetHeight };
  };
  const curve = (x1, y1, x2, y2) => {
    const dx = (x2 - x1) * 0.55;
    return `M${x1.toFixed(1)} ${y1.toFixed(1)}C${(x1 + dx).toFixed(1)} ${y1.toFixed(1)} ${(x2 - dx).toFixed(1)} ${y2.toFixed(1)} ${x2.toFixed(1)} ${y2.toFixed(1)}`;
  };
  const spread = (count, index, from, to) => from + ((to - from) * index) / Math.max(1, count - 1);

  const draw = () => {
    svg.setAttribute("viewBox", `0 0 ${fig.offsetWidth} ${fig.offsetHeight}`);
    svg.replaceChildren();
    wires.clear();
    const c = box(core);
    const a = box(inCol);
    const stacked = c.y >= a.y + a.h;
    const specs = [];
    if (stacked) {
      const b = box(outCol);
      const cx = c.x + c.w / 2;
      for (const k of [-1, 0, 1]) {
        const x = cx + k * 28;
        specs.push({ d: `M${x} ${a.y + a.h + 8}L${x} ${c.y - 8}`, delay: ((k + 1) * PIPE_CYCLE) / 3 });
        specs.push({ d: `M${x} ${c.y + c.h + 8}L${x} ${b.y - 8}`, delay: ((k + 1) * PIPE_CYCLE) / 3 + PIPE_CYCLE / 6 });
      }
    } else {
      ins.forEach((li, i) => {
        const b = box(li.firstElementChild);
        const delay = (i * PIPE_CYCLE) / ins.length;
        li.firstElementChild.style.setProperty("--d", `${delay.toFixed(2)}s`);
        specs.push({ key: li, d: curve(b.x + b.w, b.y + b.h / 2, c.x, c.y + spread(ins.length, i, 0.22, 0.78) * c.h), delay });
      });
      outs.forEach((li, j) => {
        const b = box(li.firstElementChild);
        const delay = (j * PIPE_CYCLE) / outs.length;
        li.firstElementChild.style.setProperty("--d", `${delay.toFixed(2)}s`);
        specs.push({ key: li, d: curve(c.x + c.w, c.y + spread(outs.length, j, 0.16, 0.84) * c.h, b.x, b.y + b.h / 2), delay });
      });
    }
    for (const spec of specs) {
      const base = document.createElementNS(SVG_NS, "path");
      base.setAttribute("class", "pipe-wire");
      base.setAttribute("d", spec.d);
      const packet = document.createElementNS(SVG_NS, "path");
      packet.setAttribute("class", "pipe-packet");
      packet.setAttribute("d", spec.d);
      packet.setAttribute("pathLength", "100");
      packet.style.setProperty("--d", `${spec.delay.toFixed(2)}s`);
      svg.append(base, packet);
      if (spec.key) {
        wires.set(spec.key, base);
      }
    }
  };

  const hot = (li, on) => {
    li.firstElementChild.classList.toggle("is-hot", on);
    wires.get(li)?.classList.toggle("is-hot", on);
  };
  for (const li of [...ins, ...outs]) {
    li.addEventListener("pointerenter", () => hot(li, true));
    li.addEventListener("pointerleave", () => hot(li, false));
    li.addEventListener("focusin", () => hot(li, true));
    li.addEventListener("focusout", () => hot(li, false));
  }

  let frame = 0;
  const schedule = () => {
    if (!frame) {
      frame = requestAnimationFrame(() => {
        frame = 0;
        draw();
      });
    }
  };
  if ("ResizeObserver" in window) {
    new ResizeObserver(schedule).observe(fig);
  }
  window.addEventListener("resize", schedule, { passive: true });
  draw();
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
initPipeline();
initCompareFilter();
