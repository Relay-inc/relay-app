import { useEffect, useState } from "react";
import { useT } from "../../hooks/useT";
import { formatDuration, quietFor } from "../../../domain/conversations/rules";
import "../../styles/conversations.css";

/** How long the line says the output came back (ms). */
const BACK_MS = 4000;

/** The agent is busy: the done line's divider with an accent band flowing along it towards what it is doing, so the
 *  turn ends where it ran. `label` is read out by assistive technology. `since`: when the turn started (ms), counted up
 *  every second next to the text. `heard`: when the agent last sent anything (ms); after QUIET_AFTER seconds without
 *  output the line turns amber and says for how long, and when output comes again it says after how long, for a moment.
 *  `alert`: amber regardless (the machine it runs on is offline). */
export function Working({
  text = "",
  label = "",
  since,
  heard,
  alert = false,
}: {
  text?: string;
  label?: string;
  since?: number;
  heard?: number;
  alert?: boolean;
}) {
  const { t } = useT();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!since && !heard) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [since, heard]);
  const quiet = quietFor(now, heard);
  // output again after a quiet spell seen here: how long it was, until BACK_MS after it came
  const [prevHeard, setPrevHeard] = useState(heard);
  const [back, setBack] = useState({ d: 0, at: 0 });
  if (heard !== prevHeard) {
    setPrevHeard(heard);
    setBack({ d: heard && prevHeard ? quietFor(heard, prevHeard) : 0, at: heard ?? 0 });
  }
  const backFor = back.d && now - back.at < BACK_MS ? back.d : 0;
  return (
    <div
      className={`relay-working flex items-center gap-2.5 text-xs ${quiet || alert ? "text-soon" : "text-tertiary"}`}
      role={label ? "status" : undefined}
      aria-label={label || undefined}
    >
      <span className="flow flex-1 h-px"></span>
      {backFor ? (
        <span className="dl-rise max-w-[70%] min-w-0 truncate">{t("work.back", { d: formatDuration(backFor) })}</span>
      ) : (
        <span className="dots max-w-[70%] min-w-0 truncate [&_code]:font-mono [&_code]:text-[11px]">
          {text || t("bar.working")}
        </span>
      )}
      {since ? <span className="tabular-nums">{formatDuration((now - since) / 1000)}</span> : null}
      {quiet ? <span className="tabular-nums">{t("work.quiet", { d: formatDuration(quiet) })}</span> : null}
      <span className="flow rev flex-1 h-px"></span>
    </div>
  );
}
