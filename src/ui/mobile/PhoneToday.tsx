import { clockTime } from "../../shared/format";
import type { PhoneMeeting } from "../../domain/mobile/today";
import { setTab } from "../../application/mobile/phone";
import {
  ageNow,
  command,
  commandState,
  lastCommand,
  macUp,
  openWrap,
  pickDay,
  upNext,
  useTodayStore,
} from "../../application/mobile/today";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { Label } from "./PhoneParts";

/** Today (design: Today): the Mac's day, as it last published it: the day strip, the meetings (an ended one with its
 *  note, the next one with its briefing), the reminders due, and the day's time. Everything it does runs on the Mac, so
 *  the buttons wait for it: offline, the last snapshot shows and they are off. */
export function Today() {
  const { t, locale } = useT();
  const data = useTodayStore(s => s.data);
  const picked = useTodayStore(s => s.day);
  const snap = data?.snapshot ?? null;
  const online = macUp(data);
  const day = snap?.days.find(d => d.date === (picked || snap.today)) ?? snap?.days.find(d => d.date === snap.today);
  const next = upNext(data)?.meeting.id;
  const age = ageNow(data);
  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      <header className="flex flex-col gap-2.5 px-5 pt-2 pb-2">
        <h1 className="text-3xl font-bold tracking-tight">{t("phone.tabToday")}</h1>
        <span className="inline-flex w-fit items-center gap-1.5 rounded-full bg-well px-2.5 py-1 text-xs text-label">
          <span className={`size-2 rounded-full ${online ? "bg-ok" : "bg-soon"}`} />
          {online
            ? t("phone.today.online")
            : snap && data && age !== null
              ? t("phone.today.offline", { time: clockTime(new Date(data.at - age * 1000).toISOString(), locale) })
              : t("phone.today.never")}
        </span>
        {snap ? (
          <nav className="flex gap-2" aria-label={t("phone.tabToday")}>
            {snap.days.map(d => (
              <button
                key={d.date}
                aria-current={d.date === day?.date ? "date" : undefined}
                className={`flex h-14 flex-1 flex-col items-center justify-center rounded-xl text-xs ${d.date === day?.date ? "bg-accent text-on-accent" : "bg-well text-label"}`}
                onClick={() => pickDay(d.date)}
              >
                <span className="font-medium">
                  {d.date === snap.today ? t("phone.tabToday") : weekday(d.date, locale)}
                </span>
                <span className="text-base font-semibold">{Number(d.date.slice(8))}</span>
              </button>
            ))}
          </nav>
        ) : null}
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-4.5 overflow-y-auto px-4 pt-1 pb-32">
        {!snap ? (
          <p className="rounded-2xl bg-well p-4 text-sm leading-snug text-secondary">{t("phone.today.waitMac")}</p>
        ) : (
          <>
            <section className="flex flex-col gap-2">
              <Label className="mx-1">{t("phone.today.meetings")}</Label>
              {day?.meetings.length ? (
                day.meetings.map(m => <MeetingCard key={m.id} m={m} next={m.id === next} online={online} />)
              ) : (
                <p className="px-1 text-sm text-secondary">{t("phone.today.noMeetings")}</p>
              )}
            </section>
            <Reminders online={online} />
            <Time online={online} />
          </>
        )}
      </div>
    </div>
  );
}

const weekday = (date: string, locale: string) =>
  new Intl.DateTimeFormat(locale, { weekday: "short" }).format(new Date(`${date}T12:00:00`));

/** What became of a command: waiting for the Mac, running, or why it did not work; nothing once it worked (the caller
 *  says what that means). */
function Status({ id, done }: { id: string; done?: string }) {
  const { t } = useT();
  const data = useTodayStore(s => s.data);
  if (!id) return null;
  const state = commandState(id, data);
  const why = data?.results.find(r => r.id === id)?.text ?? "";
  const text =
    state === "queued"
      ? t("phone.today.queued")
      : state === "running"
        ? t("phone.today.running")
        : state === "failed"
          ? t("phone.today.failed", { why })
          : (done ?? "");
  return text ? (
    <span className={`text-xs ${state === "failed" ? "text-bad" : "text-secondary"}`} role="status">
      {text}
    </span>
  ) : null;
}

