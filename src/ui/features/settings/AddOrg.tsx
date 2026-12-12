import { useState, type ReactNode } from "react";
import {
  cleanOrgName,
  nameFromDomain,
  orgInstallCommands,
  recogniseLine,
  type OrgDraft,
} from "../../../domain/settings/servers";
import { connectOrg, dropDraft, editDraft, openServers } from "../../../application/settings/servers";
import { useSettingsStore } from "../../../application/settings/store";
import { cancelSignIn } from "../../../application/settings/teams";
import { Html } from "../../components/Html";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, FIELD, HINT } from "./blocks";
import { ConnectHelp } from "./ConnectHelp";
import { CopyButton } from "./CopyButton";
import { CommandBlock } from "./MachineSetup";
import { ServerClaim } from "./ServerClaim";

const CARD = "grid min-w-0 gap-3 rounded-xl border border-s-border bg-raised px-4 py-3.5";
const H2 = "text-[13px] font-semibold text-s-fg";

/** A server for an organisation, set up over days, on one page: about your team (the address and the first admin), get
 *  the server running (Copy instructions for whoever runs the box, the commands of docs/relay-server.md behind Show
 *  the commands), and connect with the link it printed. What is typed stays on this Mac until it is connected (Save
 *  and close). */
export function AddOrg() {
  const { t } = useT();
  const draft = useSettingsStore(s => s.serversPage.draft);
  if (!draft) return null;
  return (
    <>
      <header className="flex items-start justify-between gap-3">
        <div className="grid gap-1">
          <h1 className="text-xl font-semibold text-s-fg">{t("srv.orgSetupTitle")}</h1>
          <p className={HINT}>{t("srv.orgSetupKept")}</p>
        </div>
        <div className="flex gap-2">
          <button className={buttonClass("ghost")} onClick={dropDraft}>
            {t("srv.stopSetup")}
          </button>
          <button className={buttonClass()} onClick={() => openServers("mac")}>
            {t("srv.saveClose")}
          </button>
        </div>
      </header>
      <p className="flex items-start gap-2.5 rounded-xl bg-s-warn/10 px-3.5 py-3 text-xs leading-[1.45] text-s-fg">
        <Icon name="alert" className="glyph mt-px size-3.5 flex-none stroke-2 text-s-warn" />
        <span>{t("srv.trustBefore")}</span>
      </p>
      <ol className="grid gap-7">
        <Step n={1} title={t("srv.orgStepTeam")}>
          <Team draft={draft} />
        </Step>
        <Step n={2} title={t("srv.orgStepRun")}>
          <Run draft={draft} />
        </Step>
        <Step n={3} title={t("srv.stepConnect")}>
          <Connect />
        </Step>
      </ol>
    </>
  );
}

function Step({ n, title, children }: { n: number; title: string; children: ReactNode }) {
  return (
    <li className="grid grid-cols-[1.75rem_1fr] gap-3">
      <span className="grid size-6 place-items-center rounded-full bg-accent-soft text-xs font-semibold text-accent-text">
        {n}
      </span>
      <div className="grid min-w-0 gap-3">
        <h2 className="pt-0.5 text-sm font-semibold text-s-fg">{title}</h2>
        {children}
      </div>
    </li>
  );
}

/** A field of the draft, kept as it is typed. */
function DraftField({
  draft,
  name,
  label,
  help,
  placeholder,
  type = "text",
}: {
  draft: OrgDraft;
  name: keyof OrgDraft;
  label: string;
  help: string;
  placeholder: string;
  type?: string;
}) {
  return (
    <div className="grid content-start gap-1">
      <label htmlFor={`org-${name}`} className="text-xs font-medium text-s-fg">
        {label}
      </label>
      <input
        id={`org-${name}`}
        className={`${FIELD} w-full font-mono text-xs`}
        type={type}
        spellCheck={false}
        placeholder={placeholder}
        value={String(draft[name])}
        onChange={e => editDraft({ [name]: e.target.value })}
      />
      <span className={HINT}>{help}</span>
    </div>
  );
}

