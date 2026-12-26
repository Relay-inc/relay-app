import { useState } from "react";
import type { TeamServer } from "../../../domain/settings/types";
import { workspacesOf } from "../../../domain/settings/servers";
import { showInvite } from "../../../application/settings/servers";
import { useSettingsStore } from "../../../application/settings/store";
import {
  newDeviceLink,
  renewTeamInvite,
  setTeamAccount,
  withdrawTeamInvite,
} from "../../../application/settings/teams";
import { sentAt } from "../../../shared/format";
import { Avatar } from "../../components/Avatar";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { BUTTON_GLYPH, buttonClass, FIELD } from "./blocks";
import { CopyButton } from "./CopyButton";
import { OrgDeviceSheet, type DeviceLink } from "./OrgDeviceSheet";
import { SettingsMenu } from "./SettingsMenu";

const H2 = "text-[13px] font-semibold text-s-fg";
const LIST = "grid min-w-0 rounded-xl border border-s-border bg-raised";
const ROW = "flex min-w-0 items-center gap-3 border-t border-s-border px-3.5 py-2.5 first:border-t-0";
/** Past this many accounts People gets a filter. */
const FILTER_FROM = 9;

/** People: one row per account with its role and devices, Add a device (a link that logs one more device in to that
 *  account, yours too), and the rarer actions in its "…" menu (organisation admin or not, turn off). A turned-off account
 *  offers Turn on instead. Below them the invites waiting to join, with Copy link (the server never gives an open
 *  invite's link again, so a link not made on this Mac is New link) and Withdraw. Only organisation admins have this
 *  tab; Add a device checks that once more. */
