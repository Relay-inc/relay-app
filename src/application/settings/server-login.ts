import { t } from "../../shared/i18n";
import type { ServerAgent, ServerLoginStatus, ServerTarget } from "../../domain/settings/types";
import { serverAgents } from "../../domain/settings/machines";
import * as backend from "../../infrastructure/backend";
import { useSettingsStore } from "./store";

// An agent's login on a server (a machine of your own, an organisation's server), signed in from Relay: the server runs
// the agent's own sign-in, Relay shows its link. Claude's page then shows a code, which goes back to the server; ChatGPT's
// asks for the code the server gave, and the server knows when that is done.

/** How often the server is asked whether the code was entered. */
const ASK_EVERY = 2000;

export const serverLoginKey = (target: ServerTarget, agent: string) =>
  `${"machine" in target ? `m:${target.machine}` : `t:${target.team}`}:${agent}`;
type Login = ReturnType<typeof useSettingsStore.getState>["serverLogin"][string];
const change = (target: ServerTarget, agent: string, recipe: (login: Login) => void) =>
  useSettingsStore.setState(draft => {
    const k = serverLoginKey(target, agent);
    recipe((draft.serverLogin[k] ??= { status: null, url: "", code: "", busy: false, message: null }));
  });
const signedIn = (status: ServerLoginStatus) => ({
  text: status.email ? t("mc.loginSignedIn", { email: status.email }) : t("mc.loginSignedInNoEmail"),
  ok: true,
});

/** Whether the server is signed in to each agent it has, and as whom; null for a server that cannot say (from before
 *  this). */
export function loadServerLogins(
  target: ServerTarget,
  there: { claude?: string; agents?: Record<string, ServerAgent> },
) {
  for (const [agent] of serverAgents(there).filter(([, { version }]) => version))
    void backend
      .serverLogin(target, agent, "status")
      .catch(() => null)
      .then(status => change(target, agent, login => void (login.status = status)));
}
/** Start a sign-in there: the link to open in the browser. */
export async function startServerLogin(target: ServerTarget, agent: string) {
  change(target, agent, login => {
    login.busy = true;
    login.message = null;
  });
  try {
    const { url, code } = await backend.serverLoginStart(target, agent);
    change(target, agent, login => {
      login.url = url;
      login.code = code ?? "";
    });
    if (code) void untilEntered(target, agent, code);
  } catch (error) {
    change(target, agent, login => void (login.message = { text: String(error), ok: false }));
  } finally {
    change(target, agent, login => void (login.busy = false));
  }
}
/** Asks the server until `code` was entered on the sign-in page, it ran out, or the sign-in stopped here. */
async function untilEntered(target: ServerTarget, agent: string, code: string) {
  const waits = () => useSettingsStore.getState().serverLogin[serverLoginKey(target, agent)]?.code === code;
  while (waits()) {
    await new Promise(resolve => setTimeout(resolve, ASK_EVERY));
    // a server that does not answer once is asked again: the sign-in goes on there
    const status = await backend.serverLogin(target, agent, "status").catch(() => null);
    if (!status || status.pending || !waits()) continue;
    change(target, agent, login => {
      login.status = status;
      login.url = login.code = "";
      login.message = status.error ? { text: status.error, ok: false } : status.loggedIn ? signedIn(status) : null;
    });
  }
}
/** The code the sign-in page showed, to the server. True once it signed in. */
export async function sendServerCode(target: ServerTarget, agent: string, code: string) {
  change(target, agent, login => {
    login.busy = true;
    login.message = null;
  });
  try {
    const status = await backend.serverLogin(target, agent, "code", code);
    change(target, agent, login => {
      login.status = status;
      login.url = "";
      login.message = signedIn(status);
    });
    return true;
  } catch (error) {
    // the CLI stops after a refused code: the next try starts again
    change(target, agent, login => {
      login.url = "";
      login.message = { text: String(error), ok: false };
    });
    return false;
  } finally {
    change(target, agent, login => void (login.busy = false));
  }
}
export async function cancelServerLogin(target: ServerTarget, agent: string) {
  change(target, agent, login => void (login.url = login.code = ""));
  await backend.serverLogin(target, agent, "cancel").catch(() => null);
}
