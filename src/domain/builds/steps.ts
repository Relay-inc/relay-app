// The steps of a build (Buddy actions, Cloud Build steps) and what the Builds tab makes of them: a state per step, the
// current one, the parallel groups, durations. Pure; application/buddy and application/cloudbuild read the answers.

/** done, running, failed, pending (not started yet), skipped (stopped, cancelled or never run). */
export type StepState = "done" | "running" | "failed" | "pending" | "skipped";
/** One step: `id` is Cloud Build's step id (or "" for Buddy), `mono` marks names that are commands or step ids,
 *  `waitFor` is Cloud Build's list of step ids it waits on; started and finished are ISO or "". */
export type Step = { name: string; state: StepState; started: string; finished: string; waitFor: string[]; id: string; mono: boolean };
/** A step as the list shows it: `notRun` after a failure or a stopped build, `waits` the ids a pending step waits on,
 *  `group` the parallel group (same number, 0 = none), `secs` the duration so far or null. */
export type Row = Step & { notRun: boolean; waits: string[]; group: number; secs: number | null };

/** Cloud Build's step status: QUEUED and PENDING are pending, CANCELLED and EXPIRED skipped, the failures failed. */
export const cloudStateOf = (status: unknown): StepState =>
  status === "SUCCESS"
    ? "done"
    : status === "WORKING"
      ? "running"
      : status === "FAILURE" || status === "INTERNAL_ERROR" || status === "TIMEOUT"
        ? "failed"
        : status === "CANCELLED" || status === "EXPIRED"
          ? "skipped"
          : "pending";

/** Buddy's action status: WAITING_FOR_* and ENQUEUED are pending, SKIPPED, NOT_EXECUTED and TERMINATED skipped. */
export const buddyStateOf = (status: unknown): StepState =>
  status === "SUCCESSFUL"
    ? "done"
    : status === "INPROGRESS" || status === "TERMINATING"
      ? "running"
      : status === "FAILED"
        ? "failed"
        : status === "SKIPPED" || status === "NOT_EXECUTED" || status === "TERMINATED"
          ? "skipped"
          : "pending";

const ms = (iso: string) => (iso ? Date.parse(iso) : NaN);

/** Seconds from start to finish, or to `now` while it runs; null when it has not started. */
export const secsOf = (started: string, finished: string, now: number): number | null => {
  const a = ms(started);
  if (Number.isNaN(a)) return null;
  const b = ms(finished);
  return Math.max(0, Math.round(((Number.isNaN(b) ? now : b) - a) / 1000));
};
/** 187 → "3:07", 3725 → "1:02:05". */
export const clock = (secs: number) => {
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = String(secs % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
};

/** The steps as rows. A step still pending when the build is over, or after a failed one, did not run. Steps that run
 *  side by side form a group: next to each other with the same `waitFor` ids, or the later one starting before the
 *  earlier one finished. */
export const rowsOf = (steps: Step[], busy: boolean, now: number): Row[] => {
  const failed = steps.some(s => s.state === "failed");
  const together = (i: number) => {
    const a = steps[i - 1];
    const b = steps[i];
    if (!a || !b) return false;
    const overlap = !!a.started && !!b.started && ms(b.started) < (ms(a.finished) || now);
    return (b.waitFor.length > 0 && b.waitFor.join() === a.waitFor.join()) || overlap;
  };
  let group = 0;
  return steps.map((s, i): Row => {
    const inGroup = together(i) || together(i + 1);
    if (inGroup && !together(i)) group += 1;
    const notRun = (s.state === "pending" && (failed || !busy)) || s.state === "skipped";
    return {
      ...s,
      state: notRun ? "skipped" : s.state,
      notRun,
      waits: s.state === "pending" && !notRun ? s.waitFor.filter(w => w !== "-") : [],
      group: inGroup ? group : 0,
      secs: secsOf(s.started, s.finished, now),
    };
  });
};

/** The step a running build is at: 1-based number, total and the step; null when nothing runs or waits. */
export const currentOf = (steps: Step[]): { n: number; total: number; step: Step } | null => {
  const i = steps.findIndex(s => s.state === "running");
  const j = i >= 0 ? i : steps.findIndex(s => s.state === "pending");
  return j >= 0 ? { n: j + 1, total: steps.length, step: steps[j] } : null;
};
/** The step a failed build stopped at (1-based), or the last one reached; 0 without steps. */
export const reachedOf = (steps: Step[]): number => {
  const i = steps.findIndex(s => s.state === "failed");
  if (i >= 0) return i + 1;
  const last = steps.map(s => s.state).findLastIndex(s => s === "done" || s === "running");
  return last + 1;
};
