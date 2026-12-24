import { useVoiceModeStore } from "../../application/mobile/voice-mode";
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { PickKind } from "../../domain/agents/types";
import type { AnswerMode } from "../../domain/settings/accounts";
import { conversationAnswers, setConversationAnswers } from "../../application/settings/agents-page";
import { ago } from "../../domain/mobile/rules";
import { inherited, picks, setPick } from "../../application/agents/agents";
import { backCloses, pair, scanToPair, usePhoneStore } from "../../application/mobile/phone";
import { useVoiceStore } from "../../application/mobile/voice";
import { agent } from "../../shared/plugins";
import { useDerived } from "../hooks/useDerived";
import { useDismiss } from "../hooks/useDismiss";
import { useT } from "../hooks/useT";
import { Icon } from "../components/Icon";
import { dragDown, sink } from "./motion";

export const glyphOf = (provider: string | undefined) => agent(provider || "claude")?.glyph ?? "";
export const firstLine = (text: string) => text.split("\n")[0];

/** "now", "2 min", "3 h", "2 d": how long ago, in seconds since the epoch. */
export function useAgo() {
  const { t } = useT();
  return (at?: number) => {
    const { unit, n } = ago(Date.now() / 1000, at);
    if (unit === "now") return t("phone.agoNow");
    return t(unit === "min" ? "phone.agoMin" : unit === "h" ? "phone.agoHour" : "phone.agoDay", { n });
  };
}

/** A round 44pt button: the back arrow, the settings gear. */
export function RoundButton({
  label,
  onClick,
  children,
  className = "",
}: {
  label: string;
  onClick?: () => void;
  children: ReactNode;
  className?: string;
}) {
  return (
    <button
      className={`grid size-11 flex-none place-items-center rounded-full ${className}`}
      aria-label={label}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

/** The model or effort of a conversation as a pill that opens a short list: 32px of pill inside a 44px hit area. A pick
 *  is the agent's last one (the desktop's), so it holds for the next message; not while a turn runs, a switch restarts it. */
export function PickPill({ kind, chat, disabled = false }: { kind: PickKind; chat: string; disabled?: boolean }) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  useDismiss(root, open, () => setOpen(false));
  useBackCloses(open, () => setOpen(false));
  const view = useDerived(() => ({
    ...picks(kind, chat),
    seen: inherited(kind, chat) ?? "",
  }));
  const options = [
    { id: "", label: t(kind === "model" ? "composer.defaultModel" : "composer.defaultEffort") },
    ...view.list,
  ];
  const name = view.list.find(choice => choice.id === view.value)?.label ?? view.seen ?? options[0].label;
  const shown = view.value ? name : view.seen || options[0].label;
  return (
    <span ref={root} className="relative">
      <button
        className="relative inline-flex h-8 items-center gap-1 rounded-full border border-separator bg-bg px-3 text-xs font-medium text-secondary disabled:opacity-50 before:absolute before:-inset-y-1.5 before:inset-x-0 before:content-['']"
        aria-haspopup="listbox"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => setOpen(!open)}
      >
        {kind === "effort" && view.value ? t("phone.effortPill", { name: shown }) : shown}
        <Icon name="down" className="glyph size-3" />
      </button>
      {open ? (
        <div
          role="listbox"
          className="absolute bottom-full left-0 z-20 mb-2 flex min-w-44 flex-col overflow-hidden rounded-2xl border border-separator-strong bg-raised py-1 shadow-lg"
        >
          {options.map(option => (
            <button
              key={option.id}
              role="option"
              aria-selected={option.id === view.value}
              className="flex h-11 items-center justify-between gap-3 px-4 text-left text-base active:bg-fill"
              onClick={() => {
                setPick(kind, option.id);
                setOpen(false);
              }}
            >
              {option.label}
              {option.id === view.value ? <Icon name="check" className="glyph size-4 text-accent-text" /> : null}
            </button>
          ))}
        </div>
      ) : null}
    </span>
  );
}

/** How the conversation answers its own questions while nobody is there, as the Mac's "…" has it: shown once it runs
 *  (its host keeps the choice), also during a turn, which is when one walks away. `busy` only reads it again. */
