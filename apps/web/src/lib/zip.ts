// Minimal ZIP writer: stored entries only, UTF-8 names, no ZIP64.
// No Node or DOM imports: runs in the browser bundle and under node --test.

export interface BlobFile {
  name: string;
  blob: Blob;
}

const TOO_LARGE = "the files are too large for one ZIP, which holds 4 GiB at most";

const TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

/** CRC-32 (IEEE), returned as an unsigned 32-bit number. */
export function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = TABLE[(c ^ bytes[i]!) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

/** Makes names unique, ignoring case, by inserting `-N` before the last extension. */
export function uniqueNames(names: string[]): string[] {
  const used = new Set<string>();
  return names.map((name) => {
    let candidate = name;
    if (used.has(candidate.toLowerCase())) {
      const dot = name.lastIndexOf(".");
      const stem = dot > 0 ? name.slice(0, dot) : name;
      const ext = dot > 0 ? name.slice(dot) : "";
      let n = 2;
      do {
        candidate = `${stem}-${n}${ext}`;
        n++;
      } while (used.has(candidate.toLowerCase()));
    }
    used.add(candidate.toLowerCase());
    return candidate;
  });
}

function dosDateTime(date: Date): { time: number; day: number } {
  const year = Math.min(Math.max(date.getFullYear(), 1980), 2107);
  return {
    time: (date.getHours() << 11) | (date.getMinutes() << 5) | (date.getSeconds() >> 1),
    day: ((year - 1980) << 9) | ((date.getMonth() + 1) << 5) | date.getDate(),
  };
}

/**
 * The archive of files that are blobs. They are read one at a time, for their
 * checksums, and go into the archive as they are, so a large batch is never in
 * memory at once.
 */
export async function zipBlobs(files: BlobFile[], date: Date = new Date()): Promise<Blob> {
  const entries = files.map(({ name, blob }) => ({ name, size: blob.size, crc: 0 }));
  // Fails on a batch that does not fit before reading any of it.
  headers(entries, date);
  for (const [i, { blob }] of files.entries()) {
    // One after the other on purpose: reading all at once needs memory for all.
    // oxlint-disable-next-line no-await-in-loop
    entries[i]!.crc = crc32(new Uint8Array(await blob.arrayBuffer()));
  }
  const { locals, end } = headers(entries, date);
  const parts = [...files.flatMap((file, i) => [locals[i]!, file.blob]), ...end];
  return new Blob(parts, { type: "application/zip" });
}

interface Entry {
  name: string;
  size: number;
  crc: number;
}

type Header = Uint8Array<ArrayBuffer>;

/** The header before each file's data, and what follows the last file. */
function headers(entries: Entry[], date: Date): { locals: Header[]; end: Header[] } {
  if (entries.length > 0xffff) throw new RangeError("too many files for one ZIP");
  const enc = new TextEncoder();
  const { time, day } = dosDateTime(date);
  const locals: Header[] = [];
  const central: Header[] = [];
  let offset = 0;

  for (const { name: text, size, crc } of entries) {
    const name = enc.encode(text);
    if (name.length > 0xffff) throw new RangeError("file name too long for a ZIP");

    const local = new Uint8Array(30 + name.length);
    const lv = new DataView(local.buffer);
    lv.setUint32(0, 0x04034b50, true);
    lv.setUint16(4, 20, true);
    lv.setUint16(6, 0x0800, true);
    lv.setUint16(8, 0, true);
    lv.setUint16(10, time, true);
    lv.setUint16(12, day, true);
    lv.setUint32(14, crc, true);
    lv.setUint32(18, size, true);
    lv.setUint32(22, size, true);
    lv.setUint16(26, name.length, true);
    lv.setUint16(28, 0, true);
    local.set(name, 30);

    const cen = new Uint8Array(46 + name.length);
    const cv = new DataView(cen.buffer);
    cv.setUint32(0, 0x02014b50, true);
    cv.setUint16(4, 20, true);
    cv.setUint16(6, 20, true);
    cv.setUint16(8, 0x0800, true);
    cv.setUint16(10, 0, true);
    cv.setUint16(12, time, true);
    cv.setUint16(14, day, true);
    cv.setUint32(16, crc, true);
    cv.setUint32(20, size, true);
    cv.setUint32(24, size, true);
    cv.setUint16(28, name.length, true);
    cv.setUint32(42, offset, true);
    cen.set(name, 46);

    locals.push(local);
    central.push(cen);
    offset += local.length + size;
    if (offset > 0xffffffff) throw new RangeError(TOO_LARGE);
  }

  const cenSize = central.reduce((n, c) => n + c.length, 0);
  if (offset + cenSize + 22 > 0xffffffff) throw new RangeError(TOO_LARGE);

  const end = new Uint8Array(22);
  const ev = new DataView(end.buffer);
  ev.setUint32(0, 0x06054b50, true);
  ev.setUint16(8, entries.length, true);
  ev.setUint16(10, entries.length, true);
  ev.setUint32(12, cenSize, true);
  ev.setUint32(16, offset, true);

  return { locals, end: [...central, end] };
}
