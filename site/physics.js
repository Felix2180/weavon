// Shared demand-driven spring physics engine for every Weavon page.
// Zero dependencies, 0% idle CPU, GPU-composited transforms only, batched
// reads-before-writes inside rAF, scoped dynamic will-change, tactile press
// springs on touch and pointer devices, and full prefers-reduced-motion support.

const reduceQuery = matchMedia("(prefers-reduced-motion: reduce)");
export const finePointer = matchMedia("(hover: hover) and (pointer: fine)");
const PASSIVE = { passive: true };

export const isReduced = () => reduceQuery.matches;
export const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

export const SNAPPY = { k: 440, d: 30 };
export const PRESS = { k: 620, d: 34 };
export const BAR = { k: 310, d: 26 };
export const SCROLL = { k: 290, d: 28 };

export function spring(value, k = SNAPPY.k, d = SNAPPY.d) {
  return { x: value, v: 0, t: value, k, d };
}

export function springLive(s, eps = 0.01) {
  return Math.abs(s.x - s.t) > eps || Math.abs(s.v) > 0.05;
}

export function stepSpring(s, dt) {
  s.v += (-s.k * (s.x - s.t) - s.d * s.v) * dt;
  s.x += s.v * dt;
}

export function stepSprings(list, dt, eps = 0.01) {
  const h = dt * 0.5;
  for (let pass = 0; pass < 2; pass++) {
    for (const s of list) stepSpring(s, h);
  }
  let active = false;
  for (const s of list) {
    if (springLive(s, eps)) {
      active = true;
    } else {
      s.x = s.t;
      s.v = 0;
    }
  }
  return active;
}

// Single shared demand-driven animation loop across the whole site.
// All registered read passes execute before any write pass to prevent layout thrashing.
const readLoops = [];
const writeLoops = [];
let rafId = 0;
let lastNow = 0;

export function onFrame(writeFn, readFn) {
  if (readFn) readLoops.push(readFn);
  writeLoops.push(writeFn);
}

export function wake() {
  if (reduceQuery.matches || rafId) return;
  lastNow = 0;
  rafId = requestAnimationFrame(tick);
}

function tick(now) {
  rafId = 0;
  const dt = lastNow ? Math.min(1 / 30, (now - lastNow) / 1000) : 1 / 60;
  lastNow = now;
  for (const read of readLoops) read(dt, now);
  let keep = false;
  for (const write of writeLoops) {
    if (write(dt, now)) keep = true;
  }
  if (keep) rafId = requestAnimationFrame(tick);
}

// Snappy scale impulse for copy buttons, tabs, and tactile clicks.
const popMap = new WeakMap();
const activePops = new Set();

export function popElement(el, velocity = 3.8) {
  if (!el || reduceQuery.matches) return;
  let entry = popMap.get(el);
  if (!entry) {
    entry = { el, s: spring(1, 520, 26) };
    popMap.set(el, entry);
  }
  entry.s.v += velocity;
  el.style.willChange = "transform";
  activePops.add(entry);
  wake();
}

onFrame((dt) => {
  if (!activePops.size) return false;
  for (const entry of [...activePops]) {
    if (stepSprings([entry.s], dt, 0.002)) {
      entry.el.style.transform = `scale(${entry.s.x.toFixed(4)})`;
    } else {
      entry.el.style.transform = "";
      entry.el.style.willChange = "";
      activePops.delete(entry);
    }
  }
  return activePops.size > 0;
});

// Tactile spring press feedback (scale 0.97 on press, crisp spring release).
const PRESS_SEL = ".button,.btn,.copy-button,.copy-btn,.copy,.kbd,.icon-btn,.race-replay,.pane-button,.seg button,.tab-list button,.tabs button,.wl button,.race-wl button,.float-dock a,.float-dock button";

