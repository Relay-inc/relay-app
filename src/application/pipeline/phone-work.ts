import type { Worker } from "../../domain/orchestrator/types";
import { prsOf, ticketOf } from "../../domain/pipeline/rules";
import { agentOf, stripOf } from "../../domain/pipeline/strip";
import {
  canMerge,
  capDiff,
  checksOf,
  prId,
  prOf,
  summaryOf,
  type Work,
  type WorkFile,
  type WorkPr,
  type WorkProject,
} from "../../domain/mobile/work";
import type { PrDetail } from "../../domain/pull-requests/types";
import * as backend from "../../infrastructure/backend";
import { isPrimary } from "../../infrastructure/window";
import { useOrchestratorStore } from "../orchestrator/store";
import { settings } from "../settings/settings";
import { projectName } from "../workspace/vault";
import { pipelinePanel, runPipelines } from "./runner";

// The pipelines for the phone (Work tab, PR review): every few seconds the main window makes a snapshot of each
// pipeline, from the same panel its own strip draws, and puts it on the machine the phone is paired on (src-tauri
// share.rs phone_work_put; relay-server keeps it, the phone reads it). The phone's commands come back as the
// pipeline's own tools (tools.ts): the same runner functions as the buttons, plus the two a phone's tap makes, `change`
// and `merge`. Nothing is made while no phone is paired.

const WEEK = 7 * 24 * 3600 * 1000;
// a PR's detail from GitHub is read at most this often, its files again only when its size changed
const DETAIL_TTL = 45_000;
const details = new Map<string, { at: number; pr: PrDetail }>();
const files = new Map<string, { sig: string; diff: WorkFile[] }>();

async function detailOf(repo: string, number: number) {
  const id = prId(repo, number);
  const hit = details.get(id);
  if (hit && Date.now() - hit.at < DETAIL_TTL) return hit.pr;
  const pr = await backend.githubPr(repo, number);
  details.set(id, { at: Date.now(), pr });
  return pr;
}
const contextsOf = (pr: PrDetail) => pr.commits?.nodes?.[0]?.commit.statusCheckRollup?.contexts?.nodes ?? [];

/** The pipelines as the phone shows them. A PR GitHub cannot be asked about now is left out (its ticket still shows). */
export async function buildWork(): Promise<Work> {
  const workers = Object.values(useOrchestratorStore.getState().workers);
  const projects: WorkProject[] = [];
  const prs: WorkPr[] = [];
  for (const project of Object.keys(settings().pipelines ?? {})) {
    const panel = pipelinePanel(project);
    if (!panel.linked) continue;
    const strip = stripOf(panel);
    const reviews: WorkProject["review"] = [];
    for (const w of strip.review) {
      const ticket = ticketOf(w)!;
      const ids: string[] = [];
      for (const url of prsOf(w)) {
        const at = prOf(url);
        const pr = at && (await detailOf(at.repo, at.number).catch(() => null));
        if (!at || !pr) continue;
        ids.push(prId(at.repo, at.number));
        const sig = `${pr.additions}/${pr.deletions}/${pr.changedFiles}`;
        let kept = files.get(url);
        if (kept?.sig !== sig) {
          const list = await backend.githubPrFiles(at.repo, at.number).catch(() => null);
          if (list) files.set(url, (kept = { sig, diff: capDiff(list) }));
        }
        prs.push({
          id: prId(at.repo, at.number),
          number: at.number,
          repo: at.repo,
          url,
          title: pr.title,
          project,
          ticket: { ref: ticket.number, title: ticket.title, url: ticket.url },
          ...checksOf(contextsOf(pr)),
          criteria: /Checks passed:/.test(pr.body ?? ""),
          draft: pr.isDraft,
          conflicts: pr.mergeable === "CONFLICTING",
          additions: pr.additions,
          deletions: pr.deletions,
          files: pr.changedFiles,
          summary: summaryOf(w.report?.summary, pr.body),
          notes: (w.review_notes ?? "").slice(0, 2000),
          diff: kept?.diff ?? [],
        });
      }
      reviews.push({ ref: ticket.number, title: ticket.title, url: ticket.url, prs: ids });
    }
    projects.push({
      project,
      name: projectName(project),
      paused: panel.paused,
      all: panel.all,
      running: panel.running,
      parallel: panel.parallel,
      counts: {
        next: strip.next.length,
        building: strip.building.length,
        review: strip.review.length,
        done: workers.filter(
          w => ticketOf(w)?.pipeline === project && w.board === "merged" && (w.ended ?? 0) > Date.now() - WEEK,
        ).length,
      },
      need: strip.need.map(n => ({
        ticket: n.worker?.key ?? n.card!.number,
        kind: n.kind,
        ref: n.ref,
        title: n.title,
        url: n.url,
        question: n.question,
        options: n.options,
      })),
      agents: strip.building.map(w => {
        const a = agentOf(w, panel.rounds);
        const ticket = ticketOf(w)!;
        return {
          ticket: w.key,
          ref: ticket.number,
          title: ticket.title,
          phase: a.kind === "checks" || a.kind === "review" ? a.kind : "build",
          done: a.done,
          total: a.total,
          note: w.step?.note ?? "",
          stuck: a.stuck,
        };
      }),
      review: reviews,
      next: strip.next.map(n => ({ ref: n.ref, title: n.title, url: n.url })),
      ignored: panel.ignored.map(x => ({ id: x.id, ref: x.number, title: x.title })),
    });
  }
  return { projects, prs };
}

