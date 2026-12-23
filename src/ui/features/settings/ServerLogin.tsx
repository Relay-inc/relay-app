import { useState } from "react";
import type { ServerAgent, ServerTarget } from "../../../domain/settings/types";
import {
  cancelServerLogin,
  serverLoginKey,
  sendServerCode,
  startServerLogin,
} from "../../../application/settings/server-login";
import { useSettingsStore } from "../../../application/settings/store";
import { openLink } from "../../../application/settings/window";
import { agent as agentOf } from "../../../shared/plugins";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, FIELD, HINT_IN_ROW } from "./blocks";
import { CommandBlock } from "./MachineSetup";
import { StatusLine } from "./StatusLine";

/** Whose account an agent signs in with. */
const ACCOUNT: Record<string, string> = { claude: "Claude", codex: "ChatGPT" };

/** An agent's login on a server, signed in from here instead of in a terminal on the box: as whom it is signed in, Sign
 *  in…, then the link to open with a field for the code its page shows, or the code to enter there. Nothing for a
 *  server that cannot say (from before this, or Relay on a Mac, which signs in there itself). */
export function ServerLogin({ target, agent }: { target: ServerTarget; agent: string }) {
  const { t } = useT();
  const login = useSettingsStore(s => s.serverLogin[serverLoginKey(target, agent)]);
  const [code, setCode] = useState("");
  if (!login?.status) return null;
  const { status, url, code: enter, busy, message } = login;
  return (
    <div className="grid gap-1.5">
      <span className="text-xs font-medium text-s-fg">{t("mc.login", { account: ACCOUNT[agent] ?? agent })}</span>
      <p className={HINT_IN_ROW}>{t("mc.loginHelp", { agent: agentOf(agent)?.name ?? agent })}</p>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {status.loggedIn ? (
          <StatusLine level="ok">
            {status.email ? t("mc.loginSignedIn", { email: status.email }) : t("mc.loginSignedInNoEmail")}
          </StatusLine>
        ) : (
          <StatusLine level="warn">{t("mc.loginSignedOut")}</StatusLine>
        )}
        <span className="flex-1"></span>
        {url ? null : (
          <button
            className={buttonClass(status.loggedIn ? "ghost" : "primary")}
            disabled={busy}
            onClick={() => void startServerLogin(target, agent)}
          >
            {busy ? t("mc.loginStarting") : t(status.loggedIn ? "mc.loginSignInAgain" : "mc.loginSignIn")}
          </button>
        )}
      </div>
      {url ? (
        <div className="grid gap-1.5">
          <CommandBlock hint={t(enter ? "mc.loginEnter" : "mc.loginUrl")} command={url} wrap />
          {enter ? <CommandBlock hint="" command={enter} /> : null}
          <div className="flex flex-wrap items-center gap-2">
            <button className={buttonClass()} onClick={() => openLink(url)}>
              {t("mc.loginOpen")}
            </button>
            {enter ? (
              <span className={`${HINT_IN_ROW} flex-1`}>{t("mc.loginWaiting")}</span>
            ) : (
              <>
                <input
                  className={FIELD}
                  value={code}
                  placeholder={t("mc.loginCode")}
                  aria-label={t("mc.loginCode")}
                  spellCheck={false}
                  autoComplete="off"
                  onChange={e => setCode(e.target.value)}
                />
                <button
                  className={buttonClass("primary")}
                  disabled={busy || !code.trim()}
                  onClick={async () => {
                    if (await sendServerCode(target, agent, code)) setCode("");
                  }}
                >
                  {busy ? t("mc.loginFinishing") : t("mc.loginFinish")}
                </button>
              </>
            )}
            <button className={buttonClass("ghost")} onClick={() => void cancelServerLogin(target, agent)}>
              {t("mc.cancel")}
            </button>
          </div>
        </div>
      ) : null}
      {message ? <span className={message.ok ? HINT_IN_ROW : ERROR_MESSAGE}>{message.text}</span> : null}
    </div>
  );
}

/** An agent's version on a server, with Update (or Install, where it is not there yet), and that it runs without its
 *  sandbox when that does not work there. */
export function ServerAgentVersion(props: {
  id: string;
  agent: ServerAgent;
  canUpdate: boolean;
  updating: boolean;
  onUpdate: () => void;
}) {
  const { t } = useT();
  const { version, sandbox } = props.agent;
  const agent = agentOf(props.id)?.name ?? props.id;
  return (
    <div className="grid gap-1">
      <div className="flex min-w-0 flex-wrap items-center gap-3">
        <span className="min-w-0 flex-1 text-[13px] font-medium text-s-fg">
          {version ? t("mc.agentVersion", { agent, version }) : t("mc.agentMissing", { agent })}
        </span>
        {props.canUpdate || props.updating ? (
          <button className={buttonClass("ghost")} disabled={props.updating} onClick={props.onUpdate}>
            {t(
              props.updating
                ? version
                  ? "mc.agentUpdating"
                  : "mc.agentInstalling"
                : version
                  ? "mc.agentUpdate"
                  : "mc.agentInstall",
              { agent },
            )}
          </button>
        ) : null}
      </div>
      {version && !sandbox ? <span className={HINT_IN_ROW}>{t("mc.agentNoSandbox", { agent })}</span> : null}
    </div>
  );
}
