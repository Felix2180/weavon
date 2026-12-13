import { selectTab } from "./app.js";
import { clamp, finePointer, isReduced, onFrame, onSettle, spring, springLive, stepSprings, wake } from "./physics.js";

const $ = (selector, scope = document) => scope.querySelector(selector);
const $$ = (selector, scope = document) => [...scope.querySelectorAll(selector)];
const deckBox = $("#deckBox");
const deck = $("#deck");
const floorEl = $("#floor");
const fmtSeg = $('[data-seg="fmt"]');
const tickEl = $("#ticker");
const geometry = JSON.parse(deck.dataset.geo);
const centerX = geometry.cx, centerY = geometry.cy, sheetWidth = 210, sheetHeight = 280, coupling = 0.22;
const LIGHT = [-0.25, -0.3, 0.92];
const state = {
  order: geometry.ang.map((_, i) => i), spread: spring(1, 140, 17), camX: spring(geometry.cam[0], 120, 16), camY: spring(geometry.cam[1], 120, 16),
  inside: false, px: centerX, py: centerY, ds: 1, drag: null, onscreen: true, vis: true, collapse: 0, boostUntil: 0, rect: { left: 0, top: 0 },
};

function pose(k, spread, col) {
  const deg = geometry.ang[k] * spread * (1 - col);
  const th = (deg * Math.PI) / 180;
  return { x: Math.sin(th) * geometry.rad + col * k * 8, y: (1 - Math.cos(th)) * geometry.rad - col * k * 10, z: -k * geometry.gap * spread * (1 - col * 0.85), a: deg };
}
const sheets = $$(".sheet", deck).map((el, i) => {
  const rest = pose(i, 1, 0);
  const s = {
    el, i, f: el.dataset.f, slot: i, pend: null, pendAt: 0, ear: $(".ear", el), lit: $$(".lit", el), cast: $(".cast", el), paint: ["", "", "", ""],
    x: spring(rest.x, 220, 22), y: spring(rest.y, 220, 22), z: spring(rest.z, 200, 22), a: spring(rest.a, 220, 22), rx: spring(0, 170, 17), ry: spring(0, 170, 17),
    sc: spring(1, 260, 20), fl: spring(0, 140, 14), lift: spring(0, 240, 20), fold: spring(0, 300, 9),
  };
  s.all = [s.x, s.y, s.z, s.a, s.rx, s.ry, s.sc, s.fl, s.lift, s.fold];
  return s;
});

const ruler = $("#deckRuler");
const rulerGeometry = JSON.parse(ruler.dataset.ruler);
const needle = $(".needle", ruler);
const zoneX = (i) => rulerGeometry.x0 + rulerGeometry.zone * (i + 0.5);
const zoneAt = (x) => clamp(Math.floor((x - rulerGeometry.x0) / rulerGeometry.zone), 0, sheets.length - 1);
const slider = {
  x: spring(zoneX(0), 300, 24), heat: spring(0, 200, 20), hx: zoneX(0), drag: null, hover: false, last: "",
  ticks: $$("i", ruler).map((el, i) => ({ el, x: rulerGeometry.x0 + i * rulerGeometry.step, h: spring(1, 380, 13), last: "" })),
};
const RULER_SPRINGS = [slider.x, slider.heat, ...slider.ticks.map((t) => t.h)];
const DECK_SPRINGS = [state.spread, state.camX, state.camY, ...sheets.flatMap((s) => s.all), ...RULER_SPRINGS];
let lastFs = "";

