"use strict";

const $ = id => document.getElementById(id);
const main = document.querySelector("main");
const controls = document.querySelector("nav");
const alertBox = document.querySelector("[role=alert]");
const reads = new Map();
const queued = [];
let inFlight = 0;
let worker, pdf, resources;
let current = 1, pageWidth = 0, normalWidth;
const nearby = new Set();
const recent = new Map();
const drawer = {zoom: null}, expanded = {zoom: null};
let view = drawer;

// Both hosts reuse one document and reading position. A null zoom tracks
// the width of that host, even if it was resized while the other was open.
function setPdfExpanded(isExpanded) {
  const next = isExpanded ? expanded : drawer;
  if (next === view) return;
  view = next;
  if (!controls.hidden) requestAnimationFrame(() => layout(true));
}

function fail(message) {
  if (!alertBox.hidden) return;
  main.hidden = controls.hidden = true;
  alertBox.hidden = false;
  alertBox.textContent = message;
  worker?.terminate();
  for (const { reject } of reads.values()) reject(new Error(message));
  reads.clear();
  queued.length = 0;
}

function decode(base64) {
  if (Uint8Array.fromBase64) return Uint8Array.fromBase64(base64);
  const bytes = atob(base64);
  const data = new Uint8Array(bytes.length);
  for (let i = 0; i < bytes.length; i++) data[i] = bytes.charCodeAt(i);
  return data;
}

// The desktop supplies versioned chunks from the selected file. No document
// path, file URL or network access is exposed to the renderer.
function read(offset) {
  if (!reads.has(offset)) {
    reads.set(offset, Promise.withResolvers());
    queued.push(offset);
    pump();
  }
  return reads.get(offset).promise;
}
function pump() {
  while (queued.length && inFlight < 2) {
    inFlight++;
    window.webkit.messageHandlers.previewRead.postMessage(queued.shift());
  }
}
function previewChunk(offset, data) {
  const request = reads.get(offset);
  if (!request) return;
  if (!data) return fail("Couldn’t read this PDF. Reopen it if the file changed.");
  reads.delete(offset);
  inFlight--;
  pump();
  request.resolve(decode(data));
}

class Resources {
  async fetch({kind, filename}) {
    resources ??= new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.src = "pdf-resources.js";
      script.onload = resolve;
      script.onerror = reject;
      document.head.append(script);
    });
    await resources;
    const value = window.pdfResources[kind + "/" + filename];
    if (!value) throw new Error("Missing PDF resource");
    return decode(value);
  }
}

async function renderPdf(size, chunkSize, horizontalPadding) {
  if (horizontalPadding != null) $("pages").style.paddingInline = horizontalPadding + "px";
  try {
    const { PDFDataRangeTransport, GlobalWorkerOptions, getDocument } = pdfjsLib;
    const url = URL.createObjectURL(new Blob([window.pdfWorkerSource], {type: "text/javascript"}));
    worker = new Worker(url);
    URL.revokeObjectURL(url);
    window.pdfWorkerSource = null;
    const failed = Promise.withResolvers();
    worker.onerror = () => {
      fail("The PDF renderer stopped.");
      failed.reject(new Error("PDF worker failed"));
    };
    GlobalWorkerOptions.workerPort = worker;
    class Ranges extends PDFDataRangeTransport {
      async requestDataRange(begin, end) {
        try {
          const data = new Uint8Array(end - begin);
          for (let pos = begin; pos < end; pos += chunkSize) {
            const bytes = await read(pos);
            data.set(bytes.subarray(0, end - pos), pos - begin);
          }
          this.onDataRange(begin, data);
        } catch (error) {
          failed.reject(error);
          fail("Couldn’t read this PDF. Reopen it if the file changed.");
        }
      }
    }
    const first = await read(0);
    const input = first.length === size ? {data: first} : {
      range: new Ranges(size, first), rangeChunkSize: chunkSize, disableStream: true, disableAutoFetch: true,
    };
    const task = getDocument({
      ...input, BinaryDataFactory: Resources, useWorkerFetch: false, useSystemFonts: false,
      maxImageSize: 32_000_000, canvasMaxAreaInBytes: 32_000_000,
    });
    pdf = await Promise.race([task.promise, failed.promise]);
    if (pdf.numPages > 5000) return fail("PDFs up to 5,000 pages can be previewed.");
    const initial = await pdf.getPage(1);
    const { width, height } = initial.getViewport({scale: 1});
    if (!(width > 0 && height > 0)) return fail("This PDF has invalid page dimensions.");
    normalWidth = width * 96 / 72;
    pageWidth = width;
    // Reserve page sizes immediately without fetching every page dictionary.
    const fragment = document.createDocumentFragment();
    for (let n = 1; n <= pdf.numPages; n++) {
      const sheet = document.createElement("section");
      sheet.setAttribute("aria-label", "Page " + n);
      sheet.number = n;
      sheet.style.aspectRatio = width + " / " + height;
      fragment.append(sheet);
    }
    $("pages").append(fragment);
    $("count").textContent = "/ " + pdf.numPages;
    $("page").style.width = Math.max(26, String(pdf.numPages).length * 9 + 10) + "px";
    controls.hidden = false;
    layout();
    goToPage(initial.pageNumber);
    await draw($("pages").children[current - 1], initial);
    const observer = new IntersectionObserver(entries => {
      for (const { target, isIntersecting } of entries) {
        if (isIntersecting) {
          recent.delete(target);
          nearby.add(target);
          renderText(target);
        } else if (nearby.delete(target)) {
          retire(target);
        }
      }
      trackPage();
      schedule();
    }, {root: main, rootMargin: "75% 0px"});
    for (const sheet of $("pages").children) observer.observe(sheet);
    new ResizeObserver(() => layout()).observe(main);
  } catch (error) {
    fail(error.name === "PasswordException" ? "This PDF requires a password." : "This PDF couldn’t be opened.");
  }
}

