import type { Tone } from "../../domain/buddy/rules";
import type { Step } from "../../domain/builds/steps";
import type { Attention } from "../../domain/navigation/views";
import { buddyOf, loadPipes, loadRuns, loadSteps, useBuddyStore } from "../buddy/buddy";
import { cloudOf, loadBuilds, useCloudStore } from "../cloudbuild/cloudbuild";
import { makeStore } from "../make-store";
import { useNavigationStore } from "../navigation/store";

// The Builds tab of the project panel: Buddy's pipelines and Cloud Build's triggers of a project as one list, and what
// the title bar says about them: a build that runs, a failed one until the tab has been opened.

/** One pipeline or trigger with its last run; `at` is ISO, "" while it runs or when it never ran. `started` and
 *  `finished` are ISO or "", `steps` is null while a Buddy run's actions have not been read (see `loadBuildSteps`). */
export type Build = {
  key: string;
  source: "buddy" | "cloudbuild";
  name: string;
  tone: Tone;
  at: string;
  branch: string;
  by: string; // who started it (Buddy) or the short commit (Cloud Build)
  started: string;
  finished: string;
  steps: Step[] | null;
  pipe?: number; // the Buddy pipeline
  place?: string; // the GCP project and location, when the vault project links several (Cloud Build)
  url: string;
};

/** Per project, the failed builds the Builds tab showed when it was last open: those no longer call for attention. */
const useSeenStore = makeStore<{ failed: Record<string, string> }>(() => ({ failed: {} }));

const RANK: Record<Tone, number> = { fail: 0, busy: 1, none: 2, ok: 3 };

/** The project's pipelines and triggers, failed first, then running. Empty while neither is linked or loaded. */
export function buildsOf(project: string): Build[] {
  const pipes = buddyOf(project) ? (useBuddyStore.getState().pipes[project]?.list ?? []) : [];
  const { runs, steps } = useBuddyStore.getState();
  const triggers = cloudOf(project).length ? (useCloudStore.getState().builds[project]?.list ?? []) : [];
  return [
    ...pipes
      .filter(pipe => !pipe.disabled)
      .map((pipe): Build => {
        const run = runs[`${project}#${pipe.id}`];
        return {
          key: `buddy#${pipe.id}`,
          source: "buddy",
          name: pipe.name,
          tone: pipe.tone,
          at: run ? run.finished || run.started : "",
          branch: run?.branch ?? "",
          by: run?.by ?? "",
          started: run?.started ?? "",
          finished: run?.finished ?? "",
          steps: steps[`${project}#${pipe.id}`]?.list ?? null,
          pipe: pipe.id,
          url: pipe.url,
        };
      }),
    ...triggers.map((trigger): Build => ({
      key: `cloudbuild#${trigger.place ?? ""}#${trigger.id}`,
      source: "cloudbuild",
      name: trigger.name,
      place: trigger.place ?? "",
      tone: trigger.tone,
      at: trigger.run.finished || trigger.run.started,
      branch: trigger.run.branch,
      by: trigger.run.commit,
      started: trigger.run.started,
      finished: trigger.run.finished,
      steps: trigger.run.steps,
      url: trigger.run.url,
    })),
  ].sort((a, b) => RANK[a.tone] - RANK[b.tone]);
}

const failedKey = (project: string) =>
  buildsOf(project)
    .filter(build => build.tone === "fail")
    .map(build => build.key)
    .join();

/** What the Builds tab says: a failed build until the tab was opened with it, else a running one. */
export function buildsAttention(project: string): Attention {
  const failed = failedKey(project);
  if (failed && failed !== useSeenStore.getState().failed[project]) return "fail";
  return buildsOf(project).some(build => build.tone === "busy") ? "busy" : null;
}

/** The Builds tab shows the failed builds: they stop calling for attention. */
export const markBuildsSeen = (project: string) => {
  const failed = failedKey(project);
  if (useSeenStore.getState().failed[project] !== failed)
    useSeenStore.setState(draft => {
      draft.failed[project] = failed;
    });
};

/** A Buddy run's actions, read when its row opens; Cloud Build's steps came with the list. */
export const loadBuildSteps = (project: string, build: Build) =>
  build.pipe === undefined ? Promise.resolve() : loadSteps(project, build.pipe, build.tone === "busy");

/** The project's pipelines and triggers read (again, with `force`, which also reads each pipeline's last run; `live`
 *  only those that run); once none has failed, the next failure is news again. A running Buddy pipeline gets its
 *  actions read too, the others only when their row opens. */
export async function readBuilds(project: string, force = false, live = false) {
  await Promise.all([
    loadPipes(project, force).then(async () => {
      if (!force) return;
      await loadRuns(project, live);
      await Promise.all(
        buildsOf(project)
          .filter(b => b.tone === "busy")
          .map(b => loadBuildSteps(project, b)),
      );
    }),
    loadBuilds(project, force),
  ]);
  if (!failedKey(project) && useSeenStore.getState().failed[project])
    useSeenStore.setState(draft => {
      delete draft.failed[project];
    });
}

// ponytail: an idle project is read when its title bar shows. A running build is read every 5 s while the Builds tab
// is open, else every minute (Buddy rate-limits).
const TICK = 5_000;
const SLOW = 60_000;
/** Read the project's builds, and again while one runs. Returns what stops it. */
export function watchBuilds(project: string) {
  void readBuilds(project);
  let last = Date.now();
  const timer = setInterval(() => {
    const tab = useNavigationStore.getState().drawer === "builds";
    if (!buildsOf(project).some(build => build.tone === "busy") || (!tab && Date.now() - last < SLOW)) return;
    last = Date.now();
    void readBuilds(project, true, true);
  }, TICK);
  return () => clearInterval(timer);
}
