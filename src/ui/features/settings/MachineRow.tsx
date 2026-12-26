import { useEffect, useState } from "react";
import type { Machine } from "../../../domain/settings/types";
import {
  addressKind,
  machineHosts,
  newerVersion,
  setupCommands,
  serverAgents,
} from "../../../domain/settings/machines";
import { useSettingsStore } from "../../../application/settings/store";
import {
  forgetMachine,
  keepMachine,
  pairPhone,
  updateMachine,
  updateMachineAgent,
} from "../../../application/settings/machines-page";
import { Html } from "../../components/Html";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, HINT_IN_ROW, PILL } from "./blocks";
import { ADDRESS_KIND_KEY, MachineAddresses } from "./MachineAddresses";
import { MachineGithub } from "./MachineGithub";
import { MachineMirror } from "./MachineMirror";
import { MachineRepos } from "./MachineRepos";
import { ServerAgentVersion, ServerLogin } from "./ServerLogin";
import { UpdateButton } from "./UpdateButton";
import { CommandBlock } from "./MachineSetup";
import { Folded, ROW } from "./OrgServer";
import { Section } from "./Section";
import { StatusLine } from "./StatusLine";

// A machine's page in sections (MachineDetail): what it does for you, keeping it up to date, its technical details and
// Forget. What Settings › Machines had in one row; nothing here talks to the machine in a new way.

const TITLE = "text-[13px] font-medium text-s-fg";
const SUB = "text-xs text-s-muted";

function useStatus(machine: Machine) {
  const status = useSettingsStore(s => s.machinesPage.status[machine.id]);
  return !status || status === "checking" ? null : status;
}

/** Online or not, for the page's header: checking, too old on one side, offline, or online and through which address
 *  when it has several. */
export function MachineStatus({ machine }: { machine: Machine }) {
  const { t } = useT();
  const raw = useSettingsStore(s => s.machinesPage.status[machine.id]);
  if (!raw || raw === "checking") return <StatusLine level="off">{t("mc.checking")}</StatusLine>;
  if (raw.outdated)
    return (
      <StatusLine level="warn">{t(raw.outdated === "server" ? "mc.outdatedServer" : "mc.outdatedApp")}</StatusLine>
    );
  if (!raw.ok) return <StatusLine level="warn">{t("mc.offline")}</StatusLine>;
  return (
    <StatusLine level="ok">
      {[
        t("mc.online"),
        raw.via && machineHosts(machine).length > 1
          ? t("mc.via", { kind: t(ADDRESS_KIND_KEY[addressKind(raw.via)]) })
          : "",
      ]
        .filter(Boolean)
        .join(" · ")}
    </StatusLine>
  );
}

/** What it does for you: conversations, the copy of this Mac, the phone and GitHub. A machine for workspaces only
 *  says that instead. */
