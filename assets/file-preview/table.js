"use strict";

const main = document.querySelector("main");
const nav = document.querySelector("nav");
const statusLine = document.querySelector("[role=status]");
const delimiter = document.getElementById("delimiter");
const select = document.getElementById("separator");
const choices = document.getElementById("choices");
const options = [...choices.children];
const rangeLabel = document.getElementById("range");
const previous = document.getElementById("prev");
const cancelSort = document.getElementById("cancel");
const next = document.getElementById("next");
let worker, pending, page = 0, current, header, sort;
const pages = [{number: 1}];

function previewChunk(offset, data) {
  worker.postMessage({offset, data});
}

function showRows(rows, start, header) {
  const columns = Math.max(header.length, ...rows.map(row => row.length));
  const numeric = header.map((_, col) => rows.some(row => row[col]) &&
    rows.every(row => !row[col] || /^[+-]?\d+(?:[.,]\d+)?%?$/.test(row[col])));
  function line(fields, number, isHeader) {
    const row = document.createElement("tr");
    const index = document.createElement("th");
    index.scope = "row";
    index.textContent = number;
    row.append(index);
    for (let col = 0; col < columns; col++) {
      const cell = document.createElement(isHeader ? "th" : "td");
      if (isHeader) {
        cell.scope = "col";
        cell.tabIndex = 0;
        cell.title = "Sort by " + (fields[col] || "column " + (col + 1));
        if (sort?.column === col) cell.setAttribute("aria-sort", sort.direction > 0 ? "ascending" : "descending");
      }
      if (numeric[col]) cell.className = "numeric";
      const value = fields[col] ?? "";
      // Treat every field as literal text, including formulas and markup.
      const lines = value.slice(0, 4096).split(/\r\n?|\n/, 4);
      cell.textContent = lines.slice(0, 3).join("\n") + (lines.length > 3 || value.length > 4096 ? "…" : "");
      if (value.length > 4096) cell.title = "Long field truncated. Switch to Raw for the full text.";
      else if (value.length > 30 || lines.length > 3) cell.title = value;
      row.append(cell);
    }
    return row;
  }
  document.querySelector("thead").replaceChildren(line(header, 1, true));
  document.querySelector("tbody").replaceChildren(...rows.map((row, i) => line(row, start + i, false)));
  main.scrollTop = 0;
}

function installDelimiterMenu() {
  function show(open) {
    choices.hidden = !open;
    select.setAttribute("aria-expanded", String(open));
    if (open) choices.querySelector('[aria-checked=true]')?.focus();
  }
  select.onclick = () => show(choices.hidden);
  for (const option of options) {
    option.onclick = () => {
      show(false);
      select.focus();
      if (option.value !== current.separator) load(0, {separator: option.value});
    };
  }
  delimiter.onkeydown = event => {
    const index = options.indexOf(document.activeElement);
    const count = options.length;
    switch (event.key) {
      case "ArrowUp":
      case "ArrowDown":
        if (choices.hidden) show(true);
        else options[(index + (event.key === "ArrowUp" ? -1 : 1) + count) % count].focus();
        break;
      case "Escape":
        if (choices.hidden) return;
        show(false);
        select.focus();
        break;
      default: return;
    }
    event.preventDefault();
    event.stopPropagation();
  };
  document.addEventListener("pointerdown", event => {
    if (!delimiter.contains(event.target)) show(false);
  });
  delimiter.onfocusout = event => {
    if (event.relatedTarget && !delimiter.contains(event.relatedTarget)) show(false);
  };
  window.addEventListener("blur", () => show(false));
}

function busy(value) {
  previous.disabled = value || page === 0;
  next.disabled = value || !pages[page + 1];
  select.disabled = value;
  main.setAttribute("aria-busy", String(value));
}

function request(data) {
  return new Promise((resolve, reject) => {
    pending = {resolve, reject};
    worker.postMessage(data);
  });
}

function remember(i, data) {
  if (data.next !== null) pages[i + 1] = {start: data.next, number: pages[i].number + data.count};
}

function display(i, data) {
  current = data;
  page = i;
  remember(page, data);
  for (const option of options) {
    const checked = option.value === data.separator;
    option.setAttribute("aria-checked", String(checked));
    if (checked) {
      select.firstElementChild.textContent = option.textContent;
      select.setAttribute("aria-label", "Delimiter, " + option.textContent);
    }
  }
  const first = pages[page].number;
  const last = first + data.count - 1;
  if (!page) header = data.rows[0];
  showRows(page ? data.rows : data.rows.slice(1), page ? first : 2, header);
  rangeLabel.textContent = first === last ? "Row " + first : "Rows " + first + "–" + last;
}

