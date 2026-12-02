// Homepage and install page interactions: OS-aware install tabs, the press
// desk specimens and the press panda, the benchmark ledger on a real-time
// stopwatch, the threads of the format atlas, and the scroll-linked panda.

import { selectTab } from "./app.js";

const KEY = "weavon-install-tab";
const SVG_NS = "http://www.w3.org/2000/svg";
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");
const narrow = matchMedia("(max-width: 900px)");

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

/** Restarts a CSS animation class, so a second click plays it again. */
function replayClass(el, klass) {
  if (!el || reduceMotion.matches) {
    return;
  }
  el.classList.remove(klass);
  void el.offsetWidth;
  el.classList.add(klass);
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

// The press desk. Each tab replays the specimen of its workflow, and the
// press panda dips its stamp with a burst of registration sparks.
function initDesk() {
  const desk = document.getElementById("desk");
  if (!desk) {
    return;
  }
  const list = desk.querySelector('[role="tablist"]');
  const press = desk.querySelector(".panda--press");
  const stamp = () => replayClass(press, "is-stamping");
  const play = (panel) => replayClass(panel, "is-playing");
  const current = () => desk.querySelector(".desk-panel:not([hidden])");

  list.addEventListener("tabchange", (event) => {
    play(current());
    stamp();
    const tab = event.detail.tab;
    if (narrow.matches) {
      const left = tab.offsetLeft - (list.clientWidth - tab.offsetWidth) / 2;
      list.scrollTo({ left, behavior: reduceMotion.matches ? "auto" : "smooth" });
    }
  });
  for (const button of document.querySelectorAll(".hero [data-copy]")) {
    button.addEventListener("click", stamp);
  }
  if (!reduceMotion.matches) {
    setTimeout(() => {
      stamp();
    }, 380);
  }
}

// The benchmark ledger. Wall time replays on a stopwatch in real time, or at
// a stated speed when the slowest run takes longer than 2.4 seconds.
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
  const MARK_TEXT = { exact: "Exact", differs: "Differs", reference: "Reference", none: "Not run", scope: "" };
  const REAL_TIME_MS = 2400;
  const state = { metric: "time", kase: "md-html" };
  const rowsEl = document.getElementById("lg-rows");
  const claimEl = document.getElementById("lg-claim");
  const speedEl = document.getElementById("lg-speed");
  const footEl = document.getElementById("lg-foot");
  const watchEl = document.getElementById("lg-watch");
  const caseGroup = document.getElementById("lg-case");
  const panda = ledger.querySelector(".panda--speed");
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
    li.className = "lg-row" + (row.win ? " is-win" : "") + (row.v == null ? " is-none" : "");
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
    mark.innerHTML = marks[row.mark];
    const text = document.createElement("span");
    text.textContent = row.note || MARK_TEXT[row.mark];
    mark.append(text);
    li.append(tool, track, val, mark);
    return li;
  }

  function render(animate) {
    cancelAnimationFrame(raf);
    const m = model();
    claimEl.textContent = m.claim;
    footEl.textContent = m.foot;
    const sizeMode = state.metric === "size";
    caseGroup.setAttribute("aria-disabled", String(sizeMode));
    for (const r of caseGroup.querySelectorAll('[role="radio"]')) {
      r.disabled = sizeMode;
      r.setAttribute("aria-disabled", String(sizeMode));
    }
    const max = Math.max(0, ...m.rows.map((r) => Math.max(r.ext || 0, r.v || 0)));
    const items = m.rows.map((r) => rowElement(r, max));
    rowsEl.replaceChildren(...items);
    const share = (v) => (max ? Math.max(v / max, v ? 0.004 : 0) : 0);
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
    const duration = m.timed ? max / factor : 760;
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
      radio.addEventListener("click", () => {
        if (group.getAttribute("aria-disabled") === "true" || radio.disabled) {
          return;
        }
        pick(radio, false);
      });
    }
    group.addEventListener("keydown", (event) => {
      if (group.getAttribute("aria-disabled") === "true") {
        return;
      }
      const index = radios.indexOf(document.activeElement);
      if (index < 0 || radios[index].disabled) {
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
  radioGroup(caseGroup, "data-case", (value) => {
    state.kase = value;
    render(true);
  });
  document.getElementById("lg-replay").addEventListener("click", () => {
    replayClass(panda, "is-zooming");
    render(true);
  });
  render(false);

  if ("IntersectionObserver" in window && !reduceMotion.matches) {
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          io.disconnect();
          render(true);
        }
      },
      { threshold: 0.35 },
    );
    io.observe(rowsEl);
  }

  // The speed panda glides on a gentle diagonal while the ledger passes the viewport.
  if (panda) {
    let frame = 0;
    const update = () => {
      frame = 0;
      if (reduceMotion.matches) {
        panda.style.removeProperty("--sx");
        panda.style.removeProperty("--sy");
        return;
      }
      const box = ledger.getBoundingClientRect();
      const vh = window.innerHeight || 1;
      if (box.bottom < -200 || box.top > vh + 200) {
        return;
      }
      // The track runs from the panda's seat toward the left, so it never leaves the page edge.
      const p = Math.min(1, Math.max(0, (vh - box.top) / (vh + box.height)));
      const reach = narrow.matches ? 48 : 120;
      panda.style.setProperty("--sx", `${(p * -reach).toFixed(1)}px`);
      panda.style.setProperty("--sy", `${((p - 0.5) * reach * 0.5).toFixed(1)}px`);
    };
    const kick = () => {
      if (!frame) {
        frame = requestAnimationFrame(update);
      }
    };
    window.addEventListener("scroll", kick, { passive: true });
    window.addEventListener("resize", kick, { passive: true });
    update();
  }
}

