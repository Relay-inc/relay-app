import type { TeamServer } from "../../../domain/settings/types";
import { orgDisplayName } from "../../../domain/settings/servers";
import { openOrgWorkspace } from "../../../application/settings/servers";
import { openForm } from "../../../application/settings/shared-vaults";
import { useSettingsStore } from "../../../application/settings/store";
import { syncTeamWorkspace, teamLink } from "../../../application/settings/teams";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { BUTTON_GLYPH, buttonClass } from "./blocks";
import { CopyButton } from "./CopyButton";
import { OrgNewWorkspace } from "./OrgNewWorkspace";
import { OrgSignOut } from "./OrgSignOut";
import { StatusLine } from "./StatusLine";

const H2 = "text-[13px] font-semibold text-s-fg";
const LIST = "grid min-w-0 rounded-xl border border-s-border bg-raised";
const ROW = "flex min-w-0 items-center gap-3 border-t border-s-border px-3.5 py-2.5 first:border-t-0";

/** A member's page of an organisation, without tabs: this Mac and how to add another device, their workspaces (Sync
 *  here…, New workspace…), who can read them, and signing this Mac out. The server tells a member nothing about other
 *  devices or the admins, so the page names neither. */
export function OrgMember({ team }: { team: TeamServer }) {
  const { t } = useT();
  const me = useSettingsStore(s => s.team.me[team.fp]);
  const busy = useSettingsStore(s => !!s.shared.busy[`team:${team.fp}`]);
  const forming = useSettingsStore(s => s.shared.form.mode === "new" && s.shared.form.machine === `team:${team.fp}`);
  const roleKey = (role: string) =>
    role === "admin" ? "set.sharedAdmin" : role === "reader" ? "set.sharedReader" : "set.sharedMember";
  return (
    <div className="grid min-w-0 gap-6">
      <section className="grid min-w-0 gap-2.5">
        <h2 className={H2}>{t("srv.yourDevices")}</h2>
        <div role="list" className={LIST}>
          <div role="listitem" className={ROW}>
            <Icon name="laptop" className="glyph size-4 flex-none stroke-[1.5] text-s-muted" />
            <span className="flex-1 text-[13px] text-s-fg">{t("srv.thisMacSignedIn")}</span>
          </div>
          <div role="listitem" className={ROW}>
            <span className="grid min-w-0 flex-1 gap-0.5">
              <span className="text-[13px] font-medium text-s-fg">{t("srv.deviceLink")}</span>
              <span className="text-xs text-s-muted">{t("srv.memberAddDevice")}</span>
            </span>
            <CopyButton label={t("srv.copySignInLink")} get={() => teamLink(team.fp)} />
          </div>
        </div>
      </section>

      <section className="grid min-w-0 gap-2.5">
        <div className="flex flex-wrap items-center gap-3">
          <h2 className={`${H2} flex-1`}>{t("srv.yourWorkspaces")}</h2>
          <button className={buttonClass()} disabled={forming} onClick={() => openForm("new", `team:${team.fp}`)}>
            <Icon name="plus" className={BUTTON_GLYPH} />
            {t("set.teamNew")}
          </button>
        </div>
        {me?.workspaces.length ? (
          <div role="list" className={LIST}>
            {me.workspaces.map(w => (
              <div key={w.id} role="listitem" className={ROW}>
                <Icon name="folder" className="glyph size-5 flex-none stroke-[1.5] text-s-muted" />
                <button
                  className="min-w-0 flex-1 truncate text-left text-[13px] font-medium text-s-fg hover:underline"
                  onClick={() => openOrgWorkspace(w.id)}
                >
                  {w.name}
                </button>
                <span className="text-xs text-s-muted">{t(roleKey(w.role))}</span>
                {w.here ? (
                  <StatusLine level="ok">{t("srv.synced")}</StatusLine>
                ) : (
                  <button
                    className={buttonClass()}
                    disabled={busy}
                    onClick={() => void syncTeamWorkspace(team.fp, w.id)}
                  >
                    {t("set.teamSyncHere")}
                  </button>
                )}
              </div>
            ))}
          </div>
        ) : (
          <span className="text-xs text-s-muted">{t("srv.anyoneMakes")}</span>
        )}
        {forming ? <OrgNewWorkspace team={team} /> : null}
        <p className="flex items-start gap-2.5 rounded-xl bg-well px-3.5 py-3 text-xs leading-relaxed text-s-muted">
          <Icon name="lock" className="glyph mt-px size-4 flex-none stroke-[1.5]" />
          {t("srv.trustLine", { name: orgDisplayName(team) })}
        </p>
      </section>

      <OrgSignOut team={team} />
    </div>
  );
}
