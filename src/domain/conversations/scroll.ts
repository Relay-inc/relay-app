/** Whether a log keeps following its end after a scroll: back within `NEAR` px of the bottom sticks, a move up
 *  unsticks. A scroll event is dispatched a frame late, after more text may have come in, so the log being further
 *  from the bottom alone does not unstick: a stream into a log at the bottom keeps following. */
export const NEAR = 80;
export function stickAfterScroll(
  stuck: boolean,
  at: { top: number; height: number; client: number },
  lastTop: number,
): boolean {
  if (at.height - at.top - at.client < NEAR) return true;
  return at.top < lastTop ? false : stuck;
}
