// Shared demand-driven spring physics engine for every Weavon page.
// Zero dependencies, 0% idle CPU, GPU-composited transforms only, and full
// prefers-reduced-motion support. Every element stays visible at full opacity.

const reduceQuery = matchMedia("(prefers-reduced-motion: reduce)");
const finePointer = matchMedia("(hover: hover) and (pointer: fine)");

export const isReduced = () => reduceQuery.matches;
export const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

// Spring presets: fast, tactile, crisp damping.
export const SNAPPY = { k: 440, d: 30 };
export const MAGNET = { k: 360, d: 24 };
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
    for (const s of list) {
      stepSpring(s, h);
    }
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
const loops = [];
let rafId = 0;
let lastNow = 0;

export function onFrame(fn) {
  loops.push(fn);
}

export function wake() {
  if (reduceQuery.matches || rafId) {
    return;
  }
  lastNow = 0;
  rafId = requestAnimationFrame(tick);
}

function tick(now) {
  rafId = 0;
  const dt = lastNow ? Math.min(1 / 30, (now - lastNow) / 1000) : 1 / 60;
  lastNow = now;
  let keep = false;
  for (const fn of loops) {
    if (fn(dt, now)) {
      keep = true;
    }
  }
  if (keep) {
    rafId = requestAnimationFrame(tick);
  }
}

// Snappy scale impulse for copy buttons, tabs, and tactile clicks.
const popMap = new WeakMap();
const activePops = new Set();

export function popElement(el, velocity = 3.8) {
  if (!el || reduceQuery.matches) {
    return;
  }
  let entry = popMap.get(el);
  if (!entry) {
    entry = { el, s: spring(1, 520, 26) };
    popMap.set(el, entry);
  }
  entry.s.v += velocity;
  activePops.add(entry);
  wake();
}

onFrame((dt) => {
  if (!activePops.size) {
    return false;
  }
  for (const entry of [...activePops]) {
    if (stepSprings([entry.s], dt, 0.002)) {
      entry.el.style.transform = `scale(${entry.s.x.toFixed(4)})`;
    } else {
      entry.el.style.transform = "";
      activePops.delete(entry);
    }
  }
  return activePops.size > 0;
});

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

  const measure = () => {
    span = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
  };

  const syncTarget = () => {
    const sy = window.scrollY;
    const now = performance.now();
    const dt = Math.max(8, now - prevT);
    scrollVel = clamp((sy - prevY) / dt, -4, 4);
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
    if (bar) {
      if (reduceQuery.matches) {
        progress.x = ratio;
        progress.v = 0;
        bar.style.setProperty("--scroll-progress", ratio.toFixed(4));
      } else {
        wake();
      }
    }
  };

  onFrame((dt) => {
    if (!bar) {
      return false;
    }
    const active = stepSprings([progress], dt, 0.0004);
    bar.style.setProperty("--scroll-progress", clamp(progress.x, 0, 1).toFixed(4));
    return active;
  });

  window.addEventListener("scroll", syncTarget, { passive: true });
  window.addEventListener("resize", () => {
    measure();
    syncTarget();
  }, { passive: true });
  window.addEventListener("load", () => {
    measure();
    syncTarget();
  }, { once: true });

  measure();
  progress.x = span > 0 ? clamp(window.scrollY / span, 0, 1) : 0;
  progress.t = progress.x;
  if (bar) {
    bar.style.setProperty("--scroll-progress", progress.x.toFixed(4));
  }
  syncTarget();
}

