import { useEffect, useState } from "react";
import { agent } from "../../../shared/plugins";
import { formatDuration, turnSince } from "../../../domain/conversations/rules";
import { useConversationsStore } from "../../../application/conversations/store";
import { useNavigationStore } from "../../../application/navigation/store";
import { chatAgent } from "../../../application/agents/agents";
import {
  clearHeld,
  editHeld,
  removeHeld,
  sendAllHeld,
  sendHeldNow,
  stopChat,
} from "../../../application/conversations/actions";
import { useT } from "../../hooks/useT";
import { Icon } from "../../components/Icon";

// the agent's display name for the open conversation
const useAgentName = (key: string) => {
  const id = chatAgent(key);
  return agent(id)?.name ?? id;
};

/** Tells a screen reader that a turn started and that it ended. Always in the page: a region that comes with its text
 *  is not read. */
export function TurnStatus() {
  const { t } = useT();
  const key = useNavigationStore(s => s.selected);
  const busy = useConversationsStore(s => s.status[key] === "busy");
  const agent = useAgentName(key);
  // the conversation seen working: only that one ends, another one opened meanwhile says nothing
  const [worked, setWorked] = useState("");
  if (busy ? worked !== key : worked && worked !== key) setWorked(busy ? key : "");
  return (
    <span className="sr-only" role="status">
      {busy ? t("work.working", { agent }) : worked === key ? t("work.ended", { agent }) : ""}
    </span>
  );
}

/** The line above the composer while a turn runs: who works and for how long, and the discreet Stop. `phone`: the Stop
 *  is an icon in a 44px tap target. */
export function WorkingRow({ phone = false, className = "" }: { phone?: boolean; className?: string }) {
  const { t } = useT();
  const key = useNavigationStore(s => s.selected);
  const busy = useConversationsStore(s => s.status[key] === "busy");
  const since = useConversationsStore(s => (s.status[key] === "busy" ? turnSince(s.messages[key]) : undefined));
  const name = useAgentName(key);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!busy) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [busy]);
  if (!busy) return null;
  return (
    <div className={`flex items-center gap-2 text-xs text-secondary ${className}`}>
      <span className="spinner" />
      <span className="truncate tabular-nums">
        {[t("work.working", { agent: name }), since ? formatDuration((now - since) / 1000) : ""]
          .filter(Boolean)
          .join(" · ")}
      </span>
      {phone ? (
        <button
          className="group -my-2 -mr-2 ml-auto grid size-11 flex-none place-items-center border-0 bg-transparent"
          aria-label={t("phone.stop")}
          onClick={() => void stopChat()}
        >
          <span className="grid size-6.5 place-items-center rounded-full border border-separator-strong">
            <span className="size-2 rounded-[2px] bg-tertiary" />
          </span>
        </button>
      ) : (
        <button
          className="ml-auto flex h-6 items-center gap-1 rounded-md border-0 bg-transparent px-1.5 text-xs text-tertiary hover:bg-fill-2"
          title={t("work.stopHelp")}
          onClick={() => void stopChat()}
        >
          <Icon name="stop" className="size-2.5" />
          {t("wait.stop")}
        </button>
      )}
    </div>
  );
}

/** The messages held while a turn runs, stacked on top of the composer card: sent when the turn ends, or (after a stop)
 *  kept until the user sends or clears them. `phone`: tapping the text edits it, and every target is 44px. */
