// Voice mode on the phone (beta, application/mobile/voice-mode.ts): what to read out of a finished turn, and when a
// spoken message is over. Pure, so the hands-free loop stays testable.
import type { Item, Recap } from "../conversations/types";

/** The agent's words since the last message of the user's: what the turn answered. */
export function lastReply(items: readonly Item[]): string {
  let from = items.length - 1;
  while (from >= 0 && items[from].kind !== "me") from--;
  return items
    .slice(from + 1)
    .filter(item => item.kind === "ai")
    .map(item => item.text)
    .join("\n\n");
}

// a turn ends with a "done" item, or an "err" one when it failed
const ended = (item: Item) => item.kind === "done" || item.kind === "err";

/** How many turns ended in a conversation. */
export const turnsDone = (items: readonly Item[]) => items.filter(ended).length;

/** What the agent said in its turn after the first `n` ended, "" while that turn has not ended. */
export function turnReply(items: readonly Item[], n: number): string {
  const ends = items.flatMap((item, i) => (ended(item) ? [i] : []));
  if (ends.length <= n) return "";
  return items
    .slice(n ? ends[n - 1] + 1 : 0, ends[n])
    .filter(item => item.kind === "ai")
    .map(item => item.text)
    .join("\n\n");
}

/** Markdown made sayable: no code, tables, links' targets or marks, each block one sentence-ending line. */
export function sayable(markdown: string): string {
  return markdown
    .replace(/```[\s\S]*?(```|$)/g, " ")
    .split("\n")
    .filter(line => !/^\s*\|/.test(line)) // table rows
    .map(line =>
      line
        .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
        .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
        .replace(/\[\[([^\]|]*\|)?([^\]]*)\]\]/g, "$2")
        .replace(/`([^`]*)`/g, "$1")
        .replace(/^\s*(#+|[-*+]|\d+[.)]|>)\s+/, "")
        .replace(/[*_~]+/g, "")
        .trim(),
    )
    .filter(Boolean)
    .map(line => (/[.!?:;]$/.test(line) ? line : `${line}.`))
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
}

/** What is read out: whole sentences of the answer up to about `max` characters, so it lasts some 15 seconds.
 *  shortcut: the start of the answer, not a summary of it; a summary pass on the server is the next step. */
export function earText(markdown: string, max = 260): string {
  const text = sayable(markdown);
  if (text.length <= max) return text;
  const sentences = text.match(/[^.!?]+[.!?]+(\s|$)/g) ?? [text];
  let out = "";
  for (const sentence of sentences) {
    if (out && out.length + sentence.length > max) break;
    out += sentence;
  }
  return (out.length > max * 1.5 ? `${out.slice(0, max).replace(/\s\S*$/, "")}…` : out).trim();
}

/** A spoken message is over once something was heard and it has not changed for `quiet` ms. */
export const spokenDone = (text: string, unchangedFor: number, quiet = 1600) => !!text.trim() && unchangedFor >= quiet;

/** Words that end voice mode instead of being sent, in the app's languages. */
export const isStopWord = (text: string) =>
  /^\s*(stop( voice( mode)?)?|end( voice( mode)?)?|stoppen|stopp|klaar)[.!]?\s*$/i.test(text);

/** The provider's one-line recap of the turn, read out when its detail is new since the message was sent (`before`,
 *  the detail then): Claude Code writes one per turn (`post_turn_summary`), and what it still needs from you comes
 *  after it. Only the detail is compared: a new turn clears the old recap's `needs`, which is no new recap. */
export function freshRecap(recap: Recap | undefined, before: string): string {
  const detail = recap?.detail.trim() ?? "";
  if (!detail || detail === before) return "";
  return [detail, recap?.needs.trim() ?? ""]
    .filter(Boolean)
    .map(part => (/[.!?]$/.test(part) ? part : `${part}.`))
    .join(" ");
}

/** What an earbud or remote button does in voice mode: one tap sends what was said while it listens, else talks now
 *  (skips the reading or the wait); next (a double tap on most earbuds) says the last answer again. */
export function pressAction(
  press: string,
  phase: "listening" | "working" | "speaking",
): "send" | "talk" | "repeat" | "" {
  if (press === "play") return phase === "listening" ? "send" : "talk";
  if (press === "next") return "repeat";
  return "";
}

// a question card answered by voice: an option by its number ("two", "de tweede", "optie 2") or its label, several on a
// multi-select ("one and three"), anything else as the "other" answer. English and Dutch, like the Desk's phrases.
const NUMBERS: Record<string, number> = {
  one: 1,
  first: 1,
  een: 1,
  één: 1,
  eerste: 1,
  two: 2,
  second: 2,
  twee: 2,
  tweede: 2,
  three: 3,
  third: 3,
  drie: 3,
  derde: 3,
  four: 4,
  fourth: 4,
  vier: 4,
  vierde: 4,
  five: 5,
  fifth: 5,
  vijf: 5,
  vijfde: 5,
  six: 6,
  sixth: 6,
  zes: 6,
  zesde: 6,
  seven: 7,
  seventh: 7,
  zeven: 7,
  zevende: 7,
  eight: 8,
  eighth: 8,
  acht: 8,
  achtste: 8,
  nine: 9,
  ninth: 9,
  negen: 9,
  negende: 9,
};
// words around a number that say nothing: "option two please", "de tweede", "number one and three"
const FILLER = new Set("option options optie opties number nummer the de het and en plus please graag".split(" "));
const REPEAT =
  /^\s*(repeat( that| the question)?|again|say (it|that) again|what\??|herhaal|nog eens|opnieuw|wat\??)[.!?]?\s*$/i;
const words = (text: string) =>
  text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s]/gu, " ")
    .split(/\s+/)
    .filter(Boolean);

/** The question read out loud: the question, each option with its number, then that your own words work too. */
export function questionAloud(
  question: { question: string; options?: { label: string }[] },
  say: { option: (n: number, label: string) => string; other: string },
): string {
  const options = (question.options ?? []).map((option, i) =>
    say.option(i + 1, sayable(option.label).replace(/[.!?:;]$/, "")),
  );
  return [sayable(question.question), ...options, say.other].join(" ");
}

/** What was said to a question: the options it picks (labels), or `other` for an answer in its own words; null when
 *  nothing usable was said ("repeat", silence), so the question is asked again. */
export function heardChoice(
  said: string,
  question: { multiSelect?: boolean; options?: { label: string }[] },
): { picked: string[]; other: string } | null {
  const text = said.trim();
  if (!text || REPEAT.test(text)) return null;
  const labels = (question.options ?? []).map(option => option.label);
  const multi = !!question.multiSelect;
  // only numbers (and filler): the options by number
  const rest = words(text).filter(word => !FILLER.has(word));
  const numbers = rest.map(word => (/^\d+$/.test(word) ? Number(word) : (NUMBERS[word] ?? 0)));
  if (rest.length && numbers.every(n => n >= 1 && n <= labels.length) && (multi || numbers.length === 1))
    return { picked: [...new Set(numbers)].sort((a, b) => a - b).map(n => labels[n - 1]), other: "" };
  // the label said, or said within the answer: a single-select needs exactly one such label
  const heard = ` ${words(text).join(" ")} `;
  const named = labels.filter(label => {
    const said = words(label).join(" ");
    return !!said && heard.includes(` ${said} `);
  });
  if (named.length && (multi || named.length === 1)) return { picked: named, other: "" };
  return { picked: [], other: text };
}
