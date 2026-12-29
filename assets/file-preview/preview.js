"use strict";

const markdown = window.markdownit({ html: true });
const escapeHtml = markdown.utils.escapeHtml;
const safeTags = new Set("p div span h1 h2 h3 h4 h5 h6 sub sup br hr strong em b i s kbd details summary".split(" "));
let htmlDocument = false;

function renderDocument(source, dark, path) {
  htmlDocument = /\.html?$/i.test(path);
  if (!htmlDocument) return renderMarkdown(source, dark, path);
  renderHTML(source, dark, path);
}

// The bundled renderer is already loaded. Lock down the view before importing
// any document content, including styles, then install only Jam's own handlers.
function renderHTML(source, dark, path) {
  const doc = document;
  const policy = doc.createElement("meta");
  policy.httpEquiv = "Content-Security-Policy";
  policy.content = "default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src jam-image:; base-uri 'none'; form-action 'none'";
  doc.head.append(policy);
  const page = new DOMParser().parseFromString(source, "text/html");
  page.querySelectorAll("script,base,link,meta,iframe,frame,frameset,object,embed,source,input[type=file]")
    .forEach(element => element.remove());
  for (const element of page.querySelectorAll("*")) {
    for (const attribute of element.getAttributeNames()) {
      if (/^(on|autofocus$|srcset$|ping$|target$|download$|xlink:href$|name$)/i.test(attribute)) {
        element.removeAttribute(attribute);
      }
    }
  }
  const base = new URL("jam-file://preview/");
  base.pathname = path;
  for (const link of page.querySelectorAll("a[href],area[href]")) {
    const href = link.getAttribute("href").trim();
    if (href.startsWith("#")) continue;
    link.removeAttribute("href");
    try {
      const url = new URL(href, base);
      if (["http:", "https:"].includes(url.protocol) ||
          (url.protocol === "jam-file:" && url.host === "preview" && !href.includes(":"))) {
        link.setAttribute("href", url.href);
      }
    } catch { /* Leave malformed links as text. */ }
  }
  for (const img of page.querySelectorAll("img[src]")) {
    const src = img.getAttribute("src").trim();
    img.removeAttribute("src");
    const url = localImage(src);
    if (url) img.src = url;
  }
  const defaults = page.createElement("style");
  defaults.textContent = ":root { color-scheme: " + (dark ? "dark" : "light") + " } body { " +
    doc.body.style.cssText + " }";
  page.head.prepend(defaults);
  doc.documentElement.replaceWith(doc.importNode(page.documentElement, true));
  doc.head.prepend(policy);
  doc.documentElement.addEventListener("click", event => {
    const href = event.target.closest("a,area")?.getAttribute("href");
    if (!href?.startsWith("#")) return;
    event.preventDefault();
    try { doc.getElementById(decodeURIComponent(href.slice(1)))?.scrollIntoView(); } catch {}
  });
  // A gallery can opt into text filtering without running its own JavaScript.
  for (const search of doc.querySelectorAll('input[type="search"][data-jam-filter]')) {
    const list = doc.getElementById(search.dataset.jamFilter);
    if (!list) continue;
    search.addEventListener("input", () => {
      const query = search.value.toLowerCase();
      for (const item of list.children) item.hidden = !item.textContent.toLowerCase().includes(query);
    });
  }
}

function dimension(value) {
  return /^\d{1,5}$/.test(value || "") && Number(value) > 0 ? Number(value) : null;
}