function setupTactilePress() {
  const pressMap = new WeakMap();
  const activePress = new Set();
  let current = null;

  onFrame((dt) => {
    if (!activePress.size) return false;
    for (const entry of [...activePress]) {
      if (stepSprings([entry.s], dt, 0.0015)) {
        entry.el.style.transform = `scale(${entry.s.x.toFixed(4)})`;
      } else {
        entry.el.style.transform = "";
        entry.el.style.willChange = "";
        activePress.delete(entry);
      }
    }
    return activePress.size > 0;
  });

  const release = (rebound) => {
    if (!current) return;
    const entry = current;
    current = null;
    entry.el.classList.remove("is-pressed");
    if (reduceQuery.matches) return;
    entry.s.t = 1;
    if (rebound) entry.s.v += 1.4;
    activePress.add(entry);
    wake();
  };

  document.addEventListener("pointerdown", (e) => {
    if (e.button > 0) return;
    const target = e.target.closest?.(PRESS_SEL);
    if (!target || target.disabled || target.getAttribute("aria-disabled") === "true") return;
    let entry = pressMap.get(target);
    if (!entry) {
      entry = { el: target, s: spring(1, PRESS.k, PRESS.d) };
      pressMap.set(target, entry);
    }
    current = entry;
    target.classList.add("is-pressed");
    if (reduceQuery.matches) return;
    entry.s.t = 0.97;
    target.style.willChange = "transform";
    activePress.add(entry);
    wake();
  }, PASSIVE);

  window.addEventListener("pointerup", () => release(true), PASSIVE);
  window.addEventListener("pointercancel", () => release(false), PASSIVE);
  document.addEventListener("pointerleave", () => release(false), PASSIVE);
}

// Spring-damped scroll progress bar and scroll velocity tracker.
let scrollVel = 0;

function setupSpringScroll() {
  const header = document.querySelector(".topbar");
  const bar = document.querySelector(".scroll-progress");
  const progress = spring(0, SCROLL.k, SCROLL.d);
  let span = 0;
  let scrolled = null;
  let prevY = window.scrollY;
  let prevT = performance.now();

  const measure = () => { span = Math.max(0, document.documentElement.scrollHeight - window.innerHeight); };

  const syncTarget = () => {
    const sy = window.scrollY;
    const now = performance.now();
    scrollVel = clamp((sy - prevY) / Math.max(8, now - prevT), -4, 4);
    prevY = sy;
    prevT = now;

    if (header) {
      const next = sy > 8;
      if (next !== scrolled) {
        scrolled = next;
        header.classList.toggle("is-scrolled", next);
      }
    }
    const ratio = span > 0 ? clamp(sy / span, 0, 1) : 0;
    progress.t = ratio;
    if (!bar) return;
    if (reduceQuery.matches) {
      progress.x = ratio;
      progress.v = 0;
      bar.style.setProperty("--scroll-progress", ratio.toFixed(4));
    } else {
      wake();
    }
  };

  onFrame((dt) => {
    if (!bar) return false;
    const active = stepSprings([progress], dt, 0.0004);
    bar.style.setProperty("--scroll-progress", clamp(progress.x, 0, 1).toFixed(4));
    return active;
  });

  const refresh = () => { measure(); syncTarget(); };
  window.addEventListener("scroll", syncTarget, PASSIVE);
  window.addEventListener("resize", refresh, PASSIVE);
  window.addEventListener("load", refresh, { once: true });
  document.addEventListener("contentvisibilityautostatechange", refresh, { capture: true, passive: true });

  measure();
  progress.x = span > 0 ? clamp(window.scrollY / span, 0, 1) : 0;
  progress.t = progress.x;
  if (bar) bar.style.setProperty("--scroll-progress", progress.x.toFixed(4));
  syncTarget();
}

