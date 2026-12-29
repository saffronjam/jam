import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInThisContext } from "node:vm";

// Drive the same message boundary used by the WebKit worker, without a DOM.
const script = new URL("../../assets/file-preview/table-reader.js", import.meta.url);
const tableWorker = runInThisContext(readFileSync(script, "utf8") + "\ntableWorker");

function reader(text, chunkSize = 65536, format = "CSV", size, read) {
  const bytes = Buffer.from(text);
  const offsets = [];
  let result;
  const port = {
    postMessage(message) {
      if (!("offset" in message)) {
        result = message;
        return;
      }
      const offset = message.offset;
      offsets.push(offset);
      const data = read ? read(offset) : bytes.subarray(offset, offset + chunkSize);
      queueMicrotask(() => port.onmessage({data: {offset, data: data?.toString("base64")}}));
    },
  };
  tableWorker(port);
  async function page(data = {size: size ?? bytes.length, chunkSize, format}) {
    result = null;
    await port.onmessage({data});
    assert.ok(result);
    return result;
  }
  return {page, offsets};
}

test("quotes, CRLF, escaped quotes, UTF-8 and trailing empty fields across blocks", async () => {
  const csv = '\ufeffCity,Code,Note\r\n"Åland, ""East""",007,"line 1\r\nline 2"\r\n東京,,';
  for (let n = 8; n < Buffer.byteLength(csv); n++) {
    const {rows, next} = await reader(csv, n).page();
    assert.deepEqual(rows, [["City", "Code", "Note"], ['Åland, "East"', "007", "line 1\r\nline 2"], ["東京", "", ""]]);
    assert.equal(next, null);
  }
  assert.deepEqual((await reader("").page()).rows, []);
  assert.deepEqual((await reader("a\rb\r").page()).rows, [["a"], ["b"]]);
});

test("separator detection, explicit formats, overrides and literal formulas", async () => {
  for (const [source, format] of [
    ['"A,B";C\n1;=2+2', "CSV"], ["sep=;\r\nA,B;C\n1;=2+2", "CSV"],
    ["A,B\tC\n1\t=2+2", "TSV"], ["A,B|C\n1|=2+2", "PSV"],
  ]) {
    const input = reader(source, 65536, format);
    assert.deepEqual((await input.page()).rows, [["A,B", "C"], ["1", "=2+2"]]);
    assert.equal((await input.page({separator: ","})).separator, ",");
  }
});

test("pages resume at exact byte boundaries and can be revisited", async () => {
  const rows = Array.from({length: 503}, (_, i) => [String(i), "å\n" + i]);
  const input = reader(rows.map(([i, value]) => i + ',"' + value + '"\r\n').join(""), 39);
  const a = await input.page();
  const b = await input.page({start: a.next});
  const c = await input.page({start: b.next});
  assert.equal(c.next, null);
  assert.deepEqual([...a.rows, ...b.rows, ...c.rows], rows);
  assert.deepEqual(await input.page({start: a.next}), b);
  assert.deepEqual(await input.page({}), a);
});

test("a 5 GiB input needs only one block to open and accepts offsets beyond 32 bits", async () => {
  const size = 5 * 1024 ** 3;
  const input = reader("", 65536, "CSV", size, () => Buffer.from("a,b\n".repeat(16384)));
  const first = await input.page();
  assert.equal(first.rows.length, 250);
  assert.deepEqual(input.offsets, [0]);
  const tail = await input.page({start: size - 4});
  assert.deepEqual(tail.rows, [["a", "b"]]);
  assert.deepEqual(input.offsets, [0, size - 65536]);
});

test("wide and malformed records are bounded, never silently skipped", async () => {
  const input = reader("a,b\n".repeat(200) + "x,".repeat(2000) + "y");
  const a = await input.page();
  assert.equal(a.rows.length, 200);
  assert.equal((await input.page({start: a.next})).rows[0].length, 2001);
  assert.match((await reader('a,"missing').page()).error, /Unclosed/);
  assert.match((await reader(",".repeat(4096)).page()).error, /columns/);
  assert.match((await reader("a".repeat(2 ** 21 + 1)).page()).error, /2 MiB/);
  assert.match((await reader(Buffer.from([0xff])).page()).error, /UTF-8/);
  assert.match((await reader("", 65536, "CSV", 10, () => null).page()).error, /changed/);
});

test("sort covers the full file, keeps the header, and restores file order", async () => {
  const values = Array.from({length: 527}, (_, n) => [String(527 - n), "ID-" + n]);
  const input = reader("Amount,ID\n" + values.map(r => r.join(",")).join("\n"), 35);
  const original = await input.page();
  assert.ok(input.offsets.at(-1) < 4000);
  let page = await input.page({sort: {column: 0, direction: 1}});
  const header = page.rows.shift();
  const result = page.rows;
  while (page.next !== null) {
    page = await input.page({start: page.next});
    result.push(...page.rows);
  }
  assert.deepEqual(header, ["Amount", "ID"]);
  assert.deepEqual(result, values.slice().reverse());
  const descending = await input.page({sort: {column: 0, direction: -1}});
  assert.deepEqual(descending.rows, original.rows);
  const text = await input.page({sort: {column: 1, direction: -1}});
  assert.equal(text.rows[1][1], "ID-526");
  assert.deepEqual(await input.page({sort: {direction: 0}}), original);
});

test("numeric sort accepts decimal commas, ties stay stable and blanks sort last", async () => {
  const input = reader("Item;Price\na;2,40\nb;10,10\nc;\nd;2,4\ne;-3,2");
  await input.page();
  for (const [direction, expected] of [[1, "eadbc"], [-1, "badec"]]) {
    const {rows} = await input.page({sort: {column: 1, direction}});
    assert.equal(rows.slice(1).map(row => row[0]).join(""), expected);
  }
});

test("Find skips sending unmatched pages and respects sorted order", async () => {
  const input = reader("A,B\n" + "1,here\n".repeat(300) + '0,"Find, me"');
  await input.page();
  const skipped = await input.page({query: "find, me"});
  assert.equal(skipped.rows, null);
  const hit = await input.page({query: "find, me", start: skipped.next});
  assert.equal(hit.rows.at(-1)[1], "Find, me");
  const sorted = await input.page({sort: {column: 0, direction: 1}, query: "find, me"});
  assert.equal(sorted.rows[1][1], "Find, me");
});
