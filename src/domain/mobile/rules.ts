import type { Item, Pending } from "../conversations/types";
import { isQuestion } from "../conversations/rules.ts";

/** What a rejected call says when the phone is not paired (before pairing, or after the laptop forgot it). */
export const notPaired = (why: string) => why.includes("not paired");

/** A conversation shared from the laptop's Mac, followed while the Mac is closed: the server cannot reach it. */
export const macDoesNotAnswer = (why: string) => /mac does not answer/i.test(why);

/** Why a conversation could not be opened, as the fix it needs: the Mac closed, the vault on the machine locked (the
 *  laptop unlocks it), the machine not reached, the phone and the machine on different protocols, else something else. */
export type OpenProblem = "mac" | "locked" | "offline" | "update" | "other";
export function openProblem(why: string): OpenProblem {
  if (macDoesNotAnswer(why)) return "mac";
  if (/\blocked\b/i.test(why)) return "locked";
  if (/speaks protocol|update one of them/i.test(why)) return "update";
  if (/no answer|refused|unreachable|timed out|timeout|no route|failed to lookup|dns|network|connect/i.test(why))
    return "offline";
  return "other";
}

/** A conversation's title on the phone: the machine's, the one started here, the first thing said in it, else the
 *  fallback. Never its key (`c:mup164io`). */
export const titleFor = (known: (string | null | undefined)[], fallback: string) =>
  known.find(title => title?.trim())?.trim() || fallback;

/** A conversation as the list sorts it: `waits` for a card open in it, `busy` for a turn that runs. */
export type Row = { key: string; title: string; waits: boolean; busy: boolean };
/** Whether a title matches what was typed in the search field: every word of it, in any case. */
export const matches = (title: string, query: string) => {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return words.every(word => title.toLowerCase().includes(word));
};
/** The list's sections: what needs the user, what runs, the rest. A search keeps the rows whose title matches; one
 *  `closed` from the list is gone at once (its card too), before the machine stops listing it. */
export function sectionsOf(rows: Row[], query: string, closed: string[] = []) {
  const shown = rows.filter(row => matches(row.title, query) && !closed.includes(row.key));
  return {
    needs: shown.filter(row => row.waits),
    running: shown.filter(row => row.busy && !row.waits),
    earlier: shown.filter(row => !row.busy && !row.waits),
  };
}

/** How long ago, as the list says it: `now` under a minute, then whole minutes, hours and days. */
export function ago(nowSeconds: number, atSeconds: number | undefined) {
  if (!atSeconds) return { unit: "now" as const, n: 0 };
  const minutes = Math.max(0, Math.floor((nowSeconds - atSeconds) / 60));
  if (minutes < 1) return { unit: "now" as const, n: 0 };
  if (minutes < 60) return { unit: "min" as const, n: minutes };
  if (minutes < 60 * 24) return { unit: "h" as const, n: Math.floor(minutes / 60) };
  return { unit: "d" as const, n: Math.floor(minutes / (60 * 24)) };
}

/** What a conversation changed, from its file edits: how many files, and the lines added and removed. */
export function changeSummary(edits: { path: string; add: number; del: number }[]) {
  return {
    files: new Set(edits.map(edit => edit.path)).size,
    add: edits.reduce((sum, edit) => sum + edit.add, 0),
    del: edits.reduce((sum, edit) => sum + edit.del, 0),
  };
}

/** The composer's text while dictating: what was typed before the mic, then what was heard, a space between. */
export const withHeard = (typed: string, heard: string) =>
  !heard.trim() ? typed : !typed.trim() ? heard : `${typed.replace(/\s+$/, "")} ${heard}`;

/** What the Now screen asks of the user: the cards of conversations not closed from the list, the one waiting longest
 *  first (a card without a time last). */
export const needsNow = (cards: Pending[], closed: string[] = []) =>
  cards
    .filter(card => !closed.includes(card.project))
    .sort((a, b) => (a.at ?? Number.MAX_SAFE_INTEGER) - (b.at ?? Number.MAX_SAFE_INTEGER));

/** Whether a card is a tall one, that folds to a bar: a plan to approve or a question. A permission does not. */
export const foldable = (card: Pending) =>
  isQuestion(card)
    ? !!card.input.questions?.length
    : card.tool_name === "ExitPlanMode" && typeof card.input.plan === "string";

/** Whether a question comes right after something to read first (steps, an explanation: more than one line), which its
 *  open card would cover on a phone: it starts folded. */
export function readFirst(card: Pending, items: Item[] = []) {
  const before = items[items.findIndex(item => !!item.id && item.id === card.tool_use_id) - 1];
  return isQuestion(card) && before?.kind === "ai" && before.text.trim().includes("\n");
}

/** The steps of a plan (ExitPlanMode) as a list: its numbered lines, else its bulleted ones, markdown emphasis dropped.
 *  Empty when the plan has none (it is shown as the document it is). */
export function planSteps(plan: string) {
  const lines = plan.split("\n");
  const pick = (marker: RegExp) =>
    lines.flatMap(line => {
      const step = marker.exec(line)?.[1];
      return step ? [step.replace(/[*_`]/g, "").trim()] : [];
    });
  const numbered = pick(/^\s*\d+[.)]\s+(.+)$/);
  return numbered.length ? numbered : pick(/^\s*[-*]\s+(.+)$/);
}

/** Where the user left a conversation: when (ms) and how many lines it had then. */
export type Left = { at: number; seen: number };
/** Away for less than this is not "away". */
export const AWAY_MS = 60_000;

/** What happened in a conversation since the user left it, for the card on top: the tool steps and a summary. The
 *  provider's own one-line summary of the turn (`recap`) when it came, else a cheap one: the start of the last thing the
 *  agent said. Null when the user was not away, or nothing happened. */
export function catchUp(items: Item[] | undefined, left: Left | undefined, nowMs: number, recap = "") {
  if (!items || !left || nowMs - left.at < AWAY_MS) return null;
  const fresh = items.slice(left.seen);
  const steps = fresh.filter(item => item.kind === "tool");
  const said =
    [...fresh]
      .reverse()
      .find(item => item.kind === "ai" && item.text.trim())
      ?.text.trim() ?? "";
  if (!steps.length && !said) return null;
  const line = said.split(/\s+/).join(" ");
  const excerpt = line.length > 200 ? `${line.slice(0, 200).replace(/\s+\S*$/, "")}…` : line;
  return { steps, summary: recap.trim() || excerpt, real: !!recap.trim() };
}

/** How many conversations' leave times are kept. */
export const LEFT_KEPT = 50;
/** The newest `n` of the leave times: the map is stored, so it stays bounded. */
export const keepRecent = (left: Record<string, Left>, n = LEFT_KEPT) =>
  Object.fromEntries(
    Object.entries(left)
      .sort((a, b) => b[1].at - a[1].at)
      .slice(0, n),
  );

/** The conversations the share sheet offers directly: the `n` listed ones the user left most recently. */
export const recentKeys = (list: { key: string }[], left: Record<string, Left>, n = 3) =>
  list
    .filter(c => left[c.key])
    .sort((a, b) => left[b.key].at - left[a.key].at)
    .slice(0, n)
    .map(c => c.key);

/** The side a swipe went to, but only from `threshold` px on. */
export const swipeChoice = (dx: number, threshold: number) =>
  dx >= threshold ? "right" : dx <= -threshold ? "left" : null;
