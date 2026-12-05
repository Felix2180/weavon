// The benchmark report race. Each lane is a CSS transform transition whose
// duration follows the measured time, so the race costs no animation frames
// when it is settled. The readout counts up in a short frame loop that stops.

const band = document.querySelector("[data-race]");
const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;

if (band) {
  const data = JSON.parse(band.dataset.race);
  const lanes = [...band.querySelectorAll(".rl")];
  const vals = lanes.map((lane) => lane.querySelector(".rl-val"));
  const list = band.querySelector(".race-wl");
  const metricSeg = band.querySelector(".race-ctl .seg");
  const readout = document.getElementById("raceRo");
  const label = document.getElementById("raceLbl");
  const UNIT = { time: " ms", rss: " MiB", size: " MB" };
  const LABEL = { time: "faster than pandoc", rss: "less memory than pandoc", size: "smaller than pandoc" };
  const state = { mode: "time", w: Number(list.querySelector('[aria-checked="true"]').dataset.i), run: 0 };
  const fmt = (v, d) => v.toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d });

  const values = () => {
    const c = data.cases[state.w];
    return state.mode === "size" ? data.size.slice() : c.r.map((row) => (row ? row[state.mode === "time" ? 0 : 1] : null));
  };
  const ratio = (v) => (v[0] && v[3] ? v[3] / v[0] : 0);

  let countFrame = 0;
  const countTo = (target) => {
    cancelAnimationFrame(countFrame);
    if (reduce) {
      readout.textContent = `${fmt(target, 1)}×`;
      return;
    }
    const start = performance.now();
    const step = (now) => {
      const t = Math.min(1, (now - start) / 700);
      readout.textContent = `${fmt(target * (1 - Math.pow(1 - t, 4)), 1)}×`;
      if (t < 1) {
        countFrame = requestAnimationFrame(step);
      }
    };
    countFrame = requestAnimationFrame(step);
  };

  const timers = [];
  const race = (animate) => {
    const run = ++state.run;
    timers.splice(0).forEach(clearTimeout);
    const v = values();
    const longest = Math.max(...v.filter((x) => x !== null));
    const digits = state.mode === "time" ? 2 : state.mode === "size" ? 2 : 1;
    lanes.forEach((lane, i) => {
      lane.classList.toggle("na", v[i] === null);
      lane.classList.remove("done", "landed");
      if (animate && !reduce) {
        lane.style.setProperty("--dur", "0s");
        lane.style.setProperty("--s", "0");
      }
    });
    const settle = () => {
      if (run !== state.run) {
        return;
      }
      lanes.forEach((lane, i) => {
        const value = v[i];
        const s = value === null ? 0 : Math.max(0.008, value / longest);
        const dur = animate && !reduce ? 0.28 + 2.1 * s : 0.42;
        lane.style.setProperty("--dur", `${dur.toFixed(3)}s`);
        lane.style.setProperty("--s", s.toFixed(4));
        timers.push(setTimeout(() => {
          if (run !== state.run) {
            return;
          }
          vals[i].textContent = value === null ? "n/a" : `${fmt(value, digits)}${UNIT[state.mode]}`;
          lane.classList.add("done");
          if (i === 0) {
            lane.classList.add("landed");
          }
        }, dur * 1000));
      });
      label.textContent = LABEL[state.mode];
      countTo(ratio(v));
    };
    if (animate && !reduce) {
      // Two frames: the bars first render at zero, then transition to their values.
      requestAnimationFrame(() => requestAnimationFrame(settle));
    } else {
      settle();
    }
  };

  const bindRadios = (group, onPick) => {
    const radios = [...group.querySelectorAll('[role="radio"]')];
    const pick = (radio, focus) => {
      radios.forEach((r) => {
        const on = r === radio;
        r.setAttribute("aria-checked", String(on));
        r.tabIndex = on ? 0 : -1;
      });
      if (focus) {
        radio.focus();
      }
      onPick(radio);
    };
    radios.forEach((radio) => radio.addEventListener("click", () => pick(radio, false)));
    group.addEventListener("keydown", (e) => {
      const index = radios.indexOf(document.activeElement);
      const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
      if (index >= 0 && step) {
        e.preventDefault();
        pick(radios[(index + step + radios.length) % radios.length], true);
      }
    });
  };

  bindRadios(list, (radio) => {
    state.w = Number(radio.dataset.i);
    race(true);
  });
  bindRadios(metricSeg, (radio) => {
    state.mode = radio.dataset.k;
    race(true);
  });
  document.getElementById("raceReplay").addEventListener("click", () => race(true));

  // The first race starts when the band scrolls into view.
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        io.disconnect();
        race(true);
      }
    }, { threshold: 0.35 });
    io.observe(band.querySelector(".race-lanes"));
  }
}
