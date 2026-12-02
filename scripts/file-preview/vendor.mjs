// Bundle the browser libraries and retain the original licenses of every runtime dependency.
import { readFileSync, writeFileSync } from "node:fs";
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
