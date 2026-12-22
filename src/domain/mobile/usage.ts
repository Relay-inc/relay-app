import type { Limits, LimitWindow } from "../agents/types.ts";
import { mostConstrained } from "../usage/rules.ts";

/** A Claude login on the phone's server with its limits as the server read them; `dir` "" is the server's own. */
export type ServerLogin = { dir: string; email?: string | null; limits: Limits };

/** The login a conversation runs on, as a name to show: its address, else its folder's last part, else `own` for the
 *  server's own. Null while the server has fewer than two logins (one is no news) or the logins are not known yet. */
export function loginLabel(logins: ServerLogin[] | null, account: string | undefined, own: string): string | null {
  if (!logins || logins.length < 2 || account === undefined) return null;
  const login = logins.find(x => x.dir === account);
  return login?.email || (account ? account.split("/").filter(Boolean).pop() || account : own);
}

/** The login and window closest to their limit, over every login that was read. */
export function tightestLogin(logins: ServerLogin[]): { login: ServerLogin; limitWindow: LimitWindow } | null {
  const top = mostConstrained(logins.map(login => ({ provider: login.dir, limits: login.limits })));
  const login = top && logins.find(x => x.dir === top.id);
  return top && login ? { login, limitWindow: top.limitWindow } : null;
}