function localImage(src) {
  if (!src || /^[a-z][a-z0-9+.-]*:|^[/\\]/i.test(src)) return null;
  const url = new URL("jam-image://preview/");
  try { url.searchParams.set("path", decodeURIComponent(src.split(/[?#]/)[0])); }
  catch { return null; }
  return url.href;
}

function imageMarkup(src, description, width, height) {
  const alt = escapeHtml(description || "Image");
  if (/^https?:\/\//i.test(src)) return '<a href="' + escapeHtml(src) + '">' + alt + '</a>';
  const url = localImage(src);
  if (!url) return alt;
  const attrs = (width ? ' width="' + width + '"' : '') + (height ? ' height="' + height + '"' : '');
  const style = (width ? 'width:' + width + 'px;' : '') +
    (width && height ? 'aspect-ratio:' + width + '/' + height : width ? 'aspect-ratio:1' : '');
  return '<span class="image-slot" style="' + style + '"><img loading="lazy" decoding="async" src="' + escapeHtml(url) +
    '" alt="' + alt + '"' + attrs + '></span>';
}

markdown.renderer.rules.image = (tokens, index) => {
  const token = tokens[index];
  return imageMarkup(token.attrGet("src"), token.content);
};

// Rebuild supported HTML tags. Only attributes emitted here reach the live document.
markdown.renderer.rules.html_inline = (tokens, index) => {
  const raw = tokens[index].content;
  const tag = /^<(\/?)([a-z][a-z0-9]*)\b/i.exec(raw);
  if (!tag) return escapeHtml(raw);
  const name = tag[2].toLowerCase();
  if (!safeTags.has(name) && name !== "img" && name !== "a") return escapeHtml(raw);
  if (tag[1]) return name === "img" ? "" : "</" + name + ">";
  const template = document.createElement("template");
  template.innerHTML = raw;
  const attrs = template.content.firstElementChild;
  if (!attrs) return "";
  if (name === "img") return imageMarkup(attrs.getAttribute("src"), attrs.getAttribute("alt"),
    dimension(attrs.getAttribute("width")), dimension(attrs.getAttribute("height")));
  if (name === "a") {
    const href = (attrs.getAttribute("href") || "").trim();
    return href && markdown.validateLink(href) ? '<a href="' + escapeHtml(href) + '">' : '<a>';
  }
  const align = attrs.getAttribute("align");
  return "<" + name + (["center", "left", "right"].includes(align) ? ' align="' + align + '"' : '') + ">";
};
markdown.renderer.rules.html_block = (tokens, index) => markdown.renderInline(tokens[index].content) + "\n";

function sizeImage(img, width, height) {
  if (!width || !height) return;
  const fixedWidth = dimension(img.getAttribute("width"));
  const fixedHeight = dimension(img.getAttribute("height"));
  const box = img.parentElement;
  box.style.width = (fixedWidth || (fixedHeight ? fixedHeight * width / height : width)) + "px";
  box.style.aspectRatio = fixedWidth && fixedHeight ? fixedWidth + "/" + fixedHeight : width + "/" + height;
}

// The native reader sends dimensions as soon as the first chunk identifies the raster.
function previewImageSize(url, width, height) {
  if (htmlDocument) return;
  for (const img of document.querySelectorAll(".image-slot img")) {
    if (img.src === url) sizeImage(img, width, height);
  }
}

const rasterWidths = [96, 160, 240, 320, 400, 512, 640, 800, 1024, 1280, 1600, 2048, 2560, 3200, 4096];

function imageCandidate(url, pixels) {
  const source = new URL(url);
  source.pathname = "/scaled/" + pixels;
  return source.href + " " + pixels + "w";
}

// Keep the intrinsic width independent of the selected bitmap. Using the
// measured width for "sizes" would stop a max-width image growing back when
// the drawer widens. Only switch sources when we cross a resolution step.
const imageWidths = new ResizeObserver(entries => {
  for (const { target: img, contentRect } of entries) {
    const required = contentRect.width * window.devicePixelRatio;
    if (!required) continue;
    const width = parseInt(img.sizes, 10);
    const pixels = rasterWidths.find(w => w >= required && w < width);
    const candidate = pixels ? imageCandidate(img.src, pixels) : img.src + " " + width + "w";
    if (candidate !== img.srcset) img.srcset = candidate;
  }
});

// WebKitGTK supplies filtered versions of still rasters. HTML owns its layout,
// while Markdown provides a sized slot and a predictable column width.
function previewImageSources(url, width) {
  if (width <= rasterWidths[0]) return;
  for (const img of document.images) {
    if (img.src !== url || img.srcset) continue;
    if (htmlDocument) {
      img.sizes = width + "px";
      const observe = () => imageWidths.observe(img, {
        box: "devicePixelContentBoxSize" in ResizeObserverEntry.prototype ? "device-pixel-content-box" : "content-box"
      });
      if (img.complete) observe();
      else img.addEventListener("load", observe, { once: true });
      continue;
    }
    const apply = () => {
      const variants = rasterWidths.filter(w => w < width).map(w => imageCandidate(url, w));
      variants.push(url + " " + width + "w");
      img.sizes = "auto, (max-width: 80ch) 92vw, 80ch";
      img.srcset = variants.join(", ");
    };
    if (img.parentElement.classList.contains("ready")) apply();
    else img.addEventListener("preview-ready", apply, { once: true });
  }
}

function showImages(main) {
  for (const img of main.querySelectorAll(".image-slot img")) {
    const reveal = async () => {
      try { await img.decode(); } catch { if (!img.naturalWidth) return; }
      sizeImage(img, img.naturalWidth, img.naturalHeight);
      img.parentElement.classList.add("ready");
      img.dispatchEvent(new Event("preview-ready"));
    };
    const failed = () => img.parentElement.replaceWith(document.createTextNode(img.alt));
    if (img.complete) { if (img.naturalWidth) reveal(); else failed(); }
    else {
      img.addEventListener("load", reveal, { once: true });
      img.addEventListener("error", failed, { once: true });
    }
  }
}

let library;
function loadMermaid() {
  if (!library) {
    library = new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.src = "mermaid.min.js";
      script.onload = () => resolve(window.mermaid);
      script.onerror = () => reject(new Error("Unable to load Mermaid"));
      document.head.append(script);
    });
  }
  return library;
}

let generation = 0;
async function renderMarkdown(source, dark, path) {
  const version = ++generation;
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
  const main = document.querySelector("main");
  main.innerHTML = markdown.render(source);
  showImages(main);
  const base = new URL("jam-file://preview/");
  base.pathname = path;
  const headings = new Map();
  for (const heading of main.querySelectorAll("h1,h2,h3,h4,h5,h6")) {
    const slug = heading.textContent.toLowerCase().trim().replace(/[^\p{L}\p{N}_ -]/gu, "").replace(/ /g, "-");
    let key = slug;
    for (let n = 1; headings.has(key); n++) key = slug + "-" + n;
    headings.set(key, heading);
  }
  for (const link of main.querySelectorAll("a[href]")) {
    const href = link.getAttribute("href");
    if (href.startsWith("#")) {
      link.addEventListener("click", event => {
        event.preventDefault();
        try { headings.get(decodeURIComponent(href.slice(1)))?.scrollIntoView(); } catch {}
      });
    } else if (!/^[a-z][a-z0-9+.-]*:|^\/\//i.test(href)) {
      link.href = new URL(href, base).href;
    }
  }
  for (const [index, code] of [...main.querySelectorAll("pre > code.language-mermaid")].entries()) {
    if (version !== generation) return;
    const figure = document.createElement("figure");
    const pre = code.parentElement;
    try {
      const mermaid = await loadMermaid();
      if (version !== generation) return;
      mermaid.initialize({ startOnLoad: false, securityLevel: "strict", theme: dark ? "dark" : "default",
        suppressErrorRendering: true, htmlLabels: false });
      const { svg } = await mermaid.render("diagram-" + version + "-" + index, code.textContent);
      figure.innerHTML = svg;
      pre.replaceWith(figure);
    } catch {
      pre.replaceWith(figure);
      const caption = document.createElement("figcaption");
      caption.textContent = "Unable to render this Mermaid diagram.";
      figure.append(caption, pre);
    }
  }
}
