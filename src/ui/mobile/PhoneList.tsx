import { useRef, useState } from "react";
import type { Pending } from "../../domain/conversations/types";
import { isQuestion } from "../../domain/conversations/rules";
import { anyRunning } from "../../domain/conversations/tasks";
import { sectionsOf, type Row } from "../../domain/mobile/rules";
import { useConversationsStore } from "../../application/conversations/store";
import { answer } from "../../application/conversations/actions";
import {
  closeFromList,
  openConversation,
  refresh,
  titleOf,
  undoClose,
  usePhoneStore,
} from "../../application/mobile/phone";
import { describe } from "../components/PermissionCard";
import { Glyph } from "../components/Glyph";
import { Icon } from "../components/Icon";
import { useDerived } from "../hooks/useDerived";
import { useT } from "../hooks/useT";
import { NewSheet, SettingsSheet } from "./PhoneSheets";
import { firstLine, glyphOf, Label, RoundButton, Sheet, useAgo } from "./PhoneParts";

const sortNewest = (a: Pending, b: Pending) => (b.at ?? 0) - (a.at ?? 0);

/** The conversations of the machine: what needs you on top (a permission answered right there, a question opened), what
 *  runs, the rest; a search by title; New at the bottom. A long press on a conversation offers to close it. */
export function List() {
  const { t } = useT();
  const server = usePhoneStore(s => s.server);
  const mac = usePhoneStore(s => s.mac);
  const error = usePhoneStore(s => s.error);
  const unreachable = usePhoneStore(s => s.unreachable);
  const busyNow = usePhoneStore(s => s.busy);
  const seen = usePhoneStore(s => s.seen);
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
    const sections = sectionsOf(rows, query, closed);
    const cards = pendingList.filter(p => sections.needs.some(r => r.key === p.project)).sort(sortNewest);
    return { cards, running: sections.running, earlier: sections.earlier, total: rows.length };
  });
  const nothing = !view.total && !unreachable;
  const none = !view.cards.length && !view.running.length && !view.earlier.length;
  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      <header className="flex flex-col gap-2.5 px-5 pt-2 pb-2">
        <div className="flex items-center justify-between">
          <h1 className="text-3xl font-bold tracking-tight">Relay</h1>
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
                  {view.total && seen ? ` ${t("phone.shownFrom", { when: ago(seen) })}` : ""}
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
        {view.cards.length ? (
          <section className="flex flex-col gap-2">
            <Label accent className="mx-1">
              {t("phone.needsSection", { n: view.cards.length })}
            </Label>
            {view.cards.map(card => (
              <NeedsCard key={card.id} card={card} />
            ))}
          </section>
        ) : null}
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
        {nothing ? <Empty onNew={() => setSheet("new")} /> : null}
        {none && !nothing && query ? <p className="px-1 py-4 text-secondary">{t("phone.noMatch", { query })}</p> : null}
      </div>
      <div className="pointer-events-none absolute inset-x-0 bottom-0 h-32 bg-linear-to-b from-transparent to-bg to-55%" />
      {undo ? (
        <div
          role="status"
          className="absolute inset-x-4 bottom-[max(env(safe-area-inset-bottom),1.5rem)] flex min-h-13 items-center gap-3 rounded-2xl bg-label py-1 pr-1 pl-4 text-bg shadow-lg"
        >
          <span className="min-w-0 flex-1 truncate">{t("toast.closed", { title: undo.title })}</span>
          <button className="h-11 rounded-xl px-4 font-semibold" onClick={undoClose}>
            {t("toast.undo")}
          </button>
        </div>
      ) : nothing || unreachable ? null : (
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

// what a card asks, in a line: a question its first question, else what it wants to run or use
function Wants({ card }: { card: Pending }) {
  const { t } = useT();
  const bash = card.tool_name === "Bash";
  return (
    <div className="text-sm leading-snug text-label">
      {t(bash ? "phone.runsInline" : "phone.usesInline", { tool: card.tool_name })}{" "}
      <code className="rounded-md bg-well px-1.5 py-0.5 font-mono text-xs wrap-anywhere">
        {bash ? firstLine(describe(card)) : firstLine(describe(card)).slice(0, 120)}
      </code>
    </div>
  );
}

/** A card that needs the user: Deny and Allow in the list for a permission, the question's summary to open for a question. */
function NeedsCard({ card }: { card: Pending }) {
  const { t } = useT();
  const ago = useAgo();
  const [busy, setBusy] = useState(false);
  const title = useDerived(() => titleOf(card.project));
  const head = (
    <div className="flex items-baseline justify-between gap-2">
      <span className="min-w-0 truncate text-base font-semibold">{title}</span>
      <span className="text-xs whitespace-nowrap text-secondary">{ago(card.at)}</span>
    </div>
  );
  if (isQuestion(card))
    return (
      <button
        className="flex w-full items-center gap-3 rounded-2xl border-2 border-accent p-3.5 text-left"
        onClick={() => openConversation(card.project, true)}
      >
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          {head}
          <span className="line-clamp-2 text-sm text-label">
            {t("phone.asks", { question: String(card.input.questions?.[0]?.question ?? "") })}
          </span>
        </div>
        <Icon name="right" className="glyph size-4 flex-none text-tertiary" />
      </button>
    );
  const pick = async (choice: "allow" | "deny") => {
    setBusy(true);
    await answer(card, choice).catch(() => false);
    setBusy(false);
  };
  return (
    <div className="flex flex-col gap-2.5 rounded-2xl border-2 border-accent p-3.5">
      <button className="flex flex-col gap-2.5 text-left" onClick={() => openConversation(card.project, true)}>
        {head}
        <Wants card={card} />
      </button>
      <div className="flex gap-2">
        <button
          className="h-11 flex-1 rounded-xl border border-separator-strong bg-bg font-semibold disabled:opacity-50"
          disabled={busy}
          onClick={() => pick("deny")}
        >
          {t("phone.deny")}
        </button>
        <button
          className="h-11 flex-1 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
          disabled={busy}
          onClick={() => pick("allow")}
        >
          {t("phone.allowButton")}
        </button>
      </div>
    </div>
  );
}

// the last thing the agent said, when this phone has read the conversation, else where it stands
function useLastSaid(key: string) {
  return useConversationsStore(s => {
    const items = s.messages[key];
    const last = items ? [...items].reverse().find(item => item.kind === "ai" && item.text.trim()) : undefined;
    return last ? firstLine(last.text.trim()) : "";
  });
}

// a press this long on a row is a hold (its menu), not a tap
const HOLD_MS = 500;

function ConversationRow({ row, onHold }: { row: Row; onHold: () => void }) {
  const { t } = useT();
  const entry = usePhoneStore(s => s.list.find(c => c.key === row.key));
  const said = useLastSaid(row.key);
  const state = row.busy ? t("phone.working") : "";
  const preview = [state, said || (row.busy ? "" : (entry?.model ?? ""))].filter(Boolean).join(" · ");
  // a long press holds (the timer, or the webview's own context menu on a long press); the tap that ends it opens nothing
  const timer = useRef(0);
  const held = useRef(false);
  const hold = () => {
    held.current = true;
    onHold();
  };
  const release = () => clearTimeout(timer.current);
  return (
    <button
      className={`flex min-h-11 w-full items-center gap-3 px-1 py-2.5 text-left select-none active:bg-fill ${row.busy ? "" : "border-b border-separator last:border-b-0"}`}
      onPointerDown={() => {
        held.current = false;
        timer.current = window.setTimeout(hold, HOLD_MS);
      }}
      onPointerUp={release}
      onPointerLeave={release}
      onPointerCancel={release}
      onContextMenu={e => {
        e.preventDefault();
        release();
        if (!held.current) hold();
      }}
      onClick={() => {
        if (!held.current) openConversation(row.key, true);
      }}
    >
      <span
        className={`grid size-9 flex-none place-items-center rounded-full ${row.busy ? "bg-accent-soft text-accent-text" : "bg-well"}`}
      >
        <Glyph svg={glyphOf(entry?.provider)} className="glyph size-4.5" />
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5 leading-tight">
        <span className="flex items-baseline justify-between gap-2">
          <span className={`min-w-0 truncate text-base ${row.busy ? "font-medium" : ""}`}>{row.title}</span>
          {row.busy ? <span className="text-xs text-accent-text">{t("phone.agoNow")}</span> : null}
        </span>
        {preview ? <span className="truncate text-sm text-secondary">{preview}</span> : null}
        <span className="text-xs text-secondary">{entry?.shared ? t("phone.onMac") : t("phone.server")}</span>
      </span>
    </button>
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
            closeFromList(row.key);
          }}
        >
          {t("phone.close")}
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
