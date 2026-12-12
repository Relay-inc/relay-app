import { useState } from "react";
import type { TeamServer } from "../../../domain/settings/types";
import { orgHints, type SetupItem } from "../../../domain/settings/servers";
import { openOrgWorkspace, pickOrgTab } from "../../../application/settings/servers";
import { useSettingsStore } from "../../../application/settings/store";
import { renewTeamInvite } from "../../../application/settings/teams";
import { sentAt } from "../../../shared/format";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";

const GO = "text-[13px] font-semibold whitespace-nowrap text-accent-text hover:underline disabled:opacity-50";

/** What still needs doing in an organisation, for its admins, at the top of its page, and nothing once it is all done:
 *  sign-in besides invite links, a second organisation admin, workspaces with one admin, an invite about to run out.
 *  Each with the one step that does it. */
export function OrgHints({ team }: { team: TeamServer }) {
  const { t, locale } = useT();
  const o = useSettingsStore(s => s.team.overview[team.fp]);
  const busy = useSettingsStore(s => !!s.shared.busy[`team:${team.fp}`]);
  // when the page opened: an invite that starts running out while it stays open shows the next time
  const [now] = useState(() => Math.floor(Date.now() / 1000));
  if (!o) return null;
  const items = orgHints(o, now);
  if (!items.length) return null;
  const line = (item: SetupItem): [string, string, () => void] => {
    switch (item.kind) {
      case "signin":
        return [t("srv.hintSignIn"), t("srv.hintSignInGo"), () => pickOrgTab("settings")];
      case "admins":
        return [t("srv.hintAdmins"), t("srv.hintAdminsGo"), () => pickOrgTab("people")];
      case "alone":
        return [
          t("srv.hintAlone", { names: item.workspaces.map(w => w.name).join(", ") }),
          t("srv.addAdmin"),
          () => (item.workspaces.length === 1 ? openOrgWorkspace(item.workspaces[0].id) : pickOrgTab("workspaces")),
        ];
      case "invite":
        return [
          t("srv.hintInvite", { email: item.email, time: sentAt(item.expires * 1000, locale) }),
          t("srv.newLink"),
          () => void renewTeamInvite(team.fp, item),
        ];
    }
  };
  return (
    <section aria-label={t("srv.hintsLabel")} className="grid min-w-0 rounded-xl bg-accent-soft">
      {items.map(item => {
        const [text, go, act] = line(item);
        return (
          <div
            key={item.kind === "invite" ? item.id : item.kind}
            className="flex min-w-0 items-center gap-3 border-t border-accent-soft px-3.5 py-3 first:border-t-0"
          >
            <Icon name="info" className="glyph size-4 flex-none stroke-2 text-accent-text" />
            <span className="min-w-0 flex-1 text-[13px] leading-snug text-s-fg">{text}</span>
            <button className={GO} disabled={busy && item.kind === "invite"} onClick={act}>
              {go}
            </button>
          </div>
        );
      })}
    </section>
  );
}
