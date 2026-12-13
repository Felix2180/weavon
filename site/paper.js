import { clamp, isReduced, onFrame, onSettle, spring as S, stepSprings, wake } from "./physics.js";

const deg = (v) => `${v.toFixed(2)}deg`;
const px = (v) => `${v.toFixed(2)}px`;
const bell = (v, at, width) => Math.max(0, 1 - Math.abs(v - at) / width);
const settle = (list) => list.forEach((s) => { s.x = s.t; s.v = 0; });

function joints(root) {
  const map = {};
  for (const el of root.querySelectorAll("[data-j]")) {
    (map[el.dataset.j] ??= []).push(el);
  }
  return map;
}

function whenVisible(el, fn) {
  new IntersectionObserver((entries) => entries.forEach(fn), { threshold: [0, 0.55] }).observe(el);
}

function keyboardButton(root, activate) {
  root.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" && e.key !== " ") return;
    e.preventDefault();
    activate();
  });
}

function motionControl(root) {
  const update = () => {
    root.tabIndex = isReduced() ? -1 : 0;
    root.setAttribute("aria-disabled", String(isReduced()));
  };
  update();
  matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", update);
}

const STAGES = {
  formats(J) {
    const cards = J.card.map((el, i) => ({ el, k: i - (J.card.length - 1) / 2, a: S(0, 150 + i * 16, 12) }));
    return {
      springs: cards.map((c) => c.a),
      aim(t) {
        const spread = 5 + 15 * Math.min(1, t * 1.6);
        cards.forEach((c) => { c.a.t = c.k * spread; });
      },
      draw() {
        cards.forEach((c) => { c.el.style.transform = `rotateY(${deg(c.a.x)})`; });
      },
      poke() {
        cards.forEach((c, i) => { c.a.v += i % 2 ? 150 : -150; });
      },
    };
  },

  parity(J) {
    const drop = S(1, 90, 8);
    const tilt = S(0, 38, 3.2);
    return {
      springs: [drop, tilt],
      aim(t) {
        drop.t = clamp((t - 0.1) / 0.3, 0, 1);
        tilt.t = -10 * (1 - clamp(drop.x, 0, 1));
      },
      draw() {
        J.beam[0].style.transform = `rotateY(${deg(tilt.x)})`;
        J.hang.forEach((el) => { el.style.transform = `rotateY(${deg(-tilt.x)})`; });
        J.load[0].style.transform = `translateZ(${px((1 - drop.x) * 90)})`;
      },
      poke() {
        tilt.v += 70;
      },
    };
  },

  filters(J) {
    const belt = J.belt[0];
    const tiles = J.tile.map((el, i) => ({ el, home: -140 + i * 70, x: 0, flip: S(0, 210, 14) }));
    let shift = 0;
    return {
      springs: tiles.map((c) => c.flip),
      aim(t) {
        shift = t * 140;
        for (const c of tiles) {
          c.x = ((c.home + shift + 175) % 350 + 350) % 350 - 175;
          c.flip.t = c.x > 0 ? 180 : 0;
        }
      },
      draw() {
        for (const c of tiles) {
          const tip = clamp((Math.abs(c.x) - 128) / 40, 0, 1);
          c.el.style.transform = `translate3d(${px(c.x)},0,0) rotateZ(${deg(c.flip.x)}) rotateX(${deg(90 * tip)}) scale(${(1 - 0.98 * tip).toFixed(3)})`;
        }
        belt.style.transform = `translateX(${px(shift % 12)})`;
      },
      poke() {
        tiles.forEach((c) => { c.flip.v += Math.abs(c.x) < 60 ? 900 : 0; });
      },
    };
  },

  pdf(J) {
    const crank = S(0, 46, 10);
    const justify = S(1, 160, 18);
    const ink = S(1, 120, 20);
    const words = J.word.map((el) => ({ el, row: Number(el.dataset.row), w: parseFloat(el.style.width), left: parseFloat(el.style.left), dx: 0 }));
    const lineWidth = parseFloat(J.word[0].parentNode.style.width);
    for (let row = 0; row <= words.at(-1).row; row++) {
      const line = words.filter((w) => w.row === row);
      const gap = (lineWidth - line.reduce((sum, w) => sum + w.w, 0)) / (line.length - 1);
      let x = 0;
      for (const w of line) {
        w.dx = x - w.left;
        x += w.w + gap;
      }
    }
    return {
      springs: [crank, justify, ink],
      aim(t) {
        crank.t = clamp(t / 0.7, 0, 1) * 360;
        justify.t = crank.x > 140 ? 1 : 0;
        ink.t = crank.x > 170 ? 1 : 0;
      },
      draw() {
        J.platen[0].style.transform = `rotateX(${deg(1 + 99 * (1 + Math.cos((crank.x * Math.PI) / 180)) / 2)})`;
        J.wheel[0].style.transform = `rotateY(${deg(crank.x)})`;
        J.print[0].style.opacity = clamp(ink.x, 0, 1).toFixed(3);
        words.forEach((w) => { w.el.style.transform = `translateX(${px(w.dx * justify.x)})`; });
      },
      poke() {
        crank.v -= 320;
      },
    };
  },

  surfaces(J) {
    const folds = J.fold.map((el, i) => ({ el, i, open: S(1, 130, 13) }));
    const packets = J.pkt.map((el, i) => ({ el, i, len: parseFloat(el.style.getPropertyValue("--len")) }));
    const lap = S(0, 30, 9);
    const mark = S(0, 220, 9);
    let t = 0.6;
    return {
      springs: [...folds.map((f) => f.open), lap, mark],
      aim(next) {
        t = next;
        folds.forEach((f) => { f.open.t = clamp(t * 3 - f.i * 0.22, 0, 1); });
      },
      draw() {
        folds.forEach((f) => { f.el.style.transform = `rotateY(${deg(-180 * (1 - f.open.x))})`; });
        for (const p of packets) {
          const f = (((t * 1.5 + lap.x + p.i * 0.21) % 1) + 1) % 1;
          const s = folds[p.i].open.x > 0.97 ? clamp(Math.min(f, 1 - f) / 0.08, 0, 1) : 0;
          p.el.style.transform = `translate3d(${px(48 + f * (p.len - 10))},0,${px(7 * Math.sin(Math.PI * f))}) scale(${s.toFixed(3)})`;
        }
        J.mark[0].style.transform = `translateZ(${px(mark.x)}) rotateY(${deg(mark.x * 1.4)})`;
      },
      poke() {
        lap.t += 1;
        mark.v += 160;
      },
    };
  },
};

