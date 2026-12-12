import type { TeamServer } from "../../../domain/settings/types";
import { nameClash, orgDisplayName, orgTabs } from "../../../domain/settings/servers";
import { orgTabName, pickOrgTab } from "../../../application/settings/servers";
import { useSettingsStore } from "../../../application/settings/store";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { ERROR_MESSAGE } from "./blocks";
import { OrgHints } from "./OrgHints";
import { OrgInvite } from "./OrgInvite";
import { OrgMember } from "./OrgMember";
import { OrgName } from "./OrgName";
import { OrgPeople } from "./OrgPeople";
import { OrgSettings } from "./OrgSettings";
import { OrgSquare } from "./OrgSquare";
import { OrgWorkspaces } from "./OrgWorkspaces";
import { Segmented } from "./Segmented";

/** An organisation on Organisations and servers: its name and who you are there, what still needs doing, then for an
 *  organisation admin People, Workspaces and Settings; a member gets one page of their own (devices, workspaces). The
 *  server's address, fingerprint and the box's commands live under Settings › Server. */
export function OrgDetail({ team }: { team: TeamServer }) {
  const { t } = useT();
  const picked = useSettingsStore(s => s.serversPage.tab);
  const workspace = useSettingsStore(s => s.serversPage.workspace || s.shared.open);
  const inviting = useSettingsStore(s => s.serversPage.inviting);
  const message = useSettingsStore(s => s.shared.messages[`team:${team.fp}`]);
  const tabs = orgTabs(team.admin);
  const tab = tabs.includes(picked) ? picked : "people";
  const name = orgDisplayName(team);
  // a server can call itself anything: one named like another organisation here says so, with that one's host
  const clash = useSettingsStore(s => nameClash(s.settings.teams, team.fp, team.name));
  return (
    <div className="mx-auto grid max-w-200 min-w-0 gap-5 px-8 pt-6 pb-10">
      <header className="flex min-w-0 items-center gap-3.5">
        <OrgSquare name={team.name} big />
        <div className="grid min-w-0 flex-1 gap-0.5">
          <OrgName team={team} />
          <span className="truncate text-xs text-s-muted">
            {t(team.admin ? "srv.youreAdmin" : "srv.youreMember")} · {team.email}
          </span>
        </div>
      </header>
      {clash ? (
        <span className="flex items-start gap-1.5 text-xs text-s-warn">
          <Icon name="alert" className="glyph mt-px size-3.5 flex-none stroke-2" />
          {t("srv.nameClashHere", { name, host: clash.host })}
        </span>
      ) : null}
      {message && !message.ok ? <span className={ERROR_MESSAGE}>{message.text}</span> : null}
      {team.admin ? (
        <>
          <OrgHints team={team} />
          <Segmented
            className="justify-self-start"
            label={name}
            options={tabs.map(id => [id, orgTabName(id)] as const)}
            value={tab}
            onPick={pickOrgTab}
          />
          {tab === "people" ? (
            <OrgPeople team={team} />
          ) : tab === "workspaces" ? (
            <OrgWorkspaces team={team} />
          ) : (
            <OrgSettings team={team} />
          )}
        </>
      ) : picked === "workspaces" && workspace ? (
        // a workspace a member opened from their page or the workspace menu: its page, with the way back
        <OrgWorkspaces team={team} />
      ) : (
        <OrgMember team={team} />
      )}
      {inviting && team.admin ? <OrgInvite team={team} /> : null}
    </div>
  );
}
