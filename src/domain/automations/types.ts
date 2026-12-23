// Automations as the settings keep them (settings.automations, per vault project) and as the backend lists them
// with their next run and history (src-tauri/src/automations.rs).

export type TriggerKind = "hourly" | "daily" | "weekdays" | "weekly" | "cron";
/** When it runs: a preset at `time` (hourly at its minute, weekly on `day`, 0 Sunday), or a cron line. */
export type Trigger = { kind: TriggerKind; time: string; day?: number; cron?: string };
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
};
export type Result = "running" | "found" | "nothing" | "needs-you" | "failed" | "skipped" | "missed";
export type AutoRun = { at: number; result: Result; summary: string; worker: string | null; ended: number | null };
/** An automation as `automations` lists it: with its project, next run (ms, null when off) and runs newest first. */
export type Listed = Automation & { project: string; next: number | null; runs: AutoRun[] };
