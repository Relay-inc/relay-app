import { useState } from "react";
import { anyRunning } from "../../domain/conversations/tasks";
import { needsNow, sectionsOf, type Row } from "../../domain/mobile/rules";
import { useConversationsStore } from "../../application/conversations/store";
import { closeFromList, refresh, titleOf, undoClose, usePhoneStore } from "../../application/mobile/phone";
import { Glyph } from "../components/Glyph";
import { Icon } from "../components/Icon";
import { useDerived } from "../hooks/useDerived";
import { useT } from "../hooks/useT";
import { NewSheet, SettingsSheet } from "./PhoneSheets";
import { NextMeetingCard } from "./PhoneToday";
import { ConversationRow, NowBody } from "./PhoneNow";
import { WorkBody } from "./PhoneWork";
import { enter, leave } from "./motion";
import { glyphOf, Label, RoundButton, Sheet, useAgo } from "./PhoneParts";

const rowOf = (key: string) => document.querySelector(`[data-row="${CSS.escape(key)}"]`);

/** The phone's two screens on the machine, the bottom bar picks: Now (what needs you, what runs) and Chats (every
 *  conversation, a search by title). New at the bottom. A swipe on a conversation archives it, a long press offers it. */
export function List() {
  const { t } = useT();
  const server = usePhoneStore(s => s.server);
  const mac = usePhoneStore(s => s.mac);
  const error = usePhoneStore(s => s.error);
  const unreachable = usePhoneStore(s => s.unreachable);
  const busyNow = usePhoneStore(s => s.busy);
  const seen = usePhoneStore(s => s.seen);
  const tab = usePhoneStore(s => s.tab);
  const [query, setQuery] = useState("");
  const [sheet, setSheet] = useState<"new" | "settings" | null>(null);
  const [held, setHeld] = useState<Row | null>(null);
  const undo = usePhoneStore(s => s.undo);
  const ago = useAgo();
  const view = useDerived(() => {
    const { list, closed } = usePhoneStore.getState();
    const { pendingList, status, tasks } = useConversationsStore.getState();
    const rows: Row[] = list.map(c => ({
      key: c.key,
      title: c.title || titleOf(c.key),
      waits: pendingList.some(p => p.project === c.key),
      // a subagent or command that runs on after the turn ended still works
      busy: status[c.key] === "busy" || c.busy || anyRunning(tasks[c.key]),
    }));
    // a card can name a conversation the list does not have
    for (const p of pendingList)
      if (!rows.some(r => r.key === p.project))
        rows.push({ key: p.project, title: titleOf(p.project), waits: true, busy: false });
    // Chats lists every conversation, one that waits on you too (Now has it on top)
    const all = sectionsOf(
      rows.map(row => ({ ...row, waits: false })),
      query,
      closed,
    );
    return {
      cards: needsNow(pendingList, closed),
      working: sectionsOf(rows, "", closed).running,
      running: all.running,
      earlier: all.earlier,
      total: rows.length,
    };
  });
  const nothing = !view.total && !unreachable;
  const none = !view.running.length && !view.earlier.length;
  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      <header className="flex flex-col gap-2.5 px-5 pt-2 pb-2">
        <div className="flex items-center justify-between">
          <h1 className="text-3xl font-bold tracking-tight">
            {t(tab === "now" ? "phone.tabNow" : tab === "work" ? "phone.tabWork" : "phone.tabChats")}
          </h1>
          <RoundButton label={t("phone.settingsTitle")} className="bg-well" onClick={() => setSheet("settings")}>
            <Icon name="gear" className="glyph size-5" />
          </RoundButton>
        </div>
        {server ? (
          <div className="flex flex-wrap gap-2">
            <StatusPill
              dot={unreachable ? "bg-bad" : server.mirror_open ? "bg-ok" : "bg-soon"}
              text={t(
                unreachable ? "phone.serverOffline" : server.mirror_open ? "phone.vaultOpen" : "phone.vaultLocked",
                {
                  host: server.host,
                },
              )}
            />
            {mac ? (
              <StatusPill
                dot={mac === "online" ? "bg-ok" : "bg-soon"}
                text={t(mac === "online" ? "phone.macPillOn" : "phone.macPillOff")}
              />
            ) : null}
          </div>
        ) : null}
        {tab === "chats" ? (
          <label className="flex h-10 items-center gap-2 rounded-xl bg-well px-3 text-secondary">
            <Icon name="search" className="glyph size-4 flex-none" />
            <input
              type="search"
              className="min-w-0 flex-1 bg-transparent text-base text-label outline-none placeholder:text-secondary"
              placeholder={t("phone.search")}
              aria-label={t("phone.search")}
              value={query}
              onChange={e => setQuery(e.target.value)}
            />
          </label>
        ) : null}
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-4.5 overflow-y-auto px-4 pt-1 pb-32">
        {error ? <p className="phone-error">{error}</p> : null}
        {unreachable ? (
          <section className="flex flex-col gap-3 rounded-2xl bg-soon/10 p-3.5">
            <div className="flex items-start gap-3">
              <Icon name="alert" className="glyph mt-0.5 size-5 flex-none text-soon" />
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="font-semibold">{t("phone.unreachable")}</span>
                <span className="text-sm leading-snug">
                  {t("phone.unreachableHelp")}
                  {view.total && seen && ago(seen) !== t("phone.agoNow")
                    ? ` ${t("phone.shownFrom", { when: ago(seen) })}`
                    : ""}
                </span>
                <span className="text-xs break-words text-secondary">{unreachable}</span>
              </div>
            </div>
            <button
              className="inline-flex h-11 items-center justify-center gap-2 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
              disabled={busyNow}
              onClick={refresh}
            >
              {busyNow ? <span className="spinner" /> : null}
              {t("phone.retry")}
            </button>
          </section>
        ) : null}
        {tab === "now" ? <NextMeetingCard /> : null}
        {tab === "now" ? (
          <NowBody cards={view.cards} working={view.working} quiet={nothing} onHold={setHeld} />
        ) : tab === "work" ? (
          <WorkBody />
        ) : (
          <>
            {view.running.length ? (
              <section className="flex flex-col">
                <Label className="mx-1 mb-1">{t("phone.running")}</Label>
                {view.running.map(row => (
                  <ConversationRow key={row.key} row={row} onHold={() => setHeld(row)} />
                ))}
              </section>
            ) : null}
            {view.earlier.length ? (
              <section className="flex flex-col">
                <Label className="mx-1 mb-1">{t("phone.earlier")}</Label>
                {view.earlier.map(row => (
                  <ConversationRow key={row.key} row={row} onHold={() => setHeld(row)} />
                ))}
              </section>
            ) : null}
          </>
        )}
        {nothing && tab !== "work" ? <Empty onNew={() => setSheet("new")} /> : null}
        {tab === "chats" && none && !nothing && query ? (
          <p className="px-1 py-4 text-secondary">{t("phone.noMatch", { query })}</p>
        ) : null}
      </div>
      <div className="pointer-events-none absolute inset-x-0 bottom-0 h-32 bg-linear-to-b from-transparent to-bg to-55%" />
      {undo ? (
        <div
          role="status"
          className="dl-rise absolute inset-x-4 bottom-[max(env(safe-area-inset-bottom),1.5rem)] flex min-h-13 items-center gap-3 rounded-2xl bg-label py-1 pr-1 pl-4 text-bg shadow-lg"
        >
          <span className="min-w-0 flex-1 truncate">{t("toast.archived", { title: undo.title })}</span>
          <button
            className="h-11 rounded-xl px-4 font-semibold"
            onClick={() => {
              undoClose();
              // drawn again before the next frame
              requestAnimationFrame(() => enter(rowOf(undo.key)));
            }}
          >
            {t("toast.undo")}
          </button>
        </div>
      ) : nothing || unreachable || tab === "work" ? null : (
        <button
          className="absolute right-5 bottom-[max(env(safe-area-inset-bottom),1.5rem)] inline-flex h-13 items-center gap-2 rounded-full bg-accent px-5 font-semibold text-on-accent shadow-lg"
          onClick={() => setSheet("new")}
        >
          <Icon name="add" className="glyph size-4.5 stroke-2" />
          {t("phone.newShort")}
        </button>
      )}
      {sheet === "new" ? <NewSheet onClose={() => setSheet(null)} /> : null}
      {sheet === "settings" ? <SettingsSheet onClose={() => setSheet(null)} /> : null}
      {held ? <CloseSheet row={held} onClose={() => setHeld(null)} /> : null}
    </div>
  );
}

