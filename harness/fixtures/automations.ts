// Automations (fixture `automations`): as `automations` lists them (src-tauri/src/automations.rs), fictional.
import { NOW } from "./util";

const H = 3_600_000;
const D = 24 * H;
const base = {
  on: true,
  precheck: "",
  model: "",
  permissions: "ask",
  grace: 60,
  repo: "",
};

export const automations = [
  {
    ...base,
    id: "a-triage",
    project: "Northwind Portal",
    name: "Triage new issues",
    prompt: "Triage the issues opened since @last: label them, link duplicates, and report what needs me.",
    trigger: { kind: "weekdays", time: "09:00", day: 1 },
    precheck: "gh issue list --search 'created:>@last' --json number | jq -e 'length>0'",
    next: NOW + D - 0.5 * H,
    runs: [
      {
        at: NOW - 0.5 * H,
        result: "needs-you",
        summary: "One duplicate to confirm, two issues without enough detail to label.",
        worker: null,
        ended: NOW - 0.5 * H + 134_000,
      },
      { at: NOW - D - 0.5 * H, result: "skipped", summary: "Precheck: no new issues.", worker: null, ended: null },
      {
        at: NOW - 2 * D - 0.5 * H,
        result: "nothing",
        summary: "Labelled 4 issues. Nothing for you.",
        worker: null,
        ended: NOW - 2 * D - 0.5 * H + 62_000,
      },
      { at: NOW - 3 * D - 0.5 * H, result: "missed", summary: "past the 60 min grace", worker: null, ended: null },
    ],
  },
  {
    ...base,
    id: "a-deps",
    project: "Northwind Portal",
    name: "Weekly dependency check",
    prompt: "List outdated dependencies with a security advisory and open a PR for the safe updates.",
    trigger: { kind: "weekly", time: "07:00", day: 1 },
    permissions: "edits",
    next: NOW + 4 * D,
    runs: [
      {
        at: NOW - 3 * D,
        result: "found",
        summary: "Two advisories; PR opened for the safe one.",
        worker: null,
        ended: NOW - 3 * D + 380_000,
      },
    ],
  },
  {
    ...base,
    id: "a-red",
    project: "Northwind Portal",
    name: "Red workflow",
    prompt: "Find out why the workflow failed and fix it in a worktree. Report what broke it.",
    trigger: { kind: "workflow-failed", time: "", branch: "develop" },
    permissions: "edits",
    repo: "/Users/demo/code/northwind",
    machine: "a1b2c3d4e5f6",
    next: null,
    runs: [
      {
        at: NOW - 5 * H,
        result: "found",
        summary: "A test used today's date; fixed, the PR is open.",
        worker: null,
        ended: NOW - 5 * H + 412_000,
      },
    ],
  },
  {
    ...base,
    id: "a-look",
    project: "Orchard Health",
    name: "Look around",
    prompt: "Read what changed in the project notes since @last and tell me only what needs a decision.",
    trigger: { kind: "cron", time: "", cron: "0 8-20/4 * * 1-5" },
    next: NOW + 2.5 * H,
    runs: [
      {
        at: NOW - 1.5 * H,
        result: "nothing",
        summary: "No decisions open.",
        worker: null,
        ended: NOW - 1.5 * H + 41_000,
      },
    ],
  },
  {
    ...base,
    id: "a-memory",
    project: "Beacon Billing",
    name: "Invoice export check",
    prompt: "Check last night's invoice export for rows without a VAT number.",
    trigger: { kind: "daily", time: "06:30", day: 1 },
    on: false,
    next: null,
    runs: [
      {
        at: NOW - 2 * D,
        result: "failed",
        summary: "The export folder was not there.",
        worker: null,
        ended: NOW - 2 * D + 12_000,
      },
    ],
  },
];
