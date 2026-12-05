// Homepage behavior: the hero deck of format sheets, the benchmark race, the
// live converter, the spec diorama, the installers, the panda on the footer
// rule, the loom thread, the section dock, quick jump, and the cursor.
// The page renders in full without this script. It only animates and switches
// what the HTML already holds.

import { copyText, selectTab, toggleTheme } from "./app.js";

const $ = (selector, scope = document) => scope.querySelector(selector);
const $$ = (selector, scope = document) => [...scope.querySelectorAll(selector)];
const NS = "http://www.w3.org/2000/svg";
const root = document.documentElement;
const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
const fine = matchMedia("(pointer: fine)").matches && !reduce;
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

/* ---------- springs: x, velocity, target, stiffness k, damping d ---------- */
const S = (v, k, d) => ({ x: v, v: 0, t: v, k, d });
function stepS(s, dt) {
  s.v += (-s.k * (s.x - s.t) - s.d * s.v) * dt;
  s.x += s.v * dt;
}
function stepAll(list, dt) {
  const h = dt / 2;
  for (let n = 0; n < 2; n++) {
    for (const s of list) {
      stepS(s, h);
    }
  }
}
const LOOPS = [];
let lastFrame = 0;
const onFrame = (fn) => LOOPS.push(fn);
function frameLoop(now) {
  const dt = lastFrame ? Math.min(1 / 30, (now - lastFrame) / 1000) : 1 / 60;
  lastFrame = now;
  for (const fn of LOOPS) {
    fn(dt, now);
  }
  requestAnimationFrame(frameLoop);
}

