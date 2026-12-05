// The compatibility report: a pre-indexed instant filter over the static
// tables, with a status switch and live counts per table.

const search = document.getElementById("filter-text");
const status = document.getElementById("filter-status");
const count = document.getElementById("filter-count");
const sections = [...document.querySelectorAll("section.matrix")].map((section) => ({
  section,
  badge: section.querySelector("[data-count]"),
  rows: [...section.querySelectorAll("tbody tr")].map((el) => ({
    el,
    status: el.dataset.status,
    text: el.textContent.toLowerCase(),
    hidden: false,
  })),
}));
const total = sections.reduce((sum, s) => sum + s.rows.length, 0);
let wanted = "all";

function apply() {
  const text = search.value.trim().toLowerCase();
  let shown = 0;
  for (const s of sections) {
    let here = 0;
    for (const row of s.rows) {
      const hide = !((wanted === "all" || row.status === wanted) && (text === "" || row.text.includes(text)));
      if (hide !== row.hidden) {
        row.hidden = hide;
        row.el.hidden = hide;
      }
      here += hide ? 0 : 1;
    }
    shown += here;
    s.badge.textContent = here === s.rows.length ? String(here) : `${here} of ${s.rows.length}`;
    s.section.classList.toggle("is-empty", here === 0);
  }
  count.textContent = `${shown} of ${total} rows`;
}

if (search && status && count) {
  const radios = [...status.querySelectorAll('[role="radio"]')];
  const pick = (radio, focus) => {
    for (const r of radios) {
      r.setAttribute("aria-checked", String(r === radio));
      r.tabIndex = r === radio ? 0 : -1;
    }
    if (focus) {
      radio.focus();
    }
    wanted = radio.dataset.v;
    apply();
  };
  radios.forEach((radio, i) => {
    radio.tabIndex = i === 0 ? 0 : -1;
    radio.addEventListener("click", () => pick(radio, false));
  });
  status.addEventListener("keydown", (e) => {
    const index = radios.indexOf(document.activeElement);
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (index >= 0 && step) {
      e.preventDefault();
      pick(radios[(index + step + radios.length) % radios.length], true);
    }
  });
  search.addEventListener("input", apply);
  apply();
}
