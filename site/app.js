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
  if (!header) {
    return;
  }
  const update = () => header.classList.toggle("is-scrolled", window.scrollY > 8);
  window.addEventListener("scroll", update, { passive: true });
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
  list.dispatchEvent(new CustomEvent("tabchange", { detail: { tab }, bubbles: true }));
}

function setupTabs() {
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
    selectTab(current);
  }
}

const ICON_COPY =
  '<svg class="icon-copy" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" ' +
  'stroke-width="1.8" stroke-linejoin="round"><rect x="8.5" y="8.5" width="11" height="11" rx="2.5"/>' +
  '<path d="M15.5 8.5v-2a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/></svg>';
const ICON_CHECK =
  '<svg class="icon-check" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" ' +
  'stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>';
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
    if (pre.closest(".command, .tool, .code-block")) {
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

setupTheme();
setupHeader();
setupTabs();
setupCopy();
setupCodeBlocks();
