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
export const MAGNET = { k: 360, d: 24 };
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
const PRESS_SEL = ".button,.btn,.copy-button,.copy-btn,.copy,.kbd,.icon-btn,.race-replay,.pane-button,.seg button,.tab-list button,.tabs button,.wl button,.race-wl button,.float-dock a,.float-dock button,.v03-card,.install-card,.related-card";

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
    entry.s.t = target.matches(".v03-card,.install-card,.related-card") ? 0.985 : 0.97;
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

// Magnetic hover-expand floating navigation dock on fine pointers,
// ergonomic static-label pill on coarse/touch pointers.
function setupFloatingDock() {
  const dock = document.querySelector(".float-dock");
  if (!dock) return;
  const knob = dock.querySelector(".dock-knob");
  const items = [...dock.querySelectorAll("a, button")];
  const topBtn = dock.querySelector("[data-scroll-top]");
  const isHome = dock.classList.contains("sec-dock");

  if (topBtn) {
    topBtn.addEventListener("click", () => {
      popElement(topBtn, 4.2);
      window.scrollTo({ top: 0, behavior: reduceQuery.matches ? "auto" : "smooth" });
    });
  }

  const dx = spring(0, MAGNET.k, MAGNET.d);
  const dy = spring(0, MAGNET.k, MAGNET.d);
  const kx = spring(0, SNAPPY.k, SNAPPY.d);
  const kw = spring(0, SNAPPY.k, SNAPPY.d);
  let knobInit = false;
  let knobDirty = true;
  let knobSnap = true;
  let knobVisible = false;
  let dockRect = null;
  let dockRectDirty = true;
  let dockMotionActive = false;

  const itemSprings = items.map((el) => ({
    el,
    x: spring(0, MAGNET.k, MAGNET.d),
    y: spring(0, MAGNET.k, MAGNET.d),
    s: spring(1, SNAPPY.k, SNAPPY.d),
    rect: null,
  }));

  let hoveredItem = null;
  let expanded = false;
  let expandFrames = 0;

  const activeItem = () => hoveredItem || dock.querySelector("a.on") || null;

  const readKnob = () => {
    if (!knob || (!knobDirty && expandFrames <= 0)) return;
    knobDirty = false;
    const target = activeItem();
    for (const el of items) el.classList.toggle("is-hot", el === target);
    if (!target || !target.offsetWidth) {
      knobVisible = false;
      return;
    }
    knobVisible = true;
    kx.t = target.offsetLeft;
    kw.t = target.offsetWidth;
    if (knobSnap || !knobInit || reduceQuery.matches) {
      knobInit = true;
      knobSnap = false;
      kx.x = kx.t;
      kx.v = 0;
      kw.x = kw.t;
      kw.v = 0;
    }
  };

  const requestKnobSync = (snap = false) => {
    knobDirty = true;
    if (snap) knobSnap = true;
    dockRectDirty = true;
    if (reduceQuery.matches) {
      readKnob();
      if (!knob) return;
      if (!knobVisible) {
        knob.style.opacity = "0";
      } else {
        knob.style.width = `${kw.x.toFixed(1)}px`;
        knob.style.transform = `translate3d(${kx.x.toFixed(1)}px,0,0)`;
        knob.style.opacity = "1";
      }
      return;
    }
    wake();
  };

  const setExpanded = (next) => {
    if (next === expanded) return;
    expanded = next;
    dock.classList.toggle("is-expanded", expanded);
    expandFrames = 26;
    dockRectDirty = true;
    requestKnobSync(false);
  };

  dock.addEventListener("pointerenter", (e) => {
    if (e.pointerType === "touch" || !finePointer.matches) return;
    dockRectDirty = true;
    setExpanded(true);
  }, PASSIVE);

  dock.addEventListener("pointerleave", (e) => {
    if (e.pointerType === "touch" || !finePointer.matches) return;
    hoveredItem = null;
    for (const it of itemSprings) {
      it.x.t = 0; it.y.t = 0; it.s.t = 1; it.rect = null;
    }
    if (!dock.matches(":focus-within")) setExpanded(false);
    requestKnobSync(false);
  }, PASSIVE);

  dock.addEventListener("focusin", (e) => {
    if (!finePointer.matches) return;
    const hit = e.target.closest("a, button");
    if (hit) hoveredItem = hit;
    setExpanded(true);
  });

  dock.addEventListener("focusout", () => {
    if (!finePointer.matches) return;
    requestAnimationFrame(() => {
      if (!dock.matches(":focus-within")) {
        hoveredItem = null;
        if (!dock.matches(":hover")) setExpanded(false);
        requestKnobSync(false);
      }
    });
  });

  for (const it of itemSprings) {
    it.el.addEventListener("pointerenter", (e) => {
      if (e.pointerType === "touch" || !finePointer.matches) return;
      hoveredItem = it.el;
      it.s.t = 1.04;
      it.rect = it.el.getBoundingClientRect();
      requestKnobSync(false);
    }, PASSIVE);

    it.el.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch" || !finePointer.matches || reduceQuery.matches) return;
      const r = it.rect || (it.rect = it.el.getBoundingClientRect());
      if (!r.width || !r.height) return;
      it.x.t = clamp((e.clientX - (r.left + r.width * 0.5)) / (r.width * 0.5), -1, 1) * 6;
      it.y.t = clamp((e.clientY - (r.top + r.height * 0.5)) / (r.height * 0.5), -1, 1) * 3.5;
      wake();
    }, PASSIVE);

    it.el.addEventListener("pointerleave", (e) => {
      if (e.pointerType === "touch" || !finePointer.matches) return;
      it.x.t = 0; it.y.t = 0; it.s.t = 1; it.rect = null;
      wake();
    }, PASSIVE);
  }

  window.addEventListener("pointermove", (e) => {
    if (e.pointerType === "touch" || !finePointer.matches || reduceQuery.matches) return;
    if (dockRectDirty || !dockRect) {
      dockRect = dock.getBoundingClientRect();
      dockRectDirty = false;
    }
    const r = dockRect;
    const pad = 56;
    if (e.clientX >= r.left - pad && e.clientX <= r.right + pad && e.clientY >= r.top - pad && e.clientY <= r.bottom + pad) {
      dx.t = clamp((e.clientX - (r.left + r.width * 0.5)) / (r.width * 0.5 + pad), -1, 1) * 8;
      dy.t = clamp((e.clientY - (r.top + r.height * 0.5)) / (r.height * 0.5 + pad), -1, 1) * 5;
      wake();
    } else if (dx.t !== 0 || dy.t !== 0) {
      dx.t = 0; dy.t = 0;
      wake();
    }
  }, PASSIVE);

  document.addEventListener("pointerleave", () => {
    if (dx.t !== 0 || dy.t !== 0) {
      dx.t = 0; dy.t = 0;
      wake();
    }
  }, PASSIVE);

  if ("MutationObserver" in window) {
    new MutationObserver(() => {
      if (finePointer.matches) expandFrames = Math.max(expandFrames, 18);
      requestKnobSync(false);
    }).observe(dock, { subtree: true, attributes: true, attributeFilter: ["class"] });
  }
  if ("ResizeObserver" in window) {
    new ResizeObserver(() => {
      dockRectDirty = true;
      for (const it of itemSprings) it.rect = null;
      requestKnobSync(false);
    }).observe(dock);
  }

  if (!isHome) {
    const slabs = [...document.querySelectorAll(".inv.slab")];
    if (slabs.length) {
      let cached = [];
      const measureSlabs = () => {
        const sy = window.scrollY;
        cached = slabs.map((el) => {
          const r = el.getBoundingClientRect();
          return [r.top + sy, r.bottom + sy];
        });
      };
      let invState = null;
      const checkInv = () => {
        const probe = window.scrollY + window.innerHeight - 40;
        const next = cached.some(([top, bot]) => top <= probe && bot >= probe);
        if (next !== invState) {
          invState = next;
          dock.classList.toggle("inv", next);
        }
      };
      const syncSlabs = () => { measureSlabs(); checkInv(); };
      syncSlabs();
      window.addEventListener("scroll", checkInv, PASSIVE);
      window.addEventListener("resize", syncSlabs, PASSIVE);
      window.addEventListener("load", syncSlabs, { once: true });
      document.addEventListener("contentvisibilityautostatechange", syncSlabs, { capture: true, passive: true });
    }
  }

  if (topBtn) {
    let shown = null;
    const toggleTop = () => {
      const next = window.scrollY > 360;
      if (next !== shown) {
        shown = next;
        topBtn.classList.toggle("is-visible", next);
        if (finePointer.matches) expandFrames = Math.max(expandFrames, 14);
        requestKnobSync(false);
      }
    };
    toggleTop();
    window.addEventListener("scroll", toggleTop, PASSIVE);
  }

  onFrame((dt) => {
    if (expandFrames > 0) {
      expandFrames--;
      dockRectDirty = true;
    }
    const dockMoved = stepSprings([dx, dy], dt, 0.02);
    if (dockMoved || dockMotionActive) {
      dock.style.setProperty("--mx", `${dx.x.toFixed(2)}px`);
      dock.style.setProperty("--my", `${dy.x.toFixed(2)}px`);
      dock.style.willChange = dockMoved ? "transform" : "";
      dockMotionActive = dockMoved;
    }
    const knobMoved = knob ? stepSprings([kx, kw], dt, 0.05) : false;
    if (knob) {
      if (!knobVisible) {
        if (knob.style.opacity !== "0") knob.style.opacity = "0";
      } else if (knobMoved || expandFrames > 0 || knob.style.opacity !== "1") {
        knob.style.width = `${kw.x.toFixed(1)}px`;
        knob.style.transform = `translate3d(${kx.x.toFixed(1)}px,0,0)`;
        knob.style.opacity = "1";
        knob.style.willChange = knobMoved || expandFrames > 0 ? "transform, width" : "";
      } else if (knob.style.willChange) {
        knob.style.willChange = "";
      }
    }
    let itemsMoved = false;
    for (const it of itemSprings) {
      const active = stepSprings([it.x, it.y, it.s], dt, 0.015);
      if (active) {
        itemsMoved = true;
        it.el.style.willChange = "transform";
        it.el.style.transform = `translate3d(${it.x.x.toFixed(2)}px,${it.y.x.toFixed(2)}px,0) scale(${it.s.x.toFixed(4)})`;
      } else if (it.el.style.transform && !it.el.classList.contains("is-pressed")) {
        it.el.style.transform = "";
        it.el.style.willChange = "";
      }
    }
    return dockMoved || knobMoved || itemsMoved || expandFrames > 0;
  }, readKnob);

  requestAnimationFrame(() => requestKnobSync(true));
  document.fonts?.ready.then(() => requestKnobSync(true));
  window.addEventListener("resize", () => requestKnobSync(true), PASSIVE);
}

