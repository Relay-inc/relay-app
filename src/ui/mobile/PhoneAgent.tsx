import { useEffect, useRef, useState } from "react";
import type { Sub } from "../../domain/conversations/types";
import { subOfTask } from "../../domain/conversations/tasks";
import { useConversationsStore } from "../../application/conversations/store";
import { slide } from "../../application/motion";
import { showAgent } from "../../application/navigation/navigation";
import { useNavigationStore } from "../../application/navigation/store";
import { stopPhoneTask, usePhoneStore } from "../../application/mobile/phone";
import { AgentPage } from "../features/agents/AgentPage";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { RoundButton } from "./PhoneParts";

const NONE: Sub[] = [];

/** A subagent of the open conversation, tapped in its tasks: the desktop's agent page under a back bar, and stop while
 *  it runs. It lies over the conversation; its title takes the focus, and back gives it to the task's row again. */
export function PhoneAgent({ id }: { id: string }) {
  const { t } = useT();
  const selected = useNavigationStore(s => s.selected);
  const task = useConversationsStore(s => s.tasks[selected]?.find(task => task.id === id));
  const subs = useConversationsStore(s => s.subs[selected] ?? NONE);
  const failure = usePhoneStore(s => (s.failure?.key === selected ? s.failure.text : ""));
  const live = task ? subOfTask(task, subs) : subs.find(sub => sub.id === id);
  // the task leaves the list a few seconds after it ends: the page keeps what it last knew of it, ended
  const [kept, setKept] = useState(live);
  if (live && (live.running !== kept?.running || live.last_at !== kept?.last_at)) setKept(live);
  const agent = live ?? (kept && { ...kept, running: false });
  const title = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    title.current?.focus();
    return () => document.querySelector<HTMLElement>(`[data-task="${CSS.escape(id)}"]`)?.focus();
  }, [id]);
  return (
    <div className="absolute inset-0 z-10 flex flex-col bg-bg">
      <header className="flex flex-none items-center gap-1 border-b border-separator px-2 pb-2">
        <RoundButton
          label={t("phone.back")}
          className="text-accent-text"
          onClick={() => slide("back", () => showAgent(""))}
        >
          <Icon name="left" className="glyph size-5.5 stroke-2" />
        </RoundButton>
        <h1
          ref={title}
          tabIndex={-1}
          className="min-w-0 flex-1 truncate text-center text-base font-semibold outline-none"
        >
          {agent?.description}
        </h1>
        {task?.status === "running" ? (
          <RoundButton
            label={t("subs.stop", { description: task.description })}
            className="text-secondary"
            onClick={() => stopPhoneTask(id)}
          >
            <Icon name="close" className="glyph size-5 stroke-2" />
          </RoundButton>
        ) : (
          <span className="size-11 flex-none" />
        )}
      </header>
      {failure ? <p className="phone-error mx-3 mt-2 flex-none">{failure}</p> : null}
      <div className="min-h-0 flex-1 overflow-y-auto px-4.5 py-3.5">
        <AgentPage id={id} agent={agent} />
      </div>
    </div>
  );
}
