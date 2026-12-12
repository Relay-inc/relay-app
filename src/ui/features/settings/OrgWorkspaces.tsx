import type { SharedRole, SharedVault, TeamServer } from "../../../domain/settings/types";
import { adminsOf, orgDisplayName } from "../../../domain/settings/servers";
import { openOrgWorkspace } from "../../../application/settings/servers";
import { openForm } from "../../../application/settings/shared-vaults";
import { useSettingsStore } from "../../../application/settings/store";
import { syncTeamWorkspace } from "../../../application/settings/teams";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { BUTTON_GLYPH, buttonClass } from "./blocks";
import { OrgNewWorkspace } from "./OrgNewWorkspace";
import { OrgWorkspace } from "./OrgWorkspace";
import { WorkspacePage } from "./SharedVaults";
import { StatusLine } from "./StatusLine";

const NO_VAULTS: SharedVault[] = [];

type Row = {
  id: string;
  name: string;
  nohistory: boolean;
  members: Record<string, SharedRole> | null; // null: a member does not see the others
  role: SharedRole | "";
  here: boolean;
};

/** Workspaces: every workspace of the organisation (an organisation admin) or yours (a member), one row each with who
 *  is in it, its only admin or that you manage it without being in it, your role and whether it syncs here; New
 *  workspace… opens in the page; who can read them under the list. A workspace synced here opens its page (the one
 *  Settings › Workspaces had), another its members. */
export function OrgWorkspaces({ team }: { team: TeamServer }) {
  const { t, tn } = useT();
  const o = useSettingsStore(s => s.team.overview[team.fp]);
  const me = useSettingsStore(s => s.team.me[team.fp]);
  const vaults = useSettingsStore(s => s.settings.sharedVaults ?? NO_VAULTS);
  const open = useSettingsStore(s => s.shared.open);
  const other = useSettingsStore(s => s.serversPage.workspace);
  const busy = useSettingsStore(s => !!s.shared.busy[`team:${team.fp}`]);
  const forming = useSettingsStore(s => s.shared.form.mode === "new" && s.shared.form.machine === `team:${team.fp}`);
  const synced = vaults.find(v => v.id === open && v.team && v.fp === team.fp);
  if (synced) return <WorkspacePage key={synced.id} vault={synced} />;
  if (other) return <OrgWorkspace key={other} team={team} id={other} />;
  const here = (id: string) => vaults.some(v => v.id === id);
  const mine = (id: string) => me?.workspaces.find(w => w.id === id)?.role ?? "";
  const rows: Row[] = o
    ? o.workspaces.map(w => ({ ...w, role: mine(w.id) || w.members[team.email] || "", here: here(w.id) }))
    : (me?.workspaces ?? []).map(w => ({ ...w, members: null, here: here(w.id) }));
  const roleKey = (role: string) =>
    role === "admin" ? "set.sharedAdmin" : role === "reader" ? "set.sharedReader" : "set.sharedMember";
  const short = (email: string) => (email === team.email ? t("srv.youCap") : email.split("@")[0]);
  // who is in it and the one thing to know: its only admin, or that you manage it without being in it
  const line = (r: Row) => {
    if (!r.members) return t(r.nohistory ? "srv.noHistoryLine" : "srv.historyLine");
    const names = Object.keys(r.members).map(short);
    const shown =
      names.length > 4
        ? t("srv.andMore", { names: names.slice(0, 3).join(", "), n: names.length - 3 })
        : names.join(", ");
    const admins = adminsOf(r.members);
    const note = !r.role
      ? t("srv.notInIt")
      : admins.length === 1
        ? t("srv.onlyAdminIs", { who: short(admins[0]) })
        : "";
    return [shown || t("srv.nobodyYet"), note].filter(Boolean).join(" · ");
  };
  return (
    <div className="grid min-w-0 gap-4">
      <div className="flex flex-wrap items-center gap-3">
        <span className="grid flex-1 gap-0.5">
          <h2 className="text-[13px] font-semibold text-s-fg">{tn("srv.workspacesN", rows.length)}</h2>
          <span className="text-xs text-s-muted">{t("srv.workspacesAbout")}</span>
        </span>
        <button className={buttonClass()} disabled={forming} onClick={() => openForm("new", `team:${team.fp}`)}>
          <Icon name="plus" className={BUTTON_GLYPH} />
          {t("set.teamNew")}
        </button>
      </div>
      {rows.length ? (
        <div role="list" className="grid min-w-0 rounded-xl border border-s-border bg-raised">
          {rows.map(r => (
            <div
              key={r.id}
              role="listitem"
              className="flex min-w-0 items-center gap-3 border-t border-s-border px-3.5 py-2.5 first:border-t-0"
            >
              <Icon name="folder" className="glyph size-5 flex-none stroke-[1.5] text-s-muted" />
              <button className="grid min-w-0 flex-1 gap-0.5 text-left" onClick={() => openOrgWorkspace(r.id)}>
                <span className="truncate text-[13px] font-medium text-s-fg">{r.name}</span>
                <span className="truncate text-xs text-s-muted">{line(r)}</span>
              </button>
              <span className="text-xs text-s-muted">
                {r.role ? t("srv.youRole", { role: t(roleKey(r.role)) }) : t("srv.notMember")}
              </span>
              {r.here ? (
                <StatusLine level="ok">{t("srv.synced")}</StatusLine>
              ) : r.role ? (
                <button className={buttonClass()} disabled={busy} onClick={() => void syncTeamWorkspace(team.fp, r.id)}>
                  {t("set.teamSyncHere")}
                </button>
              ) : null}
              <button
                className={buttonClass()}
                aria-label={t("srv.openWorkspace", { name: r.name })}
                onClick={() => openOrgWorkspace(r.id)}
              >
                {t("srv.tabPeople")}
              </button>
            </div>
          ))}
        </div>
      ) : (
        <span className="text-xs text-s-muted">{t("set.orgNoWorkspaces")}</span>
      )}
      <p className="flex items-start gap-2.5 rounded-xl bg-well px-3.5 py-3 text-xs leading-relaxed text-s-muted">
        <Icon name="lock" className="glyph mt-px size-4 flex-none stroke-[1.5]" />
        {t("srv.trustLine", { name: orgDisplayName(team) })}
      </p>
      {forming ? <OrgNewWorkspace team={team} /> : null}
    </div>
  );
}
