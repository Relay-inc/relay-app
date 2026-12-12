import { waitsForYou, workerName } from "../../orchestrator/rules.ts";
import type { WorkerState } from "../../orchestrator/types.ts";
import type { Key } from "../../../shared/i18n";
import { actionSet } from "./common.ts";
import type { SubjectDef } from "./types.ts";

export type WorkerAct = "open" | "hide";

const WHY: Partial<Record<WorkerState, Key>> = {
  blocked: "orch.state.blocked",
  failed: "orch.state.failed",
  silent: "orch.state.silent",
  done: "auto.result.found",
};

/** A run nobody else answers for (an automation's, a mention's until it replies in its thread) ended and needs the
 *  user: blocked, failed, or without a report (orchestrator/rules waitsForYou). The coordinator's and the pipeline's
 *  workers are not here: they report where they came from. Its id holds when it ended, so hiding it hides this end
 *  only. */
export const worker: SubjectDef<"worker", WorkerAct> = {
  kinds: { worker: { est: 5, rank: 3, icon: "agent", waits: true } },
  entries: (snap, w, now) =>
    snap.workers.filter(waitsForYou).map(worker => {
      const ended = worker.ended ?? now;
      return {
        kind: "worker",
        id: `worker:${worker.key}:${ended}`,
        at: ended,
        title: worker.title,
        where: snap.chats[worker.key]?.projectLabel || workerName(worker.key),
        why: w.t(WHY[worker.state] ?? "orch.state.blocked"),
        tone: worker.state === "blocked" || worker.state === "done" ? "soon" : "late",
        project: worker.project,
        subject: { type: "worker", worker },
      };
    }),
  actions: (_entry, _flags, w) =>
    actionSet(
      [
        { id: "open", label: w.t("orch.openWorker"), icon: "chat", key: "↵" },
        { id: "hide", label: w.t("wait.hide"), key: "⌫" },
      ],
      0,
      1,
    ),
};
