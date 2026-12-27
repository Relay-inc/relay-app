import type { Item } from "./types";
import { noMarkers } from "./files.ts";
import { toolLine } from "./relay.ts";

// "Continue in": a new conversation on another agent gets the old one's history in front of its first message. Picked by
// rules, without a model: it has to work when the old agent's limit is used up.

const TOTAL = 60_000; // characters, about 15k tokens: room for the work itself in the smallest window
const EACH = 12_000; // one message; its start says what it is about
const FROM: Partial<Record<Item["kind"], string>> = { me: "user", ai: "agent", err: "error" };
const WORK: Item["kind"][] = ["ai", "tool", "thinking", "agent", "compact"];

/** The user's last message when the agent did nothing with it yet (refused for the limit): it goes back to the
 *  composer of the new conversation. Null when there is an answer, or a step. */
export function unanswered(items: Item[]): Item | null {
  const at = items.map(item => item.kind).lastIndexOf("me");
  return at < 0 || items.slice(at + 1).some(item => WORK.includes(item.kind)) ? null : items[at];
}

const line = (item: Item) => {
  if (item.kind === "tool") return `[step] ${toolLine(item)}`;
  const text = item.text.length > EACH ? `${item.text.slice(0, EACH)}… (${item.text.length} characters)` : item.text;
  const files = item.files?.length ? `Attached: ${item.files.join(", ")}` : "";
  return `[${FROM[item.kind]}] ${[text, files].filter(Boolean).join("\n")}`;
};

/** The history the new agent gets, oldest first, and how many messages and steps did not fit in `total` characters.
 *  First in: the last question and answer, the first question; then the other messages, then the steps, newest first.
 *  A step is one line, without what it printed. */
export function handoffHistory(items: Item[], total = TOTAL): { text: string; left: number } {
  const skip = unanswered(items);
  const lines = items
    .filter(item => item !== skip && (item.kind === "tool" || (FROM[item.kind] && (item.text || item.files?.length))))
    .map(item => ({ kind: item.kind, text: noMarkers(line(item)) }));
  const newest = lines.map((_, i) => i).reverse();
  const asked = newest.filter(i => lines[i].kind === "me");
  const answered = newest.filter(i => lines[i].kind === "ai");
  const order = new Set([
    ...asked.slice(0, 1),
    ...answered.slice(0, 1),
    ...asked.slice(-1),
    ...newest.filter(i => lines[i].kind !== "tool"),
    ...newest,
  ]);
  const kept = new Set<number>();
  let room = total;
  for (const i of order) {
    if (lines[i].text.length > room) continue;
    kept.add(i);
    room -= lines[i].text.length;
  }
  const out: string[] = [];
  lines.forEach(({ text }, i) => {
    if (kept.has(i)) out.push(text);
    else if (i === 0 || kept.has(i - 1)) out.push("[… left out …]");
  });
  return { text: out.join("\n\n"), left: lines.length - kept.size };
}