export function MachineUses({ machine }: { machine: Machine }) {
  const { t } = useT();
  const status = useStatus(machine);
  const phone = useSettingsStore(s => s.machinesPage.phone[machine.id]);
  // a pairing works for 10 minutes from when it was made: while the code shows, a new one replaces it just before that
  useEffect(() => {
    if (!phone) return;
    const timer = setTimeout(() => pairPhone(machine.id), phone.at + 9 * 60_000 - Date.now());
    return () => clearTimeout(timer);
  }, [phone, machine.id]);
  const online = !!status?.ok;
  if (machine.sharedOnly)
    return (
      <Section title={t("srv.machineDoes")} rows>
        <p className={SUB}>{t(machine.auto ? "mc.keeperRow" : "mc.sharedOnlyRow")}</p>
      </Section>
    );
  return (
    <Section title={t("srv.machineDoes")} rows>
      <div className="grid gap-0.5">
        <span className={TITLE}>{t("srv.afterConversations")}</span>
        <span className={SUB}>{t("srv.afterConversationsHelp")}</span>
      </div>
      <MachineMirror machine={machine} />
      <div className="grid gap-2.5">
        <div className="flex flex-wrap items-center gap-3">
          <span className="grid min-w-0 flex-1 gap-0.5">
            <span className={TITLE}>{t("srv.machinePhone")}</span>
            <span className={SUB}>{t(online ? "srv.machinePhoneHelp" : "srv.machinePhoneOffline")}</span>
          </span>
          {online ? (
            <button className={buttonClass()} onClick={() => pairPhone(machine.id, !!phone)}>
              {phone ? t("mc.phoneClose") : t("mc.phoneAdd")}
            </button>
          ) : null}
        </div>
        {phone ? (
          <div className="flex flex-wrap items-start gap-4">
            <img
              className="size-60 rounded-md bg-white p-2"
              src={`data:image/svg+xml;utf8,${encodeURIComponent(phone.qr)}`}
              alt={t("mc.phoneAdd")}
            />
            <div className="grid min-w-0 flex-1 gap-2">
              <span className={HINT_IN_ROW}>{t("mc.phoneHelp", { name: machine.name })}</span>
              <CommandBlock hint={t("mc.phoneLine")} command={phone.line} />
              <CommandBlock hint={t("mc.phoneNtfy")} command={phone.ntfy} />
            </div>
          </div>
        ) : null}
      </div>
      {online ? (
        <div className="grid gap-2.5">
          <ServerLogin target={{ machine: machine.id }} agent="claude" />
          {Object.keys(status?.agents ?? {}).map(agent => (
            <ServerLogin key={agent} target={{ machine: machine.id }} agent={agent} />
          ))}
          <MachineGithub machine={machine} hasRepos={!!status?.repos} />
          {status?.repos ? <MachineRepos machine={machine} /> : null}
        </div>
      ) : null}
    </Section>
  );
}

/** Keep it up to date: the version it runs, Update when this Relay is newer (a signed release), or the commands for
 *  a relay-server from before remote updates. */
export function MachineUpdate({ machine }: { machine: Machine }) {
  const { t, tn } = useT();
  const status = useStatus(machine);
  const message = useSettingsStore(s => s.machinesPage.messages[machine.id]);
  const setup = useSettingsStore(s => s.machinesPage.setup);
  const setupFolder = useSettingsStore(s => s.machinesPage.setupFolder);
  const setupPlatform = useSettingsStore(s => s.machinesPage.setupPlatform);
  const updating = useSettingsStore(s => s.machinesPage.updating === machine.id);
  const busyThere = useSettingsStore(s => s.machinesPage.updateBusy[machine.id]);
  const updatingAgent = useSettingsStore(s => s.machinesPage.updatingAgent);
  // a release of Relay brings a machine to its own version, never back to an older one
  const behind = !!status && !!setup && !setup.dev && !!status.version && newerVersion(setup.version, status.version);
  const canUpdate = behind && (!!status?.update || !!status?.appUpdate);
  // the agents there update with their own command, where the server takes updates from Relay
  const canUpdateAgents = !!status?.ok && !!status.update;
  const byHand = !!status && (status.outdated === "server" || (behind && !canUpdate));
  // the Relay app as the machine has no container the commands could update
  const isApp = !!status?.os && status.os !== "linux";
  return (
    <Section title={t("srv.machineUpdate")} rows>
      <div className="grid gap-2.5">
        <div className="flex flex-wrap items-center gap-3">
          <span className="grid min-w-0 flex-1 gap-0.5">
            <span className={TITLE}>
              {!status?.version
                ? t("srv.machineVersionUnknown")
                : behind
                  ? t("srv.machineVersionNewer", { version: status.version })
                  : t("srv.machineVersionUpToDate", { version: status.version })}
            </span>
            <span className={SUB}>
              {canUpdate || updating
                ? t(status?.appUpdate ? "mc.updateMacHelp" : "srv.machineUpdateHelp")
                : byHand && isApp
                  ? t("mc.updateThere")
                  : (status?.os ?? "")}
            </span>
          </span>
          {setup && !busyThere ? (
            <UpdateButton
              className={buttonClass("primary")}
              label={t("mc.update", { version: setup.version })}
              busyLabel={t("mc.updating")}
              busy={updating}
              ok={message?.ok}
              show={canUpdate}
              onClick={() => updateMachine(machine.id)}
            />
          ) : null}
        </div>
        {busyThere ? (
          <div className="flex flex-wrap items-center gap-2" role="alert">
            <span className="min-w-0 flex-1 text-xs text-s-fg">{tn("mc.updateBusy", busyThere)}</span>
            <button className={buttonClass()} onClick={() => keepMachine(machine.id)}>
              {t("move.tasksWait")}
            </button>
            <button className={buttonClass("danger")} onClick={() => updateMachine(machine.id, true)}>
              {t("mc.updateAnyway")}
            </button>
          </div>
        ) : null}
        {byHand && !isApp && setup ? (
          <CommandBlock
            hint={t("mc.updateHelp")}
            command={setupCommands(setup.image, setup.version, setupFolder, setupPlatform).update}
          />
        ) : null}
        {message ? <span className={message.ok ? HINT_IN_ROW : ERROR_MESSAGE}>{message.text}</span> : null}
      </div>
      {serverAgents(status).map(([id, agent]) => (
        <ServerAgentVersion
          key={id}
          id={id}
          agent={agent}
          canUpdate={canUpdateAgents}
          updating={updatingAgent === `${machine.id}:${id}`}
          updated={message?.ok}
          onUpdate={() => updateMachineAgent(machine.id, id)}
        />
      ))}
    </Section>
  );
}

