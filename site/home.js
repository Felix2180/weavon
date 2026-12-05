// Homepage behavior: demand-driven spring deck, GPU-composited benchmark race,
// live WebAssembly converter, spec diorama, installers, footer panda, section
// dock, and quick jump. Zero always-on idle loops, zero per-scroll layout reads.

import { copyText, selectTab, toggleTheme } from "./app.js";

const $ = (selector, scope = document) => scope.querySelector(selector);
const $$ = (selector, scope = document) => [...scope.querySelectorAll(selector)];
const NS = "http://www.w3.org/2000/svg";
const root = document.documentElement;
const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const easeOut = (t) => 1 - Math.pow(1 - t, 4);
const lerp = (a, b, t) => a + (b - a) * t;
const fmt = (v, d) => v.toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d });
const isDark = () => root.dataset.theme === "dark";
const idle = (fn) => (window.requestIdleCallback ? requestIdleCallback(fn, { timeout: 2000 }) : setTimeout(fn, 600));

function spawn(tag, attrs, parent) {
  const el = document.createElementNS(NS, tag);
  for (const [key, value] of Object.entries(attrs)) {
    el.setAttribute(key, value);
  }
  parent.append(el);
  return el;
}

/* ---------- demand-driven spring scheduler (0% idle CPU) ---------- */
const S = (v, k, d) => ({ x: v, v: 0, t: v, k, d });
const springLive = (s, eps = 0.015) => Math.abs(s.x - s.t) > eps || Math.abs(s.v) > 0.08;
function stepS(s, dt) {
  s.v += (-s.k * (s.x - s.t) - s.d * s.v) * dt;
  s.x += s.v * dt;
}
function stepAll(list, dt) {
  const h = dt / 2;
  let active = false;
  for (let n = 0; n < 2; n++) {
    for (const s of list) {
      stepS(s, h);
    }
  }
  for (const s of list) {
    if (springLive(s)) {
      active = true;
    } else {
      s.x = s.t;
      s.v = 0;
    }
  }
  return active;
}

const LOOPS = [];
let rafId = 0;
let lastFrame = 0;
const onFrame = (fn) => LOOPS.push(fn);
function wake() {
  if (reduce || rafId) {
    return;
  }
  lastFrame = 0;
  rafId = requestAnimationFrame(frameLoop);
}
function frameLoop(now) {
  rafId = 0;
  const dt = lastFrame ? Math.min(1 / 30, (now - lastFrame) / 1000) : 1 / 60;
  lastFrame = now;
  let keep = false;
  for (const fn of LOOPS) {
    if (fn(dt, now)) {
      keep = true;
    }
  }
  if (keep) {
    rafId = requestAnimationFrame(frameLoop);
  }
}

/* ---------- normal panda face: eye glints follow target, ears wiggle ---------- */
const pointer = { x: innerWidth * 0.72, y: innerHeight * 0.36 };
const PANDAS = [];
function Panda(g, options = {}) {
  const glints = $$(".np-glint", g);
  const ears = $$(".np-ear-g", g).map((el) => ({ el, side: el.dataset.ear === "l" ? -1 : 1, px: el.dataset.px, py: el.dataset.py, s: S(0, 260, 12) }));
  const springs = [];
  const p = {
    g,
    gx: S(0, 170, 18),
    gy: S(0, 170, 18),
    max: options.max || 5,
    vis: false,
    cx: 0,
    cy: 0,
    delta: options.delta || null,
    lastShift: "",
  };
  springs.push(p.gx, p.gy, ...ears.map((e) => e.s));
  p.measure = () => {
    const r = g.getBoundingClientRect();
    p.cx = r.left + r.width / 2;
    p.cy = r.top + r.height * 0.55 + scrollY;
  };
  p.blink = () => {
    g.classList.add("blink");
    setTimeout(() => g.classList.remove("blink"), 120);
  };
  p.happy = (ms) => {
    g.classList.add("happy");
    clearTimeout(p.ht);
    p.ht = setTimeout(() => g.classList.remove("happy"), ms || 560);
  };
  p.flick = (a) => {
    ears.forEach((ear) => { ear.s.v += ear.side * a * 25; });
    wake();
  };
  p.perkSide = (left, right) => {
    let changed = false;
    ears.forEach((ear) => {
      const next = (ear.side < 0 ? left : right) ? ear.side * 9 : 0;
      if (ear.s.t !== next) {
        ear.s.t = next;
        changed = true;
      }
    });
    if (changed) {
      wake();
    }
  };
  p.render = () => {
    const shift = `translate(${p.gx.x.toFixed(2)} ${p.gy.x.toFixed(2)})`;
    if (shift !== p.lastShift) {
      p.lastShift = shift;
      glints.forEach((c) => c.setAttribute("transform", shift));
    }
    for (const ear of ears) {
      const rot = ear.s.x.toFixed(2);
      if (rot !== ear.lastRot) {
        ear.lastRot = rot;
        ear.el.setAttribute("transform", `rotate(${rot} ${ear.px} ${ear.py})`);
      }
    }
  };
  p.update = (dt) => {
    if (!p.vis) {
      return false;
    }
    const [dx, dy] = p.delta ? p.delta() : [pointer.x - p.cx, pointer.y - (p.cy - scrollY)];
    const d = Math.hypot(dx, dy) || 1;
    const m = Math.min(1, d / 140) * p.max;
    p.gx.t = (dx / d) * m;
    p.gy.t = (dy / d) * m;
    const extraLive = options.extra ? options.extra(dt, dx, dy) : false;
    const active = stepAll(springs, dt) || extraLive;
    p.render();
    return active;
  };
  p.render();
  PANDAS.push(p);
  return p;
}
onFrame((dt) => {
  let active = false;
  for (const p of PANDAS) {
    if (p.update(dt)) {
      active = true;
    }
  }
  return active;
});
addEventListener("pointermove", (e) => {
  pointer.x = e.clientX;
  pointer.y = e.clientY;
  for (const p of PANDAS) {
    if (p.vis && !p.delta) {
      wake();
      break;
    }
  }
}, { passive: true });
if (!reduce) {
  (function blinker() {
    PANDAS.forEach((p) => {
      if (p.vis && Math.random() < 0.5) {
        setTimeout(p.blink, Math.random() * 700);
      }
    });
    setTimeout(blinker, 2600 + Math.random() * 2200);
  })();
}

/* ---------- copy buttons ---------- */
const copyHooks = [];
for (const button of $$("[data-copy-target]")) {
  button.addEventListener("click", () => {
    const target = $(button.dataset.copyTarget);
    copyText(button, target.dataset.fullCmd || target.textContent);
    copyHooks.forEach((fn) => fn(button));
  });
}