function camTargets() {
  const col = 1 - state.collapse * 0.6;
  const g = state.drag;
  const hx = state.inside ? clamp((state.px - centerX) / centerX, -1, 1) : 0;
  const hy = state.inside ? clamp((state.py - centerY) / centerY, -1, 1) : 0;
  state.camY.t = (geometry.cam[1] + hx * 9 + (g ? clamp(g.vx * 0.004, -7, 7) : 0)) * col;
  state.camX.t = (geometry.cam[0] - hy * 6 - (g ? clamp(g.vy * 0.003, -5, 5) : 0)) * col;
}
function deckTargets(now) {
  let pending = false;
  let push = { x: 0, y: 0, a: 0 };
  for (const si of state.order) {
    const s = sheets[si];
    if (s.pend != null) {
      if (now >= s.pendAt) {
        s.slot = s.pend;
        s.pend = null;
      } else {
        pending = true;
      }
    }
    const r = pose(s.slot, state.spread.x, state.collapse);
    if (!(state.drag && state.drag.s === s)) {
      s.x.t = r.x + clamp(push.x * coupling, -28, 28);
      s.y.t = r.y + clamp(push.y * coupling, -28, 28);
      s.a.t = r.a + clamp(push.a * coupling, -6, 6);
      s.z.t = r.z;
      let w = 0;
      if (state.inside && !state.drag) {
        const dx = state.px - (centerX + s.x.x);
        w = Math.exp((-dx * dx) / 9800);
        s.ry.t = clamp(dx / sheetWidth, -1, 1) * 12;
        s.rx.t = clamp((centerY - state.py) / sheetHeight, -1, 1) * 8;
      } else {
        s.ry.t = 0;
        s.rx.t = 0;
      }
      s.lift.t = (s.slot === 0 ? -6 : -22) * w;
      s.fold.t = (s.slot === 0 ? 42 : 18) * w;
    }
    if (!isReduced()) push = { x: s.x.x - r.x, y: s.y.x - r.y, a: s.a.x - r.a };
  }
  return pending;
}

