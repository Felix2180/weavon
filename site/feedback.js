import { clamp, isReduced, onFrame, onSettle, spring, stepSprings, wake } from "./physics.js";

const PASSIVE = { passive: true };
const WAVE_SEL = ".mega, .h2, .mast-h1, .studio-h1, .colo-word, #outline";
const RULES = [
  { sel: ".sec-head", edge: "bottom", soft: true, ready: (h) => getComputedStyle(h, "::after").transform === "none" },
  { sel: ".mast", edge: "bottom", soft: true },
  { sel: ".colo-rule, .colo-line", edge: "top" },
  { sel: ".article > section:not(.filter-bar)", edge: "top", outside: true },
];
const LETTER = { k: 360, d: 17, lift: 12, turn: 6 };
const STRING = { speed: 1100, k: 70, d: 8, smooth: 30, gap: 14, step: 1 / 240 };
const texts = [];
const rules = [];
const liveTexts = new Set();
const liveRules = new Set();
const fieldOf = new WeakMap();
let epoch = 1;
let grabbed = null;
let last = null;

function splitLetters(el) {
  const kids = [...el.children];
  if (kids.length) {
    return kids.every((k) => !k.children.length && [...k.textContent].length === 1) ? kids.filter((k) => k.textContent.trim()) : null;
  }
  const text = el.textContent.replace(/\s+/g, " ").trim();
  if (!text) return null;
  if (!el.closest("[aria-hidden='true']")) el.setAttribute("aria-label", text);
  const parts = [];
  text.split(" ").forEach((word, i) => {
    if (i) parts.push(" ");
    const w = document.createElement("span");
    w.className = "wv-w";
    w.setAttribute("aria-hidden", "true");
    for (const ch of word) {
      const s = document.createElement("span");
      s.className = "wv";
      if (el.id === "outline") s.dataset.letter = ch;
      s.textContent = ch;
      w.append(s);
    }
    parts.push(w);
  });
  el.replaceChildren(...parts);
  return [...el.querySelectorAll(".wv")];
}

function kern(t) {
  const el = t.el;
  const text = el.textContent.replace(/\s+/g, " ").trim();
  const chars = [...text];
  if (chars.filter((c) => c !== " ").length !== t.letters.length) return;
  const probe = (fill) => {
    const p = el.cloneNode(false);
    p.removeAttribute("id");
    p.style.cssText = "position:absolute;left:0;top:0;visibility:hidden;white-space:nowrap;width:max-content;max-width:none;animation:none;transition:none";
    fill(p);
    el.after(p);
    return p;
  };
  const run = probe((p) => { p.textContent = text; });
  const boxes = probe((p) => p.append(...chars.map((c) => {
    if (c === " ") return " ";
    const s = document.createElement("span");
    s.style.display = "inline-block";
    s.textContent = c;
    return s;
  })));
  const range = document.createRange();
  const node = run.firstChild;
  const runX = [];
  let offset = 0;
  for (const c of chars) {
    range.setStart(node, offset);
    range.setEnd(node, offset + c.length);
    runX.push(range.getBoundingClientRect().left);
    offset += c.length;
  }
  const spans = boxes.querySelectorAll("span");
  const size = parseFloat(getComputedStyle(el).fontSize) || 16;
  let li = 0;
  let prev = null;
  chars.forEach((c, i) => {
    if (c === " ") { prev = null; return; }
    const x = spans[li].getBoundingClientRect().left;
    if (prev) {
      const gap = (runX[i] - runX[i - 1]) - (x - prev);
      t.letters[li].node.style.marginLeft = Math.abs(gap) > 0.05 ? `${(gap / size).toFixed(4)}em` : "";
    }
    prev = x;
    li++;
  });
  run.remove();
  boxes.remove();
}

function measureText(t) {
  const sx = scrollX;
  const sy = scrollY;
  const box = t.el.getBoundingClientRect();
  t.box = [box.left + sx, box.top + sy, box.right + sx, box.bottom + sy];
  t.width = box.width;
  let sum = 0;
  for (const l of t.letters) {
    const r = l.node.getBoundingClientRect();
    l.x = r.left + r.width / 2 + sx;
    l.y = r.top + r.height / 2 + sy - l.lift.x;
    l.left = r.left - box.left;
    l.w = r.width;
    sum += r.width;
  }
  const size = parseFloat(getComputedStyle(t.el).fontSize) || 16;
  t.overhang = size * 0.2;
  t.lift = Math.min(LETTER.lift, size * 0.11);
  t.reach = Math.max(14, sum / t.letters.length) * 1.05;
  t.line = size * 0.9;
  t.epoch = epoch;
}