// Magnetic hover-expand floating navigation dock on every page.
function setupFloatingDock() {
  const dock = document.querySelector(".float-dock");
  if (!dock) {
    return;
  }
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

  // Dock container magnetic springs + gliding knob springs.
  const dx = spring(0, MAGNET.k, MAGNET.d);
  const dy = spring(0, MAGNET.k, MAGNET.d);
  const kx = spring(0, SNAPPY.k, SNAPPY.d);
  const kw = spring(0, SNAPPY.k, SNAPPY.d);
  let knobInit = false;

  const itemSprings = items.map((el) => ({
    el,
    x: spring(0, MAGNET.k, MAGNET.d),
    y: spring(0, MAGNET.k, MAGNET.d),
    s: spring(1, SNAPPY.k, SNAPPY.d),
  }));

  let hoveredItem = null;
  let expanded = false;
  let expandFrames = 0;

  const activeItem = () => hoveredItem || dock.querySelector("a.on") || null;

  const syncHotClass = (target) => {
    for (const el of items) {
      el.classList.toggle("is-hot", el === target);
    }
  };

  const syncKnobTarget = (snap = false) => {
    if (!knob) {
      return;
    }
    const target = activeItem();
    syncHotClass(target);
    if (!target || !target.offsetWidth) {
      knob.style.opacity = "0";
      return;
    }
    const left = target.offsetLeft;
    const width = target.offsetWidth;
    kx.t = left;
    kw.t = width;
    if (snap || !knobInit || reduceQuery.matches) {
      knobInit = true;
      kx.x = left;
      kx.v = 0;
      kw.x = width;
      kw.v = 0;
      knob.style.width = `${width.toFixed(1)}px`;
      knob.style.transform = `translate3d(${left.toFixed(1)}px,0,0)`;
      knob.style.opacity = "1";
    } else {
      knob.style.opacity = "1";
      wake();
    }
  };

  const setExpanded = (next) => {
    if (next === expanded) {
      return;
    }
    expanded = next;
    dock.classList.toggle("is-expanded", expanded);
    expandFrames = 28;
    syncKnobTarget(false);
    wake();
  };

  dock.addEventListener("pointerenter", (e) => {
    if (e.pointerType === "touch") {
      return;
    }
    setExpanded(true);
  }, { passive: true });

  dock.addEventListener("pointerleave", () => {
    hoveredItem = null;
    for (const it of itemSprings) {
      it.x.t = 0;
      it.y.t = 0;
      it.s.t = 1;
    }
    if (!dock.matches(":focus-within")) {
      setExpanded(false);
    }
    syncKnobTarget(false);
    wake();
  }, { passive: true });

  dock.addEventListener("focusin", (e) => {
    const hit = e.target.closest("a, button");
    if (hit) {
      hoveredItem = hit;
    }
    setExpanded(true);
  });

  dock.addEventListener("focusout", () => {
    requestAnimationFrame(() => {
      if (!dock.matches(":focus-within")) {
        hoveredItem = null;
        if (!dock.matches(":hover")) {
          setExpanded(false);
        }
        syncKnobTarget(false);
        wake();
      }
    });
  });

  for (const it of itemSprings) {
    it.el.addEventListener("pointerenter", (e) => {
      if (e.pointerType === "touch") {
        return;
      }
      hoveredItem = it.el;
      it.s.t = 1.04;
      syncKnobTarget(false);
      wake();
    }, { passive: true });

    it.el.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch" || !finePointer.matches || reduceQuery.matches) {
        return;
      }
      const r = it.el.getBoundingClientRect();
      const rx = clamp((e.clientX - (r.left + r.width / 2)) / (r.width * 0.5), -1, 1);
      const ry = clamp((e.clientY - (r.top + r.height / 2)) / (r.height * 0.5), -1, 1);
      it.x.t = rx * 6;
      it.y.t = ry * 3.5;
      wake();
    }, { passive: true });

    it.el.addEventListener("pointerleave", () => {
      it.x.t = 0;
      it.y.t = 0;
      it.s.t = 1;
      wake();
    }, { passive: true });
  }

  // Whole-dock magnetic capture field (56 px halo around the pill).
  window.addEventListener("pointermove", (e) => {
    if (e.pointerType === "touch" || !finePointer.matches || reduceQuery.matches) {
      return;
    }
    const r = dock.getBoundingClientRect();
    const pad = 56;
    const inside =
      e.clientX >= r.left - pad &&
      e.clientX <= r.right + pad &&
      e.clientY >= r.top - pad &&
      e.clientY <= r.bottom + pad;
    if (inside) {
      const cx = r.left + r.width * 0.5;
      const cy = r.top + r.height * 0.5;
      const nx = clamp((e.clientX - cx) / (r.width * 0.5 + pad), -1, 1);
      const ny = clamp((e.clientY - cy) / (r.height * 0.5 + pad), -1, 1);
      dx.t = nx * 8;
      dy.t = ny * 5;
      wake();
    } else if (dx.t !== 0 || dy.t !== 0) {
      dx.t = 0;
      dy.t = 0;
      wake();
    }
  }, { passive: true });

  document.addEventListener("pointerleave", () => {
    dx.t = 0;
    dy.t = 0;
    wake();
  }, { passive: true });

  // Keep knob aligned whenever classes change (e.g. homepage scroll spy updates a.on).
  if ("MutationObserver" in window) {
    new MutationObserver(() => {
      expandFrames = Math.max(expandFrames, 20);
      syncKnobTarget(false);
    }).observe(dock, { subtree: true, attributes: true, attributeFilter: ["class"] });
  }
  if ("ResizeObserver" in window) {
    new ResizeObserver(() => syncKnobTarget(false)).observe(dock);
  }

  // Invert dock colors smoothly over inverted slabs on inner pages.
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
      measureSlabs();
      checkInv();
      window.addEventListener("scroll", checkInv, { passive: true });
      window.addEventListener("resize", () => {
        measureSlabs();
        checkInv();
      }, { passive: true });
      window.addEventListener("load", () => {
        measureSlabs();
        checkInv();
      }, { once: true });
    }
  }

  // Show back-to-top button once scrolled down.
  if (topBtn) {
    let shown = null;
    const toggleTop = () => {
      const next = window.scrollY > 360;
      if (next !== shown) {
        shown = next;
        topBtn.classList.toggle("is-visible", next);
        expandFrames = Math.max(expandFrames, 14);
        syncKnobTarget(false);
      }
    };
    toggleTop();
    window.addEventListener("scroll", toggleTop, { passive: true });
  }

  onFrame((dt) => {
    if (expandFrames > 0) {
      expandFrames--;
      syncKnobTarget(false);
    }
    const dockMoved = stepSprings([dx, dy], dt, 0.02);
    if (dockMoved || dx.x !== 0 || dy.x !== 0) {
      dock.style.setProperty("--mx", `${dx.x.toFixed(2)}px`);
      dock.style.setProperty("--my", `${dy.x.toFixed(2)}px`);
    }
    const knobMoved = knob ? stepSprings([kx, kw], dt, 0.05) : false;
    if (knob && (knobMoved || expandFrames > 0)) {
      knob.style.width = `${kw.x.toFixed(1)}px`;
      knob.style.transform = `translate3d(${kx.x.toFixed(1)}px,0,0)`;
    }
    let itemsMoved = false;
    for (const it of itemSprings) {
      const active = stepSprings([it.x, it.y, it.s], dt, 0.015);
      if (active) {
        itemsMoved = true;
        it.el.style.transform = `translate3d(${it.x.x.toFixed(2)}px,${it.y.x.toFixed(2)}px,0) scale(${it.s.x.toFixed(4)})`;
      } else if (it.el.style.transform) {
        it.el.style.transform = "";
      }
    }
    return dockMoved || knobMoved || itemsMoved || expandFrames > 0;
  });

  requestAnimationFrame(() => syncKnobTarget(true));
  document.fonts?.ready.then(() => syncKnobTarget(true));
  window.addEventListener("resize", () => syncKnobTarget(true), { passive: true });
}