// Keep a few finished pages for reverse scrolling. Bound the extra canvases
// separately from the visible pages, including on high-DPI displays.
function retire(sheet) {
  const canvas = sheet.querySelector("canvas");
  if (sheet.drawn !== pageWidth || !canvas) return discard(sheet);
  sheet.text?.cancel();
  sheet.text = null;
  sheet.querySelector(".textLayer")?.remove();
  sheet.page.cleanup();
  recent.set(sheet, canvas.width * canvas.height);
  let pixels = 0, count = 0;
  for (const [item, size] of [...recent].reverse()) {
    pixels += size;
    count++;
    if (pixels > 8_000_000 || count > 4) {
      recent.delete(item);
      discard(item);
    }
  }
}

function discard(sheet) {
  sheet.render?.cancel();
  sheet.text?.cancel();
  sheet.replaceChildren();
  sheet.page?.cleanup();
  sheet.page = sheet.text = sheet.render = sheet.viewport = null;
  sheet.drawn = 0;
}

let drawing = false;
async function schedule() {
  if (drawing) return;
  drawing = true;
  try {
    while (alertBox.hidden) {
      const sheet = [...nearby].filter(s => s.drawn !== pageWidth)
        .sort((a,b) => Math.abs(a.number - current) - Math.abs(b.number - current))[0];
      if (!sheet) break;
      try {
        const page = await pdf.getPage(sheet.number);
        if (nearby.has(sheet)) await draw(sheet, page);
      } catch (error) {
        if (error.name === "RenderingCancelledException") continue;
        if (!nearby.has(sheet)) continue;
        discard(sheet);
        sheet.textContent = "Couldn’t display page " + sheet.number;
        sheet.drawn = pageWidth;
      }
    }
  } finally { drawing = false; }
}