function facing(s) {
  const yaw = ((s.ry.x + s.fl.x) * Math.PI) / 180, tilt = (s.rx.x * Math.PI) / 180, roll = (s.a.x * Math.PI) / 180;
  const cy = (state.camY.x * Math.PI) / 180, cx = (state.camX.x * Math.PI) / 180;
  let x = Math.sin(yaw), y = 0, z = Math.cos(yaw);
  [y, z] = [y * Math.cos(tilt) - z * Math.sin(tilt), y * Math.sin(tilt) + z * Math.cos(tilt)];
  [x, y] = [x * Math.cos(roll) - y * Math.sin(roll), x * Math.sin(roll) + y * Math.cos(roll)];
  [x, z] = [x * Math.cos(cy) + z * Math.sin(cy), -x * Math.sin(cy) + z * Math.cos(cy)];
  [y, z] = [y * Math.cos(cx) - z * Math.sin(cx), y * Math.sin(cx) + z * Math.cos(cx)];
  return x * LIGHT[0] + y * LIGHT[1] + z * LIGHT[2];
}
const REST_LIGHT = facing({ ry: { x: 0 }, fl: { x: 0 }, rx: { x: 0 }, a: { x: 0 } });
function paint(s, slot, value) {
  if (s.paint[slot] !== value) {
    s.paint[slot] = value;
    return true;
  }
  return false;
}
function renderDeck() {
  const cam = `rotateX(${state.camX.x.toFixed(2)}deg) rotateY(${state.camY.x.toFixed(2)}deg) `;
  const open = state.spread.x * (1 - state.collapse);
  for (const s of sheets) {
    s.el.style.transform = `${cam}translate3d(${s.x.x.toFixed(2)}px,${(s.y.x + s.lift.x).toFixed(2)}px,${(s.z.x - s.lift.x * 1.6).toFixed(2)}px) rotate(${s.a.x.toFixed(3)}deg) rotateX(${s.rx.x.toFixed(2)}deg) rotateY(${(s.ry.x + s.fl.x).toFixed(2)}deg) scale(${s.sc.x.toFixed(4)})`;
    const ear = `translateZ(.6px) rotate(45deg) rotateX(${(180 + s.fold.x).toFixed(2)}deg)`;
    if (paint(s, 0, ear)) {
      s.ear.style.transform = ear;
    }
    const lightness = facing(s);
    const depth = s.slot * 0.016;
    const front = clamp((REST_LIGHT - lightness) * 0.4 + depth, 0, 0.34).toFixed(3);
    const back = clamp((REST_LIGHT + lightness) * 0.4 + depth, 0, 0.34).toFixed(3);
    if (paint(s, 1, front)) {
      s.lit[1].style.opacity = front;
    }
    if (paint(s, 2, back)) {
      s.lit[0].style.opacity = back;
    }
    const lifted = 1 + Math.max(0, s.z.x + s.slot * geometry.gap) / 60;
    const cast = clamp(open * Math.cos(((s.ry.x + s.fl.x) * Math.PI) / 180) * lifted * (s.slot === sheets.length - 1 ? 0.55 : 1), 0, 1.6).toFixed(2);
    if (paint(s, 3, cast)) {
      s.cast.style.opacity = cast;
    }
  }
  const fs = (0.72 + 0.34 * open).toFixed(3);
  if (fs !== lastFs) {
    lastFs = fs;
    floorEl.style.setProperty("--fs", fs);
  }
}
function stepRuler() {
  slider.heat.t = isReduced() ? 0 : slider.drag ? 1 : slider.hover ? 0.55 : 0;
  if (slider.drag) {
    slider.hx = slider.x.x;
  }
  for (const t of slider.ticks) {
    const d = (t.x - slider.hx) / 30;
    t.h.t = 1 + slider.heat.x * 1.7 * Math.exp(-d * d);
  }
}
function renderRuler() {
  const nx = `translateX(${slider.x.x.toFixed(2)}px)`;
  if (nx !== slider.last) {
    slider.last = nx;
    needle.style.transform = nx;
  }
  for (const t of slider.ticks) {
    const v = `scaleY(${Math.max(0.2, t.h.x).toFixed(3)})`;
    if (v !== t.last) {
      t.last = v;
      t.el.style.transform = v;
    }
  }
}
function deckSnap() {
  state.spread.x = state.spread.t;
  camTargets();
  deckTargets(Infinity);
  stepRuler();
  DECK_SPRINGS.forEach((q) => { q.x = q.t; q.v = 0; });
  stepRuler();
  slider.ticks.forEach((t) => { t.h.x = t.h.t; });
  renderDeck();
  renderRuler();
}
const kick = () => (isReduced() ? deckSnap() : wake());
let deckActive = false;
onFrame((dt, now) => {
  if (!state.vis) {
    return false;
  }
  state.spread.t = (state.inside ? 1.28 : 1) * (now < state.boostUntil ? 1.14 : 1);
  camTargets();
  const pending = deckTargets(now);
  stepRuler();
  const springsActive = stepSprings(DECK_SPRINGS, dt, 0.015);
  for (const s of sheets) {
    if (s.fl.t >= 360 && !springLive(s.fl, 0.05)) {
      s.fl.t %= 360;
      s.fl.x = s.fl.t;
    }
    if (s.fold.x < 0) {
      s.fold.x = 0;
      s.fold.v = -s.fold.v * 0.35;
    }
  }
  const keep = pending || springsActive || now < state.boostUntil;
  if (keep !== deckActive) {
    deckActive = keep;
    for (const s of sheets) {
      s.el.style.willChange = keep ? "transform" : "";
    }
  }
  renderDeck();
  renderRuler();
  return keep;
});
function syncVis() {
  state.vis = state.onscreen && !document.hidden;
  deckBox.closest("#hero").classList.toggle("paused", !state.vis);
  if (state.vis) {
    wake();
  }
}
new IntersectionObserver((entries) => {
  for (const e of entries) {
    state.onscreen = e.isIntersecting;
  }
  syncVis();
}).observe(deckBox);
document.addEventListener("visibilitychange", syncVis);

function setTicker(key) {
  const data = $(`[data-k="${key}"]`, fmtSeg).dataset;
  const label = document.createElement("b");
  label.textContent = data.io;
  const tail = data.note || `${data.rel} · ${Number(data.ms).toFixed(2)} ms · ${Number(data.x).toFixed(1)}× faster`;
  tickEl.replaceChildren(label, ` · ${tail}`);
}