// Spring-driven scroll motion for incoming elements (never hides opacity at 0).
function setupScrollSprings() {
  if (reduceQuery.matches || !("IntersectionObserver" in window)) {
    return;
  }
  const selectors = [
    ".article > section",
    ".v03-card",
    ".v03-stat",
    ".features > li",
    ".metrics > li",
    ".install-card",
    ".choose-card",
    ".checks > li",
    ".table-scroll",
    ".code-block",
    ".svg-card",
    ".compare",
    ".related-grid > li",
    ".steps > li",
    ".proof > li",
    ".lg-cell",
    ".ring",
  ];
  const nodes = [...document.querySelectorAll(selectors.join(","))];
  if (!nodes.length) {
    return;
  }

  const active = new Set();
  const seen = new WeakSet();

  onFrame((dt) => {
    if (!active.size) {
      return false;
    }
    const now = performance.now();
    let keep = false;
    for (const item of [...active]) {
      if (now < item.start) {
        keep = true;
        continue;
      }
      const live = stepSprings([item.y, item.sc], dt, 0.02);
      if (live) {
        keep = true;
        item.el.style.transform = `translate3d(0,${item.y.x.toFixed(2)}px,0) scale(${item.sc.x.toFixed(4)})`;
      } else {
        item.el.style.transform = "";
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
      if (!entry.isIntersecting || seen.has(el)) {
        continue;
      }
      seen.add(el);
      io.unobserve(el);
      // Only animate elements entering from below the fold.
      if (entry.boundingClientRect.top < window.innerHeight * 0.42) {
        continue;
      }
      const boost = clamp(Math.abs(scrollVel) * 6, 0, 14);
      const offset = 18 + boost;
      const y = spring(offset, SNAPPY.k, SNAPPY.d);
      y.t = 0;
      const sc = spring(0.985, SNAPPY.k, SNAPPY.d);
      sc.t = 1;
      el.style.transform = `translate3d(0,${offset.toFixed(1)}px,0) scale(0.985)`;
      active.add({ el, y, sc, start: now + Math.min(batch * 28, 160) });
      batch++;
      wake();
    }
  }, { rootMargin: "0px 0px -4% 0px", threshold: 0.04 });

  for (const el of nodes) {
    if (el.getBoundingClientRect().top > window.innerHeight * 0.92) {
      io.observe(el);
    } else {
      seen.add(el);
    }
  }
}

// Spring-animated benchmark bars on scroll into view and on tab switch.
const activeBars = new Set();

export function animateBars(rootEl) {
  if (!rootEl || reduceQuery.matches) {
    return;
  }
  const fills = [...rootEl.querySelectorAll(".bar-fill, .v03-fill, .cbar-fill")];
  const now = performance.now();
  fills.forEach((fill, idx) => {
    const raw = getComputedStyle(fill).getPropertyValue("--w") || getComputedStyle(fill).getPropertyValue("--v") || "1";
    const target = clamp(parseFloat(raw) || 1, 0.01, 1);
    const startVal = Math.min(target, 0.04);
    const s = spring(startVal, BAR.k, BAR.d);
    s.t = target;
    fill.style.transform = `scaleX(${startVal.toFixed(4)})`;
    activeBars.add({ el: fill, s, start: now + Math.min(idx * 22, 220) });
  });
  if (fills.length) {
    wake();
  }
}

onFrame((dt) => {
  if (!activeBars.size) {
    return false;
  }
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
      activeBars.delete(item);
    }
  }
  return keep;
});