/* ---------- radio groups and tab lists ---------- */
function bindRadios(group, onPick) {
  const buttons = $$("button", group);
  buttons.forEach((b) => b.addEventListener("click", () => {
    buttons.forEach((x) => x.setAttribute("aria-checked", String(x === b)));
    onPick(b.dataset.k, b);
  }));
}
const onTab = (list, fn) => list.addEventListener("tabchange", (e) => fn(e.detail.tab));

/* ---------- crisp rAF typewriter (tab switches only, never on initial load) ---------- */
const typeRuns = new WeakMap();
function typeInto(el, text) {
  const run = (typeRuns.get(el) || 0) + 1;
  typeRuns.set(el, run);
  el.dataset.fullCmd = text;
  if (reduce) {
    el.textContent = text;
    return;
  }
  const t0 = performance.now();
  const dur = Math.min(240, Math.max(90, text.length * 4));
  function step(now) {
    if (typeRuns.get(el) !== run) {
      return;
    }
    const k = Math.min(1, (now - t0) / dur);
    el.textContent = text.slice(0, Math.ceil(text.length * k));
    if (k < 1) {
      requestAnimationFrame(step);
    }
  }
  requestAnimationFrame(step);
}

/* ---------- installers ---------- */
function installer(list, code, toggle) {
  let asPandoc = false;
  const current = () => $('[aria-selected="true"]', list);
  const render = (animate) => {
    const pd = current().dataset.pd;
    toggle.setAttribute("aria-disabled", pd ? "false" : "true");
    toggle.setAttribute("aria-checked", pd && asPandoc ? "true" : "false");
    const text = pd && asPandoc ? pd : current().dataset.cmd;
    code.dataset.fullCmd = text;
    if (animate) {
      typeInto(code, text);
    } else {
      code.textContent = text;
    }
  };
  toggle.addEventListener("click", () => {
    if (current().dataset.pd) {
      asPandoc = !asPandoc;
      render(true);
    }
  });
  onTab(list, () => render(true));
  render(false);
  if (/Windows/.test(navigator.userAgent)) {
    const windows = $('[data-os="windows"]', list);
    if (windows) {
      selectTab(windows);
    }
  }
}
const heroCmd = $("#heroCmd");
installer($('[data-seg="hero"]'), heroCmd, $("#asPandoc"));
installer($('[data-seg="inst"]'), $("#instCmd"), $("#instPd"));

/* ---------- hero: five folded sheets on demand-driven springs ---------- */
(function deckRuler() {
  let d = "M40 434H580";
  for (let x = 40; x <= 580; x += 20) {
    d += `M${x} 434v${(x - 40) % 100 === 0 ? 9 : 4}`;
  }
  $("#deckRuler").setAttribute("d", d);
})();
const deckBox = $("#deckBox");
const deck = $("#deck");
const floorEl = $("#floor");
const fmtSeg = $('[data-seg="fmt"]');
const tickEl = $("#ticker");
const cv = $("#fxcv");
const ctx = cv.getContext("2d");
const CX = 310, CY = 244, SW = 210, SH = 280, RAD = 520, ANG = [0, -9, 9, -17, 17];
const D = { order: [0, 1, 2, 3, 4], spread: S(1, 140, 17), inside: false, px: CX, py: CY, ds: 1, drag: null, vis: true, collapse: 0, boostUntil: 0, rect: { left: 0, top: 0 } };
const tStart = performance.now();
const SS = $$(".sheet", deck).map((el, i) => {
  const s = {
    el, i, f: el.dataset.f, slot: -1, pend: i, pendAt: tStart + 20 + i * 35,
    x: S(0, 220, 22), y: S(46, 220, 22), a: S(0, 220, 22), rx: S(0, 170, 17), ry: S(0, 170, 17), sc: S(0.95, 260, 20), fl: S(0, 140, 14), lift: S(0, 240, 20),
  };
  s.all = [s.x, s.y, s.a, s.rx, s.ry, s.sc, s.fl, s.lift];
  el.style.zIndex = 10 - i;
  return s;
});
const DECK_SPRINGS = [D.spread, ...SS.flatMap((s) => s.all)];
let lastFs = "";

function deckTargets(now) {
  const sp = D.spread.x;
  const col = D.collapse;
  let pending = false;
  for (const s of SS) {
    if (s.pend != null) {
      if (now >= s.pendAt) {
        s.slot = s.pend;
        s.pend = null;
      } else {
        pending = true;
      }
    }
    if (s.slot < 0 || (D.drag && D.drag.s === s)) {
      continue;
    }
    const k = s.slot;
    const deg = ANG[k] * sp * (1 - col);
    const th = (deg * Math.PI) / 180;
    s.x.t = Math.sin(th) * RAD + col * k * 8;
    s.y.t = (1 - Math.cos(th)) * RAD - col * k * 10;
    s.a.t = deg;
    let w = 0;
    if (D.inside && !D.drag) {
      const dx = D.px - (CX + s.x.x);
      w = Math.exp((-dx * dx) / 9800);
      s.ry.t = clamp(dx / SW, -1, 1) * 12;
      s.rx.t = clamp((CY - D.py) / SH, -1, 1) * 8;
    } else {
      s.ry.t = 0;
      s.rx.t = 0;
    }
    s.lift.t = (k === 0 ? -6 : -22) * w;
  }
  return pending;
}
function renderDeck() {
  for (const s of SS) {
    s.el.style.transform = `translate3d(${s.x.x.toFixed(2)}px,${(s.y.x + s.lift.x).toFixed(2)}px,0) rotate(${s.a.x.toFixed(3)}deg) perspective(1100px) rotateX(${s.rx.x.toFixed(2)}deg) rotateY(${(s.ry.x + s.fl.x).toFixed(2)}deg) scale(${s.sc.x.toFixed(4)})`;
  }
  const fs = (0.72 + 0.34 * D.spread.x * (1 - D.collapse)).toFixed(3);
  if (fs !== lastFs) {
    lastFs = fs;
    floorEl.style.setProperty("--fs", fs);
  }
}
function deckSnap() {
  deckTargets(performance.now() + 1e5);
  SS.forEach((s) => s.all.forEach((q) => { q.x = q.t; q.v = 0; }));
  renderDeck();
}
onFrame((dt, now) => {
  if (!D.vis) {
    return false;
  }
  D.spread.t = (D.inside ? 1.28 : 1) * (now < D.boostUntil ? 1.14 : 1);
  const pending = deckTargets(now);
  const springsActive = stepAll(DECK_SPRINGS, dt);
  for (const s of SS) {
    if (s.fl.t >= 360 && !springLive(s.fl, 0.05)) {
      s.fl.t %= 360;
      s.fl.x = s.fl.t;
    }
  }
  renderDeck();
  const fxActive = stepFx(dt);
  return pending || springsActive || fxActive || now < D.boostUntil || Boolean(D.drag);
});
new IntersectionObserver((entries) => {
  for (const e of entries) {
    D.vis = e.isIntersecting;
    if (D.vis) {
      wake();
    }
  }
}).observe($("#hero"));

