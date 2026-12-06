import { useRef, useState, type ReactNode } from "react";
import type { PickKind } from "../../domain/agents/types";
import { ago } from "../../domain/mobile/rules";
import { inherited, picks, setPick } from "../../application/agents/agents";
import { agent } from "../../shared/plugins";
import { useDerived } from "../hooks/useDerived";
import { useDismiss } from "../hooks/useDismiss";
import { useT } from "../hooks/useT";
import { Icon } from "../components/Icon";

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

/** A bottom sheet over the screen: a grabber, then what the sheet shows. */
export function Sheet({ children, onClose }: { children: ReactNode; onClose: () => void }) {
  return (
    <div className="fixed inset-0 z-10 flex flex-col justify-end bg-black/40" onClick={onClose}>
      <div
        className="flex max-h-full flex-col gap-4 overflow-y-auto rounded-t-3xl bg-bg px-5 pt-2 pb-[max(env(safe-area-inset-bottom),2rem)]"
        onClick={e => e.stopPropagation()}
      >
        <span className="h-1.25 w-9 flex-none self-center rounded-full bg-separator-strong" />
        {children}
      </div>
    </div>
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