// Spring-driven scroll motion for incoming elements (never hides opacity at 0).
function setupScrollSprings() {
  if (reduceQuery.matches || !("IntersectionObserver" in window)) return;
  const sel = ".article>section,.v03-card,.v03-stat,.features>li,.metrics>li,.install-card,.choose-card,.checks>li,.table-scroll,.code-block,.svg-card,.compare,.related-grid>li,.steps>li,.proof>li,.lg-cell,.ring";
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
  const fills = [...rootEl.querySelectorAll(".bar-fill, .v03-fill, .cbar-fill")];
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
  const groups = [...document.querySelectorAll(".bars, .v03-bars, .compare")];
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

// Magnetic cursor pull for interactive buttons and controls (fine hover pointers only).
function setupMagneticControls() {
  if (!finePointer.matches || reduceQuery.matches) return;
  const targets = [...document.querySelectorAll(".button,.btn,.copy-button,.copy-btn,.copy,.kbd,.icon-btn,.race-replay,.brand")];
  if (!targets.length) return;
  const active = new Set();

  onFrame((dt) => {
    if (!active.size) return false;
    for (const item of [...active]) {
      if (stepSprings([item.x, item.y], dt, 0.015)) {
        item.el.style.transform = `translate3d(${item.x.x.toFixed(2)}px,${item.y.x.toFixed(2)}px,0)`;
      } else {
        if (!item.el.classList.contains("is-pressed")) {
          item.el.style.transform = "";
          item.el.style.willChange = "";
        }
        active.delete(item);
      }
    }
    return active.size > 0;
  });

  for (const el of targets) {
    const item = { el, x: spring(0, MAGNET.k, MAGNET.d), y: spring(0, MAGNET.k, MAGNET.d), rect: null };
    el.addEventListener("pointerenter", (e) => {
      if (e.pointerType !== "touch" && finePointer.matches) item.rect = el.getBoundingClientRect();
    }, PASSIVE);
    el.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch" || !finePointer.matches || reduceQuery.matches) return;
      const r = item.rect || (item.rect = el.getBoundingClientRect());
      if (!r.width || !r.height) return;
      item.x.t = clamp((e.clientX - (r.left + r.width * 0.5)) / (r.width * 0.5), -1, 1) * 4.5;
      item.y.t = clamp((e.clientY - (r.top + r.height * 0.5)) / (r.height * 0.5), -1, 1) * 3;
      el.style.willChange = "transform";
      active.add(item);
      wake();
    }, PASSIVE);
    el.addEventListener("pointerleave", () => {
      item.rect = null; item.x.t = 0; item.y.t = 0;
      active.add(item);
      wake();
    }, PASSIVE);
  }
}

