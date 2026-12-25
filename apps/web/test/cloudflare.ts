// How Cloudflare applies a `_headers` file, for the tests and for
// `test/serve.ts`: every rule that matches adds its headers, in byte order of
// the patterns, and a header set twice is joined with a comma.
// https://developers.cloudflare.com/workers/static-assets/headers/

export function headersFor(file: string, path: string): Map<string, string> {
  const rules = new Map<string, [string, string][]>();
  let rule: [string, string][] = [];
  for (const line of file.split(/\r?\n/)) {
    if (line.trim() === "" || line.startsWith("#")) continue;
    if (/^\s/.test(line)) {
      const colon = line.indexOf(":");
      rule.push([line.slice(0, colon).trim().toLowerCase(), line.slice(colon + 1).trim()]);
    } else {
      rule = [];
      rules.set(line.trim(), rule);
    }
  }
  const headers = new Map<string, string>();
  for (const [pattern, added] of [...rules].toSorted(([a], [b]) => (a < b ? -1 : 1))) {
    const [start, end] = pattern.split("*");
    const matches =
      end === undefined ? path === pattern : path.startsWith(start!) && path.endsWith(end);
    if (!matches) continue;
    for (const [name, value] of added) {
      const before = headers.get(name);
      headers.set(name, before === undefined ? value : `${before}, ${value}`);
    }
  }
  return headers;
}