/* live ticker */
let tick = { ms: 0, x: 0, run: 0 };
function writeTicker(io, tail) {
  const b = document.createElement("b");
  b.textContent = io;
  tickEl.replaceChildren(b, ` · ${tail}`);
}
function setTicker(key) {
  const data = $(`[data-k="${key}"]`, fmtSeg).dataset;
  const run = ++tick.run;
  if (data.note) {
    writeTicker(data.io, data.note);
    return;
  }
  const to = { ms: Number(data.ms), x: Number(data.x) };
  const from = tick.ms ? { ms: tick.ms, x: tick.x } : to;
  const t0 = performance.now();
  (function step(now) {
    if (run !== tick.run) {
      return;
    }
    const e = reduce ? 1 : easeOut(Math.min(1, (now - t0) / 360));
    tick.ms = lerp(from.ms, to.ms, e);
    tick.x = lerp(from.x, to.x, e);
    writeTicker(data.io, `${fmt(tick.ms, 2)} ms · ${fmt(tick.x, 1)}× faster`);
    if (e < 1) {
      requestAnimationFrame(step);
    }
  })(t0);
}
{
  const first = $('[aria-selected="true"]', fmtSeg).dataset;
  tick = { ms: Number(first.ms), x: Number(first.x), run: 0 };
}

let syncing = false;
function bringFront(i, why) {
  const order = D.order;
  const now = performance.now();
  if (order[0] === i) {
    order.push(order.shift());
  } else {
    order.splice(order.indexOf(i), 1);
    order.unshift(i);
  }
  order.forEach((si, k) => {
    const s = SS[si];
    s.el.style.zIndex = 10 - k;
    if (k === 0) {
      s.slot = 0;
      s.pend = null;
    } else {
      s.pend = k;
      s.pendAt = now + k * 35;
    }
  });
  const front = SS[order[0]];
  syncing = true;
  selectTab($(`[data-k="${front.f}"]`, fmtSeg));
  syncing = false;
  setTicker(front.f);
  if (reduce) {
    deckSnap();
    return;
  }
  front.fl.t += 360;
  front.sc.v += 1.4;
  burst(CX, CY - SH / 2 + 14, why === "copy" ? 18 : 26);
  wake();
}
function wiggle() {
  const front = SS[D.order[0]];
  front.a.v += 140;
  front.sc.v += 0.8;
  wake();
}
onTab(fmtSeg, (tab) => {
  if (syncing) {
    return;
  }
  const s = SS.find((q) => q.f === tab.dataset.k);
  if (D.order[0] !== s.i) {
    bringFront(s.i, "pill");
  } else {
    wiggle();
  }
});

/* drag, fling, click */
function deckPoint(e) {
  return { x: (e.clientX - D.rect.left) / D.ds, y: (e.clientY - (D.rect.top - scrollY)) / D.ds };
}
deckBox.addEventListener("pointerenter", () => {
  const r = deckBox.getBoundingClientRect();
  D.rect = { left: r.left, top: r.top + scrollY };
}, { passive: true });
deckBox.addEventListener("pointermove", (e) => {
  const p = deckPoint(e);
  D.px = p.x;
  D.py = p.y;
  D.inside = e.pointerType !== "touch";
  wake();
  const g = D.drag;
  if (!g || g.id !== e.pointerId) {
    return;
  }
  const now = performance.now();
  g.hist.push({ x: p.x, y: p.y, t: now });
  while (g.hist.length > 6) {
    g.hist.shift();
  }
  g.moved = Math.max(g.moved, Math.hypot(p.x - g.sx, p.y - g.sy));
  g.s.x.t = p.x - g.ox;
  g.s.y.t = p.y - g.oy;
  const h0 = g.hist[0];
  const span = Math.max(16, now - h0.t) / 1000;
  g.vx = (p.x - h0.x) / span;
  g.vy = (p.y - h0.y) / span;
  g.s.a.t = clamp(g.vx * 0.012, -24, 24);
  g.s.ry.t = clamp(g.vx * 0.01, -24, 24);
  g.s.rx.t = clamp(-g.vy * 0.01, -24, 24);
}, { passive: true });
deckBox.addEventListener("pointerleave", () => {
  D.inside = false;
  wake();
}, { passive: true });
for (const s of SS) {
  s.el.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || D.drag) {
      return;
    }
    const r = deckBox.getBoundingClientRect();
    D.rect = { left: r.left, top: r.top + scrollY };
    s.y.x += s.lift.x;
    s.y.t += s.lift.x;
    s.lift.x = 0;
    s.lift.t = 0;
    s.lift.v = 0;
    const p = deckPoint(e);
    D.drag = { s, id: e.pointerId, ox: p.x - s.x.x, oy: p.y - s.y.x, sx: p.x, sy: p.y, moved: 0, vx: 0, vy: 0, hist: [{ x: p.x, y: p.y, t: performance.now() }] };
    [s.x, s.y].forEach((q) => { q.k = 650; q.d = 46; });
    s.sc.t = 1.05;
    s.el.style.zIndex = 20;
    wake();
    try {
      s.el.setPointerCapture(e.pointerId);
    } catch {
      // The pointer is gone.
    }
  });
  const end = (e) => {
    const g = D.drag;
    if (!g || g.s !== s || g.id !== e.pointerId) {
      return;
    }
    D.drag = null;
    [s.x, s.y].forEach((q) => { q.k = 220; q.d = 22; });
    s.sc.t = 1;
    const moved = g.moved > 6;
    if (e.type === "pointercancel" && !moved) {
      D.order.forEach((si, k) => { SS[si].el.style.zIndex = 10 - k; });
      wake();
      return;
    }
    if (moved) {
      s.x.v += clamp(g.vx, -2600, 2600) * 0.6;
      s.y.v += clamp(g.vy, -2600, 2600) * 0.6;
    }
    bringFront(s.i, moved ? "fling" : "click");
  };
  s.el.addEventListener("pointerup", end);
  s.el.addEventListener("pointercancel", end);
  s.el.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      bringFront(s.i, "key");
    }
  });
}

/* install box hover ripples the deck; copy flips it */
$("#heroTerm").addEventListener("pointerenter", () => {
  if (reduce) {
    return;
  }
  D.boostUntil = performance.now() + 420;
  D.order.forEach((si, k) => setTimeout(() => {
    SS[si].y.v -= 140 + k * 25;
    SS[si].a.v += (k % 2 ? 1 : -1) * 35;
    wake();
  }, k * 35));
  wake();
}, { passive: true });
copyHooks.push((button) => {
  if (button.closest("#heroTerm")) {
    bringFront(D.order[0], "copy");
  }
});