export function QueueStack({ phone = false }: { phone?: boolean }) {
  const { t } = useT();
  const key = useNavigationStore(s => s.selected);
  const held = useConversationsStore(s => s.held[key]);
  const busy = useConversationsStore(s => s.status[key] === "busy");
  const name = useAgentName(key);
  if (!held?.length) return null;
  const pill = "rounded-full border-0 bg-accent-soft text-xs font-medium text-accent-text";
  const icon = `grid ${phone ? "size-11" : "size-6"} flex-none place-items-center rounded-md border-0 bg-transparent text-secondary hover:bg-fill-2 hover:text-label`;
  return (
    // bleeds over the card's padding to sit flush at its top edge
    <div
      className={`overflow-hidden border-b border-separator bg-well ${phone ? "rounded-t-[calc(1.5rem-1px)] pb-1" : "-mt-3 -mr-3 -ml-3.5 mb-2.5 rounded-t-[13px] pb-0.5"}`}
    >
      <div
        className={`flex items-center gap-2 pr-1.5 text-[11px] font-semibold text-secondary ${phone ? "pt-2.5 pl-4" : "min-h-7 pt-1 pl-3.5"}`}
      >
        <span className="min-w-0 flex-1 truncate">
          {busy
            ? t(phone ? "queue.labelPhone" : "queue.label", { n: held.length, agent: name })
            : held.some(item => item.wait)
              ? t("queue.unsent")
              : t("queue.stopped", { agent: name })}
        </span>
        {busy || phone ? null : (
          <>
            <button className={`${pill} h-6 px-2.5`} onClick={sendAllHeld}>
              {t("queue.send")}
            </button>
            <button
              className="h-6 rounded-full border-0 bg-transparent px-2.5 text-xs text-secondary hover:bg-fill-2"
              onClick={clearHeld}
            >
              {t("queue.clear")}
            </button>
          </>
        )}
      </div>
      <ul className="m-0 list-none p-0">
        {held.map((item, i) => {
          const text = item.text.replace(/\s+/g, " ").trim() || t("queue.attachment");
          return (
            <li
              key={i}
              className={`flex items-center gap-1.5 ${i ? "border-t border-separator" : ""} ${phone ? "min-h-12 pr-1 pl-4" : "min-h-9 pr-1.5 pl-3.5"}`}
            >
              {phone ? (
                <button
                  className="min-h-11 min-w-0 flex-1 truncate border-0 bg-transparent p-0 text-left text-[15px] text-label"
                  onClick={() => editHeld(i)}
                >
                  {text}
                </button>
              ) : (
                <span className="min-w-0 flex-1 truncate text-sm">{text}</span>
              )}
              {busy && item.wait ? (
                <span className="flex-none text-xs font-medium text-late">{t("queue.notSent")}</span>
              ) : null}
              {busy ? (
                <button
                  className={`${pill} ${phone ? "min-h-11 bg-transparent px-1" : "h-6 px-2.5"}`}
                  onClick={() => void sendHeldNow(i)}
                >
                  {phone ? (
                    <span className="rounded-full bg-accent-soft px-3 py-1.5 text-[13px] font-semibold">
                      {t("queue.sendNow")}
                    </span>
                  ) : (
                    t("queue.sendNow")
                  )}
                </button>
              ) : null}
              {phone ? null : (
                <button
                  className={icon}
                  title={t("queue.edit")}
                  aria-label={t("queue.edit")}
                  onClick={() => editHeld(i)}
                >
                  <Icon name="edit" className="glyph size-3.5" />
                </button>
              )}
              <button
                className={icon}
                title={t("queue.remove")}
                aria-label={t("queue.remove")}
                onClick={() => removeHeld(i)}
              >
                <Icon name="close" className="glyph size-3.5" />
              </button>
            </li>
          );
        })}
      </ul>
      {phone && !busy ? (
        <div className="flex gap-2 px-3 pt-1 pb-2">
          <button
            className="h-11 flex-1 rounded-xl border-0 bg-accent text-[15px] font-semibold text-white"
            onClick={sendAllHeld}
          >
            {t("queue.send")}
          </button>
          <button
            className="h-11 flex-1 rounded-xl border border-separator-strong bg-raised text-[15px] text-label"
            onClick={clearHeld}
          >
            {t("queue.clear")}
          </button>
        </div>
      ) : null}
    </div>
  );
}
