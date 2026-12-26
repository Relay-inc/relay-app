import { ciOf, type Ci } from "../pipeline/strip.ts";
import type { PrCheck } from "../pipeline/types.ts";

// The Work tab and the PR review screen of the phone: what the Mac's board pipelines look like (`Work`), as the Mac
// publishes it to the relay-server (application/pipeline/phone-work.ts) and the phone reads it. Plain data, kept small:
// a pipeline's lanes, and the PRs waiting for review with their diffs cut short.

/** A ticket that needs a person (`ticket`: what the commands name it by, its agent's key or its number). */
export type WorkNeed = {
  ticket: string;
  kind: "ask" | "plan" | "failed" | "moved";
  ref: string;
  title: string;
  url: string;
  question: string;
  options: string[];
};
/** A running agent: its phase (build, Relay's checks, Relay's review), steps done of its plan and the step it is on. */
export type WorkAgent = {
  ticket: string;
  ref: string;
  title: string;
  phase: "build" | "checks" | "review";
  done: number;
  total: number;
  note: string;
  stuck: boolean;
};
export type WorkTicket = { ref: string; title: string; url: string };
/** A ticket whose PRs wait for review (`prs`: their ids in `Work.prs`). */
export type WorkReview = WorkTicket & { prs: string[] };
export type WorkProject = {
  project: string;
  name: string;
  /** paused from its own pause, `all`: from the app-wide pause */
  paused: boolean;
  all: boolean;
  running: number;
  parallel: number;
  /** tickets per stage; done: merged in the last 7 days */
  counts: { next: number; building: number; review: number; done: number };
  need: WorkNeed[];
  agents: WorkAgent[];
  review: WorkReview[];
  next: WorkTicket[];
  ignored: { id: string; ref: string; title: string }[];
};
export type WorkFile = { path: string; additions: number; deletions: number; patch: string; cut: boolean };
/** A pipeline's PR with what the review screen shows. `security`: the checks named like a scanner's; `criteria`: Relay's
 *  own checks ran on it and passed (its description says so); `head`: the commit the diff is of (none from an older
 *  Mac); `notes`: the automatic review's notes. */
export type WorkPr = {
  id: string;
  number: number;
  repo: string;
  url: string;
  title: string;
  head?: string;
  project: string;
  ticket: WorkTicket;
  ci: Ci;
  security: Ci;
  criteria: boolean;
  draft: boolean;
  conflicts: boolean;
  additions: number;
  deletions: number;
  files: number;
  summary: string;
  notes: string;
  diff: WorkFile[];
};
export type Work = { projects: WorkProject[]; prs: WorkPr[] };

/** A PR's id in `Work.prs`: `owner/repo#12`. */
export const prId = (repo: string, number: number) => `${repo}#${number}`;
/** A PR url as repo and number, null for anything else (the snapshot only lists GitHub PRs). */
export function prOf(url: string) {
  const m = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/pull\/(\d+)\/?$/.exec(url);
  return m ? { repo: m[1], number: Number(m[2]) } : null;
}

const SCANNER = /security|aikido|snyk|codeql|trivy|semgrep|sast|secret|vulnerab/i;
/** A PR's check rollup as two words: the scanners' checks (by name) and everything else. */
export function checksOf(contexts: (PrCheck & { name?: string; context?: string })[] | null | undefined) {
  const named = (c: { name?: string; context?: string }) => SCANNER.test(c.name ?? c.context ?? "");
  const all = contexts ?? [];
  return { ci: ciOf(all.filter(c => !named(c))), security: ciOf(all.filter(named)) };
}

/** Approve and merge is offered when nothing is red or unfinished and GitHub sees no conflict; `security` may be none
 *  (no scanner on the repo). The Mac checks it again, from GitHub, before it merges. */
export const canMerge = (pr: Pick<WorkPr, "ci" | "security" | "draft" | "conflicts">) =>
  pr.ci === "passed" && pr.security !== "failed" && pr.security !== "running" && !pr.draft && !pr.conflicts;

const PER_FILE = 12_000;
const PER_PR = 90_000;
const MAX_FILES = 40;
/** A PR's files with their patches cut to what a phone shows: a patch past PER_FILE characters at a line end, all of
 *  them past PER_PR together, at most MAX_FILES files (the rest are only in the file count). */
export function capDiff(
  files: { path: string; additions: number; deletions: number; patch?: string | null }[],
): WorkFile[] {
  let room = PER_PR;
  return files.slice(0, MAX_FILES).map(f => {
    const patch = f.patch ?? "";
    const limit = Math.max(0, Math.min(PER_FILE, room));
    const cut = patch.length > limit;
    const kept = cut ? patch.slice(0, limit).replace(/\n[^\n]*$/, "") : patch;
    room -= kept.length;
    return { path: f.path, additions: f.additions, deletions: f.deletions, patch: kept, cut };
  });
}

/** What the agent said it did, in the words of the PR: the description up to the line Relay adds (the ticket's link). */
export const summaryOf = (summary: string | undefined, body: string | undefined) =>
  (summary?.trim() || (body ?? "").split(/\n\nTicket: /)[0].trim()).slice(0, 1500);

/** The pipeline the Work tab shows: the one picked, else the first. */
export const projectIn = (work: Work | null, picked: string) =>
  work?.projects.find(p => p.project === picked) ?? work?.projects[0];
/** What waits on the user across all pipelines, for the tab's badge: tickets that need a person and PRs to review. */
export const waitingIn = (work: Work | null) =>
  work ? work.projects.reduce((n, p) => n + p.need.length, 0) + work.prs.length : 0;
/** A PR's stage progress as a fraction, 0 to 1. */
export const fraction = (a: { done: number; total: number }) => (a.total > 0 ? Math.min(1, a.done / a.total) : 0);
/** What a snapshot's PR line reads: `repo` without its owner, and the number. */
export const shortPr = (pr: Pick<WorkPr, "repo" | "number">) => `${pr.repo.split("/")[1] ?? pr.repo} #${pr.number}`;
