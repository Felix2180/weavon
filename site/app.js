// Shared behaviour of each page: the theme switch, the header state, tabs,
// and copy buttons. The page works without this file.

const root = document.documentElement;
const THEME_KEY = "weavon-theme";

function storedTheme() {
  try {
    return localStorage.getItem(THEME_KEY);
  } catch {
    return null;
  }
}

function applyTheme(theme) {
  root.dataset.theme = theme;
  for (const button of document.querySelectorAll("[data-theme-switch]")) {
    const dark = theme === "dark";
    button.setAttribute("aria-checked", String(dark));
    button.setAttribute("aria-label", dark ? "Dark theme is on" : "Dark theme is off");
  }
}

function setupTheme() {
  applyTheme(root.dataset.theme === "light" ? "light" : "dark");
  for (const button of document.querySelectorAll("[data-theme-switch]")) {
    button.addEventListener("click", () => {
      const next = root.dataset.theme === "dark" ? "light" : "dark";
      applyTheme(next);
      try {
        localStorage.setItem(THEME_KEY, next);
      } catch {
        // Storage is not available. The switch still works for this page.
      }
    });
  }
  // Follow the system setting until the visitor makes a choice.
  const query = matchMedia("(prefers-color-scheme: light)");
  query.addEventListener("change", (event) => {
    if (storedTheme() === null) {
      applyTheme(event.matches ? "light" : "dark");
    }
  });
}

function setupHeader() {
  const header = document.querySelector(".site-header");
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
  placeIndicator(list);
  list.dispatchEvent(new CustomEvent("tabchange", { detail: { tab }, bubbles: true }));
}

/** Moves the sliding indicator of a tab list under its selected tab. */
function placeIndicator(list) {
  const indicator = list.querySelector(":scope > .tab-indicator");
  const tab = list.querySelector('[role="tab"][aria-selected="true"]');
  if (!indicator || !tab) {
    return;
  }
  indicator.style.setProperty("--x", `${tab.offsetLeft}px`);
  indicator.style.setProperty("--y", `${tab.offsetTop}px`);
  indicator.style.setProperty("--w", `${tab.offsetWidth}px`);
  indicator.style.setProperty("--h", `${tab.offsetHeight}px`);
}

function setupTabs() {
  const resize = "ResizeObserver" in window ? new ResizeObserver((entries) => entries.forEach((entry) => placeIndicator(entry.target))) : null;
  for (const list of document.querySelectorAll('[role="tablist"]')) {
    const tabs = [...list.querySelectorAll('[role="tab"]')];
    const indicator = document.createElement("span");
    indicator.className = "tab-indicator";
    indicator.setAttribute("aria-hidden", "true");
    list.prepend(indicator);
    list.classList.add("has-indicator");
    resize?.observe(list);
    requestAnimationFrame(() => requestAnimationFrame(() => indicator.classList.add("is-live")));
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
    selectTab(current);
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
    announcer.className = "visually-hidden";
    announcer.setAttribute("role", "status");
    document.body.append(announcer);
  }
  announcer.textContent = "";
  // A new text node makes the screen reader read the same message again.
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
      // The browser refused. Try the selection below.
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

// The install commands have their own copy button next to each command.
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

// Each other code block gets a copy button in its top right corner. The
// playground has its own output buttons.
function setupCodeBlocks() {
  for (const code of document.querySelectorAll("pre > code")) {
    const pre = code.parentElement;
    if (pre.closest(".command, .tool, .code-block, .terminal")) {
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

const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");

/** Draws the bars of one visible chart group again, so that they grow from zero. */
function redraw(group) {
  group.classList.remove("is-drawn");
  requestAnimationFrame(() => requestAnimationFrame(() => group.classList.add("is-drawn")));
}

// The comparison charts: the tabs pick a metric, the select picks a case.
// Without this code, each group shows at its full length.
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

// Animate stat counters from 0 to their target value when scrolled into view.
function animateCount(node) {
  if (node.dataset.counted) {
    return;
  }
  node.dataset.counted = "1";
  const raw = (node.dataset.count || "").replace(/,/g, "");
  const target = Number(raw);
  if (!Number.isFinite(target) || reduceMotion.matches) {
    return;
  }
  const suffix = node.dataset.suffix || "";
  const formatted = (value) => Math.round(value).toLocaleString("en-US") + suffix;
  const start = performance.now();
  const duration = 880;
  const tick = (now) => {
    const t = Math.min(1, (now - start) / duration);
    const eased = 1 - Math.pow(1 - t, 3);
    node.textContent = formatted(target * eased);
    if (t < 1) {
      requestAnimationFrame(tick);
    } else {
      node.textContent = formatted(target);
    }
  };
  requestAnimationFrame(tick);
}

// Assign stagger indices to sibling items inside [data-stagger] containers.
function setupStagger() {
  for (const list of document.querySelectorAll("[data-stagger]")) {
    let index = 0;
    for (const child of list.children) {
      if (!child.style.getPropertyValue("--i")) {
        child.style.setProperty("--i", String(index));
      }
      index += 1;
    }
  }
}

// Subtle GPU-composited scroll parallax on transparent panda artwork.
function setupParallax() {
  if (reduceMotion.matches) {
    return;
  }
  const scenes = [...document.querySelectorAll(".hero-art, .section-art")];
  if (!scenes.length) {
    return;
  }
  let frame = 0;
  const update = () => {
    frame = 0;
    const vh = window.innerHeight || 1;
    for (const scene of scenes) {
      const box = scene.getBoundingClientRect();
      if (box.bottom < -80 || box.top > vh + 80) {
        continue;
      }
      const center = (box.top + box.height / 2) / vh - 0.5;
      const shift = Math.max(-14, Math.min(14, center * -24));
      scene.style.setProperty("--parallax-y", `${shift.toFixed(1)}px`);
    }
  };
  const onScroll = () => {
    if (!frame) {
      frame = requestAnimationFrame(update);
    }
  };
  window.addEventListener("scroll", onScroll, { passive: true });
  update();
}

// Sections rise into view once. Content that is already on the screen shows
// at once, and nothing hides when the visitor prefers reduced motion.
function setupReveal() {
  setupStagger();
  const items = [...document.querySelectorAll("[data-reveal]")];
  const reveal = (item) => {
    item.classList.add("is-revealed");
    item.dispatchEvent(new CustomEvent("reveal"));
    for (const counter of item.querySelectorAll("[data-count]")) {
      animateCount(counter);
    }
    if (item.hasAttribute("data-count")) {
      animateCount(item);
    }
  };
  if (reduceMotion.matches || !("IntersectionObserver" in window)) {
    items.forEach(reveal);
    return;
  }
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          observer.unobserve(entry.target);
          reveal(entry.target);
        }
      }
    },
    { rootMargin: "0px 0px -6% 0px", threshold: 0.1 },
  );
  for (const item of items) {
    const box = item.getBoundingClientRect();
    if (box.top < innerHeight * 0.94 && box.bottom > 0) {
      item.classList.add("is-revealed", "is-instant");
      requestAnimationFrame(() => {
        item.dispatchEvent(new CustomEvent("reveal"));
        for (const counter of item.querySelectorAll("[data-count]")) {
          animateCount(counter);
        }
      });
    } else {
      observer.observe(item);
    }
  }
  root.classList.add("reveal-ready");
}

setupTheme();
setupHeader();
setupTabs();
setupCopy();
setupCodeBlocks();
setupCharts();
setupReveal();
setupParallax();
