// Bundle the browser libraries and retain the original licenses of every runtime dependency.
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { build } from "esbuild";

const dest = "../../assets/file-preview/";
await build({
  entryPoints: ["codemirror.js"], outfile: dest + "codemirror.min.js",
  bundle: true, minify: true, format: "iife", globalName: "CodeMirror",
});
const components = "core markup css clike javascript typescript jsx tsx rust json toml yaml ini python bash c cpp go swift java ruby sql docker makefile diff markdown".split(" ");
const prism = "node_modules/prismjs/";
const version = JSON.parse(readFileSync(prism + "package.json")).version;
writeFileSync(dest + "prism.min.js", [
  "/* PrismJS " + version + " | MIT | " + components.join(" ") + " */",
  ...components.map(c => readFileSync(prism + "components/prism-" + c + ".min.js", "utf8").trimEnd()),
  "",
].join("\n"));
writeFileSync(dest + "prism-LICENSE.txt", readFileSync(prism + "LICENSE"));
const licenses = [];
for (const [path, metadata] of Object.entries(JSON.parse(readFileSync("package-lock.json")).packages)) {
  if (!path || metadata.dev || path === "node_modules/prismjs") continue;
  const name = JSON.parse(readFileSync(path + "/package.json")).name;
  licenses.push(name + " " + metadata.version + "\n\n" + readFileSync(path + "/LICENSE", "utf8"));
}
writeFileSync(dest + "codemirror-LICENSE.txt", licenses.join("\n"));

// WebKit file URLs cannot reliably import module workers. Keep the parser in
// a real worker, constructed from the same pinned offline build on both desktops.
const pdf = "node_modules/pdfjs-dist/";
const library = async name => (await build({
  entryPoints: [pdf + "legacy/build/" + name + ".mjs"],
  bundle: true, minify: true, format: "iife", target: "safari17", write: false,
  define: { "import.meta.url": "undefined" },
})).outputFiles[0].text;
const notice = "/* PDF.js " + JSON.parse(readFileSync(pdf + "package.json")).version +
  " | Mozilla Foundation | Apache-2.0 | See pdf-LICENSE.txt */\n";
writeFileSync(dest + "pdf.min.js", notice + await library("pdf") +
  "globalThis.pdfWorkerSource=" + JSON.stringify(await library("pdf.worker")) + ";\n");

// Load fallback fonts, character maps and image codecs only for PDFs that
// need them. A document can only request names in this fixed table.
const data = {};
const notices = [readFileSync(pdf + "LICENSE", "utf8")];
for (const [dir, kind] of [["cmaps","cMapUrl"], ["standard_fonts","standardFontDataUrl"], ["wasm","wasmUrl"]]) {
  for (const name of readdirSync(pdf + dir).sort()) {
    const file = pdf + dir + "/" + name;
    if (name.startsWith("LICENSE")) {
      notices.push(dir + "/" + name + "\n\n" + readFileSync(file, "utf8"));
    } else if (dir !== "wasm" || (name.endsWith(".wasm") && !name.startsWith("quickjs"))) {
      data[kind + "/" + name] = readFileSync(file).toString("base64");
    }
  }
}
writeFileSync(dest + "pdf-resources.js", notice + "globalThis.pdfResources=" + JSON.stringify(data) + ";\n");
writeFileSync(dest + "pdf-LICENSE.txt", notices.map(t => t.replace(/[ \t]+$/gm, "").trimEnd()).join("\n\n") + "\n");
