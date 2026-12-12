import type { TeamServer } from "../../../domain/settings/types";
import { useSettingsStore } from "../../../application/settings/store";
import { useT } from "../../hooks/useT";
import { OrgServer } from "./OrgServer";
import { OrgSignIn } from "./OrgSignIn";
import { OrgSignOut } from "./OrgSignOut";
import { OrgSlack } from "./OrgSlack";

const H2 = "text-[13px] font-semibold text-s-fg";

/** Settings, an organisation admin's third tab: how people add a new device (sign-in), Slack, the server, and signing
 *  this Mac out. What only whoever runs the box needs stays folded inside the server card. */
export function OrgSettings({ team }: { team: TeamServer }) {
  const { t } = useT();
  const asked = useSettingsStore(s => !!s.team.overview[team.fp]);
  return (
    <div className="grid min-w-0 gap-6">
      <section className="grid min-w-0 gap-2.5">
        <h2 className={H2}>{t("srv.newDevicesTitle")}</h2>
        <OrgSignIn key={asked ? "read" : "asking"} team={team} />
      </section>
      <section className="grid min-w-0 gap-2.5">
        <h2 className={H2}>{t("srv.tabSlack")}</h2>
        <OrgSlack team={team} />
      </section>
      <section className="grid min-w-0 gap-2.5">
        <h2 className={H2}>{t("srv.server")}</h2>
        <OrgServer team={team} />
      </section>
      <OrgSignOut team={team} />
    </div>
  );
}
