"use strict";

const main = document.querySelector("main");
const nav = document.querySelector("nav");
const statusLine = document.querySelector("[role=status]");
const select = document.querySelector("select");
const previous = document.getElementById("prev");
const next = document.getElementById("next");
let worker;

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
      if (isHeader) cell.scope = "col";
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

// Keep offsets instead of accumulating parsed rows as the user pages forward.
async function renderTable(size, chunkSize, format) {
  const source = "(" + tableWorker.toString() + ")(self)";
  const url = URL.createObjectURL(new Blob([source], {type: "text/javascript"}));
  try { worker = new Worker(url); }
  finally { URL.revokeObjectURL(url); }

  const pages = [{number: 1}];
  let page = 0, header;
  let ready;
  const rendered = new Promise(resolve => { ready = resolve; });
  function load(request) {
    previous.disabled = next.disabled = select.disabled = true;
    main.setAttribute("aria-busy", "true");
    worker.postMessage(request);
  }
  function finish(message) {
    main.removeAttribute("aria-busy");
    statusLine.hidden = !message;
    statusLine.textContent = message || "";
    nav.hidden = !size;
    previous.disabled = page === 0;
    next.disabled = !pages[page + 1];
    select.disabled = false;
    ready();
  }
  worker.onerror = () => finish("The table reader stopped. Reopen this file or switch to Raw.");
  worker.onmessage = ({data}) => {
    if ("offset" in data) {
      window.webkit.messageHandlers.previewRead.postMessage(data.offset);
      return;
    }
    const {rows, separator, error} = data;
    if (separator) select.value = separator;
    if (error || !rows.length) {
      document.querySelector("thead").replaceChildren();
      document.querySelector("tbody").replaceChildren();
      nav.querySelector("span").textContent = "";
      finish(error || "This table is empty.");
      return;
    }
    const first = pages[page].number;
    const last = first + rows.length - 1;
    if (data.next !== null) pages[page + 1] = {start: data.next, number: last + 1};
    if (!page) header = rows.shift();
    showRows(rows, page ? first : 2, header);
    nav.querySelector("span").textContent = first === last ? "Row " + first : "Rows " + first + "–" + last;
    finish();
  };
  next.onclick = () => load(pages[++page]);
  previous.onclick = () => load(pages[--page]);
  select.onchange = () => {
    pages.length = 1;
    page = 0;
    main.scrollLeft = 0;
    load({separator: select.value});
  };
  load({size, chunkSize, format});
  await rendered;
}
