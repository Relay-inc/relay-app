import type { ConversationsState } from "./state";
import type { Img } from "./types";

/** A message sent while a turn runs. Relay holds it (the agent never hears it) until the turn ends. `wait`: it goes only
 *  when the user sends it, never by itself: it failed to send (and may have arrived), or is from before a restart. */
export type Held = { text: string; imgs: Img[]; files: string[]; wait?: true };
type Queue = Pick<ConversationsState, "held">;

export function hold(state: Queue, key: string, item: Held) {
  (state.held[key] ||= []).push(item);
}
/** One held message out of the queue, to send now, edit or remove. */
export function takeHeld(state: Queue, key: string, index: number): Held | undefined {
  const [item] = state.held[key]?.splice(index, 1) ?? [];
  if (!state.held[key]?.length) delete state.held[key];
  return item;
}
/** Whether the end of a turn has something to send by itself. */
export const goesNext = (items: Held[] | undefined) => !!items?.some(item => !item.wait);
// shortcut: pictures up to 2 MB of base64 in all, the phone's localStorage holds about 5; a file of its own when it is too little
const PICTURES_MAX = 2_000_000;
type KeptHeld = Record<string, { text: string; files: string[]; imgs: { mt: string; data: string }[] }[]>;
/** The held messages as they are kept over a restart; pictures that do not fit are left out. */
export function heldToKeep(held: Record<string, Held[]>): KeptHeld {
  let room = PICTURES_MAX;
  const keep = ({ text, files, imgs }: Held) => ({
    text,
    files,
    imgs: imgs.filter(img => (room -= img.data.length) >= 0).map(({ mt, data }) => ({ mt, data })),
  });
  return Object.fromEntries(
    Object.entries(held).map(([key, items]) => [
      key,
      items.map(keep).filter(item => item.text || item.files.length || item.imgs.length),
    ]),
  );
}
/** And back after the restart: they wait for the user, the turn they were for may be long over. */
export const heldAgain = (kept: KeptHeld, imageUrl: (mt: string, data: string) => string): Record<string, Held[]> =>
  Object.fromEntries(
    Object.entries(kept)
      .filter(([, items]) => items.length)
      .map(([key, items]) => [
        key,
        items.map(item => ({
          ...item,
          imgs: item.imgs.map(img => ({ ...img, url: imageUrl(img.mt, img.data) })),
          wait: true as const,
        })),
      ]),
  );
/** Held messages as one: one turn answers them together, so no turn start races the next and a stop never leaves half
 *  of them sent. The text is joined with blank lines, the images and files combined. */
export const joinHeld = (items: Held[]) => ({
  text: items
    .map(item => item.text)
    .filter(Boolean)
    .join("\n\n"),
  images: items.flatMap(item => item.imgs),
  files: [...new Set(items.flatMap(item => item.files))],
});
