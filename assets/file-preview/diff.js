"use strict";

const { Decoration, EditorState, EditorView, lineNumbers, MergeView, ViewPlugin } = CodeMirror;
let comparison;
function applyAppearance(dark, colors, background) {
  document.documentElement.style.backgroundColor = background;
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
  colors.forEach((value, i) => document.documentElement.style.setProperty("--token" + i, value));
}
function syntax(language) {
  if (!Prism.languages[language]) return [];
  function paint(view) {
    const marks = [];
    for (const {from, to} of view.visibleRanges) {
      const start = Math.max(0, from - 16384);
      const source = view.state.sliceDoc(start, Math.min(view.state.doc.length, to + 16384));
      const spans = previewSyntaxRanges(source, language);
      for (let i = 0; i < spans.length; i += 3) {
        const a = Math.max(from, start + spans[i]);
        const b = Math.min(to, start + spans[i] + spans[i + 1]);
        if (b > a) marks.push(Decoration.mark({class: "jam-token" + spans[i + 2]}).range(a, b));
      }
    }
    return Decoration.set(marks, true);
  }
  return ViewPlugin.fromClass(class {
    constructor(view) { this.decorations = paint(view); }
    update(update) { if (update.viewportChanged || update.docChanged) this.decorations = paint(update.view); }
  }, { decorations: plugin => plugin.decorations });
}
function renderDiff(original, working, language, line) {
  if (comparison) comparison.destroy();
  const extensions = [EditorState.readOnly.of(true), EditorView.editable.of(false), lineNumbers(),
    EditorView.lineWrapping, syntax(language)];
  const side = (doc, label) => ({doc, extensions: [extensions,
    EditorView.contentAttributes.of({tabindex: "0", "aria-label": label})]});
  comparison = new MergeView({a: side(original, "HEAD"), b: side(working, "Working Tree"),
    parent: document.querySelector("main"), gutter: true});
  document.querySelector("#identical").hidden = comparison.chunks.length > 0;
  const target = line ? comparison.b.state.doc.line(Math.min(line, comparison.b.state.doc.lines)).from :
    comparison.chunks[0]?.fromB;
  if (target !== undefined) comparison.b.dispatch({effects: EditorView.scrollIntoView(
    Math.min(target, comparison.b.state.doc.length), {y: "center"})});
}