let busy = false;
/** One snapshot, when a phone is paired and this is the main window. */
export async function publishWork() {
  if (busy || !isPrimary()) return;
  busy = true;
  try {
    if (await backend.phoneWorkWanted()) await backend.phoneWorkPut(JSON.stringify(await buildWork()));
  } catch {
    // the machine does not answer, or GitHub: the next round tries again
  } finally {
    busy = false;
  }
}
export function startPhoneWork() {
  setInterval(publishWork, 20_000);
  void publishWork();
}

/** The worker of a pipeline whose ticket is in review with this PR, undefined for any other PR: a phone only acts on
 *  the pipeline's own PRs. */
export function pipelinePr(project: string, repo: string, number: number): Worker | undefined {
  const url = `https://github.com/${repo}/pull/${number}`;
  return strip(project).find(w => prsOf(w).includes(url));
}
const strip = (project: string) => stripOf(pipelinePanel(project)).review;

const str = (v: unknown) => (typeof v === "string" ? v.trim() : "");
function target(args: Record<string, unknown>) {
  const repo = str(args.repo);
  const number = Number(args.number);
  const project = str(args.project);
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo) || !Number.isInteger(number) || !pipelinePr(project, repo, number))
    throw new Error("not a PR this pipeline has in review");
  return { repo, number };
}

/** "Ask for a change": the words as a review comment on the PR. The pipeline's own review loop reads it and sends it
 *  to the ticket's agent, as it does a reviewer's comment. */
export async function askChange(args: Record<string, unknown>) {
  const { repo, number } = target(args);
  const text = str(args.text);
  if (!text) throw new Error("a change needs words");
  await backend.githubPrReview(repo, number, "COMMENT", text.slice(0, 4000), []);
  runPipelines();
  return `Posted as a review comment on ${repo}#${number}: the pipeline sends it to the ticket's agent.`;
}

/** "Approve and merge", after the phone's confirm sheet: the PR is a pipeline's in review, and GitHub says now that its
 *  checks are green (the phone's snapshot may be old). gh merges it with the repo's merge method and refuses what the
 *  repo's rules refuse. */
export async function mergePr(args: Record<string, unknown>) {
  const { repo, number } = target(args);
  const pr = await backend.githubPr(repo, number);
  if (!canMerge({ ...checksOf(contextsOf(pr)), draft: pr.isDraft, conflicts: pr.mergeable === "CONFLICTING" }))
    throw new Error("the checks are not all green: open it on GitHub");
  await backend.githubPrMerge(repo, number);
  details.delete(prId(repo, number));
  runPipelines();
  return `Merged ${repo}#${number}.`;
}
