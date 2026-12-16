import { useEffect } from "react";
import type { Machine, SharedVault } from "../../../domain/settings/types";
import { vaultsByMachine } from "../../../domain/settings/machines";
import { watchMachines } from "../../../application/settings/servers";
import { checkMachine } from "../../../application/settings/machines-page";
import { useSettingsStore } from "../../../application/settings/store";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { buttonClass } from "./blocks";
import { MachineForget, MachineStatus, MachineTechnical, MachineUpdate, MachineUses } from "./MachineRow";
import { OrgConvert } from "./OrgConvert";
import { MachineVaults } from "./SharedVaults";

const NO_MACHINES: Machine[] = [];
const NO_VAULTS: SharedVault[] = [];

/** A machine of your own on Organisations and servers: whether it is online, what it does for you (conversations, the
 *  copy of this Mac, the phone, GitHub), keeping it up to date, the shared workspaces it keeps, then technical details
 *  folded away, Make it an organisation (a workspaces-only server) and Forget at the bottom. */
export function MachineDetail({ machine }: { machine: Machine }) {
  const { t } = useT();
  const machines = useSettingsStore(s => s.settings.machines ?? NO_MACHINES);
  const vaults = useSettingsStore(s => s.settings.sharedVaults ?? NO_VAULTS);
  useEffect(watchMachines, []);
  const on = vaultsByMachine(
    machines,
    vaults.filter(v => !v.team),
  ).on[machine.id];
  return (
    <div className="mx-auto grid max-w-200 min-w-0 grid-cols-1 gap-7 px-8 pt-6 pb-10 [&>*]:min-w-0">
      <header className="flex items-start gap-3.5">
        <span className="grid size-11 flex-none place-items-center rounded-xl bg-s-mutedbg text-s-muted">
          <Icon name="server" className="glyph size-5.5 stroke-[1.5]" />
        </span>
        <div className="grid min-w-0 flex-1 gap-1">
          <h1 className="truncate text-xl font-semibold text-s-fg">{machine.name}</h1>
          <p className="text-xs text-s-muted">
            {t(machine.sharedOnly ? "srv.machineSharedOnly" : machine.linked ? "srv.machineLinked" : "srv.machineOwn")}
          </p>
        </div>
        <div className="flex flex-none items-center gap-2">
          <MachineStatus machine={machine} />
          <button className={buttonClass("ghost")} onClick={() => checkMachine(machine.id)}>
            {t("mc.refresh")}
          </button>
        </div>
      </header>
      <MachineUses machine={machine} />
      {machine.linked ? null : <MachineUpdate machine={machine} />}
      {machine.linked ? null : <MachineVaults machine={machine} vaults={on} />}
      <MachineTechnical machine={machine} />
      {/* a workspaces-only server this Mac is a workspace admin of: it can become an organisation in place */}
      {machine.sharedOnly && on?.some(v => v.role === "admin") ? <OrgConvert machine={machine} /> : null}
      <MachineForget machine={machine} />
    </div>
  );
}
