import { WRITE_MAX } from "@relay/agent-core";
import { t } from "../../shared/i18n";
import { fill, prompts, untrusted, untrustedNote } from "../../shared/prompts";
import type { PR } from "../../domain/pull-requests/types";
import type { PrGroup } from "../../domain/pull-requests/group";
import { groupTitle, reviewIdOf } from "../../domain/today/kinds/pr";
import { anchorOf, inPatch, parsePatch, type DiffLine, type Side } from "../../domain/pull-requests/diff";
import { codeAt, placeAgain } from "../../domain/pull-requests/place";
import { nameOf, reviewText } from "../../domain/pull-requests/prompt";
import * as backend from "../../infrastructure/backend";
import { makeStore } from "../make-store";
import { storage } from "../../infrastructure/storage";
import { select, toast } from "../navigation/navigation";
import { useNavigationStore } from "../navigation/store";
import { WAIT } from "../../domain/navigation/views";
import { workKey } from "../../domain/navigation/keys";
import { loadPrs } from "../pull-requests/prs";
import { reviewWriter } from "../agents/agents";
import { ownIds, replaceBy } from "../../domain/pull-requests/findings";
import { loadPr } from "./load";

// The review screen under Today: one or more PRs (those of one ticket, reviewed together), their diff per file, a
// comment on any line, Claude's findings to add or dismiss, and your review (a summary, a verdict) posted on GitHub
// once you confirm it, one review per PR. Claude reads only the diffs and the descriptions, in one call without tools;
// nothing reaches GitHub before Submit and the dialog after it.

/** A PR the review covers. */
export type ReviewPr = { url: string; repo: string; number: number; title: string };
export type ReviewFile = {
  pr: string; // the PR's url
  repo: string;
  path: string;
  status: string;
  additions: number;
  deletions: number;
  lines: DiffLine[];
};
export type Finding = {
  id: string;
  pr: string;
  path: string;
  line: number;
  side: Side;
  severity: "bug" | "risk" | "nit" | "question" | "answer";
  text: string;
  state: "open" | "added" | "dismissed";
  code?: string; // the line's text (codeAt), to find it again when the PR moved
  agent?: string; // who found it; none on findings from before there was a choice (Claude's)
};
/** `line` 0: its line is no longer in the diff, the text goes in the review's summary. */
export type LineComment = {
  id: string;
  pr: string;
  path: string;
  line: number;
  side: Side;
  body: string;
  code?: string;
};
export type Verdict = "COMMENT" | "APPROVE" | "REQUEST_CHANGES";
export type Review = {
  title: string; // what the sidebar shows: "Review #412 · …"
  project: string | null; // the PR's vault project, the sidebar section it sits in
  prs: ReviewPr[]; // one, or the PRs of one ticket
  files: ReviewFile[] | null;
  heads: Record<string, string>; // per PR (its url) the commit its files are of: the review is posted on that one
  moved: boolean; // new commits came in since it was read, said on the screen until the user goes to submit again
  file: number; // the file shown
  line: string; // the line a comment is being written on, lineKey(file, side, line), "" for none
  draft: string; // what is typed on that line
  findings: Finding[];
  running: boolean; // an agent reads the diff
  reading: string; // which one, "" for a question about a line
  ran: boolean;
  by: string[]; // the agents that read it, in order
  read: number; // the files Claude got (the rest didn't fit)
  comments: LineComment[];
  body: string;
  verdict: Verdict;
  confirm: boolean;
  busy: boolean;
  err: string;
};
type ReviewState = { reviews: Record<string, Review> }; // per Today item (the PR's), the review in progress
// a started review is kept in Relay's store until it is posted or discarded: the comments, the summary, the verdict and
// Claude's findings; the files are read again, what runs is not kept
const KEY = "todayReviews";
const nextId = () => crypto.randomUUID();
type Kept = Pick<
  Review,
  "title" | "project" | "prs" | "heads" | "findings" | "ran" | "by" | "read" | "comments" | "body" | "verdict" | "file"
>;
// what is not kept (what runs, the files read) stays as this window has it
const fromKept = (now: Record<string, Review> = {}) =>
  Object.fromEntries(
    Object.entries(storage.get<Record<string, Kept>>(KEY, {})).map(([id, k]) => [
      id,
      {
        ...fresh(),
        ...now[id],
        ...k,
        // the commit of the files this window has, another window may have read newer ones
        heads: (now[id]?.files ? now[id].heads : k.heads) ?? {},
        by: k.by ?? (k.ran ? ["claude"] : []),
        findings: ownIds(k.findings, nextId),
        comments: ownIds(k.comments, nextId),
      },
    ]),
  );