/* origami confetti */
const FX = [];
let fxW = 0, fxH = 0, dpr = 1, fxCol = "#080808", fxDirty = false;
function sizeFx() {
  const r = cv.getBoundingClientRect();
  dpr = Math.min(2, devicePixelRatio || 1);
  fxW = r.width;
  fxH = r.height;
  cv.width = Math.round(fxW * dpr);
  cv.height = Math.round(fxH * dpr);
}
function burst(x, y, n) {
  fxCol = getComputedStyle(deckBox).color;
  const bx = x * D.ds + 60, by = y * D.ds + 60, k = Math.max(0.6, D.ds);
  for (let i = 0; i < n; i++) {
    const ang = ((-90 + (Math.random() - 0.5) * 150) * Math.PI) / 180;
    const sp = (260 + Math.random() * 420) * k;
    FX.push({ x: bx + (Math.random() - 0.5) * 60 * k, y: by, vx: Math.cos(ang) * sp, vy: Math.sin(ang) * sp, r: Math.random() * 6.28, vr: (Math.random() - 0.5) * 14, s: (3 + Math.random() * 4) * k, life: 1.0 + Math.random() * 0.6, ph: Math.random() * 6.28, kind: i % 3 });
  }
  wake();
}
function stepFx(dt) {
  if (!FX.length && !fxDirty) {
    return false;
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, fxW, fxH);
  fxDirty = FX.length > 0;
  ctx.fillStyle = fxCol;
  ctx.strokeStyle = fxCol;
  ctx.lineWidth = 1.2;
  const drag = Math.exp(-2.4 * dt);
  for (let i = FX.length - 1; i >= 0; i--) {
    const p = FX[i];
    p.vy += 980 * dt;
    p.vx *= drag;
    p.vy *= drag;
    p.vx += Math.sin(p.life * 9 + p.ph) * 60 * dt;
    p.x += p.vx * dt;
    p.y += p.vy * dt;
    p.r += p.vr * dt;
    p.life -= dt;
    if (p.life <= 0) {
      FX.splice(i, 1);
      continue;
    }
    ctx.globalAlpha = clamp(p.life / 0.4, 0, 1);
    ctx.save();
    ctx.translate(p.x, p.y);
    ctx.rotate(p.r);
    ctx.scale(1, Math.cos(p.life * 7 + p.ph));
    ctx.beginPath();
    if (p.kind === 2) {
      ctx.moveTo(-p.s, -p.s);
      ctx.lineTo(p.s, -p.s);
      ctx.lineTo(p.s, p.s);
    } else {
      ctx.moveTo(0, -p.s);
      ctx.lineTo(p.s * 0.7, 0);
      ctx.lineTo(0, p.s);
      ctx.lineTo(-p.s * 0.7, 0);
    }
    ctx.closePath();
    if (p.kind === 1) {
      ctx.stroke();
    } else {
      ctx.fill();
    }
    ctx.restore();
  }
  ctx.globalAlpha = 1;
  return FX.length > 0;
}
function layoutDeck() {
  const r = deckBox.getBoundingClientRect();
  D.ds = r.width / 620;
  D.rect = { left: r.left, top: r.top + scrollY };
  deck.style.setProperty("--ds", D.ds.toFixed(4));
  sizeFx();
}
layoutDeck();
if (reduce) {
  deckSnap();
} else {
  wake();
}

/* ---------- bench: GPU-composited race ---------- */
const benchEl = $("#bench");
const BENCH = JSON.parse(benchEl.dataset.bench);
const wl = $("#wl");
const lanesEl = $("#lanes");
const ro = $("#ro");
const roLbl = $("#roLbl");
const lanes = $$(".lane", lanesEl);
const laneBars = lanes.map((lane) => $(".lbar", lane));
const laneVals = lanes.map((lane) => $(".val", lane));
const track0 = $(".track", lanes[0]);
const glider = $(".glider", lanesEl);
const glBody = $(".gl-body", glider);
const glSpark = $(".gl-spark", glider);
const bench = { mode: "time", w: Number($('[aria-checked="true"]', wl).dataset.i), run: 0, seen: false, racing: false, trackW: 0 };
const UNIT = { time: " ms", rss: " MiB", size: " MB" };
const LABEL = { time: "faster than pandoc", rss: "less memory than pandoc", size: "smaller than pandoc" };

function ratio(i, mode) {
  const c = BENCH.cases[i];
  if (mode === "time") {
    return c.x;
  }
  if (mode === "rss") {
    return Math.round((c.r[3][1] / c.r[0][1]) * 10) / 10;
  }
  return Math.round((BENCH.size[3] / BENCH.size[0]) * 10) / 10;
}
function values() {
  if (bench.mode === "size") {
    return BENCH.size.slice();
  }
  const k = bench.mode === "time" ? 0 : 1;
  return BENCH.cases[bench.w].r.map((cell) => (cell ? cell[k] : null));
}
let lastGliderFrac = 0;
function placeGlider(frac) {
  lastGliderFrac = frac;
  const px = (bench.trackW || track0.clientWidth) * frac;
  glider.style.transform = `translate3d(${px.toFixed(1)}px,0,0)`;
}
function landGlider() {
  glider.classList.remove("go");
  if (reduce) {
    return;
  }
  glSpark.animate([{ transform: "scale(.3)" }, { transform: "scale(1.2)", offset: 0.5 }, { transform: "scale(1.7)", strokeWidth: "0px" }], { duration: 480, easing: "cubic-bezier(.22,1,.36,1)" });
  glBody.animate([
    { transform: "none" },
    { transform: "translate(3px,-7px) rotate(-9deg)", offset: 0.3 },
    { transform: "translate(-1px,2px) rotate(3deg)", offset: 0.6 },
    { transform: "none" },
  ], { duration: 640, easing: "cubic-bezier(.3,.7,.4,1)" }).onfinish = () => {
    if (bench.racing) {
      glider.classList.add("idle");
    }
  };
}

/* hover measurement ruler with cached track bounds */
const mrule = document.createElement("div");
mrule.className = "mrule";
mrule.setAttribute("aria-hidden", "true");
const mLabel = document.createElement("span");
mrule.append(mLabel);
lanesEl.append(mrule);
let laneBounds = null;
lanesEl.addEventListener("pointerenter", () => {
  const tr = track0.getBoundingClientRect();
  const lr = lanesEl.getBoundingClientRect();
  laneBounds = { tLeft: tr.left, tRight: tr.right, tWidth: tr.width, lLeft: lr.left, lWidth: lr.width };
}, { passive: true });
lanesEl.addEventListener("pointermove", (e) => {
  if (!laneBounds) {
    const tr = track0.getBoundingClientRect();
    const lr = lanesEl.getBoundingClientRect();
    laneBounds = { tLeft: tr.left, tRight: tr.right, tWidth: tr.width, lLeft: lr.left, lWidth: lr.width };
  }
  const { tLeft, tRight, tWidth, lLeft, lWidth } = laneBounds;
  if (e.clientX < tLeft - 8 || e.clientX > tRight + 8) {
    lanesEl.classList.remove("meas");
    return;
  }
  const x = clamp(e.clientX, tLeft, tRight);
  const vals = values();
  const max = Math.max(...vals.filter((v) => v != null));
  const v = ((x - tLeft) / tWidth) * max;
  mLabel.textContent = `${fmt(v, bench.mode === "rss" ? 1 : 2)}${UNIT[bench.mode]} · ${fmt(v / vals[0], 1)}× weavon`;
  const lx = x - lLeft;
  mrule.style.transform = `translate3d(${lx.toFixed(1)}px,0,0)`;
  const w = mLabel.offsetWidth;
  mLabel.style.transform = `translate3d(${clamp(-w / 2, -lx, lWidth - lx - w).toFixed(1)}px,0,0)`;
  lanesEl.classList.add("meas");
}, { passive: true });
lanesEl.addEventListener("pointerleave", () => {
  lanesEl.classList.remove("meas");
  laneBounds = null;
}, { passive: true });