async function load(i, options = {}) {
  if (pending) return;
  busy(true);
  statusLine.hidden = true;
  const original = rangeLabel.textContent;
  try {
    const data = await request({...pages[i], ...options});
    if (data.cancelled) { rangeLabel.textContent = original; return; }
    if ("sort" in options || options.separator) {
      pages.length = 1;
      sort = options.sort?.direction ? options.sort : null;
      if (options.separator) main.scrollLeft = 0;
    }
    if (!data.count) throw Error("This table is empty.");
    display(i, data);
  } catch (error) {
    rangeLabel.textContent = original;
    statusLine.hidden = false;
    statusLine.textContent = error.message;
  } finally {
    cancelSort.hidden = true;
    delimiter.hidden = false;
    busy(false);
  }
}

function toggleSort(cell) {
  if (!cell || select.disabled) return;
  const column = cell.cellIndex - 1;
  const direction = column !== sort?.column ? 1 : sort.direction === 1 ? -1 : 0;
  const focus = cell === document.activeElement;
  load(0, {sort: {column, direction}}).then(() => {
    if (focus) main.querySelector("thead tr")?.cells[column + 1]?.focus({preventScroll: true});
  });
}

async function renderTable(size, chunkSize, format) {
  const source = "(" + tableWorker.toString() + ")(self)";
  const url = URL.createObjectURL(new Blob([source], {type: "text/javascript"}));
  try { worker = new Worker(url); }
  finally { URL.revokeObjectURL(url); }
  worker.onerror = () => {
    pending?.reject(Error("The table reader stopped. Reopen this file or switch to Raw."));
    pending = null;
  };
  worker.onmessage = ({data}) => {
    if ("percent" in data) {
      rangeLabel.textContent = data.percent < 100 ? "Sorting " + data.percent + "%" : "Sorting…";
      cancelSort.hidden = data.percent === 100;
      delimiter.hidden = !cancelSort.hidden;
      return;
    }
    if ("offset" in data) {
      window.webkit.messageHandlers.previewRead.postMessage(data.offset);
      return;
    }
    if (data.error) pending.reject(Error(data.error));
    else pending.resolve(data);
    pending = null;
  };
  cancelSort.onclick = () => worker.postMessage({cancel: true});
  next.onclick = () => load(page + 1);
  previous.onclick = () => load(page - 1);
  installDelimiterMenu();
  main.onclick = event => toggleSort(event.target.closest("th[scope=col]"));
  main.onkeydown = event => {
    if (event.key === "Enter" || event.key === " ") {
      const cell = event.target.closest("th[scope=col]");
      if (cell) { event.preventDefault(); toggleSort(cell); }
    }
  };
  nav.hidden = !size;
  await load(0, {size, chunkSize, format});
}

// Only the matching page is rendered. Keep byte boundaries for Previous,
// even when Find jumps thousands of pages ahead.
let matched;
async function findTable(query, step, cancelled) {
  main.querySelector(".found")?.classList.remove("found");
  const old = matched;
  matched = null;
  if (!query) return "";
  if (select.disabled || !current) return "Busy";
  busy(true);
  let i = page;
  const cursor = step && old?.data === current && old.query === query ? old : null;
  let wrapped = false;
  try {
    while (!cancelled()) {
      const data = i === page ? current : await request({start: pages[i].start, query});
      if (cancelled()) break;
      remember(i, data);
      if (data.rows) {
        const hits = [];
        data.rows.forEach((row, r) => row.forEach((value, c) => {
          if (value.toLowerCase().includes(query)) hits.push({r, c});
        }));
        if (step < 0) hits.reverse();
        const hit = hits.find(({r, c}) => {
          if (!cursor || i !== page || wrapped) return true;
          return ((r - cursor.r) || (c - cursor.c)) * step > 0;
        });
        if (hit) {
          if (i !== page) display(i, data);
          matched = {...hit, data, query};
          const cell = main.querySelector("table").rows[hit.r + (i ? 1 : 0)].cells[hit.c + 1];
          cell.classList.add("found");
          cell.scrollIntoView({block: "center", inline: "center", behavior: "instant"});
          return "Row " + (pages[i].number + hit.r);
        }
      }
      if (wrapped && i === page) break;
      if (step < 0 && !i) {
        // Resolve unknown page boundaries before wrapping backwards.
        while (pages.length && !cancelled()) {
          const last = pages.length - 1;
          const tail = last === page ? current : await request({start: pages[last].start, query});
          if (tail.next === null) break;
          remember(last, tail);
        }
        i = pages.length - 1;
      } else if (step < 0) i--;
      else i = data.next === null ? 0 : i + 1;
      if (i === page) wrapped = true;
    }
    return "No match";
  } finally {
    busy(false);
  }
}