export function diorama(root, onStage) {
  const world = root.querySelector(".dio-w");
  const orb = root.querySelector('[data-j="orb"]');
  const stages = [...root.querySelectorAll(".st")].map((el) => ({ el, run: STAGES[el.dataset.k](joints(el)), pop: S(el.classList.contains("on") ? 1 : 0, 170, 19) }));
  const at = S(0.6, 110, 19);
  const yaw = S(0, 120, 9);
  const pitch = S(0, 120, 11);
  let current = -1;
  let visible = false;

  function frame(dt, snap) {
    const s = clamp(Math.floor(at.t), 0, stages.length - 1);
    if (s !== current) {
      current = s;
      onStage(s);
    }
    let live = false;
    stages.forEach((st, i) => {
      st.pop.t = i === s ? 1 : 0;
      if (st.pop.t === 0 && st.pop.x === 0) {
        return;
      }
      st.el.classList.add("on");
      st.run.aim(clamp(at.x - i, 0, 1));
      const list = [st.pop, ...st.run.springs];
      if (snap) {
        settle(list);
        st.run.aim(clamp(at.x - i, 0, 1));
        settle(list);
      } else if (stepSprings(list, dt, 0.01)) {
        live = true;
      }
      const p = st.pop.x;
      if (p <= 0 && st.pop.t === 0) {
        settle(list);
        st.el.classList.remove("on");
        return;
      }
      const grow = 0.84 + 0.16 * p;
      st.el.style.transform = p >= 1 ? "" : `rotateZ(${deg((1 - p) * -28)}) scale3d(${grow.toFixed(3)},${grow.toFixed(3)},${Math.max(p, 0.001).toFixed(3)})`;
      st.run.draw();
    });
    orb.style.transform = `rotateX(${deg(pitch.x)}) rotateZ(${deg(yaw.x)})`;
    return live;
  }

  onFrame((dt) => {
    if (!visible) {
      return false;
    }
    const moving = stepSprings([at, yaw, pitch], dt, 0.002);
    return frame(dt, false) || moving;
  });
  whenVisible(root, (e) => {
    visible = e.isIntersecting;
    if (visible) {
      wake();
    }
  });
  new ResizeObserver(() => {
    world.style.setProperty("--ds", (Math.min(root.clientWidth, root.clientHeight) / 334).toFixed(4));
  }).observe(root);

  frame(0, true);

  function poke() {
    if (isReduced()) return;
    stages[current]?.run.poke();
    wake();
  }

  motionControl(root);
  keyboardButton(root, poke);
  root.addEventListener("keydown", (e) => {
    if (isReduced()) return;
    const direction = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key];
    if (!direction) return;
    e.preventDefault();
    yaw.v = direction[0] * 420;
    pitch.v = direction[1] * 220;
    wake();
  });
  let drag = null;
  onSettle(() => {
    drag = null;
    root.classList.remove("drag");
    yaw.t = pitch.t = 0;
    settle([at, yaw, pitch]);
    frame(0, true);
  });
  root.addEventListener("pointerdown", (e) => {
    if (isReduced() || drag || !e.isPrimary || e.button !== 0) return;
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY, yaw: yaw.x, pitch: pitch.x, moved: false, last: e.timeStamp };
    root.setPointerCapture(e.pointerId);
  });
  root.addEventListener("pointermove", (e) => {
    if (!drag || e.pointerId !== drag.id) {
      return;
    }
    const dx = e.clientX - drag.x;
    const dy = e.clientY - drag.y;
    drag.moved ||= Math.hypot(dx, dy) > 6;
    if (!drag.moved) {
      return;
    }
    root.classList.add("drag");
    const dt = Math.max(0.008, (e.timeStamp - drag.last) / 1000);
    const nextYaw = clamp(drag.yaw + dx * 0.32, -55, 55);
    const nextPitch = clamp(drag.pitch - dy * 0.14, -16, 12);
    yaw.v = clamp((nextYaw - yaw.x) / dt, -360, 360);
    pitch.v = clamp((nextPitch - pitch.x) / dt, -140, 140);
    yaw.x = yaw.t = nextYaw;
    pitch.x = pitch.t = nextPitch;
    drag.last = e.timeStamp;
    wake();
  });
  const release = (e) => {
    if (!drag || e.pointerId !== drag.id) {
      return;
    }
    if (!drag.moved && e.type === "pointerup") {
      poke();
    }
    drag = null;
    root.classList.remove("drag");
    yaw.t = 0;
    pitch.t = 0;
    wake();
  };
  root.addEventListener("pointerup", release);
  root.addEventListener("pointercancel", release);
  root.addEventListener("lostpointercapture", release);

  return {
    progress(value) {
      const next = isReduced() ? Math.floor(value) + 0.65 : value;
      const target = clamp(next, 0, stages.length - 0.001);
      if (at.t === target) return;
      at.t = target;
      if (isReduced()) {
        at.x = at.t;
        frame(0, true);
      } else if (visible) {
        wake();
      }
    },
  };
}