function syncList() {
  wl.classList.toggle("off", bench.mode === "size");
  for (const b of $$("button", wl)) {
    const i = Number(b.dataset.i);
    b.setAttribute("aria-checked", i === bench.w ? "true" : "false");
    b.tabIndex = bench.mode === "size" ? -1 : 0;
    $("[data-r]", b).textContent = bench.mode === "size" ? "" : `${fmt(ratio(i, bench.mode), 1)}×`;
  }
}
function runRace(instant) {
  const token = ++bench.run;
  bench.trackW = track0.clientWidth;
  const vals = values();
  const max = Math.max(...vals.filter((v) => v != null));
  const unit = UNIT[bench.mode];
  const dec = bench.mode === "rss" ? 1 : 2;
  const target = ratio(bench.w, bench.mode);
  roLbl.textContent = LABEL[bench.mode];
  const plan = vals.map((v) => (v == null ? null : { v, frac: v / max, dur: bench.mode === "time" ? Math.max(120, (v / max) * 1450) : 900 }));
  glider.classList.remove("go", "idle");
  lanes.forEach((lane, i) => {
    lane.classList.remove("done");
    lane.classList.toggle("na", plan[i] == null);
    laneBars[i].style.transform = "scaleX(0)";
    laneVals[i].textContent = plan[i] == null ? "n/a" : `0${unit}`;
  });
  placeGlider(0);
  if (reduce || instant) {
    lanes.forEach((lane, i) => {
      if (!plan[i]) {
        return;
      }
      laneBars[i].style.transform = `scaleX(${Math.max(0.008, plan[i].frac).toFixed(4)})`;
      laneVals[i].textContent = fmt(plan[i].v, dec) + unit;
      lane.classList.add("done");
    });
    placeGlider(plan[0].frac);
    ro.textContent = `${fmt(target, 1)}×`;
    return;
  }
  glider.classList.add("go");
  bench.racing = true;
  const t0 = performance.now();
  let landed = false;
  function frame(now) {
    if (token !== bench.run) {
      return;
    }
    const elapsed = now - t0;
    let live = false;
    lanes.forEach((lane, i) => {
      const p = plan[i];
      if (!p) {
        return;
      }
      const raw = Math.min(1, elapsed / p.dur);
      const k = bench.mode === "time" ? raw : easeOut(raw);
      const s = raw === 0 ? 0 : Math.max(0.006, p.frac * k);
      laneBars[i].style.transform = `scaleX(${s.toFixed(4)})`;
      laneVals[i].textContent = fmt(p.v * k, dec) + unit;
      if (i === 0) {
        placeGlider(p.frac * k);
      }
      if (raw < 1) {
        live = true;
      } else {
        lane.classList.add("done");
      }
    });
    if (!landed && lanes[0].classList.contains("done")) {
      landed = true;
      landGlider();
    }
    const rk = easeOut(Math.min(1, elapsed / 800));
    ro.textContent = `${fmt(1 + (target - 1) * rk, 1)}×`;
    if (live || rk < 1) {
      requestAnimationFrame(frame);
    } else {
      bench.racing = false;
      glider.classList.remove("idle");
    }
  }
  requestAnimationFrame(frame);
}
for (const b of $$("button", wl)) {
  b.addEventListener("click", () => {
    bench.w = Number(b.dataset.i);
    syncList();
    runRace();
  });
}
bindRadios($('[data-seg="metric"]'), (k) => {
  bench.mode = k;
  syncList();
  runRace();
});
$("#replay").addEventListener("click", () => runRace());
syncList();
runRace(true);
new IntersectionObserver((entries, observer) => {
  for (const e of entries) {
    if (e.isIntersecting && !bench.seen) {
      bench.seen = true;
      runRace();
      observer.disconnect();
    }
  }
}, { threshold: 0.35 }).observe(lanesEl);

/* ---------- try: pipeline and live WebAssembly converter ---------- */
const pipeFx = $("#pipeFx");
let lastPacket = 0;
function ping(id) {
  const n = $(id);
  n.classList.remove("ping");
  requestAnimationFrame(() => n.classList.add("ping"));
}
function packet() {
  const now = performance.now();
  if (reduce || now - lastPacket < 120) {
    return;
  }
  lastPacket = now;
  const c = spawn("circle", { r: 4, class: "pkt" }, pipeFx);
  c.animate([
    { transform: "translate(146px,25px) scale(0)" },
    { transform: "translate(162px,25px) scale(1)", offset: 0.06 },
    { transform: "translate(300px,25px) scale(1)", offset: 0.42 },
    { transform: "translate(320px,25px) scale(1.8)", offset: 0.5 },
    { transform: "translate(340px,25px) scale(1)", offset: 0.58 },
    { transform: "translate(478px,25px) scale(1)", offset: 0.94 },
    { transform: "translate(496px,25px) scale(0)" },
  ], { duration: 900, easing: "linear" }).onfinish = () => c.remove();
  ping("#nIn");
  setTimeout(() => ping("#nAst"), 440);
  setTimeout(() => ping("#nOut"), 840);
}
const tryTabs = $("#tryTabs");
const tryCmd = $("#tryCmd");
onTab(tryTabs, (tab) => {
  typeInto(tryCmd, $(`#${tab.getAttribute("aria-controls")}`).dataset.cmd);
  packet();
});
new IntersectionObserver((entries, observer) => {
  for (const e of entries) {
    if (e.isIntersecting) {
      packet();
      observer.disconnect();
    }
  }
}, { threshold: 0.55 }).observe($("#pipe"));

