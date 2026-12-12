import { useEffect, useState } from "react";
import {
  addPerson,
  cancelAdding,
  chooseBot,
  connect,
  disconnect,
  mapChannel,
  openSlackApps,
  removePerson,
  setPolled,
  setUpTeamBot,
  showMentionsPage,
  startAdding,
  useMentionsPageStore,
} from "../../../application/settings/mentions-page";
import { useSettingsStore } from "../../../application/settings/store";
import { channelRows, usernames } from "../../../domain/settings/mentions";
import { Html } from "../../components/Html";
import { Select } from "../../components/Select";
import { useT } from "../../hooks/useT";
import { buttonClass, FIELD, FOOTER_IN_ROW, HINT_IN_ROW, SELECT, STATUS_TEXT } from "./blocks";
import { CopyButton } from "./CopyButton";
import { Field } from "./Field";
import { Footer } from "./Footer";
import { Section } from "./Section";
import { StatusLine } from "./StatusLine";
import { Switch } from "./Switch";

const ROW = "flex min-h-9 flex-wrap items-center gap-x-3 gap-y-1.5 text-[13px] text-s-fg";

/** Settings › Mentions: the Slack workspace Relay is connected to over Socket Mode, which vault project each channel
 *  belongs to, and who may ask Relay there. Adding a workspace shows the app manifest Relay writes and takes the two
 *  tokens Slack gives for it; they go to the keychain and never show again. */
export function MentionsPage({ active }: { active: boolean }) {
  const { t } = useT();
  const workspace = useSettingsStore(s => s.settings.slack);
  const teams = useSettingsStore(s => s.settings.teams) ?? [];
  const hubFp = useSettingsStore(s => s.settings.slackHub);
  const hub = teams.find(team => team.fp === hubFp);
  const bots = useMentionsPageStore(s => s.bots);
  // Team bot is offered for a server that has one, and for the one already picked whatever its server says now
  const withBot = teams.filter(team => bots[team.fp]?.set || team.fp === hubFp);
  // no bot anywhere yet: an organisation admin is pointed to where they set it up
  const adminOf = teams.find(team => team.admin && bots[team.fp] && !bots[team.fp]!.set);
  const adding = useMentionsPageStore(s => s.adding);
  useEffect(() => {
    if (active) void showMentionsPage();
  }, [active]);
  return (
    <>
      <Section title={t("mn.slack")} rows>
        {withBot.length ? (
          <Field label={t("mn.bot")} id="slack-bot">
            <Select
              id="slack-bot"
              className={SELECT}
              options={[
                { id: "", name: t("mn.ownApp") },
                ...withBot.map(team => ({ id: team.fp, name: t("mn.teamBot", { server: team.name || team.host }) })),
              ]}
              value={hub?.fp ?? ""}
              onChange={fp => void chooseBot(fp)}
            />
          </Field>
        ) : null}
        {hub ? <TeamBot /> : null}
        {!hub && workspace && !adding ? <Connected /> : null}
        {!hub && adding ? <AddForm /> : null}
        {!hub && !workspace && !adding && withBot.length ? (
          // a team bot is there: that is the way in, your own Slack app the other
          <div className={ROW}>
            <span className={`${HINT_IN_ROW} min-w-0 flex-1`}>
              {t("mn.teamHint", { server: withBot[0].name || withBot[0].host })}
            </span>
            <button className={buttonClass("ghost")} onClick={() => void startAdding()}>
              {t("mn.ownInstead")}
            </button>
            <button className={buttonClass("primary")} onClick={() => void chooseBot(withBot[0].fp)}>
              {t("mn.useTeamBot")}
            </button>
          </div>
        ) : null}
        {!hub && !workspace && !adding && !withBot.length ? (
          <div className={ROW}>
            <span className={`${HINT_IN_ROW} min-w-0 flex-1`}>{t("mn.hint")}</span>
            {adminOf ? (
              <button className={buttonClass("ghost")} onClick={() => void setUpTeamBot(adminOf.fp)}>
                {t("mn.setUpTeamBot", { server: adminOf.name || adminOf.host })}
              </button>
            ) : null}
            <button className={buttonClass("primary")} onClick={() => void startAdding()}>
              {t("mn.add")}
            </button>
          </div>
        ) : null}
      </Section>
      {hub || workspace ? <Channels /> : null}
      {!hub && workspace ? <WhoCanAsk /> : null}
      <Polled />
    </>
  );
}

/** The connection's live state; `connected` says how. */
function State({ connected }: { connected: string }) {
  const { t } = useT();
  const status = useMentionsPageStore(s => s.status);
  const state = status?.state ?? "connecting";
  return state === "connected" ? (
    <StatusLine level="ok">{connected}</StatusLine>
  ) : state === "error" ? (
    <StatusLine level="bad">{t("mn.error", { reason: status?.reason ?? "" })}</StatusLine>
  ) : state === "off" ? (
    <StatusLine level="off">{t("mn.off")}</StatusLine>
  ) : (
    <span className={STATUS_TEXT}>
      <span className="spinner"></span>
      {t("mn.connecting")}
    </span>
  );
}