let syncing = false;
function bringFront(i, why) {
  const order = state.order;
  const now = performance.now();
  if (order[0] === i) {
    order.push(order.shift());
  } else {
    order.splice(order.indexOf(i), 1);
    order.unshift(i);
  }
  order.forEach((si, k) => {
    const s = sheets[si];
    s.el.style.zIndex = 10 - k;
    s.el.tabIndex = k === 0 ? 0 : -1;
    if (k === 0) {
      s.slot = 0;
      s.pend = null;
    } else {
      s.pend = k;
      s.pendAt = now + k * 35;
    }
  });
  const front = sheets[order[0]];
  syncing = true;
  selectTab($(`[data-k="${front.f}"]`, fmtSeg));
  syncing = false;
  setTicker(front.f);
  ruler.setAttribute("aria-valuenow", front.i + 1);
  ruler.setAttribute("aria-valuetext", front.el.getAttribute("aria-label"));
  if (document.activeElement?.classList.contains("sheet")) front.el.focus({ preventScroll: true });
  if (!slider.drag) {
    slider.x.t = zoneX(front.i);
  }
  if (isReduced()) {
    deckSnap();
    return;
  }
  if (why === "scrub") {
    front.sc.v += 0.9;
    front.fold.v += 300;
  } else {
    front.fl.t += 360;
    front.sc.v += 1.4;
    front.fold.v += 460;
  }
  order.forEach((si, k) => { sheets[si].fold.v += k ? 150 / k : 0; });
  wake();
}
function wiggle() {
  const front = sheets[state.order[0]];
  front.a.v += 140;
  front.sc.v += 0.8;
  front.fold.v += 380;
  kick();
}
fmtSeg.addEventListener("tabchange", ({ detail: { tab } }) => {
  if (syncing) {
    return;
  }
  const s = sheets.find((q) => q.f === tab.dataset.k);
  if (state.order[0] !== s.i) {
    bringFront(s.i, "pill");
  } else {
    wiggle();
  }
});

function deckPoint(e) {
  return { x: (e.clientX - state.rect.left) / state.ds, y: (e.clientY - (state.rect.top - scrollY)) / state.ds };
}
function cacheRect() {
  const r = deckBox.getBoundingClientRect();
  state.rect = { left: r.left, top: r.top + scrollY };
}
const hovers = (e) => !isReduced() && e.pointerType !== "touch" && finePointer.matches;
const restack = () => state.order.forEach((si, k) => { sheets[si].el.style.zIndex = 10 - k; });
deckBox.addEventListener("pointerenter", (e) => {
  if (hovers(e)) {
    cacheRect();
  }
}, { passive: true });
deckBox.addEventListener("pointermove", (e) => {
  const p = deckPoint(e);
  state.px = p.x;
  state.py = p.y;
  const g = state.drag;
  if (hovers(e)) {
    state.inside = !ruler.contains(e.target);
    kick();
  }
  if (!g || g.id !== e.pointerId) {
    return;
  }
  const now = performance.now();
  g.hist.push({ x: p.x, y: p.y, t: now });
  while (g.hist.length > 6) {
    g.hist.shift();
  }
  g.moved = Math.max(g.moved, Math.hypot(p.x - g.sx, p.y - g.sy));
  if (isReduced()) return;
  g.s.x.t = clamp(p.x - g.ox, -centerX, centerX);
  g.s.y.t = clamp(p.y - g.oy, -centerY, centerY);
  const h0 = g.hist[0];
  const span = Math.max(16, now - h0.t) / 1000;
  g.vx = (p.x - h0.x) / span;
  g.vy = (p.y - h0.y) / span;
  g.s.a.t = clamp(g.vx * 0.012, -24, 24);
  g.s.ry.t = clamp(g.vx * 0.01, -24, 24);
  g.s.rx.t = clamp(-g.vy * 0.01, -24, 24);
  g.s.fold.t = 48 + clamp(Math.hypot(g.vx, g.vy) * 0.012, 0, 30);
  kick();
}, { passive: true });
deckBox.addEventListener("pointerleave", () => {
  state.inside = false;
  slider.hover = false;
  kick();
}, { passive: true });
for (const s of sheets) {
  s.el.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || state.drag || slider.drag || !e.isPrimary) {
      return;
    }
    cacheRect();
    s.y.x += s.lift.x;
    s.y.t += s.lift.x;
    s.z.x -= s.lift.x * 1.6;
    s.lift.x = 0;
    s.lift.t = 0;
    s.lift.v = 0;
    const p = deckPoint(e);
    state.drag = { s, id: e.pointerId, ox: p.x - s.x.x, oy: p.y - s.y.x, sx: p.x, sy: p.y, moved: 0, vx: 0, vy: 0, hist: [{ x: p.x, y: p.y, t: performance.now() }] };
    [s.x, s.y].forEach((q) => { q.k = 650; q.d = 46; });
    if (!isReduced()) {
      s.sc.t = 1.05;
      s.z.t = 70;
      s.fold.t = 48;
    }
    s.el.style.zIndex = 20;
    kick();
    s.el.setPointerCapture(e.pointerId);
  }, { passive: true });
  const end = (e) => {
    const g = state.drag;
    if (!g || g.s !== s || g.id !== e.pointerId) {
      return;
    }
    state.drag = null;
    [s.x, s.y].forEach((q) => { q.k = 220; q.d = 22; });
    s.sc.t = 1;
    if (e.type !== "pointerup") {
      restack();
      kick();
      return;
    }
    if (g.moved <= 6) {
      bringFront(s.i, "click");
      return;
    }
    if (performance.now() - g.hist.at(-1).t > 80) g.vx = g.vy = 0;
    s.x.v += clamp(g.vx, -2600, 2600) * 0.6;
    s.y.v += clamp(g.vy, -2600, 2600) * 0.6;
    s.fold.v += clamp(Math.hypot(g.vx, g.vy) * 0.4, 0, 900);
    if (s.i !== state.order[0]) {
      bringFront(s.i, "fling");
      return;
    }
    const p = deckPoint(e);
    const dx = p.x - g.sx;
    const thrown = Math.abs(dx) > Math.abs(p.y - g.sy) && (Math.abs(dx) > 90 || (Math.abs(g.vx) > 650 && Math.abs(dx) > 16));
    if (!thrown) {
      restack();
      kick();
      return;
    }
    const left = Math.abs(dx) > 30 ? dx < 0 : g.vx < 0;
    bringFront(left ? s.i : state.order[state.order.length - 1], "fling");
  };
  s.el.addEventListener("pointerup", end, { passive: true });
  s.el.addEventListener("pointercancel", end, { passive: true });
  s.el.addEventListener("lostpointercapture", end);
  s.el.addEventListener("click", (e) => {
    if (e.detail === 0) bringFront(s.i, "key");
  });
  s.el.addEventListener("keydown", (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      bringFront(s.i, "key");
    } else if (step) {
      e.preventDefault();
      const next = (state.order[0] + step + sheets.length) % sheets.length;
      bringFront(next, "key");
    }
  });
}