// The floating dock. Each entry is a mono index with a label that springs open:
// the current entry always, every entry while a fine pointer or keyboard focus
// is on the dock. Geometry is measured once (load, fonts, resize), so the frame
// loop only writes label widths, the dock position, and the ink knob.
function setupFloatingDock() {
  const dock = document.querySelector(".float-dock");
  if (!dock) return;
  const knob = dock.querySelector(".dock-knob");
  const topBtn = dock.querySelector("[data-scroll-top]");
  const isHome = dock.classList.contains("sec-dock");
  const items = [...dock.querySelectorAll("a, button")].map((el) => ({
    el, lbl: el.querySelector(".lbl"), base: 0, lw: 0, e: spring(0, SNAPPY.k, SNAPPY.d),
  }));
  const kx = spring(0, BAR.k, BAR.d);
  const kw = spring(0, BAR.k, BAR.d);
  const dx = spring(0, SCROLL.k, SCROLL.d);
  let edges = 0;
  let measured = false;
  let snap = true;
  let hovered = null;
  let pointerIn = false;
  let focusIn = false;
  let anchorItem = null;
  let anchorLeft = 0;
  let vw = window.innerWidth;

  if (topBtn) {
    topBtn.addEventListener("click", () => {
      popElement(topBtn, 4.2);
      window.scrollTo({ top: 0, behavior: reduceQuery.matches ? "auto" : "smooth" });
    });
  }

  const widthOf = (it, e) => it.base + it.lw * e;
  const offsetOf = (target) => {
    let acc = edges / 2;
    for (const it of items) { if (it === target) break; acc += widthOf(it, it.e.x); }
    return acc;
  };
  const totalOf = (key) => edges + items.reduce((sum, it) => sum + widthOf(it, it.e[key]), 0);
  const current = () => dock.querySelector("a.on") ? items.find((it) => it.el.classList.contains("on")) : null;
  const expandAll = () => (pointerIn || focusIn) && measured && totalOf("full") + 24 <= vw;

  const measure = () => {
    for (const it of items) if (it.lbl) it.lbl.style.width = "0px";
    const cs = getComputedStyle(dock);
    edges = parseFloat(cs.paddingLeft) + parseFloat(cs.paddingRight) + parseFloat(cs.borderLeftWidth) + parseFloat(cs.borderRightWidth);
    for (const it of items) {
      const m = getComputedStyle(it.el);
      it.base = it.el.offsetWidth + parseFloat(m.marginLeft) + parseFloat(m.marginRight);
      it.lw = it.lbl ? it.lbl.scrollWidth : 0;
      it.e.full = 1;
    }
    vw = window.innerWidth;
    measured = true;
    dock.classList.add("js-placed");
    snap = true;
    retarget();
  };

  const retarget = () => {
    if (!measured) return;
    const all = expandAll();
    const on = current();
    const lead = hovered || on;
    for (const it of items) {
      it.e.t = all || it === on || (it === hovered && !all) ? 1 : 0;
      it.el.classList.toggle("is-hot", it === lead);
    }
    if (snap || reduceQuery.matches) {
      for (const it of items) { it.e.x = it.e.t; it.e.v = 0; }
    }
    wake();
    if (reduceQuery.matches || snap) frame(0);
  };

  const frame = (dt) => {
    if (!measured) return false;
    let active = dt > 0 && stepSprings(items.map((it) => it.e), dt, 0.002);
    // Dock position: centred at rest. While the pointer is on an entry, that
    // entry keeps its place on screen and its neighbours open around it.
    const total = totalOf("x");
    const centred = Math.max(12, (vw - total) / 2);
    const held = anchorItem !== null;
    dx.t = held ? clamp(anchorLeft - offsetOf(anchorItem), 12, Math.max(12, vw - 12 - total)) : centred;
    if (held) { dx.x = dx.t; dx.v = 0; }
    // Knob: the hovered entry, else the current one.
    const lead = hovered || current();
    let x = 0;
    let w = 0;
    let acc = edges / 2;
    for (const it of items) {
      const iw = widthOf(it, it.e.x);
      if (it === lead) { x = acc; w = iw; }
      acc += iw;
    }
    kx.t = x;
    kw.t = w;
    if (snap || reduceQuery.matches || dt === 0) {
      for (const s of [dx, kx, kw]) { s.x = s.t; s.v = 0; }
      snap = false;
    } else if (stepSprings([dx, kx, kw], dt, 0.05)) {
      active = true;
    }
    for (const it of items) {
      if (!it.lbl) continue;
      it.lbl.style.width = `${(it.lw * it.e.x).toFixed(2)}px`;
      it.lbl.style.opacity = clamp(it.e.x * 1.4 - 0.2, 0, 1).toFixed(3);
    }
    dock.style.transform = `translate3d(${dx.x.toFixed(2)}px,0,0)`;
    if (knob) {
      knob.classList.toggle("is-live", Boolean(lead));
      knob.style.width = `${Math.max(0, kw.x).toFixed(2)}px`;
      knob.style.transform = `translate3d(${kx.x.toFixed(2)}px,0,0)`;
    }
    return active;
  };
  onFrame(frame);

  const fine = (e) => e.pointerType !== "touch" && finePointer.matches;
  dock.addEventListener("pointerenter", (e) => {
    if (!fine(e) || !measured) return;
    pointerIn = true;
    retarget();
  }, PASSIVE);
  dock.addEventListener("pointerleave", (e) => {
    if (!fine(e)) return;
    pointerIn = false;
    hovered = null;
    anchorItem = null;
    retarget();
  }, PASSIVE);
  for (const it of items) {
    it.el.addEventListener("pointerenter", (e) => {
      if (!fine(e)) return;
      hovered = it;
      anchorItem = it;
      anchorLeft = dx.x + offsetOf(it);
      retarget();
    }, PASSIVE);
    it.el.addEventListener("focus", () => { hovered = it; retarget(); });
  }
  dock.addEventListener("focusin", () => { focusIn = true; retarget(); });
  dock.addEventListener("focusout", () => {
    requestAnimationFrame(() => {
      if (dock.contains(document.activeElement)) return;
      focusIn = false;
      if (!pointerIn) hovered = null;
      retarget();
    });
  });

  // home.js moves the current section; follow it.
  if ("MutationObserver" in window) {
    new MutationObserver(() => retarget()).observe(dock, { subtree: true, attributes: true, attributeFilter: ["class"] });
  }

  // Inner pages: the dock rests until the reader scrolls, and turns over inverted bands.
  if (!isHome) {
    const slabs = [...document.querySelectorAll("main .inv")];
    let bands = [];
    let vh = window.innerHeight;
    const cache = () => {
      vh = window.innerHeight;
      const sy = window.scrollY;
      bands = slabs.map((el) => { const r = el.getBoundingClientRect(); return [r.top + sy, r.bottom + sy]; });
    };
    let atTop = null;
    let inv = null;
    const check = () => {
      const sy = window.scrollY;
      const nextTop = sy < Math.min(320, vh * 0.4);
      if (nextTop !== atTop) { atTop = nextTop; dock.classList.toggle("at-top", nextTop); }
      const y = sy + vh - 44;
      const nextInv = bands.some(([t, b]) => t <= y && b >= y);
      if (nextInv !== inv) { inv = nextInv; dock.classList.toggle("inv", nextInv); }
    };
    window.addEventListener("scroll", check, PASSIVE);
    window.addEventListener("resize", () => { cache(); check(); }, PASSIVE);
    window.addEventListener("load", () => { cache(); check(); }, { once: true });
    cache();
    check();
  }

  let resizeTimer = 0;
  window.addEventListener("resize", () => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(measure, 120);
  }, PASSIVE);
  measure();
  document.fonts?.ready.then(measure);
}