const LEG = 166;

export function pipe(root, kind) {
  const J = joints(root);
  const label = J.kind[0];
  const leaves = J.leaf.map((el) => ({ el, a: S(0, 260, 11) }));
  const lift = S(0, 200, 12);
  const src = S(0, 240, 12);
  const dst = S(0, 240, 10);
  const tokens = J.tok.map((el) => ({ el, p: S(0, 70, 12), leg: 0, wait: 0 }));
  const springs = [...leaves.map((l) => l.a), lift, src, dst];
  let belt = 0;
  let visible = false;
  let seen = false;

  function land(tok) {
    tok.leg = 0;
    tok.el.classList.add("off");
    label.textContent = kind();
    dst.v -= 160;
  }

  function draw() {
    leaves.forEach((l) => { l.el.style.transform = `rotateX(${deg(l.a.x)})`; });
    J.root[0].style.transform = `translateZ(${px(lift.x)}) rotateY(${deg(lift.x * 2.5)})`;
    J.src[0].style.transform = `rotateX(${deg(src.x)})`;
    J.dst[0].style.transform = `rotateX(${deg(dst.x)})`;
    J.belt[0].style.transform = `translateX(${px(belt % 12)})`;
    for (const tok of tokens) {
      if (!tok.leg) {
        continue;
      }
      const p = tok.p.x;
      const z = 5 + 18 * bell(p, 0, 0.32) + 16 * bell(p, 2, 0.3);
      const lean = clamp(-tok.p.v * 9, -26, 26);
      tok.el.style.transform = `translate3d(${px(-LEG + p * LEG)},${px(2 * clamp(p - 1.6, 0, 0.4) / 0.4)},${px(z)}) rotateY(${deg(lean)}) rotateX(${deg(16 * clamp((p - 1.75) / 0.25, 0, 1))})`;
    }
  }

  onFrame((dt) => {
    if (!visible) {
      return false;
    }
    let live = stepSprings(springs, dt, 0.01);
    for (const tok of tokens) {
      if (!tok.leg) {
        continue;
      }
      stepSprings([tok.p], dt, 0.004);
      belt += Math.abs(tok.p.v) * LEG * dt * (tok.p.x > 0.25 && tok.p.x < 1.75 ? 1 : 0);
      if (tok.leg === 1 && Math.abs(tok.p.x - 1) < 0.04 && Math.abs(tok.p.v) < 0.5) {
        tok.leg = 2;
        tok.wait = 0.18;
        leaves.forEach((l, i) => { l.a.v += i ? 420 : -420; });
        lift.v += 90;
      } else if (tok.leg === 2 && (tok.wait -= dt) <= 0) {
        tok.leg = 3;
        tok.p.t = 2;
      } else if (tok.leg === 3 && tok.p.x > 1.96 && Math.abs(tok.p.v) < 0.6) {
        land(tok);
      }
      live = true;
    }
    draw();
    return live;
  });

  function feed() {
    if (isReduced() || !visible) {
      label.textContent = kind();
      return;
    }
    const tok = tokens.find((t) => !t.leg);
    if (!tok) {
      return;
    }
    tok.leg = 1;
    Object.assign(tok.p, { x: 0, v: 0, t: 1 });
    tok.el.classList.remove("off");
    src.v += 220;
    wake();
  }

  whenVisible(root, (e) => {
    visible = e.isIntersecting;
    if (visible) wake();
    if (e.intersectionRatio >= 0.55 && !seen) {
      seen = true;
      feed();
    }
  });
  new ResizeObserver(() => {
    root.style.setProperty("--ps", Math.min(1.6, root.clientWidth / 480).toFixed(4));
  }).observe(root);
  motionControl(root);
  root.addEventListener("click", feed);
  keyboardButton(root, feed);
  onSettle(() => {
    for (const tok of tokens) {
      tok.leg = 0;
      tok.el.classList.add("off");
    }
    label.textContent = kind();
    settle(springs);
    draw();
  });
  draw();

  return {
    feed,
    nudge() {
      if (isReduced() || !visible) {
        return;
      }
      leaves.forEach((l) => { l.a.v += (Math.random() - 0.5) * 300; });
      wake();
    },
    busy(on) {
      lift.t = on ? 10 : 0;
      if (isReduced()) {
        settle([lift]);
        draw();
      } else {
        wake();
      }
    },
  };
}
