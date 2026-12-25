import { said, textOf, type RelayCall } from "../conversations/relay.ts";
import { canMerge, capDiff, checksOf as ciOf } from "../mobile/work.ts";
import { inPatch, parsePatch, type Side } from "./diff.ts";
import { actorName, checksOf, contextsOf, conversationOf, requestedReviewers } from "./rules.ts";
import type { PR, PrDetail, PRs } from "./types";

// What an agent gets of the user's pull requests through the `relay` command (commands/window.json), and what it may
// ask to post or merge. Only those of the user's projects and the ones in their lists, not all their GitHub login reads.

type Args = RelayCall["args"];
type File = { path: string; status: string; additions: number; deletions: number; patch?: string | null };
const MAX = 6000; // characters of one description or comment
const cut = (text = "") => (text.length > MAX ? `${text.slice(0, MAX)}\n[cut: ${text.length} characters]` : text);

export type Ref = { repo: string; number: number };
/** The pull request a call names: in a repo of a project, or in the user's lists. */
export function prFor(args: Args, repos: Record<string, string[]>, list: PRs | null): Ref {
  const repo = textOf(args, "repo");
  const number = Number(textOf(args, "number"));
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo) || !Number.isInteger(number) || number < 1)
    throw new Error("repo is owner/name and number the pull request's");
  const same = (other: string) => other.toLowerCase() === repo.toLowerCase();
  const listed = [...(list?.mine ?? []), ...(list?.review ?? [])].some(pr => same(pr.repo) && pr.number === number);
  if (!listed && !Object.values(repos).flat().some(same))
    throw new Error(`${repo} is linked to no project and #${number} is not in pr.list`);
  return { repo, number };
}

export function listPrs(list: PRs, project: string | null, label: (project: string) => string) {
  const rows = (prs: PR[]) =>
    prs
      .filter(pr => !project || pr.project === project)
      .map(({ repo, number, title, url, author, branch, draft, updated, review, ci, project }) => ({
        repo,
        number,
        title,
        url,
        author,
        branch,
        draft,
        updated,
        review,
        checks: ci,
        project: project && label(project),
      }));
  return { waiting_for_your_review: rows(list.review), yours: rows(list.mine) };
}

/** Why GitHub or Relay would not merge it now, "" when nothing is in the way. */
export function mergeStop(pr: PrDetail) {
  if (pr.state !== "OPEN") return `it is ${(pr.state ?? "not open").toLowerCase()}`;
  if (pr.isDraft) return "it is a draft";
  if (pr.mergeable === "CONFLICTING") return "it has conflicts";
  // GitHub's word on all of them too: the answer holds the first 50 checks
  const all = pr.commits?.nodes?.[0]?.commit.statusCheckRollup?.state;
  const green = all === "SUCCESS" && canMerge({ ...ciOf(contextsOf(pr)), draft: false, conflicts: false });
  return green ? "" : "its checks are not all green";
}

export const readPr = (pr: PrDetail, repo: string) => ({
  repo,
  number: pr.number,
  title: pr.title,
  url: pr.url,
  state: pr.state?.toLowerCase(),
  draft: pr.isDraft,
  author: actorName(pr.author),
  created: pr.createdAt,
  branch: pr.headRefName,
  into: pr.baseRefName,
  commit: pr.headRefOid,
  description: cut(pr.body),
  review: pr.reviewDecision ?? null,
  reviewers: requestedReviewers(pr),
  checks: checksOf(contextsOf(pr)),
  cannot_merge: mergeStop(pr) || null,
  conversation: conversationOf(pr).map(({ at, who, state, body }) => ({ at, who, state, text: cut(body) })),
  threads: (pr.reviewThreads?.nodes ?? []).map(({ path, line, isResolved, isOutdated, comments }) => ({
    path,
    line,
    resolved: isResolved,
    outdated: isOutdated,
    comments: (comments?.nodes ?? []).map(c => ({ at: c.createdAt, who: actorName(c.author), text: cut(c.body) })),
  })),
  additions: pr.additions,
  deletions: pr.deletions,
  files: pr.changedFiles,
});

/** The files with their patches, cut to what fits; one file (`path`) whole. */
export function diffOf(files: File[], args: Args) {
  const path = said(args.path);
  if (path) {
    const file = files.find(f => f.path === path);
    if (!file) throw new Error(`it does not change ${path}`);
    return file;
  }
  const patches = new Map(capDiff(files).map(f => [f.path, f]));
  return files.map(({ path, status, additions, deletions }) => {
    const shown = patches.get(path);
    return { path, status, additions, deletions, patch: shown?.patch || null, cut: !shown || !!shown.cut };
  });
}

const VERDICTS = { approve: "APPROVE", request_changes: "REQUEST_CHANGES", comment: "COMMENT" } as const;
export type Verdict = keyof typeof VERDICTS;
export const eventOf = (verdict: Verdict) => VERDICTS[verdict];
type Comment = { path: string; line: number; side: Side; body: string };
/** The review a call asks to post: every line comment on a line of the diff, as GitHub refuses the whole review else. */
export function reviewOf(args: Args, files: File[]): { verdict: Verdict; body: string; comments: Comment[] } {
  const verdict = textOf(args, "verdict").toLowerCase() as Verdict;
  if (!Object.keys(VERDICTS).includes(verdict)) throw new Error("verdict is approve, request_changes or comment");
  const body = said(args.body);
  let given: unknown = args.comments ?? [];
  if (typeof given === "string")
    try {
      given = JSON.parse(given || "[]");
    } catch {
      given = null;
    }
  if (!Array.isArray(given)) throw new Error('comments is a JSON list: [{"path": …, "line": …, "body": …}]');
  const comments = given.map((c: Record<string, unknown> | null): Comment => {
    const [path, text, line] = [said(c?.path), said(c?.body), Number(c?.line)];
    const side: Side = said(c?.side).toUpperCase() === "LEFT" ? "LEFT" : "RIGHT";
    const file = files.find(f => f.path === path);
    if (!text) throw new Error("a comment needs a body");
    if (!file || !inPatch(parsePatch(file.patch), line, side)) throw new Error(`${path}:${line} is not in the diff`);
    return { path, line, side, body: text };
  });
  if (verdict !== "approve" && !body && !comments.length) throw new Error("a review needs a body or comments");
  if (verdict === "request_changes" && !body) throw new Error("asking for changes needs a body");
  return { verdict, body, comments };
}

/** Commits pushed while the card waited: the user said yes to something else. */
export function sameCommit(call: Pick<RelayCall, "check" | "shown">, pr: PrDetail) {
  if (!pr.headRefOid) throw new Error("GitHub did not say which commit it is at");
  if (!call.check && call.shown?.commit !== pr.headRefOid)
    throw new Error("it changed since the user's card: read it again, then ask again");
  return pr.headRefOid;
}