export function OrgPeople({ team }: { team: TeamServer }) {
  const { t, tn, locale } = useT();
  const o = useSettingsStore(s => s.team.overview[team.fp]);
  const busy = useSettingsStore(s => !!s.shared.busy[`team:${team.fp}`]);
  const links = useSettingsStore(s => s.team.links);
  const [filter, setFilter] = useState("");
  const [turningOff, setTurningOff] = useState(""); // the account whose Turn off asks first
  const [sheet, setSheet] = useState<DeviceLink | null>(null);
  if (!o) return <span className="text-xs text-s-muted">{t("set.sharedAsking")}</span>;
  const shown = o.accounts.filter(a => a.email.includes(filter.trim().toLowerCase()));
  const addDevice = async (email: string) => {
    const made = await newDeviceLink(team.fp, email);
    if (made) setSheet({ email, ...made });
  };
  const detail = (a: (typeof o.accounts)[number]) => {
    if (a.off) return t("srv.rowOff");
    const spaces = workspacesOf(o, a.email).map(w => w.name);
    return [tn("set.orgDevices", a.devices), spaces.length ? spaces.join(", ") : t("srv.rowNoWorkspaces")].join(" · ");
  };
  return (
    <div className="grid min-w-0 gap-6">
      <section className="grid min-w-0 gap-2.5">
        <div className="flex flex-wrap items-center gap-3">
          <h2 className={`${H2} flex-1`}>{tn("srv.peopleN", o.accounts.length)}</h2>
          {o.accounts.length >= FILTER_FROM ? (
            <input
              className={`${FIELD} w-52`}
              type="search"
              aria-label={t("srv.filterPeople")}
              placeholder={t("srv.filterPeople")}
              value={filter}
              onChange={e => setFilter(e.target.value)}
            />
          ) : null}
          <button className={buttonClass("primary")} onClick={() => showInvite(true)}>
            <Icon name="plus" className={BUTTON_GLYPH} />
            {t("srv.invitePeople")}
          </button>
        </div>
        <div role="list" className={LIST}>
          {shown.map(a => {
            const you = a.email === team.email;
            const menu = you
              ? []
              : [
                  ...(a.off ? [] : [{ id: "admin", name: t(a.admin ? "set.orgUnmakeAdmin" : "set.orgMakeAdmin") }]),
                  ...(a.off ? [] : [{ id: "off", name: t("set.orgTurnOff"), tip: tn("srv.turnOffTip", a.devices) }]),
                ];
            return (
              <div key={a.email} role="listitem" className={ROW}>
                <Avatar name={a.email.split("@")[0]} size="size-8 text-xs" self={you || undefined} />
                <span className="grid min-w-0 flex-1 gap-0.5">
                  <span className={`truncate text-[13px] font-medium ${a.off ? "text-s-muted" : "text-s-fg"}`}>
                    {a.email}
                    {you ? <span className="font-normal text-s-muted"> {t("srv.youParen")}</span> : null}
                  </span>
                  <span className="truncate text-xs text-s-muted">{detail(a)}</span>
                </span>
                <span className="text-xs text-s-muted">{t(a.admin ? "set.orgAdmin" : "srv.member")}</span>
                {turningOff === a.email && !a.off ? (
                  <>
                    <span className="text-xs text-s-muted">{tn("srv.turnOffTip", a.devices)}</span>
                    <button
                      className={buttonClass("dangerSolid")}
                      disabled={busy}
                      onClick={() => {
                        setTurningOff("");
                        void setTeamAccount(team.fp, a.email, { off: true });
                      }}
                    >
                      {t("set.orgTurnOff")}
                    </button>
                    <button className={buttonClass("ghost")} onClick={() => setTurningOff("")}>
                      {t("mc.cancel")}
                    </button>
                  </>
                ) : a.off ? (
                  <button
                    className={buttonClass()}
                    disabled={busy}
                    onClick={() => void setTeamAccount(team.fp, a.email, { off: false })}
                  >
                    {t("set.orgTurnOn")}
                  </button>
                ) : (
                  <button
                    className={buttonClass()}
                    disabled={busy}
                    title={t("srv.deviceLinkTip")}
                    onClick={() => void addDevice(a.email)}
                  >
                    {t("srv.deviceLink")}
                  </button>
                )}
                {menu.length ? (
                  <SettingsMenu
                    tip={t("srv.moreFor", { email: a.email })}
                    width="w-60"
                    items={menu}
                    onPick={id =>
                      id === "admin"
                        ? void setTeamAccount(team.fp, a.email, { admin: !a.admin })
                        : setTurningOff(a.email)
                    }
                  />
                ) : (
                  // the same room as the "…", so the columns line up
                  <span className="w-7.5 flex-none" />
                )}
              </div>
            );
          })}
        </div>
      </section>

      {o.invites.length ? (
        <section className="grid min-w-0 gap-2.5">
          <h2 className={H2}>{t("srv.waitingToJoin")}</h2>
          <div role="list" className={LIST}>
            {o.invites.map(i => {
              const known = o.accounts.some(a => a.email === i.email);
              return (
                <div key={i.id} role="listitem" className={ROW}>
                  <span className="grid min-w-0 flex-1 gap-0.5">
                    <span className="truncate text-[13px] text-s-fg">{i.email}</span>
                    <span className="truncate text-xs text-s-muted">
                      {t(known ? "srv.waitingDevice" : "srv.waitingPerson")} ·{" "}
                      {t("srv.linkUntil", { time: sentAt(i.expires * 1000, locale) })}
                    </span>
                  </span>
                  {links[i.id] ? (
                    <CopyButton label={t("srv.copyLink")} text={links[i.id]} />
                  ) : (
                    <button
                      className={buttonClass()}
                      disabled={busy}
                      title={t("srv.newLinkTip")}
                      onClick={() => void renewTeamInvite(team.fp, i)}
                    >
                      {t("srv.newLink")}
                    </button>
                  )}
                  <button
                    className={buttonClass("ghost")}
                    disabled={busy}
                    onClick={() => void withdrawTeamInvite(team.fp, i.id)}
                  >
                    {t("set.sharedWithdraw")}
                  </button>
                </div>
              );
            })}
          </div>
          <span className="text-xs text-s-muted">{t("srv.noMailWaiting")}</span>
        </section>
      ) : null}
      {sheet ? <OrgDeviceSheet team={team} made={sheet} onClose={() => setSheet(null)} /> : null}
    </div>
  );
}
