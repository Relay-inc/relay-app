import type { ReactNode } from "react";
import type { Machine, TeamServer } from "../../../domain/settings/types";
import { orgDisplayName } from "../../../domain/settings/servers";
import { openAdd, pickServer } from "../../../application/settings/servers";
import { useSettingsStore } from "../../../application/settings/store";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { OrgSquare } from "./OrgSquare";

const NO_MACHINES: Machine[] = [];
const NO_TEAMS: TeamServer[] = [];
const GROUP = "px-2.5 pt-4 pb-1.5 text-[11px] font-semibold tracking-wider text-s-faint uppercase";

/** The page's list: This Mac, Your machines, Organisations (with one being set up on this Mac), and Add or join last.
 *  Each entry has one plain line under its name, and a machine a dot for online or offline. */
export function ServersList({ item }: { item: string }) {
  const { t } = useT();
  const machines = useSettingsStore(s => s.settings.machines ?? NO_MACHINES);
  const teams = useSettingsStore(s => s.settings.teams ?? NO_TEAMS);
  const status = useSettingsStore(s => s.machinesPage.status);
  const host = useSettingsStore(s => s.machinesPage.host);
  const draft = useSettingsStore(s => s.serversPage.draft);
  return (
    <nav aria-label={t("nav.servers")} className="flex w-65 flex-none flex-col border-r border-s-seam px-2 select-none">
      <h2 className="px-2.5 pt-5 pb-2 text-[15px] font-semibold text-s-fg">{t("nav.servers")}</h2>
      <div className="min-h-0 flex-1 overflow-y-auto pb-3">
        <Row
          icon="laptop"
          name={t("srv.thisMac")}
          sub={t(host?.on ? "srv.listMacShared" : "srv.listMac")}
          picked={item === "mac"}
          onClick={() => pickServer("mac")}
        />
        <div className={GROUP}>{t("srv.yourMachines")}</div>
        {machines.length ? (
          machines.map(machine => {
            const s = status[machine.id];
            const state = s === "checking" || !s ? "checking" : s.ok ? "online" : "offline";
            return (
              <Row
                key={machine.id}
                icon="server"
                name={machine.name}
                sub={t(
                  machine.sharedOnly
                    ? "srv.listMachineShared"
                    : machine.linked
                      ? "srv.listMachineLinked"
                      : "srv.listMachine",
                )}
                dot={state}
                picked={item === `machine:${machine.id}`}
                onClick={() => pickServer(`machine:${machine.id}`)}
              />
            );
          })
        ) : (
          <p className="px-2.5 py-1 text-xs text-s-faint">{t("srv.noMachines")}</p>
        )}
        <div className={GROUP}>{t("srv.organisations")}</div>
        {draft ? (
          <Row
            icon="building"
            name={draft.host || t("srv.kindOrgServer")}
            sub={t("srv.settingUpPlain")}
            dot="setup"
            picked={item === "setup"}
            onClick={() => pickServer("setup")}
          />
        ) : null}
        {teams.length || draft ? (
          teams.map(team => (
            <Row
              key={team.fp}
              icon="building"
              square={<OrgSquare name={team.name} />}
              name={orgDisplayName(team)}
              sub={t(team.admin ? "set.orgAdmin" : "srv.member")}
              picked={item === `org:${team.fp}`}
              onClick={() => pickServer(`org:${team.fp}`)}
            />
          ))
        ) : (
          <p className="px-2.5 py-1 text-xs text-s-faint">{t("srv.noOrgs")}</p>
        )}
      </div>
      <div className="border-t border-s-seam py-2">
        <button
          className={`flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[13px] text-accent-text hover:bg-s-hover ${item === "add" ? "bg-s-sel" : ""}`}
          aria-current={item === "add" ? "page" : undefined}
          onClick={() => openAdd()}
        >
          <Icon name="plus" className="glyph size-4 flex-none stroke-2" />
          {t("srv.add")}
        </button>
      </div>
    </nav>
  );
}

type Dot = "online" | "offline" | "checking" | "setup";
const DOT: Record<Dot, string> = {
  online: "bg-s-ok",
  offline: "bg-s-muted",
  checking: "bg-s-muted/40",
  setup: "bg-s-warn",
};
const DOT_KEY = {
  online: "srv.online",
  offline: "srv.offline",
  checking: "srv.checking",
  setup: "srv.settingUpPlain",
} as const;

function DotMark({ dot }: { dot: Dot }) {
  const { t } = useT();
  return (
    <span className="mt-1.5 flex-none" title={t(DOT_KEY[dot])}>
      <span aria-hidden="true" className={`block size-1.5 rounded-full ${DOT[dot]}`} />
      <span className="sr-only">{t(DOT_KEY[dot])}</span>
    </span>
  );
}

function Row({
  icon,
  square,
  name,
  sub,
  dot,
  picked = false,
  onClick,
}: {
  icon: string;
  square?: ReactNode;
  name: string;
  sub: ReactNode;
  /** online, offline or still checking (a machine), or being set up: a dot on the right, its word for screen readers */
  dot?: Dot;
  picked?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      className={`flex w-full items-start gap-2.5 rounded-lg px-2.5 py-1.5 text-left hover:bg-s-hover ${picked ? "bg-s-mutedbg" : ""}`}
      aria-current={picked ? "page" : undefined}
      onClick={onClick}
    >
      {square ?? <Icon name={icon} className="glyph mt-px size-4 flex-none stroke-[1.5] text-s-muted" />}
      <span className="grid min-w-0 flex-1">
        <span className="truncate text-[13px] text-s-fg">{name}</span>
        {sub ? <span className="truncate text-xs text-s-muted">{sub}</span> : null}
      </span>
      {dot ? <DotMark dot={dot} /> : null}
    </button>
  );
}
