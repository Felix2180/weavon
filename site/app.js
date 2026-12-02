// Shared behavior of each Weavon page: the masthead scroll state and reading
// progress, the sticky chapter bar and its scroll-spy, sliding-pill segmented
// controls, copy buttons, smooth FAQ accordions, scroll reveals and press
// rules, count-up numbers, and panda motion.
// The site has one light theme, so there is no theme switch.

const root = document.documentElement;
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");

function setupHeader() {
  const header = document.querySelector(".topbar");
  const bar = document.querySelector(".scroll-progress");
  if (!header && !bar) {
    return;
  }
  let frame = 0;
  const update = () => {
    frame = 0;
    if (header) {
      header.classList.toggle("is-scrolled", window.scrollY > 8);
    }
    if (bar) {
      const span = document.documentElement.scrollHeight - window.innerHeight;
      const ratio = span > 0 ? Math.min(1, Math.max(0, window.scrollY / span)) : 0;
      bar.style.setProperty("--scroll-progress", ratio.toFixed(4));
    }
  };
  const onScroll = () => {
    if (!frame) {
      frame = requestAnimationFrame(update);
    }
  };
  window.addEventListener("scroll", onScroll, { passive: true });
  window.addEventListener("resize", onScroll, { passive: true });
  update();
}

// The chapter bar sticks under the masthead. The two heights go to CSS, so the
// bar sits flush under the masthead and a jump to a chapter clears both bars.
function setupChapters() {
  const header = document.querySelector(".topbar");
  const bar = document.querySelector(".chapter-nav");
  // On a narrow screen the masthead scrolls away, so the chapter bar sits at the top.
  const measure = () => {
    const top = header && getComputedStyle(header).position === "sticky" ? header.offsetHeight : 0;
    root.style.setProperty("--topbar-real", `${top}px`);
    root.style.setProperty("--sticky-h", `${top + (bar ? bar.offsetHeight : 0)}px`);
  };
  measure();
  if ("ResizeObserver" in window) {
    const ro = new ResizeObserver(measure);
    [header, bar].forEach((el) => el && ro.observe(el));
  }
  window.addEventListener("resize", measure, { passive: true });
  if (!bar) {
    return;
  }
  const strip = bar.querySelector(".chapter-links");
  const links = [...strip.querySelectorAll('a[href^="#"]')];
  const byId = new Map(links.map((a) => [a.getAttribute("href").slice(1), a]));
  // Track every section in reading order so scrolling past the last linked chapter clears the mark.
  const sections = [...document.querySelectorAll("main section[id]")].map((section) => ({
    el: section.querySelector(".press-rule, h2") ?? section,
    link: byId.get(section.id) ?? null,
  }));
  const ink = document.createElement("span");
  ink.className = "chapter-ink";
  ink.setAttribute("aria-hidden", "true");
  strip.append(ink);
  let active = null;
  let frame = 0;

  const placeInk = () => {
    if (!active) {
      ink.style.opacity = "0";
      return;
    }
    ink.style.opacity = "1";
    ink.style.setProperty("--x", `${active.offsetLeft}px`);
    ink.style.setProperty("--y", `${active.offsetTop + active.offsetHeight}px`);
    ink.style.setProperty("--w", `${active.offsetWidth}px`);
  };
  const setActive = (link) => {
    if (link === active) {
      return;
    }
    active?.removeAttribute("aria-current");
    active = link;
    active?.setAttribute("aria-current", "true");
    bar.classList.toggle("has-active", Boolean(active));
    placeInk();
  };
  const update = () => {
    frame = 0;
    const line = bar.getBoundingClientRect().bottom + 48;
    let current = null;
    for (const item of sections) {
      if (item.el.getBoundingClientRect().top <= line) {
        current = item.link;
      }
    }
    const atEnd = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 4;
    const lastSection = sections[sections.length - 1];
    setActive(atEnd && lastSection?.link ? lastSection.link : current);
  };
  const kick = () => {
    if (!frame) {
      frame = requestAnimationFrame(update);
    }
  };
  window.addEventListener("scroll", kick, { passive: true });
  window.addEventListener("resize", () => {
    placeInk();
    kick();
  }, { passive: true });
  document.fonts?.ready.then(placeInk);
  requestAnimationFrame(() => ink.classList.add("is-live"));
  update();
}

