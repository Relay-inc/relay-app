import type { ConversationsState } from "./state";
import type { Img } from "./types";

/** A message sent while a turn runs. Relay holds it (the agent never hears it) until the turn ends. */
export type Held = { text: string; imgs: Img[]; files: string[] };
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