export function AnswersPill({ chat, busy }: { chat: string; busy: boolean }) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const [read, setRead] = useState<{ chat: string; mode: AnswerMode; live: boolean; error: string } | null>(null);
  const root = useRef<HTMLSpanElement>(null);
  useDismiss(root, open, () => setOpen(false));
  useBackCloses(open, () => setOpen(false));
  useEffect(() => {
    let current = true;
    conversationAnswers(chat).then(
      a => current && setRead({ chat, ...a, error: "" }),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [chat, busy, open]);
  const now = read?.chat === chat ? read : null;
  if (!now?.live) return null;
  const options: { id: AnswerMode; label: string }[] = [
    { id: "", label: t("cm.answersAsk") },
    { id: "decide", label: t("cm.answersDecide") },
    { id: "recommended", label: t("cm.answersRecommended") },
    { id: "first", label: t("cm.answersFirst") },
  ];
  return (
    <span ref={root} className="relative ml-auto flex-none">
      <button
        className={`relative inline-flex h-8 items-center gap-1 whitespace-nowrap rounded-full border px-3 text-xs font-medium before:absolute before:-inset-y-1.5 before:inset-x-0 before:content-[''] ${now.mode ? "border-accent bg-accent-soft text-accent-text" : "border-separator bg-bg text-secondary"}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={t("cm.answers")}
        onClick={() => setOpen(!open)}
      >
        {now.mode ? t("cm.chipAnswers") : t("cm.answersAsk")}
        <Icon name="down" className="glyph size-3" />
      </button>
      {open ? (
        <div
          role="listbox"
          aria-label={t("cm.answers")}
          className="absolute bottom-full right-0 z-20 mb-2 flex w-64 flex-col overflow-hidden rounded-2xl border border-separator-strong bg-raised py-1 shadow-lg"
        >
          <div className="px-4 pt-2 pb-1 text-xs font-semibold text-secondary">{t("cm.answers")}</div>
          {options.map(option => (
            <button
              key={option.id}
              role="option"
              aria-selected={option.id === now.mode}
              className="flex min-h-11 items-center justify-between gap-3 px-4 py-2 text-left text-base active:bg-fill"
              onClick={() =>
                setConversationAnswers(chat, option.id).then(
                  () => {
                    setRead({ ...now, mode: option.id, error: "" });
                    setOpen(false);
                  },
                  e => setRead({ ...now, error: String(e) }),
                )
              }
            >
              {option.label}
              {option.id === now.mode ? <Icon name="check" className="glyph size-4 text-accent-text" /> : null}
            </button>
          ))}
          {now.error ? <div className="px-4 py-2 text-xs text-late">{now.error}</div> : null}
        </div>
      ) : null}
    </span>
  );
}

// Android's back button closes what is open over the screen, before it leaves the screen
function useBackCloses(open: boolean, onClose: () => void) {
  const close = useEffectEvent(onClose);
  useEffect(() => (open ? backCloses(() => close()) : undefined), [open]);
}

/** A bottom sheet over the screen: a grabber, then what the sheet shows. A drag down closes it. */
export function Sheet({ children, onClose }: { children: ReactNode; onClose: () => void }) {
  useBackCloses(true, onClose);
  const dim = useRef<HTMLDivElement>(null);
  const sheet = useRef<HTMLDivElement>(null);
  const close = useEffectEvent(onClose);
  useEffect(() => dragDown(sheet.current!, () => close()), []);
  // a layout effect: its end runs while the sheet is still on the page
  useLayoutEffect(() => {
    const el = dim.current!;
    return () => sink(el);
  }, []);
  return (
    <div ref={dim} className="phone-dim fixed inset-0 z-10 flex flex-col justify-end bg-black/40" onClick={onClose}>
      <div
        ref={sheet}
        className="phone-sheet flex max-h-full overscroll-contain flex-col gap-4 overflow-y-auto rounded-t-3xl *:shrink-0 bg-bg px-5 pt-2 pb-[max(env(safe-area-inset-bottom),2rem)]"
        onClick={e => e.stopPropagation()}
      >
        <span className="h-1.25 w-9 flex-none self-center rounded-full bg-separator-strong" />
        {children}
      </div>
    </div>
  );
}

/** Why dictation could not start or stopped, when it did not work. */
export function VoiceProblem({ className = "" }: { className?: string }) {
  const { t } = useT();
  const dictation = useVoiceStore(s => s.problem);
  const voiceMode = useVoiceModeStore(s => s.problem);
  const problem = voiceMode || dictation;
  if (!problem) return null;
  return (
    <p className={`phone-error ${className}`}>
      {problem === "permission"
        ? t("phone.voicePermission")
        : problem === "unavailable"
          ? t("phone.voiceUnavailable")
          : t("phone.voiceError", { why: problem.error })}
    </p>
  );
}

/** The small caps label above a group in a sheet or a list; `accent` for the one that needs the user. */
export const Label = ({
  children,
  accent = false,
  className = "",
}: {
  children: ReactNode;
  accent?: boolean;
  className?: string;
}) => (
  <span
    className={`text-xs font-semibold tracking-wide uppercase ${accent ? "text-accent-text" : "text-secondary"} ${className}`}
  >
    {children}
  </span>
);

/** Pairing with the laptop, from the first screen and from the machine's sheet (Pair again): scan the code, or paste the
 *  line. `quiet` for the sheet, where it is not the one thing to do. */
export function PairActions({ quiet = false }: { quiet?: boolean }) {
  const { t } = useT();
  const error = usePhoneStore(s => s.error);
  const busy = usePhoneStore(s => s.busy);
  const [line, setLine] = useState("");
  return (
    <>
      {error ? <p className="phone-error">{error}</p> : null}
      <button
        className={`inline-flex items-center justify-center gap-2.5 rounded-2xl font-semibold disabled:opacity-50 ${quiet ? "h-11 bg-fill-2" : "h-13 bg-accent text-lg text-on-accent"}`}
        disabled={busy}
        onClick={scanToPair}
      >
        {busy ? <span className="spinner" /> : <Icon name="qr" className="glyph size-5" />}
        {t(busy ? "phone.pairing" : "phone.scan")}
      </button>
      <details className="group flex flex-col">
        <summary className="flex h-11 cursor-pointer list-none items-center justify-center font-medium text-accent-text group-open:hidden">
          {t("phone.paste")}
        </summary>
        <div className="flex flex-col gap-3">
          <label className="flex flex-col gap-2">
            <span className="pl-1 text-sm text-tertiary">{t("phone.line")}</span>
            <textarea
              className="min-h-24 resize-none rounded-2xl bg-well px-4 py-3.5 font-mono text-sm break-all outline-none placeholder:text-tertiary focus:ring-3 focus:ring-accent-soft"
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              placeholder="relay://…"
              value={line}
              onChange={e => setLine(e.target.value)}
            />
          </label>
          <button
            className="h-11 rounded-2xl bg-fill-2 font-semibold disabled:opacity-50"
            disabled={busy || !line.trim()}
            onClick={() => pair(line)}
          >
            {t("phone.pair")}
          </button>
        </div>
      </details>
    </>
  );
}