export const useReviewStore = makeStore<ReviewState>(() => ({ reviews: fromKept() }));
// a review another Relay window went on with
storage.watch(KEY, () => {
  const reviews = fromKept(useReviewStore.getState().reviews);
  useReviewStore.setState(draft => {
    draft.reviews = reviews;
  });
});
const set = useReviewStore.setState;
const save = () =>
  storage.set(
    KEY,
    Object.fromEntries(
      Object.entries(useReviewStore.getState().reviews).map(([id, r]): [string, Kept] => [
        id,
        {
          title: r.title,
          project: r.project,
          prs: r.prs,
          heads: r.heads,
          findings: r.findings,
          ran: r.ran,
          by: r.by,
          read: r.read,
          comments: r.comments,
          body: r.body,
          verdict: r.verdict,
          file: r.file,
        },
      ]),
    ),
  );
function fresh(): Review {
  return {
    title: "",
    project: null,
    prs: [],
    files: null,
    heads: {},
    moved: false,
    file: 0,
    line: "",
    draft: "",
    findings: [],
    running: false,
    reading: "",
    ran: false,
    by: [],
    read: 0,
    comments: [],
    body: "",
    verdict: "COMMENT",
    confirm: false,
    busy: false,
    err: "",
  };
}
const change = (id: string, recipe: (review: Review) => void) => {
  set(draft => {
    recipe((draft.reviews[id] ??= fresh()));
  });
  save();
};
const review = (id: string) => useReviewStore.getState().reviews[id] ?? fresh();
/** The line a comment is being written on, null for none. */
function openLine(r: Review) {
  const [index, side, line] = r.line.split("|") as [string, Side, string];
  const file = r.files?.[Number(index)];
  if (!r.line || !file) return null;
  const { pr, path, lines } = file;
  return { pr, path, side, line: Number(line), code: codeAt(lines, Number(line), side) };
}
/** A line of the review: by the file's place in it (two PRs can both have a README), the side and the number. */
export const lineKey = (file: number, side: Side, line: number) => `${file}|${side}|${line}`;

/** Start (or go back to) a review: its own view, in the sidebar under the project. `prs`: one PR, or the PRs of one
 *  ticket (`title` names that ticket). */
export async function startReview(id: string, prs: PR[], title?: string) {
  await select(workKey("review", id));
  return openReview(id, prs, title);
}
/** Review the PRs of a ticket together: from Today's item or the Pull requests view, the same review. */
export const reviewTogether = (group: PrGroup) => startReview(reviewIdOf(group), group.prs, groupTitle(group, t));
/** The review screen: the files of every PR, and Claude's findings the first time. Called by the view itself, so a
 *  review opened from the sidebar or after a restart loads too. A PR that joined the ticket since is added. */
export async function openReview(id: string, prs: PR[], title?: string) {
  if (!prs.length) return;
  set(draft => {
    const review = (draft.reviews[id] ??= fresh());
    review.title = title ?? `#${prs[0].number} ${prs[0].title}`;
    review.project = prs[0].project;
    review.prs = prs.map(pr => ({ url: pr.url, repo: pr.repo, number: pr.number, title: pr.title }));
  });
  save();
  try {
    await readFiles(id);
  } catch (error) {
    // what is on screen stays: posting asks GitHub again
    if (!review(id).files) return change(id, r => void (r.err = String(error)));
  }
  if (!review(id).ran) findings(id);
}
/** The files of the PRs that are new to the review or got new commits since they were read. True when one did: its
 *  comments and findings then follow their lines, and the screen says it. */
async function readFiles(id: string) {
  const { prs, files, heads } = review(id);
  const read = (
    await Promise.all(
      prs.map(async pr => {
        // the commit before the files: a push in between then shows as a move when it is posted
        const head = (await backend.githubPr(pr.repo, pr.number)).headRefOid;
        if (!head) throw new Error(`${pr.repo}#${pr.number}: GitHub did not say which commit it is at`);
        if (files && heads[pr.url] === head) return [];
        const list = await backend.githubPrFiles(pr.repo, pr.number);
        return [
          {
            url: pr.url,
            head,
            files: list.map(f => ({ ...f, pr: pr.url, repo: pr.repo, lines: parsePatch(f.patch) })),
          },
        ];
      }),
    )
  ).flat();
  const moved = read.filter(x => heads[x.url] && heads[x.url] !== x.head).map(x => x.url);
  change(id, r => {
    const all = [...(r.files ?? []).filter(f => !read.some(x => x.url === f.pr)), ...read.flatMap(x => x.files)];
    // in the order of the PRs, so a PR's files stay together
    const next = r.prs.flatMap(pr => all.filter(f => f.pr === pr.url));
    for (const x of read) r.heads[x.url] = x.head;
    if (moved.length) follow(r, next, moved);
    r.files = next;
  });
  for (const pr of prs) if (moved.includes(pr.url)) void loadPr(`review:${pr.url}`, pr, true);
  return moved.length > 0;
}
/** The review on the files of a PR that moved: a comment whose line is gone keeps its text (line 0), as does what is
 *  typed on one; a finding on such a line is dropped, the code it is about is no longer there. */