let swipe = null;
deckBox.addEventListener("pointerdown", (e) => {
  swipe = e.pointerType === "mouse" || state.drag || slider.drag ? null : { id: e.pointerId, x: e.clientX, y: e.clientY };
}, { passive: true });
deckBox.addEventListener("pointerup", (e) => {
  const g = swipe;
  swipe = null;
  if (!g || g.id !== e.pointerId) {
    return;
  }
  const dx = e.clientX - g.x;
  const dy = e.clientY - g.y;
  if (Math.abs(dx) > 36 && Math.abs(dx) > Math.abs(dy) * 1.3) {
    bringFront(state.order[dx < 0 ? 0 : state.order.length - 1], "swipe");
  }
}, { passive: true });
deckBox.addEventListener("pointercancel", () => { swipe = null; }, { passive: true });

function scrubTo(x) {
  const zone = zoneAt(x);
  const at = clamp(x, rulerGeometry.x0, rulerGeometry.x0 + rulerGeometry.step * (slider.ticks.length - 1));
  slider.x.t = at + (zoneX(zone) - at) * 0.3;
  if (zone !== state.order[0]) {
    bringFront(zone, "scrub");
    for (const t of slider.ticks) {
      const d = (t.x - slider.x.t) / 40;
      t.h.v += 16 * Math.exp(-d * d);
    }
  }
  kick();
}
ruler.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || state.drag || slider.drag || !e.isPrimary) {
    return;
  }
  cacheRect();
  const x = deckPoint(e).x;
  slider.drag = { id: e.pointerId, hist: [{ x, t: performance.now() }] };
  ruler.setPointerCapture(e.pointerId);
  scrubTo(x);
}, { passive: true });
ruler.addEventListener("pointermove", (e) => {
  const x = deckPoint(e).x;
  const g = slider.drag;
  if (g && g.id === e.pointerId) {
    g.hist.push({ x, t: performance.now() });
    while (g.hist.length > 6) {
      g.hist.shift();
    }
    scrubTo(x);
  } else if (!g && hovers(e)) {
    slider.hover = true;
    slider.hx = x;
    kick();
  }
}, { passive: true });
const rulerEnd = (e) => {
  const g = slider.drag;
  if (!g || g.id !== e.pointerId) {
    return;
  }
  slider.drag = null;
  const zone = state.order[0];
  if (e.type === "pointerup" && !isReduced() && performance.now() - g.hist.at(-1).t < 80) {
    const h0 = g.hist[0], h1 = g.hist[g.hist.length - 1];
    const vx = (h1.x - h0.x) / (Math.max(16, h1.t - h0.t) / 1000);
    const flung = zoneAt(h1.x + clamp(vx, -3000, 3000) * 0.12);
    if (flung !== zone) {
      bringFront(flung, "scrub");
    }
    slider.x.v += clamp(vx, -3000, 3000) * 0.25;
  }
  slider.x.t = zoneX(state.order[0]);
  slider.hx = slider.x.t;
  kick();
};
ruler.addEventListener("pointerup", rulerEnd, { passive: true });
ruler.addEventListener("pointercancel", rulerEnd, { passive: true });
ruler.addEventListener("lostpointercapture", rulerEnd);
ruler.addEventListener("keydown", (e) => {
  const i = state.order[0];
  const next = { ArrowRight: i + 1, ArrowUp: i + 1, ArrowLeft: i - 1, ArrowDown: i - 1, Home: 0, End: sheets.length - 1 }[e.key];
  if (next === undefined) return;
  e.preventDefault();
  const zone = clamp(next, 0, sheets.length - 1);
  if (zone !== i) bringFront(zone, "scrub");
});
ruler.addEventListener("pointerleave", () => {
  slider.hover = false;
  kick();
}, { passive: true });