/** The last mention, DM or click received. */
function Last() {
  const { t } = useT();
  const last = useMentionsPageStore(s => s.status?.last);
  const channels = useMentionsPageStore(s => s.channels);
  if (!last) return null;
  const lastChannel = channels?.find(c => c.id === last.channel && c.name !== c.id);
  return (
    <p className={HINT_IN_ROW}>
      {t("mn.last", { kind: last.kind, channel: lastChannel ? `#${lastChannel.name}` : last.channel })}
    </p>
  );
}

/** Team bot mode: the team server's shared bot, its live state, and that the server sees what is asked. */
function TeamBot() {
  const { t } = useT();
  const machine = useMentionsPageStore(s => s.status?.machine ?? "");
  return (
    <div className="grid gap-1.5">
      <State connected={t("mn.teamConnectedOn", { machine })} />
      <Last />
      <p className={HINT_IN_ROW}>{t("mn.plaintext")}</p>
    </div>
  );
}

/** The workspace's row: its name, the live status and the last event, Edit to paste new tokens. */
function Connected() {
  const { t } = useT();
  const workspace = useSettingsStore(s => s.settings.slack)!;
  const status = useMentionsPageStore(s => s.status);
  const message = useMentionsPageStore(s => s.message);
  const firstName = workspace.me.name.split(" ")[0];
  return (
    <div className="grid gap-1.5">
      <div className={ROW}>
        <div className="grid min-w-0 flex-1 gap-0.5">
          <b className="truncate font-medium">{`${workspace.team.name} · Relay · ${firstName}`}</b>
          <State connected={t("mn.connectedOn", { machine: status?.machine ?? "" })} />
        </div>
        <button className={buttonClass()} onClick={() => void startAdding()}>
          {t("mn.edit")}
        </button>
      </div>
      <Last />
      {message ? (
        <div className={FOOTER_IN_ROW}>
          <Footer message={message} />
        </div>
      ) : null}
    </div>
  );
}

/** Add workspace (or Edit): the manifest to create the app from, then its two tokens and your member id. */
function AddForm() {
  const { t, th } = useT();
  const manifest = useMentionsPageStore(s => s.manifest);
  const busy = useMentionsPageStore(s => s.busy);
  const message = useMentionsPageStore(s => s.message);
  const workspace = useSettingsStore(s => s.settings.slack);
  const [appToken, setAppToken] = useState("");
  const [botToken, setBotToken] = useState("");
  const [me, setMe] = useState(workspace?.me.id ?? "");
  return (
    <div className="grid gap-3">
      <Html as="p" className={HINT_IN_ROW} html={th("mn.step1")} />
      <pre className="max-h-40 overflow-auto rounded-lg bg-well p-2.5 font-mono text-xs leading-snug text-s-fg">
        {manifest}
      </pre>
      <div className="flex flex-wrap gap-2">
        <CopyButton label={t("mn.copy")} text={manifest} />
        <button className={buttonClass()} onClick={() => void openSlackApps()}>
          {t("mn.open")}
        </button>
      </div>
      <Html as="p" className={HINT_IN_ROW} html={th("mn.step2")} />
      <Field label={t("mn.appToken")} id="slack-app-token">
        <input
          className={FIELD}
          id="slack-app-token"
          type="password"
          autoComplete="off"
          spellCheck={false}
          placeholder="xapp-…"
          value={appToken}
          onChange={e => setAppToken(e.target.value)}
        />
      </Field>
      <Field label={t("mn.botToken")} id="slack-bot-token">
        <input
          className={FIELD}
          id="slack-bot-token"
          type="password"
          autoComplete="off"
          spellCheck={false}
          placeholder="xoxb-…"
          value={botToken}
          onChange={e => setBotToken(e.target.value)}
        />
      </Field>
      <Field label={t("mn.me")} hint={t("mn.meHint")} id="slack-me">
        <input
          className={FIELD}
          id="slack-me"
          autoComplete="off"
          spellCheck={false}
          placeholder="U012AB3CD"
          value={me}
          onChange={e => setMe(e.target.value)}
        />
      </Field>
      <div className={FOOTER_IN_ROW}>
        {workspace ? (
          <button className={buttonClass("danger")} onClick={() => void disconnect()}>
            {t("int.disconnect")}
          </button>
        ) : null}
        <Footer message={message}>
          {busy ? <span className="spinner"></span> : null}
          <button className={buttonClass("ghost")} onClick={cancelAdding}>
            {t("pop.cancel")}
          </button>
          <button
            className={buttonClass("primary")}
            disabled={busy || !appToken.trim() || !botToken.trim() || !me.trim()}
            onClick={() => void connect(appToken.trim(), botToken.trim(), me.trim())}
          >
            {t("int.connect")}
          </button>
        </Footer>
      </div>
    </div>
  );
}