const ACTIVE_ATTRS = ["aria-selected", "aria-checked", "aria-pressed"];

/** Moves the sliding pill behind the active button of a segmented control or tablist. */
export function placeSegPill(group) {
  const pill = group.querySelector(":scope > .seg-pill, :scope > .tab-indicator");
  const active = [...group.querySelectorAll("button")].find((btn) =>
    ACTIVE_ATTRS.some((attr) => btn.getAttribute(attr) === "true"),
  );
  if (!pill || !active || !active.offsetWidth) {
    if (pill) {
      pill.style.opacity = "0";
    }
    return;
  }
  pill.style.opacity = "1";
  pill.style.setProperty("--x", `${active.offsetLeft}px`);
  pill.style.setProperty("--y", `${active.offsetTop}px`);
  pill.style.setProperty("--w", `${active.offsetWidth}px`);
  pill.style.setProperty("--h", `${active.offsetHeight}px`);
}

function attachSegPill(group) {
  if (group.dataset.pill === "on") {
    return;
  }
  group.dataset.pill = "on";
  const pill = document.createElement("span");
  pill.className = "seg-pill tab-indicator";
  pill.setAttribute("aria-hidden", "true");
  group.prepend(pill);
  group.classList.add("has-indicator");
  placeSegPill(group);
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      placeSegPill(group);
      group.classList.add("pill-ready");
      pill.classList.add("is-live");
    }),
  );
  if ("MutationObserver" in window) {
    new MutationObserver(() => placeSegPill(group)).observe(group, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ACTIVE_ATTRS,
    });
  }
  if ("ResizeObserver" in window) {
    new ResizeObserver(() => placeSegPill(group)).observe(group);
  }
  group.addEventListener("scroll", () => placeSegPill(group), { passive: true });
}

/** Selects one tab of a tab list and shows its panel. */
export function selectTab(tab, { focus = false } = {}) {
  const list = tab.closest('[role="tablist"]');
  for (const other of list.querySelectorAll('[role="tab"]')) {
    const selected = other === tab;
    other.setAttribute("aria-selected", String(selected));
    other.tabIndex = selected ? 0 : -1;
    const panel = document.getElementById(other.getAttribute("aria-controls"));
    if (panel) {
      panel.hidden = !selected;
    }
  }
  if (focus) {
    tab.focus();
  }
  placeSegPill(list);
  list.dispatchEvent(new CustomEvent("tabchange", { detail: { tab }, bubbles: true }));
}

function setupTabs() {
  for (const group of document.querySelectorAll(".seg, .tab-list, [role='tablist']")) {
    attachSegPill(group);
  }
  for (const list of document.querySelectorAll('[role="tablist"]')) {
    const tabs = [...list.querySelectorAll('[role="tab"]')];
    const current = tabs.find((tab) => tab.getAttribute("aria-selected") === "true") ?? tabs[0];
    for (const tab of tabs) {
      tab.addEventListener("click", () => selectTab(tab));
    }
    list.addEventListener("keydown", (event) => {
      const index = tabs.indexOf(document.activeElement);
      if (index < 0) {
        return;
      }
      const moves = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };
      let next = null;
      if (event.key in moves) {
        next = tabs[(index + moves[event.key] + tabs.length) % tabs.length];
      } else if (event.key === "Home") {
        next = tabs[0];
      } else if (event.key === "End") {
        next = tabs[tabs.length - 1];
      }
      if (next) {
        event.preventDefault();
        selectTab(next, { focus: true });
      }
    });
    if (current) {
      selectTab(current);
    }
  }
}