$("#heroTerm").addEventListener("pointerenter", (e) => {
  if (!hovers(e)) {
    return;
  }
  state.boostUntil = performance.now() + 420;
  state.order.forEach((si, k) => setTimeout(() => {
    if (isReduced() || !state.vis) return;
    sheets[si].y.v -= 140 + k * 25;
    sheets[si].a.v += (k % 2 ? 1 : -1) * 35;
    sheets[si].fold.v += 220;
    wake();
  }, k * 35));
  wake();
}, { passive: true });
export function shuffleDeck() {
  bringFront(state.order[0], "cmd");
}

export function collapseDeck(scroll, height) {
  const start = Math.max(0, state.rect.top + centerY * state.ds - height * 0.5);
  const progress = clamp((scroll - start) / (height * 0.75), 0, 1);
  if (isReduced() || Math.abs(progress - state.collapse) <= 0.001) return;
  state.collapse = progress;
  if (state.vis) wake();
}

export function layoutDeck() {
  const r = deckBox.getBoundingClientRect();
  state.ds = r.width / 620;
  state.rect = { left: r.left, top: r.top + scrollY };
  deck.style.setProperty("--ds", state.ds.toFixed(4));
}
onSettle(() => {
  state.inside = slider.hover = false;
  state.drag = slider.drag = null;
  state.collapse = state.boostUntil = 0;
  state.spread.t = 1;
  deckActive = false;
  slider.x.t = zoneX(state.order[0]);
  restack();
  for (const sheet of sheets) {
    sheet.fl.t = 0;
    sheet.sc.t = 1;
    sheet.el.style.willChange = "";
    for (const axis of [sheet.x, sheet.y]) Object.assign(axis, { k: 220, d: 22 });
  }
  deckSnap();
});
layoutDeck();
if (isReduced()) {
  deckSnap();
} else {
  state.spread.v = 0.9;
  sheets.forEach((s, k) => { s.fold.v = 520 - k * 60; });
  wake();
}
