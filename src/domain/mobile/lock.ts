/** The phone's lock: "app" asks for the fingerprint, face or screen lock to open Relay, "approve" only before something
 *  is approved (a permission, a plan, a merge). */
export type LockMode = "off" | "approve" | "app";

// asked again only after this long: a permission after a permission, or a minute in another app to look something up
const GRACE_MS = 60_000;

/** Whether approving asks first. `confirmed`: when the user last proved who they are (0: not yet). */
export const asksToApprove = (mode: LockMode | null, confirmed: number, now: number) =>
  mode === null || (mode === "approve" && !within(confirmed, now));

/** Whether the app locks when it is back. `left`: when it went to the background (0: it did not). */
export const locksAfter = (mode: LockMode | null, left: number, now: number) =>
  mode === "app" && left > 0 && !within(left, now);

// a clock set back does not stretch it
const within = (since: number, now: number) => now >= since && now - since < GRACE_MS;
