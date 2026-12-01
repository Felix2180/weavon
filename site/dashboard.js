// The compatibility report: filter the static tables by text and status.

const search = document.getElementById("filter-text");
const status = document.getElementById("filter-status");
const count = document.getElementById("filter-count");
const rows = [...document.querySelectorAll("table[data-filterable] tbody tr")];

function apply() {
  const text = search.value.trim().toLowerCase();
  const wanted = status.value;
  let shown = 0;
  for (const row of rows) {
    const match =
      (wanted === "all" || row.dataset.status === wanted) &&
      (text === "" || row.textContent.toLowerCase().includes(text));
    row.hidden = !match;
    if (match) {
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