function svgEl(tag, attrs) {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [key, value] of Object.entries(attrs)) {
    el.setAttribute(key, String(value));
  }
  return el;
}

// The format atlas. Silk threads tie each reader to the core and the core to
// each writer and workflow. Packets travel the threads while the atlas is on
// screen, and a hovered or focused format lights its thread.
function initAtlas() {
  const atlas = document.getElementById("atlas");
  if (!atlas) {
    return;
  }
  const svg = atlas.querySelector(".atlas-threads");
  const core = atlas.querySelector(".core-card");
  const nodes = [...atlas.querySelectorAll("[data-node]")];
  const coreBox = document.getElementById("atlas-core");

  const draw = () => {
    svg.replaceChildren();
    for (const li of nodes) {
      li.thread = null;
    }
    if (narrow.matches) {
      return;
    }
    const a = atlas.getBoundingClientRect();
    const c = core.getBoundingClientRect();
    svg.setAttribute("viewBox", `0 0 ${a.width.toFixed(1)} ${a.height.toFixed(1)}`);
    const left = c.left - a.left;
    const top = c.top - a.top;
    const midY = top + c.height / 2;
    const midX = left + c.width / 2;
    const f = (n) => n.toFixed(1);
    nodes.forEach((li, index) => {
      const r = li.getBoundingClientRect();
      const kind = li.dataset.node;
      let d;
      if (kind === "in") {
        const x1 = r.right - a.left + 10;
        const y1 = r.top - a.top + r.height / 2;
        const x2 = left - 2;
        const y2 = midY + (y1 - midY) * 0.24;
        d = `M${f(x1)} ${f(y1)}C${f(x1 + (x2 - x1) * 0.55)} ${f(y1)} ${f(x2 - (x2 - x1) * 0.45)} ${f(y2)} ${f(x2)} ${f(y2)}`;
      } else if (kind === "out") {
        const x2 = r.left - a.left - 10;
        const y2 = r.top - a.top + r.height / 2;
        const x1 = left + c.width + 2;
        const y1 = midY + (y2 - midY) * 0.24;
        d = `M${f(x1)} ${f(y1)}C${f(x1 + (x2 - x1) * 0.45)} ${f(y1)} ${f(x2 - (x2 - x1) * 0.55)} ${f(y2)} ${f(x2)} ${f(y2)}`;
      } else {
        const x2 = r.left - a.left + r.width / 2;
        const y2 = r.top - a.top - 6;
        const x1 = midX + (x2 - midX) * 0.22;
        const y1 = top + c.height + 2;
        d = `M${f(x1)} ${f(y1)}C${f(x1)} ${f(y1 + (y2 - y1) * 0.62)} ${f(x2)} ${f(y2 - (y2 - y1) * 0.5)} ${f(x2)} ${f(y2)}`;
      }
      const thread = svgEl("path", { d, class: `thread is-${kind}`, pathLength: 1, style: `--k:${index}` });
      svg.append(thread);
      li.thread = thread;
      if (!reduceMotion.matches) {
        const packet = svgEl("circle", { r: kind === "in" ? 3.2 : 2.8, class: `packet is-${kind}` });
        const dur = 2.6 + (index % 5) * 0.34;
        packet.append(svgEl("animateMotion", { dur: `${dur.toFixed(2)}s`, begin: `-${((index * 0.61) % dur).toFixed(2)}s`, repeatCount: "indefinite", path: d }));
        svg.append(packet);
      }
    });
    if (!atlas.classList.contains("is-visible")) {
      svg.pauseAnimations?.();
    }
  };

  const light = (li, on) => {
    li.classList.toggle("is-hot", on);
    li.thread?.classList.toggle("is-hot", on);
    coreBox.classList.toggle("is-hot", on);
  };
  for (const li of nodes) {
    li.addEventListener("mouseenter", () => light(li, true));
    li.addEventListener("mouseleave", () => light(li, false));
    li.addEventListener("focusin", () => light(li, true));
    li.addEventListener("focusout", () => light(li, false));
  }

  draw();
  let pending = 0;
  const redraw = () => {
    cancelAnimationFrame(pending);
    pending = requestAnimationFrame(draw);
  };
  if ("ResizeObserver" in window) {
    new ResizeObserver(redraw).observe(atlas);
  } else {
    window.addEventListener("resize", redraw, { passive: true });
  }
  document.fonts?.ready.then(redraw);
  narrow.addEventListener("change", redraw);
  reduceMotion.addEventListener("change", redraw);
  if ("IntersectionObserver" in window) {
    new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            svg.unpauseAnimations?.();
          } else {
            svg.pauseAnimations?.();
          }
        }
      },
      { threshold: 0.05 },
    ).observe(atlas);
  }
}

initInstall();
initDesk();
initLedger();
initAtlas();