/* ---------- the normal panda face: eye glints follow the pointer, ears wiggle ---------- */
const pointer = { x: innerWidth * 0.72, y: innerHeight * 0.36 };
addEventListener("pointermove", (e) => {
  pointer.x = e.clientX;
  pointer.y = e.clientY;
}, { passive: true });
const PANDAS = [];
function Panda(g, options = {}) {
  const glints = $$(".np-glint", g);
  const ears = $$(".np-ear-g", g).map((el) => ({ el, side: el.dataset.ear === "l" ? -1 : 1, px: el.dataset.px, py: el.dataset.py, s: S(0, 260, 9) }));
  const p = { g, gx: S(0, 150, 17), gy: S(0, 150, 17), look: null, max: options.max || 5 };
  p.blink = () => {
    g.classList.add("blink");
    setTimeout(() => g.classList.remove("blink"), 130);
  };
  p.happy = (ms) => {
    g.classList.add("happy");
    clearTimeout(p.ht);
    p.ht = setTimeout(() => g.classList.remove("happy"), ms || 600);
  };
  p.flick = (a) => ears.forEach((ear) => { ear.s.v += ear.side * a * 25; });
  p.perk = (on) => ears.forEach((ear) => { ear.s.t = on ? ear.side * 9 : 0; });
  p.perkSide = (left, right) => ears.forEach((ear) => { ear.s.t = (ear.side < 0 ? left : right) ? ear.side * 9 : 0; });
  p.render = () => {
    const shift = `translate(${p.gx.x.toFixed(2)} ${p.gy.x.toFixed(2)})`;
    glints.forEach((c) => c.setAttribute("transform", shift));
    ears.forEach((ear) => ear.el.setAttribute("transform", `rotate(${ear.s.x.toFixed(2)} ${ear.px} ${ear.py})`));
  };
  p.update = (dt) => {
    const r = g.getBoundingClientRect();
    if (r.bottom < -40 || r.top > innerHeight + 40) {
      return;
    }
    const target = p.look ? p.look() : pointer;
    const dx = target.x - (r.left + r.width / 2);
    const dy = target.y - (r.top + r.height * 0.55);
    const d = Math.hypot(dx, dy) || 1;
    const m = Math.min(1, d / 140) * p.max;
    p.gx.t = (dx / d) * m;
    p.gy.t = (dy / d) * m;
    options.extra?.(dt, dx, dy);
    stepAll([p.gx, p.gy, ...ears.map((ear) => ear.s)], dt);
    p.render();
  };
  p.render();
  PANDAS.push(p);
  return p;
}
onFrame((dt) => PANDAS.forEach((p) => p.update(dt)));
if (!reduce) {
  (function blinker() {
    PANDAS.forEach((p) => {
      if (Math.random() < 0.5) {
        setTimeout(p.blink, Math.random() * 900);
      }
    });
    setTimeout(blinker, 2400 + Math.random() * 2000);
  })();
  requestAnimationFrame(frameLoop);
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

/* ---------- typewriter ---------- */
const typeTimers = new WeakMap();
function typeInto(el, text) {
  clearInterval(typeTimers.get(el));
  el.dataset.fullCmd = text;
  if (reduce) {
    el.textContent = text;
    return;
  }
  let i = 0;
  el.textContent = "";
  const timer = setInterval(() => {
    i += 2;
    el.textContent = text.slice(0, i);
    if (i >= text.length) {
      clearInterval(timer);
    }
  }, 12);
  typeTimers.set(el, timer);
}

/* ---------- installers: the commands live in data-cmd and data-pd ---------- */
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
setTimeout(() => typeInto(heroCmd, heroCmd.textContent), 700);

/* ---------- hero: five folded sheets on damped springs ---------- */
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
const D = { order: [0, 1, 2, 3, 4], spread: S(1, 110, 15), inside: false, px: CX, py: CY, ds: 1, drag: null, vis: true, collapse: 0, boostUntil: 0 };
const SS = $$(".sheet", deck).map((el, i) => {
  const s = {
    el, i, f: el.dataset.f, slot: -1, pend: i, pendAt: performance.now() + 240 + i * 80,
    x: S(0, 170, 19), y: S(70, 170, 19), a: S(0, 170, 19), rx: S(0, 140, 15), ry: S(0, 140, 15), sc: S(0.92, 240, 17), fl: S(0, 110, 12), lift: S(0, 200, 18),
  };
  s.all = [s.x, s.y, s.a, s.rx, s.ry, s.sc, s.fl, s.lift];
  el.style.zIndex = 10 - i;
  return s;
});
function deckTargets(now) {
  const sp = D.spread.x;
  const col = D.collapse;
  for (const s of SS) {
    if (s.pend != null && now >= s.pendAt) {
      s.slot = s.pend;
      s.pend = null;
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
}
function renderDeck() {
  for (const s of SS) {
    s.el.style.transform = `translate3d(${s.x.x.toFixed(2)}px,${(s.y.x + s.lift.x).toFixed(2)}px,0) rotate(${s.a.x.toFixed(3)}deg) perspective(1100px) rotateX(${s.rx.x.toFixed(2)}deg) rotateY(${(s.ry.x + s.fl.x).toFixed(2)}deg) scale(${s.sc.x.toFixed(4)})`;
  }
  floorEl.style.setProperty("--fs", (0.72 + 0.34 * D.spread.x * (1 - D.collapse)).toFixed(3));
}
function deckSnap() {
  deckTargets(performance.now() + 1e5);
  SS.forEach((s) => s.all.forEach((q) => { q.x = q.t; q.v = 0; }));
  renderDeck();
}
onFrame((dt, now) => {
  if (!D.vis) {
    return;
  }
  D.collapse = clamp(scrollY / (innerHeight * 0.75), 0, 1);
  D.spread.t = (D.inside ? 1.3 : 1) * (now < D.boostUntil ? 1.16 : 1);
  deckTargets(now);
  const list = [D.spread];
  SS.forEach((s) => list.push(...s.all));
  stepAll(list, dt);
  for (const s of SS) {
    if (s.fl.t >= 360 && Math.abs(s.fl.x - s.fl.t) < 0.05 && Math.abs(s.fl.v) < 0.05) {
      s.fl.t %= 360;
      s.fl.x = s.fl.t;
    }
  }
  renderDeck();
  stepFx(dt);
});
new IntersectionObserver((entries) => entries.forEach((e) => { D.vis = e.isIntersecting; })).observe($("#hero"));

/* live ticker: the numbers live in the data of each format button */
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
    const e = reduce ? 1 : easeOut(Math.min(1, (now - t0) / 520));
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
      s.pendAt = now + k * 50;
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
  burst(CX, CY - SH / 2 + 14, why === "copy" ? 20 : 30);
}
function wiggle() {
  const front = SS[D.order[0]];
  front.a.v += 140;
  front.sc.v += 0.8;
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
  const r = deckBox.getBoundingClientRect();
  return { x: (e.clientX - r.left) / D.ds, y: (e.clientY - r.top) / D.ds };
}
deckBox.addEventListener("pointermove", (e) => {
  const p = deckPoint(e);
  D.px = p.x;
  D.py = p.y;
  D.inside = e.pointerType !== "touch";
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
});
deckBox.addEventListener("pointerleave", () => { D.inside = false; });
for (const s of SS) {
  s.el.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || D.drag) {
      return;
    }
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
    [s.x, s.y].forEach((q) => { q.k = 170; q.d = 19; });
    s.sc.t = 1;
    const moved = g.moved > 6;
    if (e.type === "pointercancel" && !moved) {
      D.order.forEach((si, k) => { SS[si].el.style.zIndex = 10 - k; });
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

/* the install box: hover ripples the stack, copy turns it */
$("#heroTerm").addEventListener("pointerenter", () => {
  if (reduce) {
    return;
  }
  D.boostUntil = performance.now() + 520;
  D.order.forEach((si, k) => setTimeout(() => {
    SS[si].y.v -= 150 + k * 30;
    SS[si].a.v += (k % 2 ? 1 : -1) * 40;
  }, k * 45));
});
copyHooks.push((button) => {
  if (button.closest("#heroTerm")) {
    bringFront(D.order[0], "copy");
  }
});

/* origami confetti: diamonds and folded corners with gravity, drag and flutter */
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
    FX.push({ x: bx + (Math.random() - 0.5) * 60 * k, y: by, vx: Math.cos(ang) * sp, vy: Math.sin(ang) * sp, r: Math.random() * 6.28, vr: (Math.random() - 0.5) * 14, s: (3 + Math.random() * 4) * k, life: 1.1 + Math.random() * 0.8, ph: Math.random() * 6.28, kind: i % 3 });
  }
}
function stepFx(dt) {
  if (!FX.length && !fxDirty) {
    return;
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
    ctx.globalAlpha = clamp(p.life / 0.45, 0, 1);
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
}
function layoutDeck() {
  D.ds = deckBox.clientWidth / 620;
  deck.style.setProperty("--ds", D.ds.toFixed(4));
  sizeFx();
}
layoutDeck();
addEventListener("resize", layoutDeck);
if (reduce) {
  deckSnap();
}

/* ---------- bench: the race data lives in data-bench ---------- */
const benchEl = $("#bench");
const BENCH = JSON.parse(benchEl.dataset.bench);
const wl = $("#wl");
const lanesEl = $("#lanes");
const ro = $("#ro");
const roLbl = $("#roLbl");
const benchNote = $("#benchNote");
const lanes = $$(".lane", lanesEl);
const glider = $(".glider", lanesEl);
const glBody = $(".gl-body", glider);
const glSpark = $(".gl-spark", glider);
const bench = { mode: "time", w: Number($('[aria-checked="true"]', wl).dataset.i), run: 0, seen: false, racing: false };
const UNIT = { time: " ms", rss: " MiB", size: " MB" };
const NOTE = { time: "median wall time · 1 MB input · Apple Silicon", rss: "peak resident memory · 1 MB input · Apple Silicon", size: "stripped ARM64 binary" };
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
function landGlider() {
  glider.classList.remove("go");
  if (reduce) {
    return;
  }
  glSpark.animate([{ transform: "scale(.3)" }, { transform: "scale(1.2)", offset: 0.5 }, { transform: "scale(1.7)", strokeWidth: "0px" }], { duration: 560, easing: "cubic-bezier(.22,1,.36,1)" });
  glBody.animate([
    { transform: "none" },
    { transform: "translate(3px,-7px) rotate(-9deg)", offset: 0.3 },
    { transform: "translate(-1px,2px) rotate(3deg)", offset: 0.6 },
    { transform: "translate(0,-1px) rotate(-1deg)", offset: 0.82 },
    { transform: "none" },
  ], { duration: 780, easing: "cubic-bezier(.3,.7,.4,1)" }).onfinish = () => {
    if (bench.racing) {
      glider.classList.add("idle");
    }
  };
}
/* measurement ruler: hover the lanes to read a value and its ratio to weavon */
const mrule = document.createElement("div");
mrule.className = "mrule";
mrule.setAttribute("aria-hidden", "true");
const mLabel = document.createElement("span");
mrule.append(mLabel);
lanesEl.append(mrule);
lanesEl.addEventListener("pointermove", (e) => {
  const tr = $(".track", lanes[0]).getBoundingClientRect();
  const lr = lanesEl.getBoundingClientRect();
  if (e.clientX < tr.left - 8 || e.clientX > tr.right + 8) {
    lanesEl.classList.remove("meas");
    return;
  }
  const x = clamp(e.clientX, tr.left, tr.right);
  const vals = values();
  const max = Math.max(...vals.filter((v) => v != null));
  const v = ((x - tr.left) / tr.width) * max;
  mLabel.textContent = `${fmt(v, bench.mode === "rss" ? 1 : 2)}${UNIT[bench.mode]} · ${fmt(v / vals[0], 1)}× weavon`;
  const lx = x - lr.left;
  mrule.style.transform = `translateX(${lx.toFixed(1)}px)`;
  const w = mLabel.offsetWidth;
  mLabel.style.transform = `translateX(${clamp(-w / 2, -lx, lr.width - lx - w).toFixed(1)}px)`;
  lanesEl.classList.add("meas");
});
lanesEl.addEventListener("pointerleave", () => lanesEl.classList.remove("meas"));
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
  const vals = values();
  const max = Math.max(...vals.filter((v) => v != null));
  const unit = UNIT[bench.mode];
  const dec = bench.mode === "rss" ? 1 : 2;
  const target = ratio(bench.w, bench.mode);
  roLbl.textContent = LABEL[bench.mode];
  benchNote.textContent = NOTE[bench.mode];
  const plan = vals.map((v) => (v == null ? null : { v, pct: (v / max) * 100, dur: bench.mode === "time" ? Math.max(160, (v / max) * 2600) : 1300 }));
  glider.classList.remove("go", "idle");
  lanes.forEach((lane, i) => {
    lane.classList.remove("done");
    lane.classList.toggle("na", plan[i] == null);
    $(".lbar", lane).style.width = "0";
    $(".val", lane).textContent = plan[i] == null ? "n/a" : `0${unit}`;
  });
  glider.style.left = "0%";
  if (reduce || instant) {
    lanes.forEach((lane, i) => {
      if (!plan[i]) {
        return;
      }
      $(".lbar", lane).style.width = `max(2px, ${plan[i].pct}%)`;
      $(".val", lane).textContent = fmt(plan[i].v, dec) + unit;
      lane.classList.add("done");
    });
    glider.style.left = `${plan[0].pct}%`;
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
      $(".lbar", lane).style.width = raw === 0 ? "0" : `max(2px, ${p.pct * k}%)`;
      $(".val", lane).textContent = fmt(p.v * k, dec) + unit;
      if (i === 0) {
        glider.style.left = `${p.pct * k}%`;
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
    const rk = easeOut(Math.min(1, elapsed / 1100));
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
new IntersectionObserver((entries, observer) => entries.forEach((e) => {
  if (e.isIntersecting && !bench.seen) {
    bench.seen = true;
    runRace();
    observer.disconnect();
  }
}), { threshold: 0.35 }).observe(lanesEl);

/* ---------- try: the pipeline and the live WebAssembly converter ---------- */
const pipeFx = $("#pipeFx");
let lastPacket = 0;
function ping(id) {
  const n = $(id);
  n.classList.remove("ping");
  void n.getBoundingClientRect();
  n.classList.add("ping");
}
function packet() {
  const now = performance.now();
  if (reduce || now - lastPacket < 110) {
    return;
  }
  lastPacket = now;
  const c = spawn("circle", { r: 4, class: "pkt" }, pipeFx);
  c.animate([
    { transform: "translate(146px,25px) scale(0)" },
    { transform: "translate(162px,25px) scale(1)", offset: 0.06 },
    { transform: "translate(300px,25px) scale(1)", offset: 0.42 },
    { transform: "translate(320px,25px) scale(1.9)", offset: 0.5 },
    { transform: "translate(340px,25px) scale(1)", offset: 0.58 },
    { transform: "translate(478px,25px) scale(1)", offset: 0.94 },
    { transform: "translate(496px,25px) scale(0)" },
  ], { duration: 1100, easing: "linear" }).onfinish = () => c.remove();
  ping("#nIn");
  setTimeout(() => ping("#nAst"), 540);
  setTimeout(() => ping("#nOut"), 1040);
}
const tryTabs = $("#tryTabs");
const tryCmd = $("#tryCmd");
onTab(tryTabs, (tab) => {
  typeInto(tryCmd, $(`#${tab.getAttribute("aria-controls")}`).dataset.cmd);
  packet();
});
new IntersectionObserver((entries, observer) => entries.forEach((e) => {
  if (e.isIntersecting) {
    packet();
    setTimeout(() => {
      lastPacket = 0;
      packet();
    }, 480);
    observer.disconnect();
  }
}), { threshold: 0.6 }).observe($("#pipe"));

/* A small Markdown renderer gives an instant preview until the WebAssembly module is ready. */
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
  } catch (error) {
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
for (const type of ["pointerenter", "focusin", "touchstart"]) {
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

/* ---------- spec: the pandoc and weavon command lines ---------- */
const MODES = JSON.parse($("#modes").dataset.modes);
const modeBody = $("#modeBody");
bindRadios($('[data-seg="mode"]'), (k) => {
  modeBody.replaceChildren(...MODES[k].map(([cmd, result], i) => {
    const line = document.createElement("div");
    line.className = "mline";
    line.style.animationDelay = `${i * 70}ms`;
    const code = document.createElement("code");
    code.textContent = cmd;
    const out = document.createElement("span");
    out.className = "r";
    out.textContent = result;
    line.append(code, out);
    return line;
  }));
});

/* ---------- spec: the diorama follows the rows ---------- */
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
const dioPanda = Panda($("#dioPanda"), { max: 5 });
dioPanda.look = () => {
  const target = LOOK[Math.max(0, stage)] || braceAt;
  const pt = dio.createSVGPoint();
  pt.x = target[0];
  pt.y = target[1];
  const out = pt.matrixTransform(dio.getScreenCTM());
  return { x: out.x, y: out.y };
};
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
const dioV = S(0.6, 70, 15);
let dioVisible = false;
function scene(s, t) {
  dioV.t = s + t;
  if (reduce) {
    drawScene(dioV.t);
  }
}
onFrame((dt) => {
  if (dioVisible) {
    stepAll([dioV], dt);
    drawScene(dioV.x);
  }
});
new IntersectionObserver((entries) => entries.forEach((e) => { dioVisible = e.isIntersecting; })).observe(dio);
drawScene(0.6);

/* ---------- reveals: transform only, so every word stays visible ---------- */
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
const revealer = new IntersectionObserver((entries) => entries.forEach((e) => {
  if (e.isIntersecting) {
    e.target.classList.add("in");
    revealer.unobserve(e.target);
  }
}), { rootMargin: "0px 0px -8% 0px" });
reveals.forEach((el) => revealer.observe(el));
function revealPassed() {
  for (const el of reveals) {
    if (!el.classList.contains("in") && el.getBoundingClientRect().top < innerHeight * 0.92) {
      el.classList.add("in");
      revealer.unobserve(el);
    }
  }
}

/* ---------- the panda on the footer rule ---------- */
const peek = $("#peek");
const peekTilt = $(".pk-tilt", peek);
const peekHop = $(".pk-hop", peek);
const peekRot = S(0, 110, 10);
const peekPanda = Panda($("#peekPanda"), {
  max: 5.5,
  extra(dt, dx, dy) {
    const close = Math.hypot(dx, dy) < 320;
    peekRot.t = clamp(dx / 28, -11, 11) * (close ? 1 : 0.4);
    peekPanda.perkSide(close && dx < 70, close && dx > -70);
    stepAll([peekRot], dt);
    peekTilt.setAttribute("transform", `rotate(${peekRot.x.toFixed(2)} 128 228)`);
  },
});
function peekBounce() {
  peekPanda.happy(800);
  peekPanda.flick(10);
  if (reduce) {
    return;
  }
  peekHop.animate([
    { transform: "none" },
    { transform: "translateY(8px) scale(1.08, .9)", offset: 0.15 },
    { transform: "translateY(-56px) scale(.95, 1.06)", offset: 0.45 },
    { transform: "translateY(4px) scale(1.04, .96)", offset: 0.75 },
    { transform: "none" },
  ], { duration: 720, easing: "cubic-bezier(.3,.7,.4,1)" });
}
peek.addEventListener("click", peekBounce);
peek.addEventListener("keydown", (e) => {
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    peekBounce();
  }
});
copyHooks.push(peekBounce);

/* ---------- loom thread ---------- */
const thread = $("#thread");
const tPath = $("#tPath");
const tGhost = $("#tGhost");
const tKnots = $("#tKnots");
const TH = { len: 0, ys: [], knots: [], N: 700, mtop: 0 };
function lengthAtY(y) {
  let lo = 0;
  let hi = TH.N;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (TH.ys[mid] < y) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  return (TH.len * lo) / TH.N;
}
function buildThread() {
  const main = $("main");
  const mtop = main.getBoundingClientRect().top + scrollY;
  const width = document.documentElement.clientWidth;
  const coloTop = $("#coloGrid").getBoundingClientRect().top + scrollY - mtop;
  const height = Math.ceil(coloTop + 40);
  thread.setAttribute("viewBox", `0 0 ${width} ${height}`);
  thread.style.height = `${height}px`;
  const wrap = $(".splash .hw");
  const content = wrap.getBoundingClientRect().left + parseFloat(getComputedStyle(wrap).paddingLeft);
  const xL = Math.max(10, Math.round(content * 0.5));
  const xR = width - xL;
  const ys = ["bench", "try", "spec", "install"].map((id) => document.getElementById(id).getBoundingClientRect().top + scrollY - mtop);
  const y0 = 88;
  const span = Math.min(150, innerHeight * 0.16);
  let d = `M${xL} ${y0}`;
  let side = xL;
  const knots = [{ x: xL, y: y0, label: "" }];
  ys.forEach((y, i) => {
    const other = side === xL ? xR : xL;
    d += `L${side} ${y - span}C${side} ${y} ${other} ${y} ${other} ${y + span}`;
    knots.push({ x: width / 2, y, label: `0${i + 1}` });
    side = other;
  });
  const endX = side === xL ? content : width - content;
  d += `L${side} ${coloTop - 36}Q${side} ${coloTop} ${endX} ${coloTop}`;
  knots.push({ x: endX, y: coloTop, label: "" });
  tPath.setAttribute("d", d);
  tGhost.setAttribute("d", d);
  TH.len = tPath.getTotalLength();
  tPath.style.strokeDasharray = `${TH.len} ${TH.len + 10}`;
  TH.ys = [];
  let my = -1e9;
  for (let k = 0; k <= TH.N; k++) {
    my = Math.max(my, tPath.getPointAtLength((TH.len * k) / TH.N).y);
    TH.ys.push(my);
  }
  tKnots.replaceChildren();
  TH.knots = knots.map((knot) => {
    const g = spawn("g", { class: "knot", transform: `translate(${knot.x} ${knot.y})` }, tKnots);
    spawn("circle", { class: "kring", r: 12 }, g);
    spawn("circle", { class: "dot", r: 4.5 }, g);
    if (knot.label) {
      spawn("text", { x: 20, y: 4.5 }, g).textContent = knot.label;
    }
    return { g, at: lengthAtY(knot.y) };
  });
  TH.mtop = mtop;
  drawThread();
}
function drawThread() {
  if (!TH.len) {
    return;
  }
  const target = scrollY + innerHeight * 0.62 - TH.mtop;
  const atEnd = scrollY >= document.documentElement.scrollHeight - innerHeight - 4;
  const length = atEnd ? TH.len : lengthAtY(target);
  tPath.style.strokeDashoffset = (TH.len - length).toFixed(1);
  TH.knots.forEach((k) => k.g.classList.toggle("lit", length >= k.at - 1));
}

/* ---------- scroll choreography ---------- */
const topbar = $(".topbar");
const hero = $("#hero");
const unfurls = $$(".unfurl");
const bands = $$(".slab").filter((b) => !b.closest(".hero-copy") && b.id !== "modes");
const outline = $("#outline");
const dock = $("#secDock");
const dockLinks = $$("a", dock);
const knob = $(".knob", dock);
const sections = ["hero", "bench", "try", "spec", "install"].map((id) => document.getElementById(id));
let activeSection = "";
function placeKnob() {
  const on = $("a.on", dock);
  if (!on) {
    return;
  }
  knob.style.width = `${on.offsetWidth}px`;
  knob.style.transform = `translateX(${on.offsetLeft - 4}px)`;
}
function setActive(id) {
  if (id === activeSection) {
    return;
  }
  activeSection = id;
  dockLinks.forEach((a) => a.classList.toggle("on", a.dataset.sec === id));
  requestAnimationFrame(placeKnob);
  setTimeout(placeKnob, 520);
}
dock.addEventListener("transitionend", (e) => {
  if (e.propertyName === "max-width") {
    placeKnob();
  }
});
const overBand = (y) => bands.some((b) => {
  const r = b.getBoundingClientRect();
  return r.top <= y && r.bottom >= y;
});
let ticking = false;
function onScroll() {
  ticking = false;
  const sy = scrollY;
  const vh = innerHeight;
  const max = document.documentElement.scrollHeight - vh;
  topbar.classList.toggle("inv", overBand(28));
  dock.classList.toggle("inv", overBand(vh - 40));
  if (!reduce) {
    if (sy < vh * 1.3) {
      hero.style.setProperty("--sy", sy.toFixed(1));
    }
    for (const band of unfurls) {
      const r = band.getBoundingClientRect();
      const bp = clamp((vh - r.top) / (vh * 0.8), 0, 1);
      band.style.setProperty("--bi", `${((1 - bp) * 3.4).toFixed(2)}vw`);
      band.style.setProperty("--br", `${((1 - bp) * 40).toFixed(1)}px`);
    }
  }
  const rr = rowsEl.getBoundingClientRect();
  const p = (vh * 0.55 - rr.top) / rr.height;
  const s = clamp(Math.floor(p * 5), 0, 4);
  scene(s, clamp(p * 5 - s, 0, 1));
  const or = outline.getBoundingClientRect();
  outline.style.setProperty("--fill", `${(clamp((vh - or.top) / (vh * 0.7), 0, 1) * 100).toFixed(1)}%`);
  let current = "hero";
  sections.forEach((section) => {
    if (section.getBoundingClientRect().top <= vh * 0.45) {
      current = section.id;
    }
  });
  if (sy >= max - 4 || $("#faq").getBoundingClientRect().top <= vh * 0.45) {
    current = "install";
  }
  setActive(current);
  drawThread();
  revealPassed();
}
addEventListener("scroll", () => {
  if (!ticking) {
    ticking = true;
    requestAnimationFrame(onScroll);
  }
}, { passive: true });
let resizeTimer = 0;
function relayout() {
  buildThread();
  onScroll();
  placeKnob();
}
addEventListener("resize", () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(relayout, 120);
});
document.fonts?.ready.then(relayout);
addEventListener("load", relayout);
if (window.ResizeObserver) {
  let lastHeight = 0;
  new ResizeObserver(() => {
    const h = document.documentElement.scrollHeight;
    if (Math.abs(h - lastHeight) > 2) {
      lastHeight = h;
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(relayout, 120);
    }
  }).observe(document.body);
}
setActive("hero");
buildThread();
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
  { t: "faq", k: "", f: () => go("faq") },
  { t: "replay bench", k: "r", f: () => { go("bench"); runRace(); } },
  { t: "invert colors", k: "d", f: () => toggleTheme() },
  { t: "shuffle format deck", k: "", f: () => { go("hero"); setTimeout(() => bringFront(D.order[0], "cmd"), 300); } },
  { t: "copy install command", k: "", f: () => copyText($("#heroTerm .copy"), heroCmd.textContent) },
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
  root.classList.remove("cur-on");
  pal.showModal();
  palInput.focus();
}
function palRun(c) {
  pal.close();
  c.f();
}
pal.addEventListener("close", () => {
  if (fine) {
    root.classList.add("cur-on");
  }
});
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

/* ---------- precision cursor: damped springs, magnets, ink ripples ---------- */
if (fine) {
  root.classList.add("cur-on");
  const ring = $("#cur");
  const dot = $("#curDot");
  const CR = { x: S(-100, 380, 25), y: S(-100, 380, 25), w: S(28, 300, 21), h: S(28, 300, 21), r: S(14, 300, 24) };
  const CRL = [CR.x, CR.y, CR.w, CR.h, CR.r];
  let hoverEl = null;
  let onSheet = false;
  let outside = true;
  const MAG = ".nav a, .icon-btn, .kbd, .sec-dock a, .copy, .seg button, .tabs button, .brand, .switch";
  const mags = [];
  let magOn = null;
  addEventListener("pointermove", (e) => {
    const t = e.target;
    outside = false;
    root.classList.toggle("cur-text", Boolean(t.closest?.("textarea, input, iframe")));
    hoverEl = t.closest?.('a, button, summary, [role="button"]:not(.sheet)') ?? null;
    onSheet = Boolean(t.closest?.(".sheet"));
    const m = t.closest?.(MAG) ?? null;
    if (m !== magOn) {
      magOn = m;
      if (m && !mags.some((q) => q.el === m)) {
        mags.push({ el: m, x: S(0, 240, 13), y: S(0, 240, 13) });
      }
    }
    dot.style.transform = `translate(${e.clientX}px,${e.clientY}px)`;
  }, { passive: true });
  document.addEventListener("pointerleave", () => {
    outside = true;
    magOn = null;
  });
  addEventListener("pointerdown", (e) => {
    const c = document.createElement("div");
    const at = `translate(${e.clientX}px,${e.clientY}px)`;
    c.className = "ink-rip";
    c.style.transform = at;
    document.body.append(c);
    c.animate([{ transform: `${at} scale(.4)`, opacity: 1 }, { transform: `${at} scale(4.6)`, opacity: 0 }], { duration: 560, easing: "cubic-bezier(.22,1,.36,1)" }).onfinish = () => c.remove();
    CR.w.v -= 170;
    CR.h.v -= 170;
  }, { passive: true });
  onFrame((dt) => {
    let T = { x: pointer.x - 14, y: pointer.y - 14, w: 28, h: 28, r: 14 };
    if (outside) {
      T = { x: -100, y: -100, w: 28, h: 28, r: 14 };
    } else if (hoverEl) {
      const b = hoverEl.getBoundingClientRect();
      if (b.width < 420 && b.height < 130) {
        T = { x: b.left - 5, y: b.top - 5, w: b.width + 10, h: b.height + 10, r: Math.min(12, (b.height + 10) / 2) };
      }
    } else if (onSheet) {
      const z = D.drag ? 16 : 46;
      T = { x: pointer.x - z / 2, y: pointer.y - z / 2, w: z, h: z, r: z / 2 };
    }
    CR.x.t = T.x;
    CR.y.t = T.y;
    CR.w.t = T.w;
    CR.h.t = T.h;
    CR.r.t = T.r;
    stepAll(CRL, dt);
    ring.style.transform = `translate(${CR.x.x.toFixed(1)}px,${CR.y.x.toFixed(1)}px)`;
    ring.style.width = `${Math.max(4, CR.w.x).toFixed(1)}px`;
    ring.style.height = `${Math.max(4, CR.h.x).toFixed(1)}px`;
    ring.style.borderRadius = `${Math.max(2, CR.r.x).toFixed(1)}px`;
    for (let i = mags.length - 1; i >= 0; i--) {
      const q = mags[i];
      if (q.el === magOn) {
        const r = q.el.getBoundingClientRect();
        q.x.t = clamp((pointer.x - (r.left + r.width / 2)) * 0.22, -7, 7);
        q.y.t = clamp((pointer.y - (r.top + r.height / 2)) * 0.3, -5, 5);
      } else {
        q.x.t = 0;
        q.y.t = 0;
      }
      stepAll([q.x, q.y], dt);
      if (q.el !== magOn && Math.abs(q.x.x) < 0.05 && Math.abs(q.y.x) < 0.05 && Math.abs(q.x.v) < 0.5 && Math.abs(q.y.v) < 0.5) {
        q.el.style.transform = "";
        mags.splice(i, 1);
        continue;
      }
      q.el.style.transform = `translate(${q.x.x.toFixed(2)}px,${q.y.x.toFixed(2)}px)`;
    }
  });
}