function follow(r: Review, files: ReviewFile[], moved: string[]) {
  const fileOf = (x: { pr: string; path: string }) => files.findIndex(f => f.pr === x.pr && f.path === x.path);
  const lineOf = (x: Omit<LineComment, "id" | "body">) =>
    moved.includes(x.pr) ? placeAgain(files[fileOf(x)]?.lines ?? [], x) : x.line;
  for (const c of r.comments) c.line = lineOf(c);
  r.findings = r.findings.map(f => ({ ...f, line: lineOf(f) })).filter(f => f.line);
  const open = openLine(r);
  const line = open ? lineOf(open) : 0;
  if (open && !line && r.draft.trim()) r.comments.push({ ...open, id: nextId(), line, body: r.draft.trim() });
  r.line = open && line ? lineKey(fileOf(open), open.side, line) : "";
  if (!line) r.draft = "";
  const shown = r.files?.[r.file];
  r.file = shown ? Math.max(0, fileOf(shown)) : r.file;
  r.moved = true;
  r.confirm = false;
}
/** Back to Today: the review stays in progress (in the sidebar), to come back to. */
export const closeReview = () => select(WAIT);
/** Discard a review in progress: its comments, summary and verdict are gone; its view, when open, goes back to Today. */
export function discardReview(id: string) {
  set(draft => {
    delete draft.reviews[id];
  });
  save();
  if (useNavigationStore.getState().selected === workKey("review", id)) select(WAIT);
}
export const showFile = (id: string, file: number) =>
  change(id, r => {
    r.file = file;
    r.line = "";
  });
export const pickLine = (id: string, key: string) =>
  change(id, r => {
    r.line = r.line === key ? "" : key;
    r.draft = "";
  });
export const setLineDraft = (id: string, text: string) => change(id, r => void (r.draft = text));
export const setBody = (id: string, text: string) => change(id, r => void (r.body = text));
export const setVerdict = (id: string, verdict: Verdict) => change(id, r => void (r.verdict = verdict));
export const askConfirm = (id: string, on: boolean) =>
  change(id, r => {
    r.confirm = on;
    if (on) r.moved = false;
  });

const WRAP = untrusted("pull_requests", "").length;
/** An agent reads the diffs (of every PR of the review, as one change) and lists what it would comment on; a finding
 *  not on a line of a diff is dropped. Its earlier findings make way, the other agents' stay. */
export async function findings(id: string, descriptions: string[] = [], agent = reviewWriter()) {
  const prs = review(id).prs;
  const { files, heads } = review(id);
  if (!files || review(id).running) return;
  const sent = reviewText(prs, descriptions, files, WRITE_MAX - WRAP - 20);
  change(id, r => {
    r.running = true;
    r.reading = agent;
    r.err = "";
    r.read = sent.read;
  });
  try {
    const text = await backend.aiWrite(
      fill(prompts.pullRequests.reviewFindings, { untrusted: untrustedNote(["pull_requests"]) }),
      untrusted("pull_requests", sent.text),
      agent,
    );
    const json = text.slice(text.indexOf("["), text.lastIndexOf("]") + 1);
    const raw: unknown = JSON.parse(json || "[]");
    const found = (Array.isArray(raw) ? raw : []).flatMap((f): Finding[] => {
      const file = files.find(x => nameOf(x, prs) === f?.path);
      const side: Side = f?.side === "LEFT" ? "LEFT" : "RIGHT";
      const line = Number(f?.line);
      if (!file || !inPatch(file.lines, line, side) || typeof f?.text !== "string") return [];
      const severity = ["bug", "risk", "nit", "question"].includes(f.severity) ? f.severity : "nit";
      return [
        {
          id: nextId(),
          pr: file.pr,
          path: file.path,
          line,
          side,
          code: codeAt(file.lines, line, side),
          severity,
          text: f.text.slice(0, 1000),
          state: "open",
          agent,
        },
      ];
    });
    change(id, r => {
      // the PR may have moved while the agent read it
      const now = found.flatMap(f => {
        const lines = r.files?.find(x => x.pr === f.pr && x.path === f.path)?.lines ?? [];
        const line = r.heads[f.pr] === heads[f.pr] ? f.line : placeAgain(lines, f);
        return line ? [{ ...f, line }] : [];
      });
      r.findings = replaceBy(r.findings, agent, now);
      if (!r.by.includes(agent)) r.by.push(agent);
      r.ran = true;
      r.running = false;
      r.reading = "";
    });
  } catch (error) {
    change(id, r => {
      r.running = false;
      r.reading = "";
      r.ran = true;
      r.err = String(error);
    });
  }
}

