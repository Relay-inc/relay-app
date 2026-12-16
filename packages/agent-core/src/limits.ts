/** The most characters of text a provider's `write` (aiWrite) takes: it cuts the rest, the instruction does not count.
 *  Callers budget from this. Same value as `WRITE_MAX` in lib.rs. */
export const WRITE_MAX = 20_000;
/** What Claude's `write` takes (on stdin): ~85k tokens, a meeting transcript of hours. Same value as in lib.rs. */
export const CLAUDE_WRITE_MAX = 300_000;
