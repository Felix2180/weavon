// The compatibility report: pre-indexed instant filter over static tables.

const search = document.getElementById("filter-text");
const status = document.getElementById("filter-status");
const count = document.getElementById("filter-count");
const rows = [...document.querySelectorAll("table[data-filterable] tbody tr")].map((el) => ({
  el,
  status: el.dataset.status,
  text: el.textContent.toLowerCase(),
  hidden: false,
}));

function apply() {
  const text = search.value.trim().toLowerCase();
  const wanted = status.value;
  let shown = 0;
  for (const row of rows) {
    const hide = !((wanted === "all" || row.status === wanted) && (text === "" || row.text.includes(text)));
    if (hide !== row.hidden) {
      row.hidden = hide;
      row.el.hidden = hide;
    }
    if (!hide) {
      shown += 1;
    }
  }
  count.textContent = `${shown} of ${rows.length} rows`;
}

if (search && status && count) {
  search.addEventListener("input", apply);
  status.addEventListener("change", apply);
  apply();
}