// Subtle pointer-reactive elevation, micro-tilt, and monochrome sheen on cards (fine hover pointers only).
function setupCardTilt() {
  if (!finePointer.matches || reduceQuery.matches) return;
  const cards = [...document.querySelectorAll(".v03-card,.v03-stat,.features>li,.install-card,.choose-card,.metrics>li")];
  if (!cards.length) return;
  const active = new Set();

  onFrame((dt) => {
    if (!active.size) return false;
    for (const c of [...active]) {
      if (stepSprings([c.rx, c.ry, c.lift], dt, 0.015)) {
        c.el.style.transform = `perspective(900px) translate3d(0,${c.lift.x.toFixed(2)}px,0) rotateX(${c.rx.x.toFixed(2)}deg) rotateY(${c.ry.x.toFixed(2)}deg)`;
      } else {
        if (!c.el.classList.contains("is-pressed")) {
          c.el.style.transform = "";
          c.el.style.willChange = "";
        }
        active.delete(c);
      }
    }
    return active.size > 0;
  });

  for (const el of cards) {
    el.classList.add("tilt-surface");
    const c = { el, rx: spring(0, SNAPPY.k, SNAPPY.d), ry: spring(0, SNAPPY.k, SNAPPY.d), lift: spring(0, SNAPPY.k, SNAPPY.d), rect: null };
    el.addEventListener("pointerenter", (e) => {
      if (e.pointerType !== "touch" && finePointer.matches) c.rect = el.getBoundingClientRect();
    }, PASSIVE);
    el.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch" || !finePointer.matches || reduceQuery.matches) return;
      const r = c.rect || (c.rect = el.getBoundingClientRect());
      if (!r.width || !r.height) return;
      const px = clamp((e.clientX - r.left) / r.width, 0, 1);
      const py = clamp((e.clientY - r.top) / r.height, 0, 1);
      el.style.setProperty("--sheen-x", `${(px * 100).toFixed(1)}%`);
      el.style.setProperty("--sheen-y", `${(py * 100).toFixed(1)}%`);
      c.ry.t = (px - 0.5) * 4.2;
      c.rx.t = (0.5 - py) * 3.4;
      c.lift.t = -2.5;
      el.style.willChange = "transform";
      active.add(c);
      wake();
    }, PASSIVE);
    el.addEventListener("pointerleave", () => {
      c.rect = null; c.rx.t = 0; c.ry.t = 0; c.lift.t = 0;
      active.add(c);
      wake();
    }, PASSIVE);
  }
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
  setupMagneticControls();
  setupCardTilt();
}
