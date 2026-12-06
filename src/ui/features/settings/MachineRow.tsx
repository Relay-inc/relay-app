import { useEffect, useState } from "react";
import type { Machine } from "../../../domain/settings/types";
import { addressKind, machineHosts, newerVersion, setupCommands } from "../../../domain/settings/machines";
import { useSettingsStore } from "../../../application/settings/store";
import { forgetMachine, pairPhone, updateMachine } from "../../../application/settings/machines-page";
import { Html } from "../../components/Html";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, HINT_IN_ROW, PILL, ROW_ACTIONS, ROW_DETAILS, ROW_HEAD } from "./blocks";
import { ADDRESS_KIND_KEY, MachineAddresses } from "./MachineAddresses";
import { MachineGithub } from "./MachineGithub";
import { MachineMirror } from "./MachineMirror";
import { MachineRepos } from "./MachineRepos";
import { CommandBlock } from "./MachineSetup";
import { StatusLine } from "./StatusLine";

/** A paired machine on Settings › Machines: its name, address, whether it is online and its fingerprint, Forget (with
 *  how to revoke it on the machine), its mirror, GitHub and repos. The workspaces it keeps are on Settings › Workspaces.
 *  One for shared vaults only says so instead of a mirror: no mirror, phone or GitHub there. One this Mac keeps as a vault's admin (`auto`) has no Forget: it comes and goes with that role. */
export function MachineRow({ machine }: { machine: Machine }) {
  const { t, th } = useT();
  const status = useSettingsStore(s => s.machinesPage.status[machine.id]);
  const message = useSettingsStore(s => s.machinesPage.messages[machine.id]);
  const setup = useSettingsStore(s => s.machinesPage.setup);
  const setupFolder = useSettingsStore(s => s.machinesPage.setupFolder);
  const setupPlatform = useSettingsStore(s => s.machinesPage.setupPlatform);
  const updating = useSettingsStore(s => s.machinesPage.updating === machine.id);
  const phone = useSettingsStore(s => s.machinesPage.phone[machine.id]);
  const [confirming, setConfirming] = useState(false);
  // a pairing works for 10 minutes: while the code shows, a new one replaces it just before that
  useEffect(() => {
    if (!phone) return;
    const timer = setTimeout(() => pairPhone(machine.id), 9 * 60_000);
    return () => clearTimeout(timer);
  }, [phone, machine.id]);
  // a release of Relay brings a machine to its own version, never back to an older one: with the button when the
  // server takes updates, else with the commands (a relay-server from before remote updates)
  const behind =
    !!status &&
    status !== "checking" &&
    !!setup &&
    !setup.dev &&
    !!status.version &&
    newerVersion(setup.version, status.version);
  const canUpdate = behind && !!status.update;

  const statusLine =
    !status || status === "checking" ? (
      <StatusLine level="off">{t("mc.checking")}</StatusLine>
    ) : status.outdated ? (
      <StatusLine level="warn">{t(status.outdated === "server" ? "mc.outdatedServer" : "mc.outdatedApp")}</StatusLine>
    ) : !status.ok ? (
      <StatusLine level="warn">{t("mc.offline")}</StatusLine>
    ) : (
      <StatusLine level="ok">
        {[
          t("mc.online"),
          status.version,
          status.os,
          // which address answers, when there is a choice
          status.via && machineHosts(machine).length > 1
            ? t("mc.via", { kind: t(ADDRESS_KIND_KEY[addressKind(status.via)]) })
            : "",
        ]
          .filter(Boolean)
          .join(" · ")}
      </StatusLine>
    );
  return (
    <div className="grid min-w-0 grid-cols-1 gap-2.5 border-b border-s-border px-3.5 py-3 last:border-b-0">
      <div className={ROW_HEAD}>
        <div className={ROW_DETAILS}>
          <span className="text-[13px] font-semibold text-s-fg">{machine.name}</span>
          <span className="font-mono text-xs text-s-muted">:{machine.port}</span>
          {statusLine}
          <span className={`${PILL} font-mono`} title={t("mc.fingerprint")}>
            {(machine.fp ?? "").slice(0, 16)}
          </span>
        </div>
        <div className={ROW_ACTIONS}>
          {canUpdate || updating ? (
            <button className={buttonClass("primary")} disabled={updating} onClick={() => updateMachine(machine.id)}>
              {updating ? t("mc.updating") : t("mc.update", { version: setup!.version })}
            </button>
          ) : null}
          {status && status !== "checking" && status.ok && !machine.sharedOnly ? (
            <button className={buttonClass("ghost")} onClick={() => pairPhone(machine.id, !!phone)}>
              {phone ? t("mc.phoneClose") : t("mc.phoneAdd")}
            </button>
          ) : null}
          {machine.auto ? null : confirming ? (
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
      </div>
      <MachineAddresses machine={machine} via={status && status !== "checking" ? status.via : undefined} />
      {confirming ? <Html as="p" className={HINT_IN_ROW} html={th("mc.forgetHelp", { name: machine.name })} /> : null}
      {status && status !== "checking" && (status.outdated === "server" || (behind && !status.update)) && setup ? (
        <CommandBlock
          hint={t("mc.updateHelp")}
          command={setupCommands(setup.image, setup.version, setupFolder, setupPlatform).update}
        />
      ) : null}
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
      {message ? <span className={message.ok ? HINT_IN_ROW : ERROR_MESSAGE}>{message.text}</span> : null}
      {machine.sharedOnly ? (
        <p className={HINT_IN_ROW}>{t(machine.auto ? "mc.keeperRow" : "mc.sharedOnlyRow")}</p>
      ) : (
        <MachineMirror machine={machine} />
      )}
      {status && status !== "checking" && status.ok && !machine.sharedOnly ? (
        <>
          <MachineGithub machine={machine} hasRepos={!!status.repos} />
          {status.repos ? <MachineRepos machine={machine} /> : null}
        </>
      ) : null}
    </div>
  );
}
