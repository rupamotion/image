/** Where the site lives on its domain: rupamotion.com/image. */
export const BASE = "/image";

/** The address of a page or file of this site: `href("/compress-png/")`. */
export function href(path: string): string {
  return `${BASE}${path}`;
}
