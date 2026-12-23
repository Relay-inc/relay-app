import { useRef, useState } from "react";
import type { Pending } from "../../domain/conversations/types";
import { isQuestion } from "../../domain/conversations/rules";
import { swipeChoice, type Row } from "../../domain/mobile/rules";
import { useConversationsStore } from "../../application/conversations/store";
import { buzz, slide } from "../../application/motion";
import { answerCard, closeFromList, openConversation, titleOf, usePhoneStore } from "../../application/mobile/phone";
import { openReview, useWorkStore } from "../../application/mobile/work";
import { canMerge, shortPr } from "../../domain/mobile/work";
import { describe } from "../components/PermissionCard";
import { nameOf } from "../../shared/plugins";
import { Glyph } from "../components/Glyph";
import { Icon } from "../components/Icon";
import { useDerived } from "../hooks/useDerived";
import { useT } from "../hooks/useT";
import { leave } from "./motion";
import { firstLine, glyphOf, Label, useAgo } from "./PhoneParts";
import { RecordCard } from "./PhoneRecord";

const NO_PRS: never[] = [];
const open = (key: string) => slide("in", () => void openConversation(key, true));

/** Now: what needs you, longest waiting first (a permission answered right there, a question by its options, a plan to
 *  read), then what runs. `quiet`: no conversation at all, the list says so itself. */