/** The commands as plain text with the values filled in, for a mail or a ticket to whoever runs the box. */
function instructions(t: ReturnType<typeof useT>["t"], d: OrgDraft) {
  const c = orgInstallCommands(d);
  return [
    t("srv.textTitle", { host: d.host || "relay.example.com" }),
    "",
    `1. ${t("srv.installDocker")}`,
    c.check,
    "",
    `2. ${t("srv.installLogin")}`,
    c.login,
    "",
    `3. ${t("srv.installStart")}`,
    c.install,
    "",
    `4. ${t("srv.installPort")}`,
    c.port,
    "",
    `5. ${t("srv.installDns", { host: d.host || "relay.example.com" })}`,
    "",
    `6. ${t("srv.installTeam")}`,
    c.team,
    "",
    `7. ${t("srv.installBackup")}`,
    c.cron,
  ].join("\n");
}

/** Step 1: the address the Macs use and the first organisation admin. */
function Team({ draft }: { draft: OrgDraft }) {
  const { t } = useT();
  return (
    <div className="grid gap-4 md:grid-cols-2">
      <DraftField
        draft={draft}
        name="host"
        label={t("srv.fieldHost")}
        help={t("srv.fieldHostHelp")}
        placeholder="relay.example.com"
      />
      <DraftField
        draft={draft}
        name="admin"
        label={t("srv.fieldAdmin")}
        help={t("srv.fieldAdminHelp")}
        placeholder="you@example.com"
        type="email"
      />
    </div>
  );
}

/** Step 2: Copy instructions for whoever runs the box; Show the commands opens what that takes, the folder and the
 *  network the firewall rule needs, and the commands one by one. */
function Run({ draft }: { draft: OrgDraft }) {
  const { t, th } = useT();
  const [open, setOpen] = useState(false);
  const version = useSettingsStore(s => s.machinesPage.setup?.version ?? "");
  const ready = !!draft.host.trim() && draft.admin.includes("@");
  const c = orgInstallCommands(draft);
  const step = (n: number, title: string, children: ReactNode) => (
    <li className="grid grid-cols-[1.5rem_1fr] gap-2 border-t border-s-border py-3 first:border-t-0">
      <span className="grid size-5 place-items-center rounded-full bg-s-mutedbg text-[11px] font-semibold text-s-fg">
        {n}
      </span>
      <div className="grid min-w-0 gap-2">
        <span className="text-[13px] font-medium text-s-fg">{title}</span>
        {children}
      </div>
    </li>
  );
  return (
    <>
      <p className="text-[13px] leading-[1.45] text-s-fg">{t("srv.orgRunHelp")}</p>
      <div className="flex flex-wrap items-center gap-3">
        {ready ? (
          <CopyButton label={t("srv.copyInstructions")} text={instructions(t, draft)} />
        ) : (
          <span className={HINT}>{t("srv.fillFirst")}</span>
        )}
        <button
          className="inline-flex items-center gap-1 text-[13px] text-accent-text hover:underline"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {t(open ? "srv.hideCommands" : "srv.showCommands")}
          <Icon name={open ? "down" : "right"} className="glyph size-3 stroke-2" />
        </button>
      </div>
      {open ? (
        <div className="grid min-w-0 gap-4">
          <section className={CARD}>
            <h3 className={H2}>{t("srv.youNeed")}</h3>
            <ul className="grid list-disc gap-1 pl-4 text-xs text-s-fg">
              <li>{t("srv.needBox")}</li>
              <li>{t("srv.needDocker")}</li>
              <li>{t("srv.needPort")}</li>
              <li>{t("srv.needDns")}</li>
              <li>{t("srv.needHttpsOrg")}</li>
              {version ? <li>{t("srv.needVersion", { version })}</li> : null}
            </ul>
            <div className="grid gap-4 md:grid-cols-2">
              <DraftField
                draft={draft}
                name="folder"
                label={t("srv.fieldFolder")}
                help={t("srv.fieldFolderHelp")}
                placeholder="/opt/relay-server"
              />
              <DraftField
                draft={draft}
                name="network"
                label={t("srv.fieldNetwork")}
                help={t("srv.fieldNetworkHelp")}
                placeholder="192.168.1.0/24"
              />
            </div>
          </section>
          <ol className="grid rounded-xl border border-s-border bg-raised px-4 py-1">
            {step(1, t("srv.installDocker"), <CommandBlock hint={t("srv.installDockerHelp")} command={c.check} />)}
            {step(2, t("srv.installLogin"), <CommandBlock hint={t("srv.installLoginHelp")} command={c.login} />)}
            {step(
              3,
              t("srv.installStart"),
              <>
                <CommandBlock hint={t("srv.installStartHelp")} command={c.install} />
                <Html className={HINT} html={th("srv.installHealthy")} />
                <Html className={HINT} html={th("srv.installFails")} />
              </>,
            )}
            {step(4, t("srv.installPort"), <CommandBlock hint={t("srv.installPortHelp")} command={c.port} />)}
            {step(
              5,
              t("srv.installDns", { host: draft.host || "…" }),
              <span className={HINT}>{t("srv.installDnsHelp")}</span>,
            )}
            {step(
              6,
              t("srv.installTeam"),
              <>
                <CommandBlock hint={t("srv.installTeamHelp", { admin: draft.admin })} command={c.team} wrap />
                <span className={HINT}>{t("srv.installTeamRefuses")}</span>
              </>,
            )}
            {step(7, t("srv.installBackup"), <CommandBlock hint={t("srv.installBackupHelp")} command={c.cron} wrap />)}
          </ol>
        </div>
      ) : null}
    </>
  );
}

