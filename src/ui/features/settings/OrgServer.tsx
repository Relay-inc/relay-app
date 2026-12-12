import { useState, type ReactNode } from "react";
import type { TeamServer } from "../../../domain/settings/types";
import { orgServerCommands } from "../../../domain/settings/servers";
import { newerVersion } from "../../../domain/settings/machines";
import { useSettingsStore } from "../../../application/settings/store";
import { updateTeamServer, updateTeamServerClaude } from "../../../application/settings/teams";
import { Html } from "../../components/Html";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, HINT } from "./blocks";
import { CommandBlock } from "./MachineSetup";
import { ServerClaudeLogin } from "./ServerClaudeLogin";
import { StatusLine } from "./StatusLine";

export const ROW = "grid min-w-0 gap-3 border-t border-s-border px-3.5 py-2.5 first:border-t-0";
const KV = "grid min-w-0 grid-cols-[8rem_1fr] items-center gap-3";
const KEY = "text-xs text-s-muted";
const SUB = "text-xs font-semibold text-s-fg";

/** The server as this Mac sees it: reached or not. */
export function ServerStatus({ team }: { team: TeamServer }) {
  const { t } = useT();
  const me = useSettingsStore(s => s.team.me[team.fp]);
  const busy = useSettingsStore(s => !!s.shared.busy[`team:${team.fp}`]);
  const message = useSettingsStore(s => s.shared.messages[`team:${team.fp}`]);
  if (message && !message.ok) return <StatusLine level="warn">{t("srv.unreachable")}</StatusLine>;
  if (!me || busy) return <StatusLine level="off">{t("srv.checking")}</StatusLine>;
  return <StatusLine level="ok">{t("srv.connected")}</StatusLine>;
}

/** Settings › Server: the version with Update (a signed release, as a machine) when this app is newer, then two folded
 *  rows for whoever runs the box: Backups (the commands and what the file holds; Relay cannot see whether one runs)
 *  and Technical details (address, fingerprint, the update commands, moving, what the server keeps). */