function setupBarSprings() {
  if (reduceQuery.matches || !("IntersectionObserver" in window)) {
    return;
  }
  const groups = [...document.querySelectorAll(".bars, .v03-bars, .compare")];
  if (!groups.length) {
    return;
  }
  const io = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (entry.isIntersecting) {
        io.unobserve(entry.target);
        animateBars(entry.target);
      }
    }
  }, { threshold: 0.15 });
  for (const group of groups) {
    io.observe(group);
  }
}

// Magnetic cursor pull for interactive buttons and controls.
function setupMagneticControls() {
  if (!finePointer.matches || reduceQuery.matches) {
    return;
  }
  const targets = [
    ...document.querySelectorAll(
      ".button, .btn, .copy-button, .copy-btn, .copy, .kbd, .icon-btn, .race-replay, .brand",
    ),
  ];
  if (!targets.length) {
    return;
  }
  const active = new Set();

  onFrame((dt) => {
    if (!active.size) {
      return false;
    }
    for (const item of [...active]) {
      const live = stepSprings([item.x, item.y], dt, 0.015);
      if (live) {
        item.el.style.transform = `translate3d(${item.x.x.toFixed(2)}px,${item.y.x.toFixed(2)}px,0)`;
      } else {
        item.el.style.transform = "";
        active.delete(item);
      }
    }
    return active.size > 0;
  });

  for (const el of targets) {
    const item = { el, x: spring(0, MAGNET.k, MAGNET.d), y: spring(0, MAGNET.k, MAGNET.d) };
    el.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch" || reduceQuery.matches) {
        return;
      }
      const r = el.getBoundingClientRect();
      const nx = clamp((e.clientX - (r.left + r.width * 0.5)) / (r.width * 0.5), -1, 1);
      const ny = clamp((e.clientY - (r.top + r.height * 0.5)) / (r.height * 0.5), -1, 1);
      item.x.t = nx * 4.5;
      item.y.t = ny * 3;
      active.add(item);
      wake();
    }, { passive: true });
    el.addEventListener("pointerleave", () => {
      item.x.t = 0;
      item.y.t = 0;
      active.add(item);
      wake();
    }, { passive: true });
  }
}

