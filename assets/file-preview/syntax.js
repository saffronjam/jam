"use strict";

function previewSyntaxRanges(source, language) {
  const styles = {
    comment: 1, prolog: 1, doctype: 1,
    keyword: 2, atrule: 2, tag: 2, builtin: 2, important: 2,
    string: 3, char: 3, regex: 3, 'attr-value': 3, inserted: 3,
    number: 4, boolean: 4, constant: 4, symbol: 4, deleted: 4,
    function: 5, property: 5, key: 5, 'attr-name': 5, selector: 5,
    'class-name': 6, namespace: 6, variable: 6, macro: 6
  };
  let offset = 0;
  const ranges = [];
  function walk(node, style) {
    if (typeof node === "string") {
      if (style && node.length) ranges.push(offset, node.length, style);
      offset += node.length;
    } else if (Array.isArray(node)) {
      for (const child of node) walk(child, style);
    } else {
      walk(node.content, styles[node.type] || styles[node.alias] || style);
    }
  }
  walk(Prism.tokenize(source, Prism.languages[language]), 0);
  return ranges;
}
