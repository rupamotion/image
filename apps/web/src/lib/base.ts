/** The public origin, for canonical links, share images and the sitemap. */
export const ORIGIN = "https://rupamotion.com";

/** The policy of the whole domain. */
export const PRIVACY = `${ORIGIN}/privacy/`;

/** The source code. */
export const SOURCE = "https://github.com/rupamotion/image";

/** Where the site lives on its domain: rupamotion.com/image. */
export const BASE = "/image";

/** The address of a page or file of this site: `href("/compress-png/")`. */
export function href(path: string): string {
  return `${BASE}${path}`;
}