const ICON_ATTRS =
  'viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" ' +
  'stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"';
const ICON_COPY =
  `<svg class="icon icon-copy" ${ICON_ATTRS}><rect x="8.5" y="8.5" width="11" height="11" rx="2.5"/>` +
  '<path d="M15.5 8.5v-2a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/></svg>';
const ICON_CHECK = `<svg class="icon icon-check" ${ICON_ATTRS}><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>`;
const COPIED_MS = 1800;

let announcer = null;

/** Tells a screen reader a short message, for example "Copied". */
export function announce(message) {
  if (!announcer) {
    announcer = document.createElement("p");
    announcer.id = "live-region";
    announcer.className = "visually-hidden";
    announcer.setAttribute("role", "status");
    document.body.append(announcer);
  }
  announcer.textContent = "";
  requestAnimationFrame(() => {
    announcer.textContent = message;
  });
}

async function writeClipboard(text) {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fallback below.
    }
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.append(area);
  area.select();
  let done = false;
  try {
    done = document.execCommand("copy");
  } catch {
    done = false;
  }
  area.remove();
  return done;
}

/** Copies text and marks the button as copied for a short time. */
export async function copyText(button, text) {
  const label = button.querySelector(".copy-label");
  const done = await writeClipboard(text);
  clearTimeout(Number(button.dataset.copyTimer) || 0);
  if (!label) {
    button.dataset.label ??= button.getAttribute("aria-label") ?? "";
  } else {
    button.dataset.label ??= label.textContent;
  }
  const message = done ? "Copied" : "Select the text and copy it";
  if (done) {
    button.dataset.copied = "";
  }
  if (label) {
    label.textContent = message;
  } else {
    button.setAttribute("aria-label", message);
  }
  announce(message);
  const timer = setTimeout(() => {
    delete button.dataset.copied;
    if (label) {
      label.textContent = button.dataset.label;
    } else {
      button.setAttribute("aria-label", button.dataset.label);
    }
  }, COPIED_MS);
  button.dataset.copyTimer = String(timer);
}

function setupCopy() {
  for (const button of document.querySelectorAll("[data-copy]")) {
    button.addEventListener("click", () => {
      const code = button.closest(".command")?.querySelector("pre code");
      if (code) {
        copyText(button, code.textContent);
      }
    });
  }
}

function setupCodeBlocks() {
  for (const code of document.querySelectorAll("pre > code")) {
    const pre = code.parentElement;
    if (pre.closest(".command, .tool, .code-block, .terminal, .desk-out")) {
      continue;
    }
    const block = document.createElement("div");
    block.className = "code-block";
    pre.replaceWith(block);
    block.append(pre);
    const button = document.createElement("button");
    button.type = "button";
    button.className = "copy-button";
    button.setAttribute("aria-label", "Copy the code");
    button.innerHTML = ICON_COPY + ICON_CHECK;
    button.addEventListener("click", () => copyText(button, code.textContent));
    block.append(button);
  }
}

function redraw(group) {
  group.classList.remove("is-drawn");
  requestAnimationFrame(() => requestAnimationFrame(() => group.classList.add("is-drawn")));
}

function setupCharts() {
  for (const chart of document.querySelectorAll("[data-compare]")) {
    const select = chart.querySelector("[data-compare-case]");
    const field = select.closest(".compare-case");
    const list = chart.querySelector('[role="tablist"]');
    const show = () => {
      const tab = list.querySelector('[aria-selected="true"]');
      const byCase = tab.hasAttribute("data-by-case");
      field.hidden = !byCase;
      const panel = document.getElementById(tab.getAttribute("aria-controls"));
      for (const group of panel.querySelectorAll(".compare-group")) {
        group.hidden = byCase && group.dataset.case !== select.value;
        if (!group.hidden && chart.classList.contains("is-revealed")) {
          redraw(group);
        }
      }
    };
    list.addEventListener("tabchange", show);
    select.addEventListener("change", show);
    chart.addEventListener("reveal", show);
    show();
  }
}

