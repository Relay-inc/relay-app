import type { Limits, LimitWindow } from "../agents/types.ts";
import { mostConstrained } from "../usage/rules.ts";

/** A Claude login on the phone's server with its limits as the server read them; `dir` "" is the server's own. */
export type ServerLogin = { dir: string; email?: string | null; limits: Limits };

/** The login and window closest to their limit, over every login that was read. */
export function tightestLogin(logins: ServerLogin[]): { login: ServerLogin; limitWindow: LimitWindow } | null {
  const top = mostConstrained(logins.map(login => ({ provider: login.dir, limits: login.limits })));
  const login = top && logins.find(x => x.dir === top.id);
  return top && login ? { login, limitWindow: top.limitWindow } : null;
}