// Spring-driven scroll motion for incoming elements (never hides opacity at 0).
function setupScrollSprings() {
  if (reduceQuery.matches || !("IntersectionObserver" in window)) return;
  const sel = ".article>section,.v3-cell,.dl,.v3-log>.fold,.features>li,.metrics>li,.install-card,.choose-card,.checks>li,.table-scroll,.code-block,.svg-card,.compare,.related-grid>li,.steps>li,.proof>li,.lg-cell,.ring";
  const nodes = [...document.querySelectorAll(sel)];
  if (!nodes.length) return;

  const active = new Set();
  const seen = new WeakSet();

  onFrame((dt) => {
    if (!active.size) return false;
    const now = performance.now();
    let keep = false;
    for (const item of [...active]) {
      if (now < item.start) {
        keep = true;
        continue;
      }
      if (stepSprings([item.y, item.sc], dt, 0.02)) {
        keep = true;
        item.el.style.transform = `translate3d(0,${item.y.x.toFixed(2)}px,0) scale(${item.sc.x.toFixed(4)})`;
      } else {
        item.el.style.transform = "";
        item.el.style.willChange = "";
        active.delete(item);
      }
    }
    return keep;
  });

  const io = new IntersectionObserver((entries) => {
    let batch = 0;
    const now = performance.now();
    for (const entry of entries) {
      const el = entry.target;
      if (!entry.isIntersecting || seen.has(el)) continue;
      seen.add(el);
      io.unobserve(el);
      if (entry.boundingClientRect.top < window.innerHeight * 0.42) continue;
      const offset = 18 + clamp(Math.abs(scrollVel) * 6, 0, 14);
      const y = spring(offset, SNAPPY.k, SNAPPY.d);
      y.t = 0;
      const sc = spring(0.985, SNAPPY.k, SNAPPY.d);
      sc.t = 1;
      el.style.willChange = "transform";
      el.style.transform = `translate3d(0,${offset.toFixed(1)}px,0) scale(0.985)`;
      active.add({ el, y, sc, start: now + Math.min(batch * 28, 160) });
      batch++;
      wake();
    }
  }, { rootMargin: "0px 0px -4% 0px", threshold: 0.04 });

  for (const el of nodes) {
    if (el.getBoundingClientRect().top > window.innerHeight * 0.92) io.observe(el);
    else seen.add(el);
  }
}