export function NowBody({
  cards,
  working,
  quiet,
  onHold,
}: {
  cards: Pending[];
  working: Row[];
  quiet: boolean;
  onHold: (row: Row) => void;
}) {
  const { t } = useT();
  const done = useWorkStore(s => s.done);
  const prs = useWorkStore(s => s.work?.prs ?? NO_PRS).filter(pr => !done.includes(`merge:${pr.id}`));
  return (
    <>
      <RecordCard />
      {cards.length ? (
        <section className="flex flex-col gap-2">
          <Label accent className="mx-1">
            {t("phone.needsSection", { n: cards.length })}
          </Label>
          {cards.map(card => (
            <NeedsCard key={card.id} card={card} />
          ))}
        </section>
      ) : quiet || prs.length ? null : (
        <section className="flex flex-col items-center gap-1 rounded-2xl bg-well px-4 py-6 text-center">
          <span className="grid size-11 place-items-center rounded-full bg-accent-soft text-accent-text">
            <Icon name="check" className="glyph size-5 stroke-2" />
          </span>
          <span className="mt-2 text-lg font-semibold">{t("phone.nowEmptyTitle")}</span>
          <span className="max-w-72 text-sm leading-snug text-secondary">{t("phone.nowEmptyHelp")}</span>
        </section>
      )}
      {prs.length ? (
        <section className="flex flex-col gap-2">
          <Label accent className="mx-1">
            {t("phone.now.review", { n: prs.length })}
          </Label>
          {prs.map(pr => (
            <button
              key={pr.id}
              className="flex w-full items-center gap-3 rounded-2xl border-2 border-accent p-3.5 text-left"
              onClick={() => slide("in", () => openReview(pr.id))}
            >
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="truncate text-base font-semibold">{pr.title}</span>
                <span className="truncate text-xs text-secondary">
                  {shortPr(pr)} · {t(canMerge(pr) ? "phone.now.green" : "phone.now.notGreen")}
                </span>
              </div>
              <span className="text-sm font-semibold text-accent-text">{t("phone.work.review")}</span>
            </button>
          ))}
        </section>
      ) : null}
      {working.length ? (
        <section className="flex flex-col">
          <Label className="mx-1 mb-1">{t("phone.workingSection", { n: working.length })}</Label>
          {working.map(row => (
            <ConversationRow key={row.key} row={row} onHold={() => onHold(row)} />
          ))}
        </section>
      ) : null}
    </>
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

// a swipe this far (px) counts, any less snaps back
const SWIPE = 96;
// leaves: what is swiped goes with it, `run` once it is gone from view
type Side = { label: string; className: string; run: () => void; leaves?: boolean };
/** What a swipe sideways does something to: a permission card, a conversation. What it will do shows behind it, faded
 *  until the swipe is far enough. Always a shortcut, never the only way. `className` is the outer box, `row` names it (the list finds it by that). */
function Swipeable({
  left,
  right,
  off = false,
  row,
  className = "",
  children,
}: {
  left: Side;
  right: Side;
  off?: boolean;
  row?: string;
  className?: string;
  children: React.ReactNode;
}) {
  const [dx, setDx] = useState(0);
  const from = useRef<number | null>(null);
  const moved = useRef(false);
  const box = useRef<HTMLDivElement>(null);
  const end = (release: boolean) => {
    const side = release ? swipeChoice(dx, SWIPE) : null;
    from.current = null;
    if (!side) return setDx(0);
    const { run, leaves } = side === "right" ? right : left;
    if (leaves) return void leave(box.current, side).then(run);
    setDx(0);
    run();
  };
  const bind = {
    onPointerDown: (e: React.PointerEvent) => {
      if (off) return;
      from.current = e.clientX;
      moved.current = false;
    },
    onPointerMove: (e: React.PointerEvent) => {
      if (from.current === null) return;
      const d = e.clientX - from.current;
      if (!moved.current && Math.abs(d) < 8) return;
      if (!moved.current) e.currentTarget.setPointerCapture(e.pointerId);
      moved.current = true;
      const next = Math.max(-160, Math.min(160, d));
      if (swipeChoice(next, SWIPE) && !swipeChoice(dx, SWIPE)) buzz();
      setDx(next);
    },
    onPointerUp: () => end(true),
    onPointerCancel: () => end(false),
    // the click that ends a drag is not a tap on what was swiped
    onClickCapture: (e: React.MouseEvent) => {
      if (!moved.current) return;
      moved.current = false;
      e.stopPropagation();
      e.preventDefault();
    },
  };
  const side = dx > 0 ? right : left;
  return (
    <div ref={box} data-row={row} className={`relative overflow-hidden ${className}`}>
      {dx ? (
        <div
          aria-hidden
          className={`absolute inset-0 flex items-center px-5 font-semibold ${dx > 0 ? "justify-start" : "justify-end"} ${side.className} ${swipeChoice(dx, SWIPE) ? "" : "opacity-60"}`}
        >
          {side.label}
        </div>
      ) : null}
      <div
        {...bind}
        style={{ transform: `translateX(${dx}px)`, transition: dx ? undefined : "transform 0.2s" }}
        className="relative touch-pan-y"
      >
        {children}
      </div>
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
  if (isQuestion(card)) {
    const first = card.input.questions?.[0];
    // one single-choice question can be answered by its option right here; anything else is opened
    const chips = card.input.questions?.length === 1 && !first?.multiSelect ? (first?.options ?? []) : [];
    const choose = async (label: string) => {
      setBusy(true);
      await answerCard(card, { picked: [[label]], other: [""], notes: [""] }).catch(() => false);
      setBusy(false);
    };
    return (
      <div className="flex flex-col gap-2.5 rounded-2xl border-2 border-accent p-3.5">
        <button className="flex flex-col gap-1 text-left" onClick={() => open(card.project)}>
          {head}
          <span className="line-clamp-2 text-sm text-label">
            {t("phone.asks", { question: String(first?.question ?? "") })}
          </span>
        </button>
        <div className="flex flex-wrap gap-2">
          {chips.map(option => (
            <button
              key={option.label}
              className="min-h-11 rounded-full border border-accent bg-accent-soft px-4 text-sm font-semibold text-accent-text disabled:opacity-50"
              disabled={busy}
              onClick={() => choose(option.label)}
            >
              {option.label}
            </button>
          ))}
          <button
            className="min-h-11 rounded-full border border-separator-strong px-4 text-sm font-semibold"
            onClick={() => open(card.project)}
          >
            {t("phone.answerOpen")}
          </button>
        </div>
      </div>
    );
  }
  // a plan is read before it is approved: it opens
  if (card.tool_name === "ExitPlanMode")
    return (
      <button
        className="flex w-full items-center gap-3 rounded-2xl border-2 border-accent p-3.5 text-left"
        onClick={() => open(card.project)}
      >
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          {head}
          <span className="text-sm text-label">{t("phone.planTitle", { agent: nameOf(card.provider) })}</span>
        </div>
        <span className="text-sm font-semibold text-accent-text">{t("phone.planReview")}</span>
      </button>
    );
  return <PermissionRow card={card} head={head} />;
}

// a permission card: Deny and Allow, or a swipe
function PermissionRow({ card, head }: { card: Pending; head: React.ReactNode }) {
  const { t } = useT();
  const [busy, setBusy] = useState(false);
  const pick = async (choice: "allow" | "deny") => {
    setBusy(true);
    await answerCard(card, choice).catch(() => false);
    setBusy(false);
  };
  return (
    <Swipeable
      className="rounded-2xl"
      off={busy}
      right={{ label: t("phone.allowButton"), className: "bg-ok text-on-accent", run: () => pick("allow") }}
      left={{ label: t("phone.deny"), className: "bg-late text-on-accent", run: () => pick("deny") }}
    >
      <div className="flex flex-col gap-2.5 rounded-2xl border-2 border-accent bg-bg p-3.5">
        <button className="flex flex-col gap-2.5 text-left" onClick={() => open(card.project)}>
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
    </Swipeable>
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

/** A conversation in the list: a tap opens it, a long press offers its menu (`onHold`), a swipe to either side archives
 *  it with the undo bar, as in a mail app. One that works would be stopped by that, so its swipe asks first (the menu). */
export function ConversationRow({ row, onHold }: { row: Row; onHold: () => void }) {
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
  const archive = {
    label: t("ctx.archiveChat"),
    className: "bg-accent text-on-accent",
    leaves: !row.busy,
    run: () => (row.busy ? onHold() : closeFromList(row.key)),
  };
  return (
    <Swipeable
      row={row.key}
      left={archive}
      right={archive}
      className={row.busy ? "" : "border-b border-separator last:border-b-0"}
    >
      {/* solid under the pressed row's tint, which would let the swipe's colour through */}
      <div className="bg-bg">
        <button
          className="flex min-h-11 w-full items-center gap-3 px-1 py-2.5 text-left select-none active:bg-fill"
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
            if (!held.current) open(row.key);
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
      </div>
    </Swipeable>
  );
}
