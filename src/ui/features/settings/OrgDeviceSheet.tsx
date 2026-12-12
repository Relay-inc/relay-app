import type { TeamServer } from "../../../domain/settings/types";
import { orgDisplayName } from "../../../domain/settings/servers";
import { sentAt } from "../../../shared/format";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { buttonClass, HINT } from "./blocks";
import { CopyButton } from "./CopyButton";

/** A link Add a device made: for `email`, until `expires` (unix seconds). */
export type DeviceLink = { email: string; link: string; expires: number };

const STEP =
  "grid size-5.5 flex-none place-items-center rounded-full bg-accent-soft text-xs font-semibold text-accent-text";

/** Add a device, a sheet over People: the link that logs one more Mac or phone in to an account, in two steps (copy
 *  it, open it there), and the one thing to know: whoever opens it signs in as that person. */
export function OrgDeviceSheet({ team, made, onClose }: { team: TeamServer; made: DeviceLink; onClose: () => void }) {
  const { t, locale } = useT();
  const you = made.email === team.email;
  return (
    <div
      className="s-palette fixed inset-0 z-50 grid place-items-center bg-[rgba(10,10,14,.32)]"
      onClick={e => e.target === e.currentTarget && onClose()}
    >
      <div
        role="dialog"
        aria-label={t("srv.sheetTitle", { email: made.email })}
        className="grid w-110 max-w-[calc(100vw-48px)] gap-4.5 rounded-[14px] bg-s-bg p-6 shadow-xl"
      >
        <header className="grid gap-1">
          <h2 className="text-base font-semibold text-s-fg">{t("srv.sheetTitle", { email: made.email })}</h2>
          <p className={HINT}>{t("srv.sheetHelp")}</p>
        </header>
        <ol className="grid gap-3.5">
          <li className="flex gap-3">
            <span className={STEP}>1</span>
            <div className="grid min-w-0 flex-1 gap-2">
              <span className="text-[13px] font-medium text-s-fg">
                {you ? t("srv.sheetCopyYou") : t("srv.sheetCopy", { email: made.email })}
              </span>
              <div className="flex min-w-0 items-center gap-2">
                <span className="min-w-0 flex-1 truncate rounded-md bg-well px-2.5 py-1.5 font-mono text-[11px] text-s-muted">
                  {made.link}
                </span>
                <CopyButton label={t("mc.copy")} text={made.link} />
              </div>
            </div>
          </li>
          <li className="flex gap-3">
            <span className={STEP}>2</span>
            <span className="text-[13px] leading-snug text-s-fg">
              {t("srv.sheetOpen", { name: orgDisplayName(team) })}
            </span>
          </li>
        </ol>
        <p className="flex items-start gap-2 rounded-lg bg-s-warn/10 px-3 py-2 text-xs leading-snug text-s-fg">
          <Icon name="alert" className="glyph mt-px size-3.5 flex-none stroke-2 text-s-warn" />
          {t(you ? "srv.sheetWarnYou" : "srv.sheetWarn", {
            email: made.email,
            time: sentAt(made.expires * 1000, locale),
          })}
        </p>
        <div className="flex justify-end">
          <button className={buttonClass()} onClick={onClose}>
            {t("set.sharedDone")}
          </button>
        </div>
      </div>
    </div>
  );
}
