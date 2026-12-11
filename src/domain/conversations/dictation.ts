/** Dictated `text` put in `value` in place of `start`..`end`, a space added where it would touch a word, and where the
 *  cursor goes after it. */
export function insertDictated(value: string, start: number, end: number, text: string) {
  const before = value.slice(0, start);
  const after = value.slice(end);
  const lead = before && !/\s$/.test(before) ? " " : "";
  const trail = after && !/^\s/.test(after) ? " " : "";
  const head = before + lead + text;
  return { value: head + trail + after, cursor: head.length };
}

/** Where live text goes while it records (Settings › Voice › Live text): the field as it was when the first words came,
 *  the span the dictation takes (the selection then, or the end), and the field as live text last left it. */
export type LiveSpot = { value: string; start: number; end: number; shown: string };
/** The field with `text` in the live spot, and the cursor after it: the words so far while it records, or the final
 *  text at the end, which replaces them ("" takes them out again). Null once the field changed since live text last
 *  wrote it (typed in meanwhile): then the spot is not written over. */
export function atSpot(spot: LiveSpot, current: string, text: string) {
  if (current !== spot.shown) return null;
  if (!text) return { value: spot.value, cursor: spot.start };
  return insertDictated(spot.value, spot.start, spot.end, text);
}
/** The final text at the end of a recording with live text: in the spot when nothing was typed meanwhile, else in
 *  place of the last live words where they still stand, else null (then it goes in as without live text). */
export function liveDone(spot: LiveSpot, current: string, live: string, text: string) {
  const exact = atSpot(spot, current, text);
  if (exact) return exact;
  const at = live ? current.lastIndexOf(live) : -1;
  if (at < 0) return null;
  return { value: current.slice(0, at) + text + current.slice(at + live.length), cursor: at + text.length };
}
