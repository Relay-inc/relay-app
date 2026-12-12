import { useSettingsStore } from "../../../application/settings/store";
import { makeHostLine, setHost } from "../../../application/settings/machines-page";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, HINT_IN_ROW } from "./blocks";
import { Field } from "./Field";
import { CLAUDE_INSTALL, CommandBlock } from "./MachineSetup";
import { Section } from "./Section";
import { StatusLine } from "./StatusLine";
import { Switch } from "./Switch";

/** This Mac as a machine: Relay's own relay-server under a LaunchAgent, so another Mac can run conversations here.
 *  One switch; what it needs (stopped, on disk, Claude Code missing or logged out) shows only when it is a problem, and
 *  the pairing line and the paired devices only while it is on. */
export function MachineHost() {
  const { t } = useT();
  const host = useSettingsStore(s => s.machinesPage.host);
  const line = useSettingsStore(s => s.machinesPage.hostLine);
  const error = useSettingsStore(s => s.machinesPage.hostError);
  const claude = useSettingsStore(s => s.agentsPage.detected?.providers.find(p => p.id === "claude")?.detect);
  if (!host) return null;
  return (
    <Section title={t("mc.hostTitle")}>
      <Field label={t("mc.hostSwitch")} hint={host.supported ? t("mc.hostHelp") : t("mc.hostUnsupported")} id="mchost">
        {host.supported || host.on ? <Switch id="mchost" on={host.on} onToggle={setHost} /> : null}
      </Field>
      {host.on && (!host.running || !host.ram) ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          {host.running ? null : <StatusLine level="warn">{t("mc.hostStopped")}</StatusLine>}
          {host.ram ? null : <StatusLine level="warn">{t("mc.hostDisk")}</StatusLine>}
        </div>
      ) : null}
      {!host.on ? null : claude && !claude.installed ? (
        <CommandBlock hint={t("mc.hostClaudeMissing")} command={CLAUDE_INSTALL} />
      ) : claude && claude.loggedIn === false ? (
        <span className={HINT_IN_ROW}>{t("mc.hostClaudeLogin")}</span>
      ) : null}
      {host.running ? (
        <>
          <div>
            <button className={buttonClass()} onClick={makeHostLine}>
              {t("mc.hostPair")}
            </button>
          </div>
          {line ? <CommandBlock hint={t("mc.hostPairHelp")} command={line} /> : null}
        </>
      ) : null}
      {error ? <span className={ERROR_MESSAGE}>{error}</span> : null}
      {host.on ? (
        <span className={HINT_IN_ROW}>
          {host.clients.length ? `${t("mc.hostClients")} ${host.clients.join(", ")}` : t("mc.hostNoClients")}
        </span>
      ) : null}
    </Section>
  );
}