const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
function mdInline(s) {
  return esc(s)
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/\*([^*]+)\*/g, "<em>$1</em>");
}
function mdPreview(src) {
  const out = [];
  const lines = src.replace(/\r\n?|\u2028|\u2029/g, "\n").split("\n");
  let i = 0;
  const take = (re) => {
    const items = [];
    while (i < lines.length && re.test(lines[i])) {
      items.push(lines[i++].replace(re, ""));
    }
    return items;
  };
  while (i < lines.length) {
    const line = lines[i];
    const h = /^(#{1,6})[ \t]+([^\n]*)$/.exec(line);
    if (/^```/.test(line)) {
      const buf = [];
      i++;
      while (i < lines.length && !/^```/.test(lines[i])) {
        buf.push(lines[i++]);
      }
      i++;
      out.push(`<pre><code>${esc(buf.join("\n"))}</code></pre>`);
    } else if (h) {
      out.push(`<h${h[1].length}>${mdInline(h[2])}</h${h[1].length}>`);
      i++;
    } else if (/^\s*[-*+]\s+/.test(line)) {
      out.push(`<ul>${take(/^\s*[-*+]\s+/).map((t) => `<li>${mdInline(t)}</li>`).join("")}</ul>`);
    } else if (/^\s*\d+\.\s+/.test(line)) {
      out.push(`<ol>${take(/^\s*\d+\.\s+/).map((t) => `<li>${mdInline(t)}</li>`).join("")}</ol>`);
    } else if (/^>\s?/.test(line)) {
      out.push(`<blockquote><p>${mdInline(take(/^>\s?/).join(" "))}</p></blockquote>`);
    } else if (!line.trim()) {
      i++;
    } else {
      const para = [];
      while (i < lines.length && lines[i].trim() && !/^(#{1,6}[ \t]+|>|\s*[-*+]\s|\s*\d+\.\s|```)/.test(lines[i])) {
        para.push(lines[i++]);
      }
      if (!para.length) {
        para.push(lines[i++]);
      }
      out.push(`<p>${mdInline(para.join(" "))}</p>`);
    }
  }
  return out.join("\n");
}
const wbInput = $("#wb-input");
const wbPreview = $("#wb-preview");
const wbStatus = $("#wb-status");
let workbench = null;
let shownHtml = null;
let wasmState = "idle";
const loadModule = () => (workbench ??= import("./workbench.js"));
async function showPreview(html) {
  const mod = await loadModule();
  shownHtml = html;
  wbPreview.srcdoc = mod.previewDoc(html, wbPreview.dataset[isDark() ? "dark" : "light"]);
}
async function convert() {
  const mod = await loadModule();
  const engine = mod.currentEngine();
  const src = wbInput.value;
  if (!engine) {
    showPreview(mdPreview(src));
    return;
  }
  try {
    const t0 = performance.now();
    const html = engine.convert({ input: src, from: "markdown", to: "html" });
    const ms = performance.now() - t0;
    showPreview(html);
    wbStatus.textContent = `weavon ${engine.version().version} wasm · ${fmt(ms, 2)} ms`;
  } catch {
    wbStatus.textContent = "conversion error";
  }
}
async function startWasm() {
  if (wasmState !== "idle") {
    return;
  }
  wasmState = "loading";
  wbStatus.textContent = "loading wasm";
  const mod = await loadModule();
  try {
    await mod.loadWeavon();
    wasmState = "ready";
    convert();
  } catch {
    wasmState = "idle";
    wbStatus.textContent = "js preview";
  }
}
let typing = 0;
wbInput.addEventListener("input", () => {
  packet();
  startWasm();
  clearTimeout(typing);
  typing = setTimeout(convert, wbInput.value.length > 50000 ? 120 : 0);
});
for (const type of ["focusin", "click"]) {
  $("#try .frame").addEventListener(type, startWasm, { once: true, passive: true });
}
addEventListener("weavon:theme", () => {
  if (shownHtml != null) {
    showPreview(shownHtml);
  } else {
    convert();
  }
});
idle(() => {
  if (root.dataset.theme !== (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light")) {
    convert();
  }
});

/* ---------- spec: command comparison ---------- */
const MODES = JSON.parse($("#modes").dataset.modes);
const modeBody = $("#modeBody");
bindRadios($('[data-seg="mode"]'), (k) => {
  modeBody.replaceChildren(...MODES[k].map(([cmd, result], i) => {
    const line = document.createElement("div");
    line.className = "mline";
    line.style.animationDelay = `${i * 50}ms`;
    const code = document.createElement("code");
    code.textContent = cmd;
    const out = document.createElement("span");
    out.className = "r";
    out.textContent = result;
    line.append(code, out);
    return line;
  }));
});

/* ---------- spec: diorama (demand-driven, pure SVG eye math) ---------- */
(function ticks() {
  let t = "";
  for (let y = 24; y <= 416; y += 16) {
    t += `M16 ${y}h${y % 64 === 24 ? 8 : 4}`;
  }
  $("#dioTicks").setAttribute("d", t);
})();
const dio = $("#dio");
const scenes = $$(".vg", dio);
const srows = $$(".srow");
const rowsEl = $("#rows");
const CARDS = $$("#fan .card");
const NODES = $$("#hubNodes > g").map((g) => ({ g, x: Number(g.dataset.x), y: Number(g.dataset.y), sx: Number(g.dataset.sx), sy: Number(g.dataset.sy) }));
const PACKETS = $$("#packets > path");
const stampEl = $("#stamp");
const stampShadow = $("#stampSh");
const imprint = $$("#imprint .d-ln");
const pct = $("#pct");
const pressPage = $("#pressPage");
const gearA = $("#gearA");
const gearB = $("#gearB");
const braceL = $("#braceL");
const braceR = $("#braceR");
const orbBack = $("#orbBack");
const orbFront = $("#orbFront");
const C12 = Math.cos((-12 * Math.PI) / 180);
const S12 = Math.sin((-12 * Math.PI) / 180);

function orbitPoint(a) {
  const x = 124 * Math.cos(a);
  const y = 34 * Math.sin(a);
  return [220 + x * C12 - y * S12, 190 + x * S12 + y * C12, Math.sin(a)];
}
function placeBrace(el, a) {
  const p = orbitPoint(a);
  const parent = p[2] > 0 ? orbFront : orbBack;
  if (el.parentNode !== parent) {
    parent.append(el);
  }
  el.setAttribute("transform", `translate(${p[0].toFixed(1)} ${p[1].toFixed(1)}) scale(${(0.78 + 0.15 * (p[2] + 1)).toFixed(3)})`);
  return p;
}
const LOOK = [[220, 162], [220, 236], null, [220, 186], [220, 196]];
let stage = -1;
let braceAt = [220, 190];
const dioPanda = Panda($("#dioPanda"), {
  max: 5,
  delta() {
    const target = LOOK[Math.max(0, stage)] || braceAt;
    return [target[0] - 220, target[1] - 355];
  },
});
function drawScene(v) {
  const s = clamp(Math.floor(v), 0, 4);
  const t = clamp(v - s, 0, 1);
  const e = easeOut(t);
  if (s !== stage) {
    stage = s;
    scenes.forEach((g) => g.classList.toggle("on", Number(g.dataset.s) === s));
    srows.forEach((r, i) => r.classList.toggle("on", i === s));
    dioPanda.blink();
    dioPanda.flick(8);
  }
  if (s === 0) {
    CARDS.forEach((g, i) => g.setAttribute("transform", `rotate(${((i - 2) * (9 + 12 * e)).toFixed(2)} 220 330)`));
  } else if (s === 1) {
    const press = t < 0.45 ? easeOut(t / 0.45) : 1 - easeOut(clamp((t - 0.55) / 0.45, 0, 1)) * 0.75;
    stampEl.setAttribute("transform", `translate(0 ${lerp(-44, 112, press).toFixed(1)})`);
    stampShadow.setAttribute("transform", `translate(220 252) scale(${(0.3 + 0.7 * press).toFixed(3)}) translate(-220 -252)`);
    const ink = clamp((t - 0.38) / 0.3, 0, 1);
    imprint.forEach((p) => { p.style.strokeDashoffset = (1 - ink).toFixed(3); });
    pct.setAttribute("transform", `translate(0 ${((1 - ink) * 8).toFixed(1)})`);
  } else if (s === 2) {
    const a = t * Math.PI * 2 + 0.6;
    const left = placeBrace(braceL, a);
    const right = placeBrace(braceR, a + Math.PI);
    braceAt = left[2] > 0 ? left : right;
  } else if (s === 3) {
    pressPage.setAttribute("transform", `translate(0 ${((1 - e) * 160).toFixed(1)})`);
    gearA.setAttribute("transform", `rotate(${(t * 540).toFixed(1)} 146 279)`);
    gearB.setAttribute("transform", `rotate(${(-t * 540).toFixed(1)} 294 279)`);
  } else {
    PACKETS.forEach((c, i) => {
      const f = (t * 2.4 + i * 0.2) % 1;
      const n = NODES[i];
      const sc = f < 0.08 ? f / 0.08 : f > 0.9 ? (1 - f) / 0.1 : 1;
      c.setAttribute("transform", `translate(${lerp(n.sx, n.x, f).toFixed(1)} ${lerp(n.sy, n.y, f).toFixed(1)}) scale(${sc.toFixed(3)})`);
      const pulse = 1 + 0.12 * Math.max(0, 1 - Math.abs(f - 0.95) * 12);
      n.g.setAttribute("transform", `translate(${n.x} ${n.y}) scale(${pulse.toFixed(3)}) translate(${-n.x} ${-n.y})`);
    });
  }
}
const dioV = S(0.6, 110, 19);
let dioVisible = false;
let lastDioX = -1;
function scene(s, t) {
  dioV.t = s + t;
  if (reduce) {
    drawScene(dioV.t);
  } else if (dioVisible) {
    wake();
  }
}
onFrame((dt) => {
  if (!dioVisible) {
    return false;
  }
  const active = stepAll([dioV], dt);
  if (Math.abs(dioV.x - lastDioX) > 0.0005) {
    lastDioX = dioV.x;
    drawScene(dioV.x);
  }
  return active;
});
new IntersectionObserver((entries) => {
  for (const e of entries) {
    dioVisible = e.isIntersecting;
    dioPanda.vis = dioVisible;
    if (dioVisible) {
      wake();
    }
  }
}).observe(dio);
drawScene(0.6);

/* ---------- reveals (IntersectionObserver only, zero per-scroll reads) ---------- */
for (const h of $$(".h2")) {
  const text = h.textContent;
  h.setAttribute("aria-label", text);
  h.replaceChildren(...[...text].map((c, i) => {
    const span = document.createElement("span");
    span.className = "ch";
    span.setAttribute("aria-hidden", "true");
    span.style.setProperty("--i", i);
    span.textContent = c;
    return span;
  }));
}
const reveals = $$(".rv, .h2, .sec-head, #coloGrid");
const revealer = new IntersectionObserver((entries) => {
  for (const e of entries) {
    if (e.isIntersecting) {
      e.target.classList.add("in");
      revealer.unobserve(e.target);
    }
  }
}, { rootMargin: "0px 0px -6% 0px" });
reveals.forEach((el) => revealer.observe(el));

/* ---------- panda on the footer rule ---------- */
const peek = $("#peek");
const peekTilt = $(".pk-tilt", peek);
const peekHop = $(".pk-hop", peek);
const peekRot = S(0, 130, 14);
let lastPeekRot = "";
const peekPanda = Panda($("#peekPanda"), {
  max: 5.5,
  extra(dt, dx, dy) {
    const close = Math.hypot(dx, dy) < 320;
    peekRot.t = clamp(dx / 28, -11, 11) * (close ? 1 : 0.4);
    peekPanda.perkSide(close && dx < 70, close && dx > -70);
    const active = stepAll([peekRot], dt);
    const r = peekRot.x.toFixed(2);
    if (r !== lastPeekRot) {
      lastPeekRot = r;
      peekTilt.setAttribute("transform", `rotate(${r} 128 228)`);
    }
    return active;
  },
});
new IntersectionObserver((entries) => {
  for (const e of entries) {
    peekPanda.vis = e.isIntersecting;
    if (peekPanda.vis) {
      peekPanda.measure();
      wake();
    }
  }
}).observe(peek);
function peekBounce() {
  peekPanda.happy(700);
  peekPanda.flick(10);
  if (reduce) {
    return;
  }
  peekHop.animate([
    { transform: "none" },
    { transform: "translateY(8px) scale(1.08, .9)", offset: 0.15 },
    { transform: "translateY(-48px) scale(.95, 1.06)", offset: 0.45 },
    { transform: "translateY(4px) scale(1.04, .96)", offset: 0.75 },
    { transform: "none" },
  ], { duration: 600, easing: "cubic-bezier(.3,.7,.4,1)" });
}
peek.addEventListener("click", peekBounce);
peek.addEventListener("keydown", (e) => {
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    peekBounce();
  }
});
copyHooks.push(peekBounce);

/* ---------- scroll choreography (pure cached arithmetic, ZERO layout reads) ---------- */
const topbar = $(".topbar");
const bands = $$(".slab").filter((b) => !b.closest(".hero-copy") && b.id !== "modes");
const outline = $("#outline");
const dock = $("#secDock");
const dockLinks = $$("a", dock);
const knob = $(".knob", dock);
const sections = ["hero", "bench", "try", "spec", "install"].map((id) => document.getElementById(id));
let activeSection = "";
let topInv = null;
let dockInv = null;
let lastFill = "";

const L = { vh: innerHeight, max: 0, bands: [], sections: [], rowsTop: 0, rowsH: 1, outlineTop: 0 };
function measureLayout() {
  const sy = scrollY;
  L.vh = innerHeight;
  L.max = Math.max(0, document.documentElement.scrollHeight - L.vh);
  L.bands = bands.map((b) => {
    const r = b.getBoundingClientRect();
    return [r.top + sy, r.bottom + sy];
  });
  L.sections = sections.map((s) => ({ id: s.id, top: s.getBoundingClientRect().top + sy }));
  const rr = rowsEl.getBoundingClientRect();
  L.rowsTop = rr.top + sy;
  L.rowsH = Math.max(1, rr.height);
  L.outlineTop = outline.getBoundingClientRect().top + sy;
  bench.trackW = track0.clientWidth;
  peekPanda.measure();
}

function placeKnob() {
  const on = $("a.on", dock);
  if (!on) {
    return;
  }
  knob.style.width = `${on.offsetWidth}px`;
  knob.style.transform = `translate3d(${on.offsetLeft - 4}px,0,0)`;
}
function setActive(id) {
  if (id === activeSection) {
    return;
  }
  activeSection = id;
  dockLinks.forEach((a) => a.classList.toggle("on", a.dataset.sec === id));
  requestAnimationFrame(placeKnob);
}
dock.addEventListener("transitionend", (e) => {
  if (e.propertyName === "max-width") {
    placeKnob();
  }
});

const overBand = (docY) => L.bands.some(([top, bot]) => top <= docY && bot >= docY);

let ticking = false;
function onScroll() {
  ticking = false;
  const sy = scrollY;
  const vh = L.vh;

  const nextTop = overBand(sy + 28);
  if (nextTop !== topInv) {
    topInv = nextTop;
    topbar.classList.toggle("inv", nextTop);
  }
  const nextDock = overBand(sy + vh - 40);
  if (nextDock !== dockInv) {
    dockInv = nextDock;
    dock.classList.toggle("inv", nextDock);
  }

  if (D.vis) {
    const nextCol = clamp(sy / (vh * 0.75), 0, 1);
    if (Math.abs(nextCol - D.collapse) > 0.001) {
      D.collapse = nextCol;
      wake();
    }
  }

  if (dioVisible) {
    const p = (sy + vh * 0.55 - L.rowsTop) / L.rowsH;
    const s = clamp(Math.floor(p * 5), 0, 4);
    scene(s, clamp(p * 5 - s, 0, 1));
  }

  const orTop = L.outlineTop - sy;
  if (orTop < vh + 100 && orTop > -vh) {
    const fill = `${(clamp((vh - orTop) / (vh * 0.7), 0, 1) * 100).toFixed(1)}%`;
    if (fill !== lastFill) {
      lastFill = fill;
      outline.style.setProperty("--fill", fill);
    }
  }

  const probe = sy + vh * 0.45;
  let current = "hero";
  for (const sec of L.sections) {
    if (sec.top <= probe) {
      current = sec.id;
    }
  }
  if (sy >= L.max - 4) {
    current = "install";
  }
  setActive(current);
}

addEventListener("scroll", () => {
  if (!ticking) {
    ticking = true;
    requestAnimationFrame(onScroll);
  }
}, { passive: true });

let resizeTimer = 0;
function relayout() {
  layoutDeck();
  measureLayout();
  if (!bench.racing) {
    placeGlider(lastGliderFrac);
  }
  onScroll();
  placeKnob();
}
addEventListener("resize", () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(relayout, 120);
}, { passive: true });
document.fonts?.ready.then(relayout);
addEventListener("load", relayout, { once: true });
setActive("hero");
measureLayout();
onScroll();

