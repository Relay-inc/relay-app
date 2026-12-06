/** What a rejected call says when the phone is not paired (before pairing, or after the laptop forgot it). */
export const notPaired = (why: string) => why.includes("not paired");

/** A conversation shared from the laptop's Mac, followed while the Mac is closed: the server cannot reach it. */
export const macDoesNotAnswer = (why: string) => /mac does not answer/i.test(why);

/** A conversation's title on the phone: the machine's, the one started here, the first thing said in it, else the
 *  fallback. Never its key (`c:mup164io`). */
export const titleFor = (known: (string | null | undefined)[], fallback: string) =>
  known.find(title => title?.trim())?.trim() || fallback;