// Subtle pointer-reactive elevation, micro-tilt, and monochrome sheen on cards.
function setupCardTilt() {
  if (!finePointer.matches || reduceQuery.matches) {
    return;
  }
  const cards = [
    ...document.querySelectorAll(
      ".v03-card, .v03-stat, .features > li, .install-card, .choose-card, .metrics > li",
    ),
  ];
  if (!cards.length) {
    return;
  }
  const active = new Set();

  onFrame((dt) => {
    if (!active.size) {
      return false;
    }
    for (const c of [...active]) {
      const live = stepSprings([c.rx, c.ry, c.lift], dt, 0.015);
      if (live) {
        c.el.style.transform = `perspective(900px) translate3d(0,${c.lift.x.toFixed(2)}px,0) rotateX(${c.rx.x.toFixed(2)}deg) rotateY(${c.ry.x.toFixed(2)}deg)`;
      } else {
        c.el.style.transform = "";
        active.delete(c);
      }
    }
    return active.size > 0;
  });

  for (const el of cards) {
    el.classList.add("tilt-surface");
    const c = {
      el,
      rx: spring(0, SNAPPY.k, SNAPPY.d),
      ry: spring(0, SNAPPY.k, SNAPPY.d),
      lift: spring(0, SNAPPY.k, SNAPPY.d),
    };
    el.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch" || reduceQuery.matches) {
        return;
      }
      const r = el.getBoundingClientRect();
      const px = clamp((e.clientX - r.left) / r.width, 0, 1);
      const py = clamp((e.clientY - r.top) / r.height, 0, 1);
      el.style.setProperty("--sheen-x", `${(px * 100).toFixed(1)}%`);
      el.style.setProperty("--sheen-y", `${(py * 100).toFixed(1)}%`);
      c.ry.t = (px - 0.5) * 4.2;
      c.rx.t = (0.5 - py) * 3.4;
      c.lift.t = -2.5;
      active.add(c);
      wake();
    }, { passive: true });
    el.addEventListener("pointerleave", () => {
      c.rx.t = 0;
      c.ry.t = 0;
      c.lift.t = 0;
      active.add(c);
      wake();
    }, { passive: true });
  }
}

let initialized = false;
export function initPhysics() {
  if (initialized) {
    return;
  }
  initialized = true;
  setupSpringScroll();
  setupFloatingDock();
  setupScrollSprings();
  setupBarSprings();
  setupMagneticControls();
  setupCardTilt();
}