export function OrgServer({ team }: { team: TeamServer }) {
  const { t, th } = useT();
  const setup = useSettingsStore(s => s.machinesPage.setup);
  const info = useSettingsStore(s => s.team.server[team.fp]);
  const updating = useSettingsStore(s => !!s.shared.busy[`update:${team.fp}`]);
  const message = useSettingsStore(s => s.shared.messages[`update:${team.fp}`]);
  const updatingClaude = useSettingsStore(s => !!s.shared.busy[`claude:${team.fp}`]);
  const claudeMessage = useSettingsStore(s => s.shared.messages[`claude:${team.fp}`]);
  const c = setup ? orgServerCommands(setup.image, setup.version) : null;
  // a release of Relay brings the server to its own version, never back to an older one
  const behind = !!info && !!setup && !setup.dev && newerVersion(setup.version, info.version);
  return (
    <div className="grid min-w-0 rounded-xl border border-s-border bg-raised">
      <div className={ROW}>
        <div className="flex min-w-0 flex-wrap items-center gap-3">
          <span className="grid min-w-0 flex-1 gap-0.5">
            <span className="text-[13px] font-medium text-s-fg">
              {info
                ? behind
                  ? t("srv.versionNewer", { version: info.version })
                  : t("srv.versionUpToDate", { version: info.version })
                : t("srv.versionUnknown")}
            </span>
            <span className="text-xs text-s-muted">
              {(behind && info?.update) || updating
                ? t("srv.updateFromHere")
                : info
                  ? t("srv.versionHelpAdmin")
                  : t("srv.versionHelp")}
            </span>
          </span>
          {(behind && info?.update) || updating ? (
            <button
              className={buttonClass("primary")}
              disabled={updating}
              onClick={() => void updateTeamServer(team.fp)}
            >
              {updating ? t("mc.updating") : t("mc.update", { version: setup!.version })}
            </button>
          ) : null}
        </div>
        {message ? <span className={message.ok ? "text-xs text-s-fg" : ERROR_MESSAGE}>{message.text}</span> : null}
      </div>
      {info?.claude ? (
        <div className={ROW}>
          <div className="flex min-w-0 flex-wrap items-center gap-3">
            <span className="min-w-0 flex-1 text-[13px] font-medium text-s-fg">
              {t("mc.claudeVersion", { version: info.claude })}
            </span>
            {info.claudeUpdate || updatingClaude ? (
              <button
                className={buttonClass("ghost")}
                disabled={updatingClaude}
                onClick={() => void updateTeamServerClaude(team.fp)}
              >
                {updatingClaude ? t("mc.claudeUpdating") : t("mc.claudeUpdate")}
              </button>
            ) : null}
          </div>
          {claudeMessage ? (
            <span className={claudeMessage.ok ? "text-xs text-s-fg" : ERROR_MESSAGE}>{claudeMessage.text}</span>
          ) : null}
        </div>
      ) : null}
      <div className={`${ROW} empty:hidden`}>
        <ServerClaudeLogin target={{ team: team.fp }} />
      </div>
      <Folded title={t("srv.backups")} help={t("srv.backupsHelp")} more={t("srv.how")}>
        {c ? (
          <>
            <CommandBlock hint={t("srv.backupNow")} command={c.backup} />
            <CommandBlock hint={t("srv.backupNightly")} command={c.cron} wrap />
          </>
        ) : null}
        <span className="flex items-start gap-2 rounded-lg bg-s-warn/10 px-3 py-2 text-xs text-s-fg">
          <Icon name="alert" className="glyph mt-px size-3.5 flex-none stroke-2 text-s-warn" />
          {t("srv.backupKey", { host: team.host })}
        </span>
        {c ? (
          <>
            <span className={SUB}>{t("srv.restore")}</span>
            <CommandBlock hint={t("srv.restoreHelp")} command={c.restore} />
            <span className="text-xs text-s-muted">
              {t("srv.restoreDns")} <b className="font-medium text-s-fg">{t("srv.restoreNoWayBack")}</b>
            </span>
          </>
        ) : null}
      </Folded>
      <Folded title={t("srv.technical")} help={t("srv.technicalHelp")} more={t("srv.show")}>
        <div className={KV}>
          <span className={KEY}>{t("srv.address")}</span>
          <span className="min-w-0 truncate text-xs text-s-fg">
            <span className="font-mono">{team.host}</span>
            <span className="text-s-muted"> {t("srv.port", { port: team.port })}</span>
          </span>
        </div>
        <div className={KV}>
          <span className={KEY}>{t("srv.fingerprint")}</span>
          <span className="min-w-0 font-mono text-[11px] break-all text-s-fg">{team.fp}</span>
        </div>
        <div className={KV}>
          <span className={KEY}>{t("srv.status")}</span>
          <ServerStatus team={team} />
        </div>
        {info ? (
          <div className={KV}>
            <span className={KEY}>{t("srv.serverVersion")}</span>
            <span className="text-xs text-s-fg">relay-server {info.version}</span>
          </div>
        ) : null}
        {setup ? (
          <div className={KV}>
            <span className={KEY}>{t("srv.thisApp")}</span>
            <span className="text-xs text-s-fg">Relay {setup.version}</span>
          </div>
        ) : null}
        {c ? (
          <>
            <span className={SUB}>{t("srv.update")}</span>
            <span className={HINT}>{t(info?.update ? "srv.updateHelpBox" : "srv.updateHelp")}</span>
            <CommandBlock hint={t("srv.updateEnv")} command={c.env} wrap />
            <CommandBlock hint={t("srv.updateThen")} command={c.update} />
            <Html className={HINT} html={th("srv.updateDone")} />
          </>
        ) : null}
        <span className={SUB}>{t("srv.move")}</span>
        <span className="text-xs text-s-muted">{t("srv.moveHelp", { host: team.host })}</span>
        <span className={SUB}>{t("srv.keeps")}</span>
        <div className={KV}>
          <code className="font-mono text-xs text-s-fg">team.json</code>
          <span className={KEY}>{t("srv.keepsTeam")}</span>
        </div>
        <div className={KV}>
          <code className="font-mono text-xs text-s-fg">vaults/&lt;id&gt;/</code>
          <span className={KEY}>{t("srv.keepsVaults")}</span>
        </div>
        <div className={KV}>
          <code className="font-mono text-xs text-s-fg">identity.crt.der</code>
          <span className={KEY}>{t("srv.keepsIdentity")}</span>
        </div>
      </Folded>
    </div>
  );
}

/** A row of the server card whose content is for whoever runs the box: its title and one line, folded open by `more`. */
export function Folded({
  title,
  help,
  more,
  children,
}: {
  title: string;
  help: string;
  more: string;
  children: ReactNode;
}) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  return (
    <div className={ROW}>
      <div className="flex min-w-0 items-center gap-3">
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className="text-[13px] font-medium text-s-fg">{title}</span>
          <span className="text-xs text-s-muted">{help}</span>
        </span>
        <button
          className="inline-flex items-center gap-1 text-[13px] whitespace-nowrap text-accent-text hover:underline"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? t("srv.hide") : more}
          <Icon name={open ? "down" : "right"} className="glyph size-3 stroke-2" />
        </button>
      </div>
      {open ? <div className="grid min-w-0 gap-2.5">{children}</div> : null}
    </div>
  );
}
