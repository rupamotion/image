import { total } from "./format.ts";

/** What the status texts need to know about a file. */
export interface Progress {
  file: { name: string; size: number };
  status: "working" | "done" | "error";
  output?: { size: number };
  error?: string;
}

/** Errors read out in full; a longer list is easier to read in the results. */
const NAMED_ERRORS = 3;

function images(count: number): string {
  return `${count} ${count === 1 ? "image" : "images"}`;
}

/** The line under the results: how many files are done and what they saved. */
export function summary(rows: Progress[]): string {
  const done = rows.filter((row) => row.status === "done");
  const before = done.reduce((sum, row) => sum + row.file.size, 0);
  const after = done.reduce((sum, row) => sum + (row.output?.size ?? 0), 0);
  return `${images(done.length)} · ${total(before, after)}`;
}

/**
 * What screen readers hear about a batch. It changes when work starts and when
 * all of it is done, not for every file, so a large batch does not chatter.
 */
export function announcement(rows: Progress[]): string {
  if (rows.length === 0) return "";
  if (rows.some((row) => row.status === "working")) return `Converting ${images(rows.length)}…`;
  const failed = rows.filter((row) => row.status === "error");
  const parts: string[] = [];
  if (failed.length < rows.length) parts.push(`Done: ${summary(rows)}.`);
  if (failed.length > 0) {
    const named = failed.slice(0, NAMED_ERRORS).map((row) => `${row.file.name}: ${row.error}`);
    const more = failed.length > NAMED_ERRORS ? "; and more" : "";
    parts.push(`${images(failed.length)} failed. ${named.join("; ")}${more}.`);
  }
  return parts.join(" ");
}
