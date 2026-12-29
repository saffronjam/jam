"use strict";

// Each request starts on a record boundary. Only the last input block, one
// field buffer and the current output page need to fit in memory.
function tableWorker(port) {
  const maxRecord = 2 * 1024 * 1024;
  const field = new Uint8Array(maxRecord);
  const decoder = new TextDecoder("utf-8", {fatal: true, ignoreBOM: true});
  let size, chunkSize, separator, first, block, base, pending, headerWidth;

  async function load(position) {
    const offset = position - position % chunkSize;
    if (offset === base) return;
    const data = await new Promise(resolve => {
      pending = {offset, resolve};
      port.postMessage({offset});
    });
    if (!data) throw Error("Couldn’t read this table. Reopen it if the file changed.");
    const bytes = Uint8Array.fromBase64 ? Uint8Array.fromBase64(data) :
      Uint8Array.from(atob(data), c => c.charCodeAt(0));
    if (bytes.length !== Math.min(size - offset, chunkSize)) throw Error("Incomplete table data.");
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

  async function page(start) {
    const rows = [];
    const delimiter = separator.charCodeAt(0);
    let at = start, width = start === first ? 0 : headerWidth;
    while (at < size && rows.length < 250 && at - start < 512 * 1024) {
      const row = [], record = at;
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
          row.push(decoder.decode(field.subarray(0, used)));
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
      // Ragged rows are padded in the view. Bound the rectangular grid,
      // including a very wide header carried over from the first page.
      width = Math.max(width, row.length);
      if (rows.length && width * (rows.length + 1) > 8192) {
        at = record;
        break;
      }
      if (record === first) headerWidth = width;
      rows.push(row);
    }
    port.postMessage({rows, separator, next: at < size ? at : null});
  }

  port.onmessage = async ({data}) => {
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
      if (data.separator) separator = data.separator;
      await page(data.start ?? first);
    } catch (error) {
      port.postMessage({error: error instanceof TypeError ? "This table is not UTF-8 text." : error.message, separator});
    }
  };
}