function MeetingCard({ m, next, online }: { m: PhoneMeeting; next: boolean; online: boolean }) {
  const { t, tn, locale } = useT();
  useTodayStore(s => s.sent); // the prep's status
  const time = `${clockTime(m.start, locale)}–${clockTime(m.end, locale)}`;
  const prep = lastCommand("prep", m.id);
  const ended = m.stage === "ended";
  const steps = m.wrap?.steps.length ?? 0;
  const head = (
    <div className="flex items-baseline justify-between gap-2">
      <span className="min-w-0 truncate text-base font-semibold">{m.title}</span>
      <span className="text-xs whitespace-nowrap text-secondary">{time}</span>
    </div>
  );
  const sub = (
    <span className="text-sm text-secondary">
      {m.stage === "recording"
        ? t("phone.today.recording")
        : ended && m.note
          ? steps
            ? tn("phone.today.noteReady", steps)
            : t("phone.today.noteOnly")
          : tn("phone.today.people", m.people)}
    </span>
  );
  if (ended)
    return m.wrap ? (
      <button
        className="flex flex-col gap-1 rounded-2xl border border-separator p-3.5 text-left opacity-70 active:bg-fill"
        onClick={() => openWrap(m.id)}
      >
        {head}
        {sub}
        <span className="text-sm font-semibold text-accent-text">{t("phone.today.wrap")}</span>
      </button>
    ) : (
      <div className="flex flex-col gap-1 rounded-2xl border border-separator p-3.5 opacity-60">
        {head}
        {sub}
      </div>
    );
  return (
    <div
      className={`flex flex-col gap-2 rounded-2xl p-3.5 ${next ? "border-2 border-accent" : "border border-separator"}`}
    >
      {head}
      {sub}
      {next ? (
        <>
          {m.briefing.length ? (
            <ul className="flex list-disc flex-col gap-1 pl-5 text-sm leading-snug">
              {m.briefing.map((point, i) => (
                <li key={i}>{point}</li>
              ))}
            </ul>
          ) : null}
          <div className="flex gap-2">
            <button
              className="h-11 flex-1 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
              disabled={!online}
              onClick={() => void command({ kind: "prep", meeting: m.id }, m.id)}
            >
              {t("phone.today.prep")}
            </button>
            <button
              className="flex h-11 flex-1 flex-col items-center justify-center rounded-xl bg-well font-semibold opacity-60"
              disabled
            >
              <span className="leading-tight">{t("phone.today.record")}</span>
              <span className="text-[11px] leading-tight font-normal text-secondary">
                {t("phone.today.recordSoon")}
              </span>
            </button>
          </div>
          <Status id={prep} done={t("phone.today.started")} />
        </>
      ) : null}
    </div>
  );
}

function Reminders({ online }: { online: boolean }) {
  const { t } = useT();
  const snap = useTodayStore(s => s.data?.snapshot);
  const data = useTodayStore(s => s.data);
  useTodayStore(s => s.sent);
  return (
    <section className="flex flex-col">
      <Label className="mx-1 mb-1">{t("phone.today.reminders")}</Label>
      {snap?.reminders.length ? (
        snap.reminders.map(r => {
          const id = lastCommand("done", r.id);
          const state = id ? commandState(id, data) : null;
          const checked = state !== null && state !== "failed";
          return (
            <div
              key={r.id}
              className="flex min-h-11 items-center gap-3 border-b border-separator px-1 py-2 last:border-b-0"
            >
              <button
                role="checkbox"
                aria-checked={checked}
                aria-label={r.text}
                disabled={!online || checked}
                className={`grid size-7 flex-none place-items-center rounded-full border-2 disabled:opacity-60 ${checked ? "border-accent bg-accent text-on-accent" : "border-separator-strong"}`}
                onClick={() => void command({ kind: "done", reminder: r.id }, r.id)}
              >
                {checked ? <Icon name="check" className="glyph size-4 stroke-3" /> : null}
              </button>
              <span className="flex min-w-0 flex-1 flex-col leading-tight">
                <span className={`text-base ${checked ? "text-secondary line-through" : ""}`}>{r.text}</span>
                <span className={`text-xs ${r.overdue ? "text-late" : "text-secondary"}`}>{r.date}</span>
                <Status id={state === "failed" ? id : ""} />
              </span>
            </div>
          );
        })
      ) : (
        <p className="px-1 text-sm text-secondary">{t("phone.today.noReminders")}</p>
      )}
    </section>
  );
}

// the day's time: Productive is not asked on the Mac either, so no booked-versus-target bar; the minutes of work that
// look unbooked and the button that starts the Mac's "Time from sessions" (a conversation to review, nothing booked)
function Time({ online }: { online: boolean }) {
  const { t } = useT();
  const snap = useTodayStore(s => s.data?.snapshot);
  useTodayStore(s => s.sent);
  const fill = snap ? lastCommand("fill", snap.today) : "";
  return (
    <section className="flex flex-col gap-2 rounded-2xl bg-well p-3.5">
      <span className="text-sm leading-snug">
        {snap?.activity ? t("phone.today.activity", { n: snap.activity }) : t("phone.today.activityNone")}
      </span>
      <button
        className="h-11 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
        disabled={!online || !snap}
        onClick={() => snap && void command({ kind: "fill", date: snap.today }, snap.today)}
      >
        {t("phone.today.fill")}
      </button>
      <Status id={fill} done={t("phone.today.started")} />
    </section>
  );
}

/** The Now screen's card for the next meeting: opens Today. Nothing when there is none (or the Mac never published). */
export function NextMeetingCard() {
  const { t, locale } = useT();
  const data = useTodayStore(s => s.data);
  const next = upNext(data);
  if (!next) return null;
  return (
    <button className="flex flex-col gap-1 rounded-2xl bg-accent-soft p-3.5 text-left" onClick={() => setTab("today")}>
      <span className="text-xs font-semibold text-accent-text">
        {next.minutes ? t("phone.today.nextIn", { n: next.minutes }) : t("phone.today.nextNow")}
      </span>
      <span className="flex items-baseline justify-between gap-2">
        <span className="min-w-0 truncate text-base font-semibold">{next.meeting.title}</span>
        <span className="text-xs whitespace-nowrap text-secondary">{clockTime(next.meeting.start, locale)}</span>
      </span>
    </button>
  );
}
