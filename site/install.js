// Install page interactions: OS-aware install tabs that remember the last
// choice, and the --as-pandoc toggle.

import { selectTab } from "./app.js";

const KEY = "weavon-install-tab";

function savedKey() {
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

function isWindows() {
  const platform = navigator.userAgentData?.platform ?? navigator.platform ?? "";
  return /^win/i.test(platform) || /\bWindows\b/.test(navigator.userAgent);
}

function tabKey(tab) {
  return tab.id.slice(tab.id.lastIndexOf("-tab-") + 5);
}

function initInstall() {
  for (const widget of document.querySelectorAll("[data-install]")) {
    const list = widget.querySelector('[role="tablist"]');
    if (!list) {
      continue;
    }
    const saved = savedKey();
    const tab =
      (saved && document.getElementById(`${widget.id}-tab-${saved}`)) ||
      list.querySelector(`[data-os="${isWindows() ? "windows" : "unix"}"]`);
    if (tab && list.contains(tab)) {
      selectTab(tab);
    }
    list.addEventListener("tabchange", (event) => {
      try {
        localStorage.setItem(KEY, tabKey(event.detail.tab));
      } catch {
        // Storage is unavailable.
      }
    });

    const toggle = widget.querySelector("[data-as-pandoc]");
    if (toggle) {
      const syncCommands = () => {
        const asPandoc = toggle.checked;
        for (const cmd of widget.querySelectorAll(".install-cmd")) {
          const code = cmd.querySelector("pre code");
          const target = asPandoc ? cmd.dataset.pandocCmd : cmd.dataset.baseCmd;
          if (code && target) {
            code.textContent = target;
          }
        }
      };
      toggle.addEventListener("change", syncCommands);
      syncCommands();
    }
  }
}

initInstall();