// Smooth animated FAQ accordions matching Wefti.
function setupFaq() {
  for (const item of document.querySelectorAll("details.faq-item")) {
    const summary = item.querySelector("summary");
    const answer = item.querySelector(".faq-answer");
    if (!summary || !answer) {
      continue;
    }
    if (item.open) {
      item.classList.add("is-open");
    }
    summary.addEventListener("click", (event) => {
      event.preventDefault();
      if (!item.open) {
        item.open = true;
        requestAnimationFrame(() => requestAnimationFrame(() => item.classList.add("is-open")));
        return;
      }
      item.classList.remove("is-open");
      if (reduceMotion.matches) {
        item.open = false;
        return;
      }
      const done = () => {
        if (!item.classList.contains("is-open")) {
          item.open = false;
        }
      };
      answer.addEventListener("transitionend", done, { once: true });
      setTimeout(done, 420);
    });
  }
}

// Count-up animation for the numbers marked with data-count.
const NUM_RE = /\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?/g;

function formatLike(sample, value) {
  const dec = (sample.split(".")[1] || "").length;
  return value.toLocaleString("en-US", {
    minimumFractionDigits: dec,
    maximumFractionDigits: dec,
    useGrouping: sample.includes(","),
  });
}

function runCount(el) {
  if (el.dataset.counted || reduceMotion.matches) {
    return;
  }
  el.dataset.counted = "1";
  const walker = document.createTreeWalker(el, 4);
  const nodes = [];
  while (walker.nextNode()) {
    if (/\d/.test(walker.currentNode.nodeValue)) {
      nodes.push(walker.currentNode);
    }
  }
  if (!nodes.length) {
    return;
  }
  const finals = nodes.map((n) => n.nodeValue);
  const duration = 1200;
  const start = performance.now();
  const step = (now) => {
    if (reduceMotion.matches) {
      nodes.forEach((n, i) => {
        n.nodeValue = finals[i];
      });
      return;
    }
    const t = Math.min(1, (now - start) / duration);
    const eased = t === 1 ? 1 : 1 - Math.pow(2, -10 * t);
    nodes.forEach((n, i) => {
      n.nodeValue = finals[i].replace(NUM_RE, (m) => formatLike(m, Number(m.replace(/,/g, "")) * eased));
    });
    if (t < 1) {
      requestAnimationFrame(step);
    } else {
      nodes.forEach((n, i) => {
        n.nodeValue = finals[i];
      });
    }
  };
  requestAnimationFrame(step);
}

