import { useEffect } from "react";
import { loadServerUsage, useServerUsageStore } from "../../application/mobile/usage";
import { resetWhen } from "../../application/usage/usage";
import { tightestLogin, type ServerLogin } from "../../domain/mobile/usage";
import { level } from "../../domain/usage/rules";
import { esc } from "../../shared/html";
import { agent } from "../../shared/plugins";
import { Html } from "../components/Html";
import { UsageBar, UsageMeter } from "../features/usage/UsageMeter";
import { useT } from "../hooks/useT";
import { Label } from "./PhoneParts";

const PCT = { "": "", soon: "text-soon", late: "text-late" };

/** The Claude logins on the phone's server (the settings sheet's section): the tightest limit over all of them first,
 *  then each login with its meters, as the desktop's usage view draws them. */
export function ServerUsage() {
  const { t, ath, locale } = useT();
  const { logins, error, busy } = useServerUsageStore();
  useEffect(() => {
    void loadServerUsage();
  }, []);
  const claude = agent("claude");
  const wording = (key: string, params?: Record<string, string>) => (claude ? ath(claude, key, params) : esc(key));
  const name = (login: ServerLogin) => login.email || (login.dir ? login.dir.split("/").pop() : t("phone.usageOwn"));
  const top = logins ? tightestLogin(logins) : null;
  const body = (login: ServerLogin) => {
    const limits = login.limits;
    // not signed in or not read: the provider's own words, never a guess
    if (!limits?.ok)
      return (
        <Html as="p" className="text-sm text-secondary" html={wording(`off.${limits?.reason ?? "unavailable"}`)} />
      );
    return limits.windows.map(w => {
      const when = resetWhen(w.resets, locale);
      return (
        <UsageMeter
          key={w.id}
          label={wording(w.label, { name: w.name ?? "" })}
          percent={w.pct}
          level={level(w.pct)}
          resets={when ? t("usage.resets", { when }) : ""}
        />
      );
    });
  };
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center justify-between">
        <Label>{t("phone.usage")}</Label>
        <button
          className="flex h-11 items-center gap-2 px-1 font-medium text-accent-text disabled:opacity-50"
          disabled={busy}
          onClick={() => loadServerUsage(true)}
        >
          {busy ? <span className="spinner" /> : null}
          {t("phone.usageRefresh")}
        </button>
      </div>
      {top ? (
        <div className="flex flex-col gap-1.5 rounded-xl bg-well px-3.5 py-3">
          <span className="flex items-baseline gap-2">
            <span className={`text-2xl font-semibold tabular-nums ${PCT[level(top.limitWindow.pct)]}`}>
              {Math.round(top.limitWindow.pct)}%
            </span>
            <span className="text-sm text-secondary">{t("usage.tightest")}</span>
          </span>
          <UsageBar percent={top.limitWindow.pct} level={level(top.limitWindow.pct)} />
          <span className="flex gap-1 text-xs text-secondary">
            <Html
              className="min-w-0 truncate"
              html={wording(top.limitWindow.label, { name: top.limitWindow.name ?? "" })}
            />
            <span>· {name(top.login)}</span>
          </span>
        </div>
      ) : null}
      {logins ? (
        logins.map(login => (
          <div key={login.dir} className="flex flex-col gap-3 border-t border-separator pt-3">
            <span className="truncate text-sm font-medium">{name(login)}</span>
            {body(login)}
          </div>
        ))
      ) : error ? null : (
        <Html as="p" className="text-sm text-secondary" html={wording("limits.loading")} />
      )}
      {error ? <p className="phone-error">{error}</p> : null}
    </div>
  );
}
