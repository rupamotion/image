import type { Attachment } from "svelte/attachments";
import type { Player } from "@rupamotion/player";
import type { RupaFile } from "@rupamotion/player/file";
import url from "../animations/converting.rupaplay?url&no-inline";

/** The file, loaded once for every row that converts. */
let file: Promise<RupaFile | null> | undefined;

/**
 * Plays the Rupamotion "converting" loader in the element. The player is
 * fetched with the first row that converts. Once the animation is mounted the
 * element gets `data-ready`. Under reduced motion, or if the file fails to
 * load, nothing is mounted and the row keeps its text.
 */
export const converting: Attachment<HTMLElement> = (node) => {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  let gone = false;
  let player: Player | undefined;

  void (async () => {
    const { loadFile, mountFile } = await import("@rupamotion/player/file");
    file ??= loadFile(url).then((result) => result.file ?? null);
    const loaded = await file;
    if (loaded === null || gone) return;
    const result = await mountFile(node, loaded, { markup: "replace" });
    if (gone) {
      result.player?.destroy();
      return;
    }
    if (result.player) {
      player = result.player;
      node.dataset.ready = "";
    }
  })();

  return () => {
    gone = true;
    player?.destroy();
  };
};