function setupMotion() {
  for (const list of document.querySelectorAll("[data-stagger]")) {
    let index = 0;
    for (const child of list.children) {
      if (!child.style.getPropertyValue("--i")) {
        child.style.setProperty("--i", String(index));
      }
      index += 1;
    }
  }

  const revealItems = [...document.querySelectorAll("[data-reveal], [data-draw-rule]")];
  const animateItems = [...document.querySelectorAll("[data-animate]")];
  const loopItems = [...document.querySelectorAll("[data-loop]")];
  const countItems = [...document.querySelectorAll("[data-count]")];

  const markReveal = (item) => {
    item.classList.add("is-revealed");
    item.dispatchEvent(new CustomEvent("reveal"));
  };

  if (reduceMotion.matches || !("IntersectionObserver" in window)) {
    revealItems.forEach(markReveal);
    animateItems.forEach((el) => {
      el.classList.add("is-in");
      el.dispatchEvent(new CustomEvent("animatein"));
    });
    loopItems.forEach((el) => el.classList.add("is-visible"));
    return;
  }

  const revealIO = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          revealIO.unobserve(entry.target);
          markReveal(entry.target);
        }
      }
    },
    { rootMargin: "0px 0px -6% 0px", threshold: 0.05 },
  );
  for (const item of revealItems) {
    const box = item.getBoundingClientRect();
    if (box.top < innerHeight * 0.94 && box.bottom > 0) {
      item.classList.add("is-revealed", "is-instant");
      requestAnimationFrame(() => item.dispatchEvent(new CustomEvent("reveal")));
    } else {
      revealIO.observe(item);
    }
  }
  root.classList.add("reveal-ready");

  const animIO = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          animIO.unobserve(entry.target);
          entry.target.classList.add("is-in");
          entry.target.dispatchEvent(new CustomEvent("animatein"));
        }
      }
    },
    { threshold: 0.2 },
  );
  animateItems.forEach((el) => animIO.observe(el));

  const loopIO = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        entry.target.classList.toggle("is-visible", entry.isIntersecting);
      }
    },
    { threshold: 0.05 },
  );
  loopItems.forEach((el) => loopIO.observe(el));

  const countIO = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          countIO.unobserve(entry.target);
          runCount(entry.target);
        }
      }
    },
    { threshold: 0.5 },
  );
  countItems.forEach((el) => countIO.observe(el));

  reduceMotion.addEventListener("change", () => {
    if (!reduceMotion.matches) {
      return;
    }
    revealIO.disconnect();
    animIO.disconnect();
    loopIO.disconnect();
    countIO.disconnect();
    revealItems.forEach(markReveal);
    animateItems.forEach((el) => {
      el.classList.add("is-in");
      el.dispatchEvent(new CustomEvent("animatein"));
    });
    loopItems.forEach((el) => el.classList.add("is-visible"));
  });
}

function setupPandaMotion() {
  const pandas = [...document.querySelectorAll(".panda-scene")];
  if (!pandas.length) {
    return;
  }
  const visible = new Set();
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        entries.forEach((e) => (e.isIntersecting ? visible.add(e.target) : visible.delete(e.target)));
      },
      { rootMargin: "160px 0px" },
    );
    pandas.forEach((p) => io.observe(p));
  }
  let lastY = window.scrollY;
  let tilt = 0;
  let raf = 0;
  const reset = () => {
    if (raf) {
      cancelAnimationFrame(raf);
      raf = 0;
    }
    tilt = 0;
    lastY = window.scrollY;
    pandas.forEach((p) => {
      p.style.removeProperty("--py");
      p.style.removeProperty("--pr");
    });
  };
  const frame = () => {
    raf = 0;
    if (reduceMotion.matches) {
      reset();
      return;
    }
    const y = window.scrollY;
    const v = y - lastY;
    lastY = y;
    tilt += (Math.max(-5, Math.min(5, v * 0.25)) - tilt) * 0.16;
    const vh = window.innerHeight || 1;
    visible.forEach((p) => {
      // A perched panda sits on a card, so it only tilts and never drifts off its seat.
      const perched = p.classList.contains("is-perched") || Boolean(p.closest(".peek"));
      if (!perched) {
        const r = p.getBoundingClientRect();
        const off = Math.max(-1, Math.min(1, (r.top + r.height / 2 - vh / 2) / vh));
        p.style.setProperty("--py", `${(off * -16).toFixed(1)}px`);
      }
      p.style.setProperty("--pr", `${(-tilt).toFixed(2)}deg`);
    });
    if (Math.abs(tilt) > 0.04 || v !== 0) {
      raf = requestAnimationFrame(frame);
    }
  };
  const kick = () => {
    if (reduceMotion.matches) {
      reset();
      return;
    }
    if (!raf) {
      raf = requestAnimationFrame(frame);
    }
  };
  window.addEventListener("scroll", kick, { passive: true });
  window.addEventListener("resize", kick, { passive: true });
  reduceMotion.addEventListener("change", () => {
    if (reduceMotion.matches) {
      reset();
    } else {
      lastY = window.scrollY;
      kick();
    }
  });
  if (!reduceMotion.matches) {
    kick();
  }
}

setupHeader();
setupChapters();
setupTabs();
setupCopy();
setupCodeBlocks();
setupCharts();
setupFaq();
setupMotion();
setupPandaMotion();
