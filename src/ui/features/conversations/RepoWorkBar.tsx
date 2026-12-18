import { useConversationsStore } from "../../../application/conversations/store";
import { useNavigationStore } from "../../../application/navigation/store";
import { answerRepoWork } from "../../../application/conversations/actions";
import { useT } from "../../hooks/useT";
import { Html } from "../../components/Html";
import { strip } from "./layout";

/** Under the log of a conversation that was to move from a machine back to this Mac while a repo of its project has
 *  work there that is not pushed: push it to the machine's branch and move, move anyway, or stay. The other way
 *  (`here`), the same for its checkouts on this Mac, pushed to this Mac's branches. */
export function RepoWorkBar({ className }: { className: string }) {
  const { t, th, tnh } = useT();
  const selected = useNavigationStore(s => s.selected);
  const work = useConversationsStore(s => s.repoWork[selected]);
  if (!work) return null;
  const more = work.more ?? 0;
  const what = !work.here
    ? th("move.repoWork", { repo: work.repo, machine: work.machine })
    : more
      ? tnh("move.repoWorkHereMore", more, { repo: work.repo })
      : th("move.repoWorkHere", { repo: work.repo });
  return (
    <div className={className}>
      <div className={`${strip} border border-separator bg-fill`}>
        <Html html={what} />
        <span className="flex-1"></span>
        <button className="btn shrink-0 whitespace-nowrap" disabled={work.busy} onClick={() => answerRepoWork(null)}>
          {t("move.repoCancel")}
        </button>
        <button className="btn shrink-0 whitespace-nowrap" disabled={work.busy} onClick={() => answerRepoWork("move")}>
          {t("move.repoAnyway")}
        </button>
        <button
          className="btn btn-primary shrink-0 whitespace-nowrap"
          disabled={work.busy}
          onClick={() => answerRepoWork("push")}
        >
          {more ? t("move.repoPushAll") : t("move.repoPush", { branch: work.branch })}
        </button>
      </div>
    </div>
  );
}