/* ---------- quick jump ---------- */
const pal = $("#pal");
const palInput = $("#palIn");
const palList = $("#palList");
const go = (id) => document.getElementById(id)?.scrollIntoView({ behavior: reduce ? "auto" : "smooth" });
const visit = (href) => { window.location.href = href; };
const COMMANDS = [
  { t: "bench", k: "1", f: () => go("bench") },
  { t: "try", k: "2", f: () => go("try") },
  { t: "spec", k: "3", f: () => go("spec") },
  { t: "install", k: "4", f: () => go("install") },
  { t: "replay bench", k: "r", f: () => { go("bench"); runRace(); } },
  { t: "invert colors", k: "d", f: () => toggleTheme() },
  { t: "shuffle format deck", k: "", f: () => { go("hero"); setTimeout(() => bringFront(D.order[0], "cmd"), 260); } },
  { t: "copy install command", k: "", f: () => copyText($("#heroTerm .copy"), heroCmd.dataset.fullCmd || heroCmd.textContent) },
  { t: "playground", k: "", f: () => visit("./playground.html") },
  { t: "benchmarks", k: "", f: () => visit("./benchmarks.html") },
  { t: "compatibility", k: "", f: () => visit("./dashboard.html") },
  { t: "install guide", k: "", f: () => visit("./install.html") },
  { t: "github", k: "", f: () => visit("https://github.com/weavon/weavon") },
];
let palSelected = 0;
let palItems = [];
function palRender() {
  const q = palInput.value.trim().toLowerCase();
  palItems = COMMANDS.filter((c) => !q || c.t.includes(q));
  palSelected = Math.min(palSelected, Math.max(0, palItems.length - 1));
  palList.replaceChildren(...palItems.map((c, i) => {
    const li = document.createElement("li");
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "option");
    b.setAttribute("aria-selected", i === palSelected ? "true" : "false");
    const label = document.createElement("span");
    label.textContent = c.t;
    const key = document.createElement("kbd");
    key.textContent = c.k;
    b.append(label, key);
    b.addEventListener("click", () => palRun(c));
    b.addEventListener("mousemove", () => {
      if (palSelected !== i) {
        palSelected = i;
        palRender();
      }
    });
    li.append(b);
    return li;
  }));
}
function palOpen() {
  if (pal.open) {
    return;
  }
  palInput.value = "";
  palSelected = 0;
  palRender();
  pal.showModal();
  palInput.focus();
}
function palRun(c) {
  pal.close();
  c.f();
}
palInput.addEventListener("input", () => {
  palSelected = 0;
  palRender();
});
palInput.addEventListener("keydown", (e) => {
  const count = Math.max(1, palItems.length);
  if (e.key === "ArrowDown") {
    e.preventDefault();
    palSelected = (palSelected + 1) % count;
    palRender();
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    palSelected = (palSelected - 1 + count) % count;
    palRender();
  } else if (e.key === "Enter" && palItems[palSelected]) {
    e.preventDefault();
    palRun(palItems[palSelected]);
  }
});
pal.addEventListener("click", (e) => {
  if (e.target === pal) {
    pal.close();
  }
});
$("#palBtn").addEventListener("click", palOpen);
addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    if (pal.open) {
      pal.close();
    } else {
      palOpen();
    }
    return;
  }
  const tag = (e.target.tagName || "").toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select" || e.target.isContentEditable || e.metaKey || e.ctrlKey || e.altKey || pal.open) {
    return;
  }
  const jumps = { 0: "hero", 1: "bench", 2: "try", 3: "spec", 4: "install" };
  if (jumps[e.key]) {
    e.preventDefault();
    go(jumps[e.key]);
  } else if (e.key === "/") {
    e.preventDefault();
    palOpen();
  } else if (e.key === "r") {
    go("bench");
    runRace();
  } else if (e.key === "d") {
    toggleTheme();
  }
});
