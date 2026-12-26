import { anchorOf, type DiffLine, type Side } from "./diff.ts";

// A comment on a line of a PR that got new commits: the line's text and that of its neighbours find it again in the
// new diff, a number alone would put it on other code.

const textAt = (lines: DiffLine[], i: number) => (lines[i] && lines[i].kind !== "hunk" ? lines[i].text : "");
const around = (lines: DiffLine[], i: number) => [i - 1, i, i + 1].map(n => textAt(lines, n)).join("\n");
const indexOf = (lines: DiffLine[], line: number, side: Side) =>
  lines.findIndex(l => anchorOf(l)?.line === line && anchorOf(l)?.side === side);

/** The text of a line with the one before and after it, to find it again by ("" when it is not in the diff). */
export function codeAt(lines: DiffLine[], line: number, side: Side) {
  const i = indexOf(lines, line, side);
  return i < 0 ? "" : around(lines, i);
}

/** Where a comment goes in the diff as it is now: its own line when that still reads the same, else the one line that
 *  does, 0 when none or several do. Without `code` (kept from before there was one) only its number counts. */
export function placeAgain(lines: DiffLine[], at: { line: number; side: Side; code?: string }) {
  if (at.code === undefined) return indexOf(lines, at.line, at.side) < 0 ? 0 : at.line;
  if (!at.code.trim()) return 0;
  if (codeAt(lines, at.line, at.side) === at.code) return at.line;
  const same = lines.flatMap((l, i) =>
    anchorOf(l)?.side === at.side && around(lines, i) === at.code ? anchorOf(l)!.line : [],
  );
  return same.length === 1 ? same[0] : 0;
}
