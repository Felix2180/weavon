// The install commands: select the tab of the visitor's system first, and
// remember the tab that the visitor chooses.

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

// The tab id is "<widget id>-tab-<key>". The key is the same in each widget.
function tabKey(tab) {
  return tab.id.slice(tab.id.lastIndexOf("-tab-") + 5);
}

for (const widget of document.querySelectorAll("[data-install]")) {
  const list = widget.querySelector('[role="tablist"]');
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
      // Storage is not available. The choice applies to this visit only.
    }
  });
}
