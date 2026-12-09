import { useState } from "react";
import type { Sub } from "../../domain/conversations/types";
import { subOfTask } from "../../domain/conversations/tasks";
import { stopTask } from "../../application/conversations/actions";
import { useConversationsStore } from "../../application/conversations/store";
import { closeAgent } from "../../application/navigation/navigation";
import { useNavigationStore } from "../../application/navigation/store";
import { AgentPage } from "../features/agents/AgentPage";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { RoundButton } from "./PhoneParts";

const NONE: Sub[] = [];

/** A subagent of the open conversation, tapped in its tasks: the desktop's agent page under a back bar, and stop while
 *  it runs. */
export function PhoneAgent({ id }: { id: string }) {
  const { t } = useT();
  const selected = useNavigationStore(s => s.selected);
  const task = useConversationsStore(s => s.tasks[selected]?.find(task => task.id === id));
  const subs = useConversationsStore(s => s.subs[selected] ?? NONE);
  const live = task ? subOfTask(task, subs) : subs.find(sub => sub.id === id);
  // the task leaves the list a few seconds after it ends: the page keeps what it last knew of it, ended
  const [kept, setKept] = useState(live);
  if (live && (live.running !== kept?.running || live.last_at !== kept?.last_at)) setKept(live);
  const agent = live ?? (kept && { ...kept, running: false });
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-none items-center gap-1 border-b border-separator px-2 pb-2">
        <RoundButton label={t("phone.back")} className="text-accent-text" onClick={closeAgent}>
          <Icon name="left" className="glyph size-5.5 stroke-2" />
        </RoundButton>
        <span className="min-w-0 flex-1 truncate text-center text-base font-semibold">{agent?.description}</span>
        {task?.status === "running" ? (
          <RoundButton label={t("subs.stop")} className="text-secondary" onClick={() => stopTask(id)}>
            <Icon name="close" className="glyph size-5 stroke-2" />
          </RoundButton>
        ) : (
          <span className="size-11 flex-none" />
        )}
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto px-4.5 py-3.5">
        <AgentPage id={id} agent={agent} />
      </div>
    </div>
  );
}