const running = (el) => el.getAnimations({ subtree: true }).some((a) => a.playState === "running");
const flat = (el) => /^(none|matrix\(1, 0, 0, 1, 0, 0\))$/.test(getComputedStyle(el).transform);

function arm(t) {
  if (running(t.el) || !t.letters.every((l) => flat(l.node))) return false;
  if (getComputedStyle(t.el).overflowY === "clip") t.el.style.overflow = "visible";
  t.el.classList.add("armed");
  t.armed = true;
  measureText(t);
  return true;
}

function feelText(t, px, py) {
  if (t.epoch !== epoch) measureText(t);
  const [left, top, right, bottom] = t.box;
  const pad = t.line * 0.35;
  if (px < left - t.reach || px > right + t.reach || py < top - pad || py > bottom + pad) {
    if (t.near) releaseText(t);
    return;
  }
  if (!t.armed && !arm(t)) return;
  t.near = true;
  for (const l of t.letters) {
    const dx = (px - l.x) / t.reach;
    const dy = Math.max(0, Math.abs(py - l.y) - t.line / 2) / t.line;
    const w = Math.exp(-dx * dx - dy * dy * 2);
    const on = w > 0.02;
    l.lift.t = on ? -t.lift * w : 0;
    l.turn.t = on ? -LETTER.turn * dx * w : 0;
  }
  liveTexts.add(t);
  wake();
}

function releaseText(t) {
  t.near = false;
  for (const l of t.letters) { l.lift.t = 0; l.turn.t = 0; }
  if (t.letters.some((l) => l.on)) { liveTexts.add(t); wake(); }
}

function paintLetter(l) {
  const s = l.node.style;
  if (!l.lift.x && !l.turn.x) {
    if (!l.on) return;
    s.transform = "";
    l.on = false;
    return;
  }
  l.on = true;
  s.transform = `translateY(${l.lift.x.toFixed(2)}px) rotate(${l.turn.x.toFixed(2)}deg)`;
}

export function fillOutline(el, share) {
  const t = fieldOf.get(el);
  if (!t) return;
  if (t.epoch !== epoch) measureText(t);
  for (const l of t.letters) {
    const cut = clamp(l.left + l.w - share * t.width, -t.overhang, l.w + t.overhang);
    l.node.style.setProperty("--cut", `${cut.toFixed(1)}px`);
  }
}

function stepText(t, dt) {
  let moving = false;
  for (const l of t.letters) {
    if (stepSprings(l.springs, dt)) moving = true;
    paintLetter(l);
  }
  return moving;
}

function settleText(t) {
  t.near = false;
  for (const l of t.letters) {
    for (const s of l.springs) { s.x = 0; s.t = 0; s.v = 0; }
    paintLetter(l);
  }
  liveTexts.delete(t);
}

function measureRule(r) {
  const b = r.host.getBoundingClientRect();
  r.x0 = b.left + scrollX;
  r.x1 = b.right + scrollX;
  r.y = (r.kind.edge === "top" ? b.top + 0.5 : b.bottom - 0.5) + scrollY;
  const n = clamp(Math.round((r.x1 - r.x0) / STRING.gap), 16, 120) + 1;
  r.ys = new Float32Array(n);
  r.vs = new Float32Array(n);
  r.pins = new Uint8Array(n);
  r.pins[0] = 1;
  r.pins[n - 1] = 1;
  r.gap = (r.x1 - r.x0) / (n - 1);
  const cross = r.host.querySelector(":scope > .colo-reg, :scope > .mast-in");
  if (cross) {
    const pseudo = cross.classList.contains("mast-in");
    const cs = getComputedStyle(cross, pseudo ? "::after" : null);
    if (cs.display !== "none" && (!pseudo || cs.content !== "none")) {
      const c = cross.getBoundingClientRect();
      const x = pseudo ? c.right - parseFloat(cs.right) - parseFloat(cs.width) / 2 : c.left + c.width / 2;
      const i = Math.round((x + scrollX - r.x0) / r.gap);
      if (i > 0 && i < n - 1) r.pins[i] = 1;
    }
  }
  r.amp = clamp((r.x1 - r.x0) * 0.05, 14, 36);
  r.epoch = epoch;
}

