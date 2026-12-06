/** What a rejected call says when the phone is not paired (before pairing, or after the laptop forgot it). */
export const notPaired = (why: string) => why.includes("not paired");

/** A conversation shared from the laptop's Mac, followed while the Mac is closed: the server cannot reach it. */
export const macDoesNotAnswer = (why: string) => /mac does not answer/i.test(why);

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
