export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

/** Relative size change as a whole percent, "" when there is no baseline. */
export function change(before: number, after: number): string {
  if (before === 0) return "";
  const percent = Math.round(((after - before) / before) * 100);
  if (percent > 0) return `+${percent}%`;
  return percent === 0 ? "0%" : `${percent}%`;
}

export function stem(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}

/** The summary line for a batch. */
export function total(before: number, after: number): string {
  if (after < before) return `saved ${formatSize(before - after)}`;
  if (after > before) return `${formatSize(after - before)} larger`;
  return "no change";
}
