import { useEffect, useState, type ReactNode } from "react";
import type { TeamServer } from "../../../domain/settings/types";
import { useSettingsStore } from "../../../application/settings/store";
import {
  loadSlackBot,
  loadSlackManifest,
  pollSlackBot,
  setSlackBot,
  unsetSlackBot,
} from "../../../application/settings/teams";
import { openLink } from "../../../application/settings/window";
import { Html } from "../../components/Html";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { BUTTON_GLYPH, buttonClass, ERROR_MESSAGE, FIELD, HINT } from "./blocks";
import { CopyButton } from "./CopyButton";

const CARD = "grid min-w-0 gap-1.5 rounded-xl border border-s-border bg-raised px-3.5 py-3";
const SLACK_APPS = "https://api.slack.com/apps";

/** Slack bot (an organisation admin): the team's one shared Slack bot on this server (relay-server slack.rs), set up
 *  from here as `relay-server slack set` does on the box. Its state, then the steps: the manifest to create the app
 *  from, the two tokens, Save; Remove takes it off. Beside them what the server sees and what members do next. */
export function OrgSlack({ team }: { team: TeamServer }) {
  const { t, th } = useT();
  const bot = useSettingsStore(s => s.team.slackBot[team.fp]);
  const manifest = useSettingsStore(s => s.team.slackManifest[team.fp] ?? "");
  const busy = useSettingsStore(s => !!s.shared.busy[`team:${team.fp}`]);
  const message = useSettingsStore(s => s.shared.messages[`team:${team.fp}`]);
  const [editing, setEditing] = useState(false);
  const [app, setApp] = useState("");
  const [botToken, setBotToken] = useState("");
  useEffect(() => {
    void loadSlackBot(team.fp);
    void loadSlackManifest(team.fp);
  }, [team.fp]);
  // the server connects within seconds of new tokens and says so in its status: asked again every 3 s until the bot
  // is connected or failed, so the card follows without reopening the tab
  const waiting = !!bot?.set && bot.state !== "connected" && bot.state !== "error";
  useEffect(() => {
    if (!waiting) return;
    const every = setInterval(() => void pollSlackBot(team.fp), 3000);
    return () => clearInterval(every);
  }, [waiting, team.fp]);
  if (bot === undefined) return <span className="text-xs text-s-muted">{t("set.sharedAsking")}</span>;
  // a server from before 0.0.92 answers no slack_bot: the box's CLI is the way there
  if (bot === null) return <span className="text-xs text-s-muted">{t("srv.slackOld")}</span>;
  const form = !bot.set || editing;
  const save = async () => {
    await setSlackBot(team.fp, app, botToken);
    if (useSettingsStore.getState().shared.messages[`team:${team.fp}`]?.ok !== false) {
      setApp("");
      setBotToken("");
      setEditing(false);
    }
  };
  const step = (n: number, title: string, body: ReactNode) => (
    <li className="grid grid-cols-[1.5rem_1fr] gap-2 border-t border-s-border py-3 first:border-t-0">
      <span className="grid size-5 place-items-center rounded-full bg-s-mutedbg text-[11px] font-semibold text-s-fg">
        {n}
      </span>
      <div className="grid min-w-0 gap-1.5">
        <span className="text-[13px] font-medium text-s-fg">{title}</span>
        {body}
      </div>
    </li>
  );
  const token = (id: string, label: string, value: string, set: (v: string) => void, placeholder: string) => (
    <div className="grid gap-1">
      <label htmlFor={id} className="text-xs text-s-muted">
        {label}
      </label>
      <input
        id={id}
        type="password"
        autoComplete="off"
        className={`${FIELD} w-full font-mono text-xs`}
        spellCheck={false}
        placeholder={placeholder}
        value={value}
        onChange={e => set(e.target.value)}
      />
    </div>
  );
  const dot = bot.state === "connected" ? "bg-s-ok" : bot.state === "error" ? "bg-s-err" : "bg-s-warn animate-pulse";
  return (
    <div className="grid min-w-0 grid-cols-1 items-start gap-5 lg:grid-cols-[minmax(0,1fr)_minmax(0,20rem)]">
      <div className="grid min-w-0 gap-5">
        {bot.set ? (
          <section className={CARD}>
            <div className="flex min-w-0 items-start gap-3">
              <div className="grid min-w-0 flex-1 gap-1">
                <h2 className="text-[13px] font-semibold text-s-fg">{t("srv.slackBotOf", { team: bot.team ?? "" })}</h2>
                <span className="inline-flex items-center gap-1.5 text-xs text-s-muted">
                  <span className={`size-1.5 flex-none rounded-full ${dot}`} />
                  {bot.state === "connected"
                    ? t("srv.slackConnected")
                    : bot.state === "error"
                      ? t("srv.slackError", { reason: bot.reason ?? "" })
                      : t("srv.slackConnecting")}
                </span>
              </div>
              {!editing ? (
                <button className={buttonClass()} onClick={() => setEditing(true)}>
                  {t("srv.slackNewTokens")}
                </button>
              ) : null}
              <button className={buttonClass("danger")} disabled={busy} onClick={() => void unsetSlackBot(team.fp)}>
                {t("srv.slackRemove")}
              </button>
            </div>
            {!form && message && !message.ok ? <span className={ERROR_MESSAGE}>{message.text}</span> : null}
          </section>
        ) : null}
        {form ? (
          <section className={CARD}>
            <h2 className="text-[13px] font-semibold text-s-fg">
              {bot.set ? t("srv.slackNewTokens") : t("srv.slackSetUp")}
            </h2>
            <ol className="grid">
              {bot.set
                ? null
                : step(
                    1,
                    t("srv.slackStep1"),
                    <>
                      <Html className={HINT} html={th("srv.slackStep1Help")} />
                      <pre className="max-h-40 overflow-auto rounded-lg bg-well p-2.5 font-mono text-xs leading-snug text-s-fg">
                        {manifest}
                      </pre>
                      <div className="flex flex-wrap gap-2">
                        <CopyButton label={t("mn.copy")} text={manifest} />
                        <button className={buttonClass()} onClick={() => openLink(SLACK_APPS)}>
                          api.slack.com/apps
                          <Icon name="out" className={BUTTON_GLYPH} />
                        </button>
                      </div>
                    </>,
                  )}
              {step(
                bot.set ? 1 : 2,
                t("srv.slackStep2"),
                <>
                  <Html className={HINT} html={th("srv.slackStep2Help")} />
                  {token("team-slack-app", t("mn.appToken"), app, setApp, "xapp-…")}
                  {token("team-slack-bot", t("mn.botToken"), botToken, setBotToken, "xoxb-…")}
                </>,
              )}
              {step(
                bot.set ? 2 : 3,
                t("srv.save"),
                <div className="flex flex-wrap items-center gap-3">
                  <button
                    className={buttonClass("primary")}
                    disabled={busy || !app.trim() || !botToken.trim()}
                    onClick={() => void save()}
                  >
                    {t("srv.slackSave")}
                  </button>
                  {bot.set ? (
                    <button className={buttonClass("ghost")} onClick={() => setEditing(false)}>
                      {t("pop.cancel")}
                    </button>
                  ) : null}
                  {busy ? <span className="spinner"></span> : null}
                  {message && !message.ok ? <span className={ERROR_MESSAGE}>{message.text}</span> : null}
                </div>,
              )}
            </ol>
          </section>
        ) : null}
      </div>
      <div className="grid min-w-0 gap-3">
        <Note title={t("srv.slackHowTitle")}>{t("srv.slackHow")}</Note>
        <Note title={t("srv.slackSeesTitle")}>{t("srv.slackSees")}</Note>
        <Note title={t("srv.slackNextTitle")}>{t("srv.slackNext")}</Note>
      </div>
    </div>
  );
}

function Note({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className={CARD}>
      <h3 className="text-[13px] font-semibold text-s-fg">{title}</h3>
      <p className="text-xs leading-relaxed text-s-muted">{children}</p>
    </section>
  );
}
