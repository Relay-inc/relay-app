import { useState } from "react";
import type { StepRoute } from "../../domain/mobile/today";
import { slide } from "../../application/motion";
import {
  closeWrap,
  command,
  commandState,
  macUp,
  markWrapped,
  meetingOf,
  useTodayStore,
} from "../../application/mobile/today";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { Label, RoundButton } from "./PhoneParts";

const tomorrow = () => new Date(Date.now() + 864e5).toLocaleDateString("sv-SE");

/** Wrap-up of an ended meeting with a note: its summary, your next steps each with the chip it goes to (a reminder or a
 *  ticket), the follow-up mail as a draft, and one button that sends the picks to the Mac as one command. What the Mac
 *  made of each shows when it reports back. The steps are the note's own: the Mac reads their text from it. */
export function Wrapup() {
  const { t, tn, locale } = useT();
  const id = useTodayStore(s => s.wrap);
  const data = useTodayStore(s => s.data);
  const wrapped = useTodayStore(s => (id ? s.wrapped.includes(id) : false));
  const [routes, setRoutes] = useState<Record<number, StepRoute>>({});
  const [mail, setMail] = useState(false);
  const [sent, setSent] = useState("");
  const m = id ? meetingOf(data, id) : undefined;
  const wrap = m?.wrap;
  const online = macUp(data);
  const due = tomorrow();
  const date = new Intl.DateTimeFormat(locale, { weekday: "short", day: "numeric", month: "short" }).format(
    new Date(`${due}T12:00:00`),
  );
  const picked = Object.keys(routes).length + (mail ? 1 : 0);
  const state = sent ? commandState(sent, data) : null;
  const result = sent ? data?.results.find(r => r.id === sent) : undefined;
  const lock = state !== null && state !== "failed";
  const go = async () => {
    if (!id || !picked) return;
    const steps = Object.entries(routes).map(([index, route]) => ({
      index: Number(index),
      route,
      ...(route === "reminder" ? { due } : {}),
    }));
    const made = await command({ kind: "wrapup", meeting: id, steps, mail }, id);
    if (made) {
      setSent(made);
      markWrapped(id);
    }
  };
  const chip = (index: number, route: StepRoute, label: string) => {
    const on = routes[index] === route;
    return (
      <button
        key={route}
        aria-pressed={on}
        disabled={lock || wrapped}
        className={`min-h-11 rounded-full border px-4 text-sm font-semibold disabled:opacity-60 ${on ? "border-accent bg-accent-soft text-accent-text" : "border-separator-strong"}`}
        onClick={() =>
          setRoutes(prev => {
            const next = { ...prev };
            if (prev[index] === route) delete next[index];
            else next[index] = route;
            return next;
          })
        }
      >
        {label}
      </button>
    );
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-none items-center gap-1 border-b border-separator px-2 pb-2">
        <RoundButton label={t("phone.back")} className="text-accent-text" onClick={() => slide("back", closeWrap)}>
          <Icon name="left" className="glyph size-5.5 stroke-2" />
        </RoundButton>
        <div className="flex min-w-0 flex-1 flex-col items-center">
          <span className="max-w-full truncate text-base font-semibold">{m?.title ?? t("phone.wrap.title")}</span>
          <span className="text-xs text-secondary">{t("phone.wrap.title")}</span>
        </div>
        <span className="size-11 flex-none" />
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-4.5 overflow-y-auto px-4 pt-4 pb-8">
        {wrap ? (
          <>
            <section className="flex flex-col gap-1.5">
              <Label className="mx-1">{t("phone.wrap.summary")}</Label>
              <p className="rounded-2xl bg-well p-3.5 text-sm leading-snug whitespace-pre-wrap">{wrap.summary}</p>
            </section>
            <section className="flex flex-col gap-3">
              <Label className="mx-1">{t("phone.wrap.steps")}</Label>
              {wrap.steps.length ? (
                wrap.steps.map((step, i) => {
                  const action = result?.actions?.find(a => a.key === `step:${i}`);
                  return (
                    <div key={i} className="flex flex-col gap-2 border-b border-separator pb-3 last:border-b-0">
                      <span className="text-base leading-snug">{step}</span>
                      <div className="flex flex-wrap gap-2">
                        {chip(i, "reminder", t("phone.wrap.reminder", { date }))}
                        {chip(i, "ticket", t("phone.wrap.ticket"))}
                      </div>
                      {action ? (
                        <span className={`text-xs ${action.ok ? "text-secondary" : "text-bad"}`}>{action.text}</span>
                      ) : null}
                    </div>
                  );
                })
              ) : (
                <p className="px-1 text-sm text-secondary">{t("phone.wrap.noSteps")}</p>
              )}
            </section>
            <section className="flex flex-col gap-1">
              <button
                role="switch"
                aria-checked={mail}
                disabled={lock || wrapped || wrap.followed}
                className="flex min-h-11 items-center justify-between gap-3 rounded-xl bg-well px-3.5 text-left disabled:opacity-60"
                onClick={() => setMail(!mail)}
              >
                <span className="text-base">{t("phone.wrap.mail")}</span>
                <span className={`h-6 w-10 flex-none rounded-full p-0.5 ${mail ? "bg-accent" : "bg-separator-strong"}`}>
                  <span
                    className={`block size-5 rounded-full bg-bg transition-transform ${mail ? "translate-x-4" : ""}`}
                  />
                </span>
              </button>
              <span className="mx-1 text-xs text-secondary">{t("phone.wrap.mailHelp")}</span>
              {result?.actions?.find(a => a.key === "mail") ? (
                <span
                  className={`mx-1 text-xs ${result.actions.find(a => a.key === "mail")!.ok ? "text-secondary" : "text-bad"}`}
                >
                  {result.actions.find(a => a.key === "mail")!.text}
                </span>
              ) : null}
            </section>
            <button
              className="h-12 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
              disabled={!online || !picked || lock || wrapped}
              onClick={() => void go()}
            >
              {state === "ok" || (wrapped && state === null)
                ? t("phone.wrap.done")
                : state === "queued"
                  ? t("phone.today.queued")
                  : state === "running"
                    ? t("phone.today.running")
                    : picked
                      ? tn("phone.wrap.do", picked)
                      : t("phone.wrap.pick")}
            </button>
            {state === "failed" && result?.text ? (
              <p className="phone-error">{t("phone.today.failed", { why: result.text })}</p>
            ) : null}
          </>
        ) : (
          <p className="px-1 text-sm text-secondary">{t("phone.wrap.noSteps")}</p>
        )}
      </div>
    </div>
  );
}