// Spring-animated benchmark bars on scroll into view and tab switch (batched reads before writes).
const activeBars = new Set();

export function animateBars(rootEl) {
  if (!rootEl || reduceQuery.matches) return;
  const fills = [...rootEl.querySelectorAll(".bar-fill, .dl-new, .cbar-fill")];
  if (!fills.length) return;
  const targets = fills.map((fill) => {
    const raw = fill.style.getPropertyValue("--w") || fill.closest(".cbar")?.style.getPropertyValue("--v") || getComputedStyle(fill).getPropertyValue("--w") || getComputedStyle(fill).getPropertyValue("--v") || "1";
    return clamp(parseFloat(raw) || 1, 0.01, 1);
  });
  const now = performance.now();
  fills.forEach((fill, idx) => {
    const target = targets[idx];
    const startVal = Math.min(target, 0.04);
    const s = spring(startVal, BAR.k, BAR.d);
    s.t = target;
    fill.style.willChange = "transform";
    fill.style.transform = `scaleX(${startVal.toFixed(4)})`;
    activeBars.add({ el: fill, s, start: now + Math.min(idx * 22, 220) });
  });
  wake();
}

onFrame((dt) => {
  if (!activeBars.size) return false;
  const now = performance.now();
  let keep = false;
  for (const item of [...activeBars]) {
    if (now < item.start) {
      keep = true;
      continue;
    }
    if (stepSprings([item.s], dt, 0.0015)) {
      keep = true;
      item.el.style.transform = `scaleX(${clamp(item.s.x, 0, 1).toFixed(4)})`;
    } else {
      item.el.style.transform = "";
      item.el.style.willChange = "";
      activeBars.delete(item);
    }
  }
  return keep;
});

function setupBarSprings() {
  if (reduceQuery.matches || !("IntersectionObserver" in window)) return;
  const groups = [...document.querySelectorAll(".bars, .delta, .compare")];
  if (!groups.length) return;
  const io = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (entry.isIntersecting) {
        io.unobserve(entry.target);
        animateBars(entry.target);
      }
    }
  }, { threshold: 0.15 });
  for (const group of groups) io.observe(group);
}

let initialized = false;
export function initPhysics() {
  if (initialized) return;
  initialized = true;
  setupTactilePress();
  setupSpringScroll();
  setupFloatingDock();
  setupScrollSprings();
  setupBarSprings();
}
