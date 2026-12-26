import type { Work, WorkPr } from "../../domain/mobile/work";
import * as backend from "../../infrastructure/backend";
import { phoneWorkCmd, phoneWorkGet } from "../../infrastructure/mobile";
import { mayApprove } from "./lock";
import { makeStore } from "../make-store";
import { cancelVoice, startVoice, stopVoice, useVoiceStore, type Sink } from "./voice";

// The Work tab and the PR review screen: the Mac's pipelines as it published them (domain/mobile/work.ts), read through
// the server every few seconds while the phone is paired, and the commands for them, signed and sent to the Mac.
// work: null before the Mac published any; rev: the revision the phone has (the server then sends only newer ones);
// project: the pipeline shown (the first when none is picked); review: the PR on the review screen, by id;
// done: tickets and PRs answered from here, kept off the screen until the Mac's next snapshot says so;
// busy: the command in flight; notice: why the last one did not go through ("the Mac does not answer"), or what it did
type WorkState = {
  work: Work | null;
  rev: number;
  seen: number;
  error: string;
  project: string;
  review: string;
  done: string[];
  busy: string;
  notice: string;
  change: string;
  merging: boolean;
};
export const useWorkStore = makeStore<WorkState>(() => ({
  work: null,
  rev: 0,
  seen: 0,
  error: "",
  project: "",
  review: "",
  done: [],
  busy: "",
  notice: "",
  change: "",
  merging: false,
}));
const set = useWorkStore.setState;
const get = useWorkStore.getState;

const text = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** The newest snapshot, when the Mac published one since: its tickets answered from here come back as they are. */
export async function refreshWork() {
  try {
    const got = await phoneWorkGet(get().rev);
    set(draft => {
      draft.error = "";
      draft.seen = Math.floor(Date.now() / 1000);
      if (got.work === undefined) return;
      draft.rev = got.rev;
      draft.work = got.work;
      draft.done = [];
    });
  } catch (error) {
    set(draft => {
      draft.error = text(error);
    });
  }
}

export const pickProject = (project: string) =>
  set(draft => {
    draft.project = project;
  });
export const openReview = (id: string) =>
  set(draft => {
    Object.assign(draft, { review: id, notice: "", change: "", merging: false });
  });
export function closeReview() {
  void cancelVoice();
  set(draft => {
    Object.assign(draft, { review: "", notice: "", change: "", merging: false });
  });
}
export const dismissNotice = () =>
  set(draft => {
    draft.notice = "";
  });

/** A command for the Mac: true when it did it (`key` then stays off the screen), else `notice` says why not. */
async function command(cmd: Record<string, unknown>, key: string) {
  if (get().busy) return false;
  set(draft => {
    Object.assign(draft, { busy: key, notice: "" });
  });
  try {
    await phoneWorkCmd(cmd);
    set(draft => {
      draft.done.push(key);
    });
    return true;
  } catch (error) {
    set(draft => {
      draft.notice = text(error);
    });
    return false;
  } finally {
    set(draft => {
      draft.busy = "";
    });
  }
}

/** Pause the pipeline (no new tickets, running agents finish their step) or let it go on. */
export async function setPaused(project: string, paused: boolean) {
  if (!(await command({ op: "pause", project, paused }, `pause:${project}`))) return;
  set(draft => {
    const p = draft.work?.projects.find(x => x.project === project);
    if (p) p.paused = paused;
    draft.done = draft.done.filter(k => k !== `pause:${project}`);
  });
}
export const ignoreTicket = (project: string, ticket: string) =>
  command({ op: "ignore", project, ticket }, `need:${project}:${ticket}`);
export const unignoreTicket = (project: string, id: string) =>
  command({ op: "unignore", project, ticket: id }, `ignored:${project}:${id}`);
/** Answer a ticket that needs a person: the words (an option or typed), approve a plan, or try a failed run again. */
export const answerTicket = async (
  project: string,
  ticket: string,
  kind: "answer" | "approve" | "changes" | "retry",
  words: string,
) =>
  kind !== "approve" || (await mayApprove())
    ? command({ op: "answer", project, ticket, kind, text: words }, `need:${project}:${ticket}`)
    : false;

/** "Ask for a change": the dictated or typed words go to the pipeline as review feedback on the PR. */
export async function askChange(pr: WorkPr) {
  const words = get().change.trim();
  if (
    !words ||
    !(await command(
      { op: "change", project: pr.project, repo: pr.repo, number: pr.number, text: words },
      `change:${pr.id}`,
    ))
  )
    return false;
  void cancelVoice();
  set(draft => {
    draft.change = "";
  });
  return true;
}
/** "Approve and merge", after the confirm sheet: the Mac merges with gh and the repo's merge method, once it has checked
 *  the PR is the pipeline's and green. */
export async function mergePr(pr: WorkPr) {
  if (!(await mayApprove())) return false;
  const cmd = { op: "merge", project: pr.project, repo: pr.repo, number: pr.number, head: pr.head };
  if (!(await command(cmd, `merge:${pr.id}`))) return false;
  closeReview();
  return true;
}

// the change box's words, dictated or typed
const field: Sink = {
  read: () => get().change,
  write: words =>
    set(draft => {
      draft.change = words;
    }),
  alive: () => !!get().review,
};
export const setChange = field.write;
export const toggleChangeVoice = () =>
  void (useVoiceStore.getState().state === "off" ? startVoice(field) : stopVoice());

/** A PR or ticket in the phone's browser. */
export const openLink = (url: string) => void backend.openUrl(url).catch(() => {});
