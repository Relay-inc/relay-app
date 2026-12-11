import { useNavigationStore } from "../../../application/navigation/store";
import { useOrchestratorStore } from "../../../application/orchestrator/store";
import { openSlackThread, setSlackPost } from "../../../application/orchestrator/orchestrator";
import { slackAsk } from "../../../domain/orchestrator/rules";
import { useT } from "../../hooks/useT";
import { strip } from "./layout";

/** Above the composer of a conversation that answers a Slack thread: who asked where, a link back to the thread, and
 *  whether the end of a turn is posted there. Off, the user steers it here without the asker seeing. */
export function SlackBar({ className }: { className: string }) {
  const { t } = useT();
  const selected = useNavigationStore(s => s.selected);
  const ask = useOrchestratorStore(s => slackAsk(s.workers[selected]));
  if (!ask) return null;
  const where =
    ask.source === "github" || ask.source === "linear"
      ? t("slack.onIssue", { issue: ask.channelName || ask.thread })
      : ask.dm
        ? t("slack.inDm")
        : t("slack.inChannel", { channel: ask.channelName || ask.channel });
  return (
    <div className={className}>
      <div className={`${strip} border border-separator bg-fill`} data-slack-bar>
        <span className="min-w-0 truncate">{t("slack.askedBy", { name: ask.name, where })}</span>
        <button className="btn" onClick={() => openSlackThread(ask.link)}>
          {t("slack.openThread")}
        </button>
        <span className="flex-1"></span>
        <label className="flex flex-none items-center gap-1.5 text-secondary">
          <input
            type="checkbox"
            checked={ask.post !== false}
            onChange={e => setSlackPost(selected, e.target.checked)}
          />
          {t("slack.post")}
        </label>
      </div>
    </div>
  );
}
