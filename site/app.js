// Shared behavior of each Weavon page: light/dark theme toggle, masthead
// scroll state, subpage chapter bar, sliding-pill segmented controls, copy
// buttons, comparison chart switchers, and smooth FAQ accordions.
// Zero scroll-reveal hiding: every section renders at full opacity immediately.

const root = document.documentElement;
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");
const THEME_KEY = "weavon-theme";

let applyTheme = null;

// Flips the color theme. Where the browser supports view transitions, the new
// theme grows as a circle from the pointer or from the theme button.
export function toggleTheme(origin) {
  if (!applyTheme) {
    return;
  }
  const next = root.dataset.theme === "dark" ? "light" : "dark";
  const flip = () => {
    applyTheme(next, true);
    announce(next === "dark" ? "Dark theme" : "Light theme");
  };
  if (!document.startViewTransition || reduceMotion.matches) {
    flip();
    return;
  }
  const button = document.getElementById("theme-toggle");
  const box = button ? button.getBoundingClientRect() : { left: innerWidth, top: 0, width: 0, height: 0 };
  const x = origin?.clientX || box.left + box.width / 2;
  const y = origin?.clientY || box.top + box.height / 2;
  const radius = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
  document.startViewTransition(flip).ready.then(() => {
    root.animate(
      { clipPath: [`circle(0px at ${x}px ${y}px)`, `circle(${radius}px at ${x}px ${y}px)`] },
      { duration: 700, easing: "cubic-bezier(0.22, 1, 0.36, 1)", pseudoElement: "::view-transition-new(root)" },
    );
  }).catch(() => {});
}

function setupTheme() {
  const button = document.getElementById("theme-toggle");
  const darkQuery = matchMedia("(prefers-color-scheme: dark)");
  const apply = (theme, persist) => {
    root.dataset.theme = theme;
    if (persist) {
      try {
        localStorage.setItem(THEME_KEY, theme);
      } catch {
        // Storage is unavailable.
      }
    }
    if (button) {
      const isDark = theme === "dark";
      button.setAttribute("aria-pressed", String(isDark));
      button.setAttribute("aria-label", isDark ? "Switch to light theme" : "Switch to dark theme");
    }
    window.dispatchEvent(new CustomEvent("weavon:theme", { detail: { theme } }));
  };
  let initial = root.dataset.theme;
  if (initial !== "dark" && initial !== "light") {
    initial = darkQuery.matches ? "dark" : "light";
  }
  apply(initial, false);
  applyTheme = apply;
  if (button) {
    button.addEventListener("click", (event) => toggleTheme(event));
  }
  darkQuery.addEventListener("change", (event) => {
    try {
      if (localStorage.getItem(THEME_KEY)) {
        return;
      }
    } catch {
      // Ignore storage errors.
    }
    apply(event.matches ? "dark" : "light", false);
  });
}

function setupHeader() {
  const header = document.querySelector(".topbar");
  const bar = document.querySelector(".scroll-progress");
  if (!header && !bar) {
    return;
  }
  let frame = 0;
  let span = 0;
  let scrolled = null;
  const measure = () => {
    span = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
  };
  const update = () => {
    frame = 0;
    const sy = window.scrollY;
    if (header) {
      const next = sy > 8;
      if (next !== scrolled) {
        scrolled = next;
        header.classList.toggle("is-scrolled", next);
      }
    }
    if (bar) {
      const ratio = span > 0 ? Math.min(1, Math.max(0, sy / span)) : 0;
      bar.style.setProperty("--scroll-progress", ratio.toFixed(4));
    }
  };
  const onScroll = () => {
    if (!frame) {
      frame = requestAnimationFrame(update);
    }
  };
  const onResize = () => {
    measure();
    onScroll();
  };
  window.addEventListener("scroll", onScroll, { passive: true });
  window.addEventListener("resize", onResize, { passive: true });
  window.addEventListener("load", onResize, { once: true });
  measure();
  update();
}

function setupChapters() {
  const bar = document.querySelector(".chapter-nav");
  if (!bar) {
    return;
  }
  const header = document.querySelector(".topbar");
  const measure = () => {
    const top = header && getComputedStyle(header).position === "sticky" ? header.offsetHeight : 0;
    root.style.setProperty("--topbar-real", `${top}px`);
    root.style.setProperty("--sticky-h", `${top + bar.offsetHeight}px`);
  };
  measure();
  if ("ResizeObserver" in window) {
    const ro = new ResizeObserver(measure);
    [header, bar].forEach((el) => el && ro.observe(el));
  }
  window.addEventListener("resize", measure, { passive: true });
  const strip = bar.querySelector(".chapter-links");
  const links = [...strip.querySelectorAll('a[href^="#"]')];
  const byId = new Map(links.map((a) => [a.getAttribute("href").slice(1), a]));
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

export function selectTab(tab, { focus = false } = {}) {
  const list = tab.closest('[role="tablist"]');
  for (const other of list.querySelectorAll('[role="tab"]')) {
    const selected = other === tab;
    other.setAttribute("aria-selected", String(selected));
    other.tabIndex = selected ? 0 : -1;
    const controls = other.getAttribute("aria-controls");
    if (controls) {
      const panel = document.getElementById(controls);
      if (panel && !panel.hasAttribute("data-shared-panel") && panel.id !== "wb-out-panel") {
        panel.hidden = !selected;
      }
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
  // Clicking the command text inside an install pill copies it as one Fitts target.
  for (const cmd of document.querySelectorAll(".install-cmd")) {
    cmd.addEventListener("click", (event) => {
      if (event.target.closest("button")) {
        return;
      }
      const selection = window.getSelection?.();
      if (selection && String(selection).length > 0) {
        return;
      }
      const code = cmd.querySelector("pre code");
      const button = cmd.querySelector("[data-copy]");
      if (code && button) {
        copyText(button, code.textContent);
      }
    });
  }
}

function setupCodeBlocks() {
  for (const code of document.querySelectorAll("pre > code")) {
    const pre = code.parentElement;
    if (pre.closest(".command, .tool, .code-block, .terminal, .desk-out, .wb-pane")) {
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
      }
    };
    list.addEventListener("tabchange", show);
    select.addEventListener("change", show);
    show();
  }
}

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
      setTimeout(done, 380);
    });
  }
}

setupTheme();
setupHeader();
setupChapters();
setupTabs();
setupCopy();
setupCodeBlocks();
setupCharts();
setupFaq();