async function draw(sheet, page) {
  const width = pageWidth;
  const natural = page.getViewport({scale: 1});
  const viewport = page.getViewport({scale: width / natural.width});
  const {height} = viewport;
  const above = sheet.number < current;
  const oldHeight = sheet.offsetHeight;
  sheet.style.aspectRatio = width + " / " + height;
  if (above) position(main.scrollTop + sheet.offsetHeight - oldHeight);
  // Bound both the pixel area and individual dimensions on Retina and at high zoom.
  const scale = Math.min(devicePixelRatio, Math.sqrt(6000000 / (width * height)), 8192 / Math.max(width, height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  sheet.page = page;
  const job = sheet.render = page.render({
    canvas, viewport, transform: [canvas.width / width, 0, 0, canvas.height / height, 0, 0],
  });
  await job.promise;
  if (sheet.render !== job || pageWidth !== width) return;
  sheet.drawn = width;
  sheet.viewport = viewport;
  sheet.render = null;
  sheet.text?.cancel();
  sheet.text = null;
  sheet.replaceChildren(canvas);
  renderText(sheet);
}

function renderText(sheet) {
  if (scrolling || !sheet.viewport || sheet.text || sheet.drawn !== pageWidth) return;
  const {page, viewport} = sheet;
  const container = document.createElement("div");
  container.className = "textLayer";
  container.style.setProperty("--total-scale-factor", viewport.scale * page.userUnit);
  sheet.append(container);
  sheet.text = new pdfjsLib.TextLayer({container, viewport, textContentSource: page.streamTextContent()});
  // A missing or malformed text layer must not hide a rendered page.
  sheet.text.render().then(() => highlightPdf(sheet)).catch(() => container.remove());
}

function layout(changedView = false) {
  if (!main.clientWidth) return;
  const {zoom} = view;
  const inset = parseFloat(getComputedStyle($("pages")).paddingLeft) * 2;
  const width = Math.max(1, Math.min(16384, Math.round(zoom ? normalWidth * zoom : main.clientWidth - inset)));
  $("fit").setAttribute("aria-pressed", String(!zoom));
  if (!changedView && width === pageWidth && $("pages").style.width) return;
  const sheet = $("pages").children[current - 1];
  const fraction = Math.max(0, (main.scrollTop + 12 - sheet.offsetTop) / sheet.offsetHeight);
  const center = changedView ? 0.5 : (main.scrollLeft + main.clientWidth / 2) / pageWidth;
  pageWidth = width;
  $("pages").style.width = (width + inset) + "px";
  position(sheet.offsetTop + fraction * sheet.offsetHeight - 12);
  main.scrollLeft = center * width - main.clientWidth / 2;
  $("scale").textContent = Math.round(100 * width / normalWidth) + "%";
  $("in").disabled = width >= normalWidth * 4;
  $("out").disabled = width <= normalWidth * 0.1;
  for (const item of recent.keys()) discard(item);
  recent.clear();
  for (const item of nearby) item.render?.cancel();
  schedule();
}

function updatePage(n) {
  current = n;
  if (document.activeElement !== $("page")) $("page").value = n;
  $("prev").disabled = n === 1;
  $("next").disabled = n === pdf.numPages;
}
function goToPage(number) {
  const n = Math.min(Math.max(1, Math.round(number) || current), pdf.numPages);
  updatePage(n);
  position($("pages").children[n - 1].offsetTop - 12);
}
// Several short pages can share the same clamped scroll position. Keep an
// explicit page choice until the user actually scrolls away from it.
let positioned;
function position(top) {
  main.scrollTop = top;
  positioned = main.scrollTop;
}
function trackPage() {
  if (!pdf || main.scrollTop === positioned) return;
  positioned = undefined;
  if (main.scrollTop <= 0) return updatePage(1);
  if (main.scrollTop + main.clientHeight >= main.scrollHeight - 1) return updatePage(pdf.numPages);
  const y = main.scrollTop + Math.min(main.clientHeight / 2, 120);
  const item = [...nearby].find(s => y >= s.offsetTop - 12 && y < s.offsetTop + s.offsetHeight);
  if (item && item.number !== current) updatePage(item.number);
}
// WebKit otherwise paints thousands of transparent, individually transformed
// glyphs per frame. Keep the canvas scrolling natively and avoid disturbing a
// live selection. Restore hit testing immediately if the user starts a drag.
let scrolling;
function restoreText() {
  clearTimeout(scrolling);
  scrolling = undefined;
  main.classList.remove("scrolling");
  for (const sheet of nearby) renderText(sheet);
}
main.addEventListener("scroll", () => {
  trackPage();
  if (!window.getSelection()?.isCollapsed) return;
  if (!scrolling) main.classList.add("scrolling");
  clearTimeout(scrolling);
  scrolling = setTimeout(restoreText, 120);
}, {passive: true});
main.addEventListener("pointerdown", restoreText);
$("prev").onclick = () => goToPage(current - 1);
$("next").onclick = () => goToPage(current + 1);
$("page").onfocus = event => event.target.select();
$("page").onchange = event => { goToPage(Number(event.target.value)); event.target.value = current; };
$("page").onkeydown = event => {
  if (event.key === "Enter") event.target.blur();
  if (event.key === "Escape") { event.target.value = current; event.target.blur(); }
};
function magnify(factor) {
  view.zoom = factor && Math.min(4, Math.max(0.1, factor));
  layout();
}
$("out").onclick = () => magnify(pageWidth / normalWidth / 1.25);
$("in").onclick = () => magnify(pageWidth / normalWidth * 1.25);
$("scale").onclick = () => magnify(1);
$("fit").onclick = () => magnify(null);

// Only read text from intervening PDF pages. Render the matching page
// through the usual bounded canvas cache and highlight its live text layer.
let pdfHit;
function highlightPdf(sheet) {
  if (!pdfHit || sheet.number !== pdfHit.number) return;
  const nodes = [...sheet.querySelectorAll(".textLayer span")].map(s => s.firstChild)
    .filter(n => n?.nodeType === Node.TEXT_NODE);
  const range = textRange(nodes, pdfHit.at, pdfHit.query.length);
  if (range) {
    highlightRange(range);
    // Keep an explicit page selection even when the hit is at its very top.
    position(main.scrollTop);
    updatePage(sheet.number);
  }
}
async function findPdf(query, step, cancelled) {
  const old = pdfHit;
  pdfHit = null;
  if (!query || !pdf) return "";
  const direction = step < 0 ? -1 : 1;
  const cursor = step && old?.query === query ? old : null;
  let number = cursor?.number ?? current;
  for (let i = 0; i < pdf.numPages + (cursor ? 1 : 0); i++) {
    const page = await pdf.getPage(number);
    if (cancelled()) return "";
    const text = (await page.getTextContent()).items.map(item => item.str).join("").toLowerCase();
    if (cancelled()) return "";
    const last = i === 0 ? cursor : null;
    const at = direction > 0 ? text.indexOf(query, last ? last.at + query.length : 0)
      : last?.at === 0 ? -1 : text.lastIndexOf(query, last ? last.at - 1 : text.length);
    if (at >= 0) {
      pdfHit = {number, at, query};
      goToPage(number);
      highlightPdf($("pages").children[number - 1]);
      return "Page " + number;
    }
    number = (number - 1 + direction + pdf.numPages) % pdf.numPages + 1;
  }
  return "No match";
}
