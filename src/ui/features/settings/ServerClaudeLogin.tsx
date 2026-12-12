import { useState } from "react";
import type { ServerTarget } from "../../../domain/settings/types";
import {
  cancelClaudeLogin,
  claudeLoginKey,
  sendClaudeCode,
  startClaudeLogin,
} from "../../../application/settings/claude-login";
import { useSettingsStore } from "../../../application/settings/store";
import { openLink } from "../../../application/settings/window";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, FIELD, HINT_IN_ROW } from "./blocks";
import { CommandBlock } from "./MachineSetup";
import { StatusLine } from "./StatusLine";

/** The Claude login on a server, signed in from here instead of `claude` and `/login` on the box: as whom it is signed
 *  in, Sign in…, then the link to open and a field for the code the sign-in page shows. Nothing for a server that
 *  cannot say (from before this, or Relay on a Mac, which signs in there itself). */
export function ServerClaudeLogin({ target }: { target: ServerTarget }) {
  const { t } = useT();
  const login = useSettingsStore(s => s.claudeLogin[claudeLoginKey(target)]);
  const [code, setCode] = useState("");
  if (!login?.status) return null;
  const { status, url, busy, message } = login;
  return (
    <div className="grid gap-1.5">
      <span className="text-xs font-medium text-s-fg">{t("mc.claudeLogin")}</span>
      <p className={HINT_IN_ROW}>{t("mc.claudeLoginHelp")}</p>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {status.loggedIn ? (
          <StatusLine level="ok">
            {status.email ? t("mc.claudeSignedIn", { email: status.email }) : t("mc.claudeSignedInNoEmail")}
          </StatusLine>
        ) : (
          <StatusLine level="warn">{t("mc.claudeSignedOut")}</StatusLine>
        )}
        <span className="flex-1"></span>
        {url ? null : (
          <button
            className={buttonClass(status.loggedIn ? "ghost" : "primary")}
            disabled={busy}
            onClick={() => void startClaudeLogin(target)}
          >
            {busy ? t("mc.claudeStarting") : t(status.loggedIn ? "mc.claudeSignInAgain" : "mc.claudeSignIn")}
          </button>
        )}
      </div>
      {url ? (
        <div className="grid gap-1.5">
          <CommandBlock hint={t("mc.claudeLoginUrl")} command={url} wrap />
          <div className="flex flex-wrap items-center gap-2">
            <button className={buttonClass()} onClick={() => openLink(url)}>
              {t("mc.claudeOpen")}
            </button>
            <input
              className={FIELD}
              value={code}
              placeholder={t("mc.claudeCode")}
              aria-label={t("mc.claudeCode")}
              spellCheck={false}
              autoComplete="off"
              onChange={e => setCode(e.target.value)}
            />
            <button
              className={buttonClass("primary")}
              disabled={busy || !code.trim()}
              onClick={async () => {
                if (await sendClaudeCode(target, code)) setCode("");
              }}
            >
              {busy ? t("mc.claudeFinishing") : t("mc.claudeFinish")}
            </button>
            <button className={buttonClass("ghost")} onClick={() => void cancelClaudeLogin(target)}>
              {t("mc.cancel")}
            </button>
          </div>
        </div>
      ) : null}
      {message ? <span className={message.ok ? HINT_IN_ROW : ERROR_MESSAGE}>{message.text}</span> : null}
    </div>
  );
}
