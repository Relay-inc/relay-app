import { projectFor, type RelayAnswer, type RelayCall } from "../domain/conversations/relay";
import {
  diffOf,
  eventOf,
  listPrs,
  mergeStop,
  prFor,
  readPr,
  reviewOf,
  sameCommit,
  type Ref,
} from "../domain/pull-requests/relay";
import * as backend from "../infrastructure/backend";
import { loadPrs, startReview } from "./pull-requests/prs";
import type { Change } from "./relay-commands";
import { useWorkspaceStore } from "./workspace/store";
import { projectLabel } from "./workspace/vault";

// The `relay pr.*` commands: the user's pull requests, through their own GitHub login. Others see a review and a merge,
// so those two ask every time (commands/window.json `always_asks`).
async function refOf(call: RelayCall): Promise<Ref> {
  const repos = await backend.projectRepos();
  // the lists only when the repo is no project's: they are a search on GitHub
  try {
    return prFor(call.args, repos, null);
  } catch {
    return prFor(call.args, repos, await backend.githubPrs());
  }
}
const detail = ({ repo, number }: Ref) => backend.githubPr(repo, number);
const named = ({ repo, number }: Ref, title: string) => ({ pull_request: `${repo}#${number}`, title });

export const PR_READS: Record<string, (call: RelayCall) => RelayAnswer | Promise<RelayAnswer>> = {
  "pr.list": async call => {
    const project = projectFor(useWorkspaceStore.getState().snap, call);
    return { result: listPrs(await backend.githubPrs(), project, projectLabel) };
  },
  "pr.read": async call => {
    const ref = await refOf(call);
    return { result: readPr(await detail(ref), ref.repo) };
  },
  "pr.diff": async call => {
    const { repo, number } = await refOf(call);
    return { result: diffOf(await backend.githubPrFiles(repo, number), call.args) };
  },
};

export const PR_WRITES: Record<string, (call: RelayCall) => Change | Promise<Change>> = {
  "pr.start_review": async call => {
    const ref = await refOf(call);
    const pr = await detail(ref);
    return { shown: named(ref, pr.title), run: () => ({ key: startReview(pr, ref.repo, call.mail) }) };
  },
  "pr.review": async call => {
    const ref = await refOf(call);
    const [pr, files] = await Promise.all([detail(ref), backend.githubPrFiles(ref.repo, ref.number)]);
    if (pr.state !== "OPEN") throw new Error("it is not open");
    const { verdict, body, comments } = reviewOf(call.args, files);
    const commit = sameCommit(call, pr);
    return {
      shown: { ...named(ref, pr.title), verdict, body, comments, commit },
      run: async () => {
        await backend.githubPrReview(ref.repo, ref.number, eventOf(verdict), body, comments, commit);
        void loadPrs();
        return "posted";
      },
    };
  },
  "pr.merge": async call => {
    const ref = await refOf(call);
    const pr = await detail(ref);
    const stop = mergeStop(pr);
    if (stop) throw new Error(`not merged: ${stop}`);
    const commit = sameCommit(call, pr);
    return {
      shown: { ...named(ref, pr.title), into: pr.baseRefName, branch: pr.headRefName, commit },
      run: async () => {
        await backend.githubPrMerge(ref.repo, ref.number, commit);
        void loadPrs();
        return "merged";
      },
    };
  },
};