/** Every agent that read it reads it again, one after the other. */
export async function readAgain(id: string, descriptions: string[]) {
  const by = review(id).by;
  for (const agent of by.length ? [...by] : [reviewWriter()]) await findings(id, descriptions, agent);
}

/** Your comment on the open line, into the review (posted with it). */
export function addLineComment(id: string) {
  const at = openLine(review(id));
  if (!at || !review(id).draft.trim()) return;
  change(id, x => {
    x.comments.push({ ...at, id: nextId(), body: x.draft.trim() });
    x.line = "";
    x.draft = "";
  });
}
export const removeComment = (id: string, comment: string) =>
  change(id, r => {
    r.comments = r.comments.filter(c => c.id !== comment);
  });
/** A finding as your comment, or dismissed. */
export function takeFinding(id: string, finding: string, add: boolean) {
  const f = review(id).findings.find(x => x.id === finding);
  if (!f) return;
  change(id, r => {
    const it = r.findings.find(x => x.id === finding)!;
    it.state = add ? "added" : "dismissed";
    const { pr, path, line, side, code } = f;
    if (add) r.comments.push({ id: nextId(), pr, path, line, side, code, body: f.text });
  });
}
/** Ask Claude about the open line (the typed text is the question): the answer lands with the findings. */
export async function askLine(id: string) {
  const r = review(id);
  const [index, side, line] = r.line.split("|");
  const file = r.files?.[Number(index)];
  if (!file) return;
  const path = file.path;
  const n = Number(line);
  const at = file.lines.findIndex(l => anchorOf(l)?.line === n && anchorOf(l)?.side === side);
  const around = file.lines.slice(Math.max(0, at - 15), at + 15);
  const question = r.draft.trim() || t("review.explain");
  change(id, x => {
    x.line = "";
    x.draft = "";
    x.running = true;
  });
  try {
    const text = await backend.aiWrite(
      fill(prompts.pullRequests.reviewExplain, { untrusted: untrustedNote(["diff"]) }),
      `Bestand: ${path}\n${untrusted("diff", around.map(l => (l === file.lines[at] ? ">> " : "   ") + (l.kind === "hunk" ? l.text : l.text)).join("\n"))}\n\nVraag: ${question}`,
    );
    change(id, x => {
      x.findings.unshift({
        id: nextId(),
        pr: file.pr,
        path,
        line: n,
        side: side as Side,
        code: codeAt(file.lines, n, side as Side),
        severity: "answer",
        text,
        state: "open",
      });
      x.running = false;
    });
  } catch (error) {
    change(id, x => {
      x.running = false;
      x.err = String(error);
    });
  }
}

/** Post the review on GitHub, after the dialog: per PR one review, with the verdict, the summary and that PR's
 *  comments, on the commit that was read. Nothing is posted when a PR got new commits since: the screen shows them and
 *  the user submits again. When one fails, the ones posted leave the review and the rest can be posted again. */
export async function submitReview(id: string) {
  if (review(id).busy) return;
  change(id, x => {
    x.busy = true;
    x.err = "";
  });
  const posted: string[] = [];
  try {
    if (await readFiles(id)) return change(id, x => void (x.busy = false));
    const r = review(id);
    for (const pr of r.prs) {
      const mine = r.comments.filter(c => c.pr === pr.url);
      const loose = mine.filter(c => !c.line).map(c => `\`${c.path}\`: ${c.body}`);
      await backend.githubPrReview(
        pr.repo,
        pr.number,
        r.verdict,
        [r.body.trim(), ...loose].filter(Boolean).join("\n\n"),
        mine.filter(c => c.line).map(({ path, line, side, body }) => ({ path, line, side, body })),
        r.heads[pr.url],
      );
      posted.push(pr.url);
    }
    set(draft => {
      delete draft.reviews[id];
    });
    save();
    select(WAIT);
    toast(t("review.posted", { verdict: t(`review.verdict.${r.verdict}`) }));
    loadPrs();
  } catch (error) {
    change(id, x => {
      x.prs = x.prs.filter(pr => !posted.includes(pr.url));
      x.files = x.files?.filter(file => !posted.includes(file.pr)) ?? null;
      x.comments = x.comments.filter(c => !posted.includes(c.pr));
      x.findings = x.findings.filter(f => !posted.includes(f.pr));
      for (const url of posted) delete x.heads[url];
      x.file = 0;
      x.busy = false;
      x.confirm = false;
      x.err = posted.length ? t("review.partly", { n: posted.length, error: String(error) }) : String(error);
    });
    if (posted.length) loadPrs();
  }
}