/** Step 3: the link the team command printed, the organisation's name, Log in. After Check this server the name is
 *  filled in with the one the server has (`--name`), else from its sign-in's domain. The organisation's page opens
 *  with what is left to set up. */
function Connect() {
  const { t } = useT();
  const busy = useSettingsStore(s => !!s.shared.busy.team);
  const message = useSettingsStore(s => s.shared.messages.team);
  const [line, setLine] = useState("");
  const [name, setName] = useState<string | null>(null);
  const seen = recogniseLine(line);
  const team = seen?.kind === "team-invite" || seen?.kind === "team-signin";
  const link = line.trim();
  // filled in once Check this server asked the server: the name it has, else from its sign-in's domain
  const peek = useSettingsStore(s => (s.team.peek?.link === link ? s.team.peek : null));
  const shown = name ?? (cleanOrgName(peek?.name) || nameFromDomain(peek?.domain ?? ""));
  return (
    <>
      <section className={CARD}>
        <label htmlFor="org-link" className={H2}>
          {t("set.teamLink")}
        </label>
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <input
            id="org-link"
            className={`${FIELD} min-w-0 flex-1 basis-64 font-mono text-xs`}
            placeholder="relay://join?server=…&team&fp=…&invite=…"
            spellCheck={false}
            value={line}
            onChange={e => setLine(e.target.value)}
          />
          {busy ? (
            <>
              <span className="text-xs text-s-muted">{t("set.teamSigningIn")}</span>
              <button className={buttonClass("ghost")} onClick={cancelSignIn}>
                {t("mc.cancel")}
              </button>
            </>
          ) : (
            <button className={buttonClass("primary")} disabled={!team} onClick={() => void connectOrg(link, shown)}>
              {t("set.teamLogin")}
            </button>
          )}
        </div>
        {seen && seen.kind !== "team-invite" && seen.kind !== "team-signin" ? (
          <span className="text-xs text-s-warn">{t("srv.seenNotTeam")}</span>
        ) : seen ? (
          <>
            <span className="flex items-center gap-1.5 text-xs text-s-ok">
              <Icon name="check" className="glyph size-3.5 stroke-2" />
              {t("srv.seenTeam", { host: seen.host })}
            </span>
            <ServerClaim link={link} host={seen.host} fp={seen.fp} />
          </>
        ) : (
          <span className={HINT}>{t("srv.connectHelp")}</span>
        )}
        {message && !message.ok ? <span className={ERROR_MESSAGE}>{message.text}</span> : null}
        <label htmlFor="org-name" className={H2}>
          {t("srv.name")}
        </label>
        <input
          id="org-name"
          className={`${FIELD} w-80`}
          placeholder={seen?.host || "relay.example.com"}
          maxLength={60}
          value={shown}
          onChange={e => setName(e.target.value)}
        />
        <span className={HINT}>{t("srv.nameConnectHelp")}</span>
      </section>
      <span className={HINT}>{t("srv.afterConnectHelp")}</span>
      <ConnectHelp />
    </>
  );
}