/** Each channel the bot is in, with the vault project its mentions go to; the rest goes to General, which asks. */
function Channels() {
  const { t, th } = useT();
  const settings = useSettingsStore(s => s.settings);
  const channels = useMentionsPageStore(s => s.channels);
  const projects = useMentionsPageStore(s => s.projects);
  const message = useMentionsPageStore(s => s.channelsMessage);
  const rows = channelRows(settings, channels ?? []);
  const options = [{ id: "", name: t("mn.general") }, ...projects];
  return (
    <Section title={t("mn.channels")} rows>
      {rows.map(row => (
        <div key={row.id} className={ROW}>
          <span className="min-w-0 flex-1 truncate">{`#${row.name}`}</span>
          <span className="text-s-muted">→</span>
          <Select
            className={SELECT}
            aria-label={t("mn.projectOf", { channel: row.name })}
            options={options}
            value={row.project}
            onChange={project => void mapChannel(row, project)}
          />
        </div>
      ))}
      {channels && !channels.length ? <Html as="p" className={HINT_IN_ROW} html={th("mn.noChannels")} /> : null}
      <div className={ROW}>
        <span className="min-w-0 flex-1 truncate">{t("mn.otherChannels")}</span>
        <span className="text-s-muted">→</span>
        <span className="text-s-muted">{t("mn.otherGo")}</span>
      </div>
      {message ? (
        <div className={FOOTER_IN_ROW}>
          <Footer message={message} />
        </div>
      ) : null}
    </Section>
  );
}

/** You, and the Slack users you trust: their requests are always Ask, and only you approve them. */
function WhoCanAsk() {
  const { t } = useT();
  const workspace = useSettingsStore(s => s.settings.slack)!;
  const trusted = useSettingsStore(s => s.settings.slackTrusted ?? []);
  const message = useMentionsPageStore(s => s.peopleMessage);
  const [id, setId] = useState("");
  const [open, setOpen] = useState(false);
  return (
    <Section title={t("mn.who")} desc={t("mn.whoHint")} rows>
      <div className={ROW}>
        <span className="min-w-0 flex-1 truncate">{t("mn.you", { name: workspace.me.name })}</span>
      </div>
      {trusted.map(person => (
        <div key={person.id} className={ROW}>
          <span className="min-w-0 flex-1 truncate">
            {person.name}
            <span className="ml-2 text-xs text-s-muted">{t("mn.trusted")}</span>
          </span>
          <button className={buttonClass("ghost")} onClick={() => void removePerson(person.id)}>
            {t("mail.remove")}
          </button>
        </div>
      ))}
      <div className={FOOTER_IN_ROW}>
        <Footer message={message}>
          {open ? (
            <>
              <input
                className={FIELD}
                aria-label={t("mn.me")}
                autoComplete="off"
                spellCheck={false}
                placeholder={t("mn.personId")}
                value={id}
                onChange={e => setId(e.target.value)}
              />
              <button
                className={buttonClass("primary")}
                disabled={!id.trim()}
                onClick={async () => {
                  if (!(await addPerson(id))) return;
                  setId("");
                  setOpen(false);
                }}
              >
                {t("mn.addPerson")}
              </button>
            </>
          ) : (
            <button className={buttonClass()} onClick={() => setOpen(true)}>
              {t("mn.addPerson")}
            </button>
          )}
        </Footer>
      </div>
    </Section>
  );
}

/** GitHub and Linear, polled every 2 minutes: each on or off, and whose mentions run besides yours. A mapped repo or
 *  team only; anyone not listed is ignored without a reply. */
function Polled() {
  const { t } = useT();
  const github = useSettingsStore(s => s.settings.githubMentions);
  const linear = useSettingsStore(s => s.settings.linearMentions);
  const sources = [
    { key: "githubMentions", id: "gh", name: "GitHub", hint: t("mn.ghHint"), trusted: t("mn.ghTrusted"), cfg: github },
    {
      key: "linearMentions",
      id: "linear",
      name: "Linear",
      hint: t("mn.linearHint"),
      trusted: t("mn.linearTrusted"),
      cfg: linear,
    },
  ] as const;
  return (
    <Section title={t("mn.polled")} desc={t("mn.polledHint")} rows>
      {sources.flatMap(source => [
        <Field key={source.id} label={source.name} hint={source.hint} id={`mention-${source.id}`}>
          <Switch
            id={`mention-${source.id}`}
            on={!!source.cfg?.on}
            onToggle={on => void setPolled(source.key, { on })}
          />
        </Field>,
        <Field
          key={`${source.id}-trusted`}
          label={source.trusted}
          hint={t("mn.trustedHint")}
          id={`mention-${source.id}-trusted`}
          wrap
        >
          <input
            className={FIELD}
            id={`mention-${source.id}-trusted`}
            autoComplete="off"
            spellCheck={false}
            placeholder="octocat, sam"
            defaultValue={(source.cfg?.trusted ?? []).join(", ")}
            key={(source.cfg?.trusted ?? []).join(",")}
            onBlur={e => void setPolled(source.key, { trusted: usernames(e.target.value) })}
          />
        </Field>,
      ])}
    </Section>
  );
}
