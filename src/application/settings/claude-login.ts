import { t } from "../../shared/i18n";
import type { ServerTarget } from "../../domain/settings/types";
import * as backend from "../../infrastructure/backend";
import { useSettingsStore } from "./store";

// The Claude login on a server (a machine of your own, an organisation's server), signed in from Relay: the server
// runs `claude auth login`, Relay shows its link, the code the sign-in page shows goes back to the server.

export const claudeLoginKey = (target: ServerTarget) =>
  "machine" in target ? `m:${target.machine}` : `t:${target.team}`;
type Login = ReturnType<typeof useSettingsStore.getState>["claudeLogin"][string];
const change = (target: ServerTarget, recipe: (login: Login) => void) =>
  useSettingsStore.setState(draft => {
    const k = claudeLoginKey(target);
    recipe((draft.claudeLogin[k] ??= { status: null, url: "", busy: false, message: null }));
  });

/** Whether the server is signed in to Claude, and as whom; null for a server that cannot say (from before this). */
export async function loadClaudeLogin(target: ServerTarget) {
  const status = await backend.serverClaudeLogin(target, "status").catch(() => null);
  change(target, login => void (login.status = status));
}
/** Start a sign-in there: the link to open in the browser. */
export async function startClaudeLogin(target: ServerTarget) {
  change(target, login => {
    login.busy = true;
    login.message = null;
  });
  try {
    const { url } = await backend.serverClaudeLoginStart(target);
    change(target, login => void (login.url = url));
  } catch (error) {
    change(target, login => void (login.message = { text: String(error), ok: false }));
  } finally {
    change(target, login => void (login.busy = false));
  }
}
/** The code the sign-in page showed, to the server. True once it signed in. */
export async function sendClaudeCode(target: ServerTarget, code: string) {
  change(target, login => {
    login.busy = true;
    login.message = null;
  });
  try {
    const status = await backend.serverClaudeLogin(target, "code", code);
    change(target, login => {
      login.status = status;
      login.url = "";
      login.message = {
        text: status.email ? t("mc.claudeSignedIn", { email: status.email }) : t("mc.claudeSignedInNoEmail"),
        ok: true,
      };
    });
    return true;
  } catch (error) {
    // the CLI stops after a refused code: the next try starts again
    change(target, login => {
      login.url = "";
      login.message = { text: String(error), ok: false };
    });
    return false;
  } finally {
    change(target, login => void (login.busy = false));
  }
}
export async function cancelClaudeLogin(target: ServerTarget) {
  change(target, login => void (login.url = ""));
  await backend.serverClaudeLogin(target, "cancel").catch(() => null);
}
