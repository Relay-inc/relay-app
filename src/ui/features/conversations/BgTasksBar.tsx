import { useConversationsStore } from "../../../application/conversations/store";
import { useNavigationStore } from "../../../application/navigation/store";
import { answerBgTasks } from "../../../application/conversations/actions";
import { useT } from "../../hooks/useT";
import { Html } from "../../components/Html";
import { strip } from "./layout";

/** Under the log of a conversation that was to move while background tasks (subagents, shells) still run: moving
 *  stops them, so wait for them, or stop them and move. */
export function BgTasksBar({ className }: { className: string }) {
  const { t, tnh } = useT();
  const selected = useNavigationStore(s => s.selected);
  const bg = useConversationsStore(s => s.bgTasks[selected]);
  if (!bg) return null;
  const list = bg.tasks.slice(0, 3).join(", ") + (bg.tasks.length > 3 ? ", …" : "");
  return (
    <div className={className}>
      <div className={`${strip} border border-separator bg-fill`}>
        <Html html={tnh("move.tasks", bg.count, { list })} />
        <span className="flex-1"></span>
        <button className="btn" disabled={bg.busy} onClick={() => answerBgTasks(false)}>
          {t("move.tasksWait")}
        </button>
        <button className="btn btn-primary" disabled={bg.busy} onClick={() => answerBgTasks(true)}>
          {t("move.tasksStop")}
        </button>
      </div>
    </div>
  );
}