/** Technical details, folded: the addresses it is tried on (add or remove one), its port and its fingerprint. */
export function MachineTechnical({ machine }: { machine: Machine }) {
  const { t } = useT();
  const status = useStatus(machine);
  return (
    <div className="grid min-w-0 rounded-xl border border-s-border bg-raised">
      <Folded title={t("srv.technical")} help={t("srv.machineTechnicalHelp")} more={t("srv.show")}>
        <MachineAddresses machine={machine} via={status?.via} />
        <div className="flex flex-wrap items-center gap-2 text-xs text-s-muted">
          <span>{t("srv.machinePort", { port: machine.port })}</span>
          <span className={`${PILL} font-mono break-all`} title={t("mc.fingerprint")}>
            {machine.fp ?? ""}
          </span>
        </div>
      </Folded>
    </div>
  );
}

/** Forget this machine, with how to revoke it on the machine. Not on one this Mac keeps as a vault's admin (`auto`):
 *  it comes and goes with that role. */
export function MachineForget({ machine }: { machine: Machine }) {
  const { t, th } = useT();
  const [confirming, setConfirming] = useState(false);
  if (machine.auto) return null;
  return (
    <div className={`${ROW} rounded-xl border border-s-border bg-raised`}>
      <div className="flex flex-wrap items-center gap-3">
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className={TITLE}>{t("srv.machineForget")}</span>
          <span className={SUB}>{t("srv.machineForgetHelp")}</span>
        </span>
        {confirming ? (
          <>
            <span className="text-xs text-s-muted">{t("mc.forgetSure")}</span>
            <button
              className={buttonClass("dangerSolid")}
              onClick={() => {
                setConfirming(false);
                forgetMachine(machine.id);
              }}
            >
              {t("mc.forget")}
            </button>
            <button className={buttonClass("ghost")} onClick={() => setConfirming(false)}>
              {t("mc.cancel")}
            </button>
          </>
        ) : (
          <button className={buttonClass("danger")} onClick={() => setConfirming(true)}>
            {t("mc.forget")}
          </button>
        )}
      </div>
      {confirming ? <Html as="p" className={HINT_IN_ROW} html={th("mc.forgetHelp", { name: machine.name })} /> : null}
    </div>
  );
}
