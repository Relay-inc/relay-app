import { useState } from "react";
import { clock } from "../../domain/mobile/record";
import { mark, note, startRecording, stopRecording, sync, useRecordStore } from "../../application/mobile/record";
import { hhmm } from "../../domain/calendar/meeting-view";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";

/** Recording a meeting: the timer, how loud it is, Mark and Note (a field and two buttons) and what was added so far,
 *  latest first, then Stop. It takes the whole screen while it runs. */
export function RecordScreen() {
  const { t } = useT();
  const { phase, now, level, meta } = useRecordStore();
  const [text, setText] = useState("");
  const stopping = phase === "stopping";
  const items = [
    ...meta.marks.map(m => ({ at: m.at, label: m.label, mark: true })),
    ...meta.notes.map(n => ({ at: n.at, label: n.text, mark: false })),
  ].sort((a, b) => b.at - a.at);
  const add = (fn: (text: string) => void) => {
    fn(text);
    setText("");
  };
  const title = meta.meeting?.title || t("rec.nowTitle", { time: hhmm(new Date(meta.started || now)) });
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4 px-5 pt-4 pb-[max(env(safe-area-inset-bottom),1.5rem)]">
      <header className="flex flex-col items-center gap-1 text-center">
        <span className="flex items-center gap-2 text-sm font-semibold text-late">
          <span className="size-2.5 animate-pulse rounded-full bg-late" />
          {t("phone.record.recording")}
        </span>
        <span className="max-w-full truncate text-base text-secondary">{title}</span>
        <span className="text-6xl font-light tabular-nums" role="timer">
          {clock(now - meta.started)}
        </span>
        <div
          className="mt-2 h-2 w-48 overflow-hidden rounded-full bg-fill-2"
          role="meter"
          aria-valuemin={0}
          aria-valuemax={1}
          aria-valuenow={level}
        >
          <div
            className="h-full rounded-full bg-accent transition-[width] duration-300"
            style={{ width: `${Math.max(level, 0.03) * 100}%` }}
          />
        </div>
      </header>
      <div className="flex flex-col gap-2 rounded-2xl border border-separator-strong p-1 focus-within:border-accent">
        <input
          className="h-11 bg-transparent px-2.5 text-base outline-none placeholder:text-tertiary"
          placeholder={t("phone.record.field")}
          aria-label={t("phone.record.field")}
          maxLength={200}
          value={text}
          onChange={e => setText(e.target.value)}
        />
        <div className="flex gap-2">
          <button className="h-11 flex-1 rounded-xl bg-accent font-semibold text-on-accent" onClick={() => add(mark)}>
            {t("phone.record.mark")}
          </button>
          <button
            className="h-11 flex-1 rounded-xl bg-well font-semibold disabled:opacity-40"
            disabled={!text.trim()}
            onClick={() => add(note)}
          >
            {t("phone.record.note")}
          </button>
        </div>
      </div>
      <ul className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto">
        {items.length ? (
          items.map((item, i) => (
            <li key={i} className="flex items-baseline gap-3 px-1 py-1.5">
              <span className="w-12 flex-none text-sm text-secondary tabular-nums">
                {clock(item.at - meta.started)}
              </span>
              <span className={`min-w-0 flex-1 text-base leading-snug ${item.mark ? "font-medium" : ""}`}>
                {item.mark ? `${t("rec.marked")}${item.label ? `: ${item.label}` : ""}` : item.label}
              </span>
            </li>
          ))
        ) : (
          <li className="px-1 py-4 text-center text-sm text-secondary">{t("phone.record.empty")}</li>
        )}
      </ul>
      <button
        className="inline-flex h-14 items-center justify-center gap-2 rounded-2xl bg-late text-lg font-semibold text-on-accent disabled:opacity-50"
        disabled={stopping}
        onClick={() => void stopRecording()}
      >
        {stopping ? <span className="spinner" /> : <span className="size-3.5 rounded-sm bg-on-accent" />}
        {t("phone.record.stop")}
      </button>
    </div>
  );
}

/** The card on Now that starts a recording, and what became of the last ones: on their way to the Mac, or waiting for it. */
export function RecordCard() {
  const { t } = useT();
  const { pending, waiting, error } = useRecordStore();
  return (
    <section className="flex flex-col gap-2">
      <button
        className="flex w-full items-center gap-3 rounded-2xl bg-well p-3.5 text-left"
        onClick={() => void startRecording()}
      >
        <span className="grid size-10 flex-none place-items-center rounded-full bg-accent text-on-accent">
          <Icon name="mic" className="glyph size-5 stroke-2" />
        </span>
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="text-base font-semibold">{t("phone.record.title")}</span>
          <span className="text-sm leading-snug text-secondary">{t("phone.record.help")}</span>
        </span>
      </button>
      {error ? <p className="phone-error">{error}</p> : null}
      {pending ? (
        <button className="flex items-center gap-2 px-1 text-left text-sm text-secondary" onClick={() => void sync()}>
          {waiting ? <span className="size-2 rounded-full bg-soon" /> : <span className="spinner size-3.5" />}
          {t(waiting ? "phone.record.waiting" : "phone.record.sending")}
        </button>
      ) : null}
    </section>
  );
}
