"use strict";

// The native entry keeps focus. Serialize lookups so a new query cancels
// an in-flight scan without racing the table's single chunk reader.
let findVersion = 0, finding = Promise.resolve();
function findPreview(value, step) {
  const version = ++findVersion;
  const cancelled = () => version !== findVersion;
  finding = finding.then(async () => {
    if (cancelled()) return "";
    const query = value.toLowerCase();
    CSS.highlights?.delete("jam-find");
    if (typeof findTable === "function") return findTable(query, step, cancelled);
    if (typeof findDiff === "function") return findDiff(query, step);
    if (typeof findPdf === "function") return findPdf(query, step, cancelled);
    return findDocument(query, step);
  }).catch(() => "Find failed");
  return finding;
}

function highlightRange(range) {
  if (CSS.highlights) {
    if (!document.querySelector("style[data-jam-find]")) {
      const style = document.createElement("style");
      style.dataset.jamFind = "";
      style.textContent = "::highlight(jam-find) { background-color: #ffba2680; }";
      document.head.append(style);
    }
    CSS.highlights.set("jam-find", new Highlight(range));
  } else {
    const selection = getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
  }
  const rect = range.getBoundingClientRect();
  if (rect.top < 0 || rect.bottom > innerHeight - 36 || rect.left < 0 || rect.right > innerWidth) {
    range.startContainer.parentElement.scrollIntoView({block: "center", inline: "center", behavior: "instant"});
    // A long block such as <pre> may be taller than the viewport.
    const top = range.getBoundingClientRect().top;
    if (top < 0 || top > innerHeight) window.scrollBy(0, top - innerHeight / 2);
  }
}

// Map a match across inline formatting or adjacent PDF glyph spans.
function textRange(nodes, offset, length) {
  const range = document.createRange();
  for (const node of nodes) {
    if (offset >= node.length) { offset -= node.length; continue; }
    if (offset >= 0) range.setStart(node, offset);
    if (offset + length <= node.length) {
      range.setEnd(node, offset + length);
      return range;
    }
    offset -= node.length;
  }
}

let documentHit = -1;
function findDocument(query, step) {
  if (!query) { documentHit = -1; return ""; }
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  const groups = [];
  let previous;
  for (let node; (node = walker.nextNode());) {
    const element = node.parentElement;
    if (element.closest("style,script,noscript,[hidden]") || !element.getClientRects().length) continue;
    const block = element.closest("p,div,li,th,td,tr,h1,h2,h3,h4,h5,h6,pre,section,article");
    if (block !== previous || !groups.length) groups.push([]);
    previous = block;
    groups.at(-1).push(node);
  }
  const hits = [];
  for (const nodes of groups) {
    const text = nodes.map(n => n.data).join("").toLowerCase();
    for (let at = text.indexOf(query); at >= 0; at = text.indexOf(query, at + query.length)) {
      hits.push([nodes, at]);
    }
  }
  if (!hits.length) return "No match";
  documentHit = step ? (documentHit + step + hits.length) % hits.length : 0;
  const [nodes, at] = hits[documentHit];
  highlightRange(textRange(nodes, at, query.length));
  return (documentHit + 1) + "/" + hits.length;
}