function StatusPill({ dot, text }: { dot: string; text: string }) {
  return (
    <span className="inline-flex items-center gap-1.5 rounded-full bg-well px-2.5 py-1 text-xs text-label">
      <span className={`size-2 rounded-full ${dot}`} />
      {text}
    </span>
  );
}

/** What a held conversation offers: closing it, as on the laptop (stopped, session kept, undo for a few seconds). */
function CloseSheet({ row, onClose }: { row: Row; onClose: () => void }) {
  const { t } = useT();
  const shared = usePhoneStore(s => s.list.find(c => c.key === row.key)?.shared);
  return (
    <Sheet onClose={onClose}>
      <div className="flex flex-col gap-1 px-1">
        <h2 className="truncate text-lg font-semibold">{row.title}</h2>
        <p className="text-sm leading-snug text-secondary">{t(shared ? "phone.closeHelpMac" : "phone.closeHelp")}</p>
      </div>
      <div className="flex flex-col gap-2">
        <button
          className="h-12 rounded-xl bg-bad/10 font-semibold text-bad"
          onClick={() => {
            onClose();
            void leave(rowOf(row.key), "left").then(() => closeFromList(row.key));
          }}
        >
          {t("ctx.archiveChat")}
        </button>
        <button className="h-12 rounded-xl bg-well font-semibold" onClick={onClose}>
          {t("phone.cancel")}
        </button>
      </div>
    </Sheet>
  );
}

function Empty({ onNew }: { onNew: () => void }) {
  const { t } = useT();
  return (
    <section className="flex flex-col items-center gap-3 rounded-2xl bg-well px-4 py-6 text-center">
      <span className="grid size-13 place-items-center rounded-full bg-accent-soft text-accent-text">
        <Glyph svg={glyphOf("claude")} className="glyph size-6" />
      </span>
      <span className="text-lg font-semibold">{t("phone.emptyTitle")}</span>
      <span className="max-w-72 text-sm leading-snug text-label">{t("phone.emptyHelp")}</span>
      <button className="h-11 rounded-full bg-accent px-5 font-semibold text-on-accent" onClick={onNew}>
        {t("phone.new")}
      </button>
    </section>
  );
}