function wakeRule(r) {
  if (r.live) return;
  if (!r.strip) {
    r.strip = document.createElement("span");
    r.strip.className = r.kind.soft ? "pluck is-soft" : "pluck";
    r.strip.setAttribute("aria-hidden", "true");
    if (r.kind.outside) r.host.parentElement.append(r.strip);
    else r.host.prepend(r.strip);
  }
  r.strip.style.display = "block";
  r.strip.style.width = `${r.x1 - r.x0}px`;
  r.strip.style.transform = "";
  const o = r.strip.getBoundingClientRect();
  r.strip.style.transform = `translate(${r.x0 - o.left - scrollX}px, ${r.y - o.top - scrollY - 60}px)`;
  r.host.classList.add("is-plucked");
  r.live = true;
  r.strip.style.clipPath = "inset(59.5px 0)";
  liveRules.add(r);
  wake();
}

function stepRule(r, dt) {
  const { ys, vs, pins } = r;
  const n = ys.length;
  const c = (STRING.speed / r.gap) ** 2;
  const steps = Math.ceil(dt / STRING.step);
  const h = dt / steps;
  const cap = r.amp * 1.5;
  for (let s = 0; s < steps; s++) {
    for (let i = 1; i < n - 1; i++) {
      if (pins[i]) continue;
      const a = c * (ys[i - 1] + ys[i + 1] - 2 * ys[i]) + STRING.smooth * (vs[i - 1] + vs[i + 1] - 2 * vs[i]) - STRING.k * ys[i] - STRING.d * vs[i];
      vs[i] += a * h;
    }
    for (let i = 1; i < n - 1; i++) {
      if (!pins[i]) ys[i] = clamp(ys[i] + vs[i] * h, -cap, cap);
    }
    if (r.grab >= 0) {
      ys[r.grab] += (r.pull - ys[r.grab]) * 0.25;
      vs[r.grab] = 0;
    }
  }
  let peak = 0;
  let speed = 0;
  for (let i = 0; i < n; i++) {
    peak = Math.max(peak, Math.abs(ys[i]));
    speed = Math.max(speed, Math.abs(vs[i]));
  }
  if (r.grab < 0 && peak < 0.05 && speed < 1.5) {
    settleRule(r);
    return false;
  }
  const top = [];
  const bottom = [];
  for (let i = 0; i < n; i++) {
    const x = (i * r.gap).toFixed(1);
    top.push(`${x}px ${(59.5 + ys[i]).toFixed(2)}px`);
    bottom.push(`${x}px ${(60.5 + ys[i]).toFixed(2)}px`);
  }
  r.strip.style.clipPath = `polygon(${top.join(",")},${bottom.reverse().join(",")})`;
  return true;
}

function settleRule(r) {
  r.grab = -1;
  if (r.ys) { r.ys.fill(0); r.vs.fill(0); }
  if (!r.live) return;
  r.live = false;
  r.strip.style.display = "none";
  r.host.classList.remove("is-plucked");
  liveRules.delete(r);
}

function settleField() {
  for (const t of texts) settleText(t);
  for (const r of rules) settleRule(r);
  grabbed = null;
}

function measured(r) {
  if (!r.live && r.epoch !== epoch) measureRule(r);
  return r;
}

const spans = (r, px) => px > r.x0 && px < r.x1 && (!r.kind.ready || r.kind.ready(r.host));

function ruleAt(px, py, band) {
  return rules.find((r) => r.seen && Math.abs(py - measured(r).y) <= band && spans(r, px)) ?? null;
}

function nodeAt(r, px) {
  const i = clamp(Math.round((px - r.x0) / r.gap), 1, r.ys.length - 2);
  if (!r.pins[i]) return i;
  return r.pins[i + 1] ? i - 1 : i + 1;
}

function flick(px, py, now) {
  const dt = Math.max(8, now - last.t) / 1000;
  for (const r of rules) {
    if (!r.seen || (last.y - measured(r).y) * (py - r.y) >= 0 || !spans(r, px)) continue;
    const kick = clamp((py - last.y) / dt, -2400, 2400) * 0.35;
    const at = (px - r.x0) / r.gap;
    for (let i = Math.max(1, Math.floor(at - 4)); i <= Math.min(r.ys.length - 2, Math.ceil(at + 4)); i++) {
      if (!r.pins[i]) r.vs[i] += kick * Math.exp(-(((i - at) / 1.6) ** 2));
    }
    wakeRule(r);
  }
}

