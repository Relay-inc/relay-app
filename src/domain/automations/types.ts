// Automations as the settings keep them (settings.automations, per vault project) and as the backend lists them
// with their next run and history (src-tauri/src/automations.rs).

export type TriggerKind = "hourly" | "daily" | "weekdays" | "weekly" | "cron";
/** What happens on GitHub in the automation's repo: a workflow failed on `branch`, a review was asked of the user, an
 *  issue has `label`. */
export type EventKind = "workflow-failed" | "review-requested" | "issue-labeled";
/** When it runs: a preset at `time` (hourly at its minute, weekly on `day`, 0 Sunday), a cron line, or an event. */
export type Trigger = {
  kind: TriggerKind | EventKind;
  time: string;
  day?: number;
  cron?: string;
  branch?: string;
  label?: string;
};
/** Ask: a permission card waits in Waiting for you; edits: accept edits; full: no permission asked. */
export type Permissions = "ask" | "edits" | "full";
export type Automation = {
  id: string;
  name: string;
  on: boolean;
  prompt: string;
  trigger: Trigger;
  /** a shell command run in the repo (else the vault) before the run: exit 0 runs it, anything else skips it */
  precheck: string;
  /** the agent it runs on; without one, as every automation from before the choice, Claude Code */
  agent?: string;
  model: string;
  permissions: Permissions;
  /** minutes a missed run may be late and still run once at wake */
  grace: number;
  /** the checkout the run works in (its own worktree), "" for none */
  repo: string;
  /** the work machine whose relay-server runs it, also with this Mac closed; "" or absent for this Mac */
  machine?: string;
};
export type Result = "running" | "found" | "nothing" | "needs-you" | "failed" | "skipped" | "missed";
export type AutoRun = { at: number; result: Result; summary: string; worker: string | null; ended: number | null };
/** An automation as `automations` lists it: with its project, next run (ms, null when off or when it waits for an
 *  event), its runs newest first, and why it cannot run now ("" when it can: GitHub or its machine did not answer). */
export type Listed = Automation & { project: string; next: number | null; runs: AutoRun[]; error?: string };
