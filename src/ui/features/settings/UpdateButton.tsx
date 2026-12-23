import { useEffect, useState } from "react";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";

/** An update's button, which shows how the update goes in its own place (ui/styles/delight.css, .dl-up): with a known
 *  `pct` it shrinks to a bar and grows back once that is full, without one it has a spinner. An update that worked
 *  (`ok` when `busy` ends) says so with a check for a moment; after that the button is there only while `show`. */
export function UpdateButton({
  className,
  label,
  busyLabel,
  busy,
  ok = false,
  pct = null,
  show = true,
  disabled = false,
  title,
  onClick,
}: {
  className: string;
  label: string;
  busyLabel: string;
  busy: boolean;
  ok?: boolean;
  pct?: number | null; // null: how far it is, is not known
  show?: boolean;
  disabled?: boolean;
  title?: string;
  onClick: () => void;
}) {
  const { t } = useT();
  const [was, setWas] = useState(busy);
  const [done, setDone] = useState(false);
  if (busy !== was) {
    setWas(busy);
    setDone(!busy && ok);
  }
  useEffect(() => {
    if (!done) return;
    const timer = setTimeout(() => setDone(false), 1500);
    return () => clearTimeout(timer);
  }, [done]);
  if (!busy && !done && !show) return null;
  const state = busy ? (pct === null ? "wait" : pct < 100 ? "bar" : "full") : done ? "done" : "idle";
  return (
    <span className="relative inline-grid">
      {state === "bar" ? (
        <span
          role="progressbar"
          aria-label={busyLabel}
          aria-valuenow={pct!}
          className="absolute inset-y-0 right-26 flex items-center text-xs text-secondary tabular-nums"
        >
          {`${pct}%`}
        </span>
      ) : null}
      <button
        className={`${className} dl-up`}
        data-state={state}
        disabled={disabled || state !== "idle"}
        title={title}
        onClick={onClick}
      >
        <span className="grid place-items-center">
          {/* keeps its room in every state, so the button never gets narrower */}
          <span className={`[grid-area:1/1] ${state === "idle" ? "" : "invisible"}`}>{label}</span>
          {state === "idle" || state === "bar" ? null : (
            <span className="[grid-area:1/1] inline-flex items-center gap-1.5" aria-live="polite">
              {state === "wait" ? (
                <span className="spinner" />
              ) : (
                <Icon name="check" className="dl-wipe glyph size-3.5 flex-none stroke-2" />
              )}
              {state === "wait" ? busyLabel : t(state === "full" ? "upd.restarting" : "upd.agentDone")}
            </span>
          )}
        </span>
        {state === "bar" ? <span className="dl-up-fill" style={{ transform: `scaleX(${pct! / 100})` }} /> : null}
      </button>
    </span>
  );
}