export function setupField() {
  if (!("IntersectionObserver" in window)) return;
  const stale = () => { epoch++; };
  const fontsReady = document.fonts?.ready ?? Promise.resolve();
  const chrome = (e) => e.target.closest?.("dialog, .float-dock, .topbar");

  const start = () => {
    for (const el of document.querySelectorAll(WAVE_SEL)) {
      const nodes = splitLetters(el);
      if (!nodes?.length) continue;
      const letters = nodes.map((node) => {
        const lift = spring(0, LETTER.k, LETTER.d);
        const turn = spring(0, LETTER.k, LETTER.d);
        return { node, lift, turn, springs: [lift, turn], on: false };
      });
      texts.push({ el, letters, near: false, armed: false, seen: false, epoch: 0 });
    }
    for (const kind of RULES) {
      for (const host of document.querySelectorAll(kind.sel)) {
        if (!kind.outside && matchMedia("(pointer: coarse)").matches) {
          const grip = document.createElement("span");
          grip.className = "rule-grip " + kind.edge;
          grip.setAttribute("aria-hidden", "true");
          host.append(grip);
        }
        rules.push({ host, kind, grab: -1, live: false, seen: false, epoch: 0 });
      }
    }
    const io = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        const item = fieldOf.get(entry.target);
        item.seen = entry.isIntersecting;
        if (item.seen && item.letters && !item.kerned && !item.el.matches(".mega, .h2")) {
          item.kerned = true;
          fontsReady.then(() => { kern(item); stale(); });
        }
        if (item.seen) continue;
        if (item.letters) settleText(item);
        else settleRule(item);
        if (grabbed === item) grabbed = null;
      }
    });
    for (const item of [...texts, ...rules]) {
      const el = item.el || item.host;
      fieldOf.set(el, item);
      io.observe(el);
    }
  };

  document.addEventListener("pointermove", (e) => {
    if (isReduced() || chrome(e)) {
      last = null;
      for (const t of texts) if (t.near) releaseText(t);
      return;
    }
    const px = e.pageX;
    const py = e.pageY;
    if (grabbed) {
      grabbed.pull = grabbed.amp * Math.tanh((py - grabbed.y) / grabbed.amp);
    } else if (last && e.pointerType !== "touch") {
      flick(px, py, e.timeStamp);
    }
    for (const t of texts) if (t.seen) feelText(t, px, py);
    last = { y: py, t: e.timeStamp };
  }, PASSIVE);

  document.addEventListener("pointerdown", (e) => {
    if (isReduced() || !e.isPrimary || e.button > 0 || chrome(e) || e.target.closest("a, button, input, textarea, [role=button]")) return;
    const px = e.pageX;
    const py = e.pageY;
    const r = ruleAt(px, py, e.pointerType === "touch" ? 16 : 8);
    if (r) {
      wakeRule(r);
      r.grab = nodeAt(r, px);
      r.pull = r.amp * Math.tanh((py - r.y) / r.amp);
      grabbed = r;
    }
    if (e.pointerType === "touch") for (const t of texts) if (t.seen) feelText(t, px, py);
  }, PASSIVE);

  const letGo = (e) => {
    if (grabbed) { grabbed.grab = -1; grabbed = null; }
    if (e.pointerType === "touch") for (const t of texts) if (t.near) releaseText(t);
  };
  window.addEventListener("pointerup", letGo, PASSIVE);
  window.addEventListener("pointercancel", letGo, PASSIVE);
  window.addEventListener("pointerout", (e) => {
    if (e.relatedTarget) return;
    last = null;
    for (const t of texts) if (t.near) releaseText(t);
  }, PASSIVE);
  document.addEventListener("selectstart", (e) => { if (grabbed) e.preventDefault(); });
  document.addEventListener("visibilitychange", () => { if (document.hidden) settleField(); });
  window.addEventListener("weavon:theme", () => { for (const r of liveRules) settleRule(r); });
  window.addEventListener("blur", settleField);
  window.addEventListener("resize", stale, PASSIVE);
  window.addEventListener("load", stale, { once: true });
  document.addEventListener("contentvisibilityautostatechange", stale, { capture: true, passive: true });
  if ("ResizeObserver" in window) new ResizeObserver(stale).observe(document.body);
  onSettle(settleField);

  onFrame((dt) => {
    if (!liveTexts.size && !liveRules.size) return false;
    for (const t of liveTexts) if (!stepText(t, dt)) liveTexts.delete(t);
    for (const r of liveRules) stepRule(r, dt);
    return liveTexts.size + liveRules.size > 0;
  });

  if (document.readyState === "complete") start();
  else document.addEventListener("DOMContentLoaded", start, { once: true });
}
