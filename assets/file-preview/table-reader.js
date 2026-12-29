"use strict";

// Each request starts on a record boundary. Only the last input block, one
// field buffer and the current output page need to fit in memory.
function tableWorker(port) {
  const maxRecord = 2 * 1024 * 1024;
  const field = new Uint8Array(maxRecord);
  const decoder = new TextDecoder("utf-8", {fatal: true, ignoreBOM: true});
  let size, chunkSize, separator, first, block, base, pending, headerWidth;

  // Sorting indexes one key and one byte offset per record. Keep a small
  // block cache for random reads, never a copy of the parsed table.
  let index, cancelled;
  const cache = new Map();
  async function load(position) {
    const offset = position - position % chunkSize;
    if (offset === base) return;
    if (cache.has(offset)) {
      base = offset;
      block = cache.get(offset);
      return;
    }
    const data = await new Promise(resolve => {
      pending = {offset, resolve};
      port.postMessage({offset});
    });
    if (!data) throw Error("Couldn’t read this table. Reopen it if the file changed.");
    const bytes = Uint8Array.fromBase64 ? Uint8Array.fromBase64(data) :
      Uint8Array.from(atob(data), c => c.charCodeAt(0));
    if (bytes.length !== Math.min(size - offset, chunkSize)) throw Error("Incomplete table data.");
    if (index) {
      if (cache.size >= 128) cache.delete(cache.keys().next().value);
      cache.set(offset, bytes);
    }
    block = bytes;
    base = offset;
  }

  // Spreadsheet exports sometimes have a delimiter directive before the header.
  async function detect(format) {
    first = 0;
    if (!size) return ",";
    await load(0);
    if (block[0] === 239 && block[1] === 187 && block[2] === 191) first = 3;
    if (format === "TSV") return "\t";
    if (format === "PSV") return "|";
    const directive = /^sep=([,;\t|])(\r\n|\n|\r)/i.exec(
      String.fromCharCode(...block.subarray(first, first + 7)));
    if (directive) {
      first += directive[0].length;
      return directive[1];
    }
    const counts = new Map([[44, 0], [59, 0], [9, 0], [124, 0]]);
    let quoted = false;
    for (const byte of block.subarray(first)) {
      if (byte === 34) quoted = !quoted;
      if (quoted) continue;
      if (byte === 10 || byte === 13) break;
      if (counts.has(byte)) counts.set(byte, counts.get(byte) + 1);
    }
    return String.fromCharCode([...counts].sort((a, b) => b[1] - a[1])[0][0]);
  }

  async function recordAt(record, column) {
    const row = [], delimiter = separator.charCodeAt(0);
    let at = record;
    let used = 0, quoted = false, closed = false;
    for (;;) {
      if (at < size && (at < base || at >= base + block.length)) await load(at);
      const byte = at < size ? block[at++ - base] : -1;
      if (at - record > maxRecord) throw Error("A row exceeds 2 MiB. Switch to Raw to read it.");
      if (quoted) {
        if (byte === -1) throw Error("Unclosed quoted field. Check the delimiter or switch to Raw.");
        if (byte === 34) {
          quoted = false;
          closed = true;
        } else field[used++] = byte;
      } else if (byte === 34 && (closed || !used)) {
        if (closed) field[used++] = 34;
        quoted = true;
        closed = false;
      } else if (byte === delimiter || byte === 10 || byte === 13 || byte === -1) {
        if (row.length === 4096) throw Error("A row exceeds 4,096 columns. Switch to Raw to read it.");
        row.push(column === undefined || row.length === column
          ? decoder.decode(field.subarray(0, used)) : "");
        used = 0;
        closed = false;
        if (byte === delimiter) continue;
        if (byte === 13 && at < size) {
          await load(at);
          if (block[at - base] === 10) at++;
        }
        break;
      } else {
        closed = false;
        field[used++] = byte;
      }
    }
    return {row, end: at};
  }

  function number(value) {
    return /^[+-]?\d+(?:[.,]\d+)?%?$/.test(value)
      ? Number(value.replace(",", ".").replace("%", "")) : NaN;
  }

  async function sort({column, direction}) {
    if (!direction) {
      index = null;
      cache.clear();
      return;
    }
    if (index?.column !== column) {
      // Only a deliberate sort scans the file. Give up before a pathological
      // number of records or very large keys can exhaust the web process.
      const keys = [], offsets = [];
      let at = (await recordAt(first)).end, chars = 0, numeric = true;
      let percent = 0;
      while (at < size) {
        if (cancelled) return;
        const {row, end} = await recordAt(at, column);
        if (size > 512 * 1024 && Math.floor(end * 100 / size) > percent) {
          percent = Math.floor(end * 100 / size);
          port.postMessage({percent});
        }
        const key = (row[column] ?? "").trim();
        chars += key.length;
        if (keys.length >= 2_000_000 || chars > 16_000_000) {
          throw Error("Too large to sort. Try a shorter column or a smaller file.");
        }
        if (key && !Number.isFinite(number(key))) numeric = false;
        keys.push(key);
        offsets.push(at);
        at = end;
      }
      if (numeric) {
        for (let i = 0; i < keys.length; i++) keys[i] = keys[i] ? number(keys[i]) : null;
      }
      index = {column, keys, offsets, numeric, order: new Uint32Array(keys.length)};
    }
    const {keys, numeric, order} = index;
    const collator = new Intl.Collator(undefined, {numeric: true, sensitivity: "base"});
    for (let i = 0; i < order.length; i++) order[i] = i;
    order.sort((a, b) => {
      const x = keys[a], y = keys[b];
      if (x === y) return 0;
      if (x === null || x === "") return 1;
      if (y === null || y === "") return -1;
      return direction * (numeric ? x - y : collator.compare(x, y));
    });
  }

  // A sorted cursor is an ordinal (zero is the header). In file order it
  // remains an exact byte offset, including for files larger than 4 GiB.
  async function page(start, query) {
    const rows = [];
    const limit = index ? index.order.length + 1 : size;
    const initial = index ? 0 : first;
    let at = start ?? initial, width = at === initial ? 0 : headerWidth, bytes = 0;
    while (at < limit && rows.length < 250 && bytes < 512 * 1024) {
      const record = index ? (at ? index.offsets[index.order[at - 1]] : first) : at;
      const {row, end} = await recordAt(record);
      width = Math.max(width, row.length);
      if (rows.length && width * (rows.length + 1) > 8192) break;
      if (at === initial) headerWidth = width;
      rows.push(row);
      bytes += end - record;
      at = index ? at + 1 : end;
    }
    // During Find, do not send unmatched pages to the UI.
    const skip = query && !rows.some(row => row.some(value => value.toLowerCase().includes(query)));
    port.postMessage({rows: skip ? null : rows, count: rows.length, separator, next: at < limit ? at : null});
  }

  port.onmessage = async ({data}) => {
    if (data.cancel) { cancelled = true; return; }
    if ("offset" in data) {
      if (pending?.offset === data.offset) {
        pending.resolve(data.data);
        pending = null;
      }
      return;
    }
    try {
      if ("size" in data) {
        ({size, chunkSize} = data);
        separator = await detect(data.format);
      }
      if (data.separator) {
        separator = data.separator;
        index = null;
        cache.clear();
      }
      if (data.sort) {
        cancelled = false;
        await sort(data.sort);
        if (cancelled) return port.postMessage({cancelled: true});
      }
      await page(data.start, data.query);
    } catch (error) {
      port.postMessage({error: error instanceof TypeError ? "This table is not UTF-8 text." : error.message, separator});
    }
  };
}
