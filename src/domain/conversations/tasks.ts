import type { BackgroundTask } from "../agents/types";
import type { BgTask, Sub } from "./types";

/** How long a finished task stays in the list with its result (ms). */
export const TASK_LINGER = 8000;

/** The tasks after Claude Code's list changed: its set replaces the running ones (a task already known keeps its start
 *  and progress), and a task that ended stays a few seconds with its result. */
export function applyTasks(known: BgTask[] = [], listed: BackgroundTask[], now: number): BgTask[] {
  const old = new Map(known.map(task => [task.id, task]));
  const live = listed.map((t): BgTask => {
    // a subagent resumed with SendMessage is listed again under its id with a new run: that one runs, from now
    const k = t.run && old.get(t.id)?.run && old.get(t.id)?.run !== t.run ? undefined : old.get(t.id);
    // one that already ended keeps its result while the set still lists it
    if (k && k.status !== "running") return k;
    return {
      ...k,
      id: t.id,
      kind: t.kind,
      agent: t.agent ?? undefined,
      description: t.description,
      ...(t.run ? { run: t.run } : {}),
      since: k?.since ?? now,
      status: "running",
    };
  });
  const ids = new Set(listed.map(t => t.id));
  const lingering = known.filter(t => t.status !== "running" && !ids.has(t.id) && now - (t.end ?? now) < TASK_LINGER);
  return [...live, ...lingering];
}

/** A task ended: its state and when, kept in the list for a few seconds. */
export function endTask(tasks: BgTask[] = [], id: string, status: BgTask["status"], now: number): BgTask[] {
  return tasks.map(t => (t.id === id && t.status === "running" ? { ...t, status, end: now } : t));
}

/** The running tasks and the ones that ended a moment ago, subagents included: the phone's list, which has no agents
 *  list of its own. */
export const liveTasks = (tasks: BgTask[], now: number) =>
  tasks.filter(t => t.status === "running" || now - (t.end ?? 0) < TASK_LINGER);

/** What the desktop's list shows at `now`: the live tasks but subagents, the conversation's agents list shows them. */
export const shownTasks = (tasks: BgTask[], now: number) => liveTasks(tasks, now).filter(t => t.kind !== "local_agent");

/** Whether a subagent or background command still runs: the conversation works on after its turn ended. */
export const anyRunning = (tasks: BgTask[] | undefined) => !!tasks?.some(t => t.status === "running");

/** The subagent a background task is: Claude Code lists a subagent under its agent id, the id of its transcript and of
 *  its entry in the conversation's `subs`. That entry when there is one, else one made from the task (the phone, whose
 *  store lists no subagents). */
export function subOfTask(task: BgTask, subs: Sub[] = []): Sub {
  return (
    subs.find(sub => sub.id === task.id) ?? {
      id: task.id,
      description: task.description,
      agentType: task.agent,
      running: task.status === "running",
      started_at: new Date(task.since).toISOString(),
      last_at: new Date(task.end ?? task.since).toISOString(),
    }
  );
}
