import type { Tone } from "../buddy/rules";
import { cloudStateOf, type Step } from "../builds/steps.ts";

// Google Cloud Build per vault project (application/cloudbuild): what the API answers, read into what the title bar shows.

/** The GCP project linked to a vault project, with the location its builds run in (`global` or a region). */
export type CloudRef = { project: string; location: string };
/** A trigger's last build: when it started and finished (ISO, "" while running), the branch, the short commit, its log,
 *  and its steps. */
export type Run = { started: string; finished: string; branch: string; commit: string; url: string; steps: Step[] };
/** A trigger and its last build; `id` is "" for the builds that came from no trigger (shown as "Manual"). `place` is the
 *  ref it came from ("orchard-prod · europe-west1"), set only when the vault project has several. */
export type Trigger = { id: string; name: string; tone: Tone; run: Run; place?: string };
/** What Settings › Projects can offer to link, found in the project's Terraform (src-tauri cloudbuild_detect). */
export type Detected = CloudRef & { sources: string[] };

/** A build status as a tone: QUEUED, PENDING and WORKING are busy; CANCELLED, EXPIRED and the rest are none. */
export const toneOf = (status: unknown): Tone =>
  status === "SUCCESS"
    ? "ok"
    : status === "FAILURE" || status === "INTERNAL_ERROR" || status === "TIMEOUT"
      ? "fail"
      : status === "QUEUED" || status === "PENDING" || status === "WORKING"
        ? "busy"
        : "none";

type Json = Record<string, unknown>;
const text = (v: unknown) => (typeof v === "string" ? v : "");
/** Only a link into the Google Cloud console opens in the browser. */
const page = (v: unknown) => (/^https:\/\/console\.cloud\.google\.com\//.test(text(v)) ? text(v) : "");

/** A build's steps: named by `id` when set, else by the last segment of the builder image (`gcr.io/cloud-builders/docker`). */
export const stepsOf = (build: Json): Step[] =>
  ((build.steps as Json[] | undefined) ?? []).map(s => {
    const timing = (s.timing as Json | undefined) ?? {};
    const id = text(s.id);
    return {
      id,
      name: id || text(s.name).split("/").pop() || "",
      state: cloudStateOf(s.status),
      started: text(timing.startTime),
      finished: text(timing.endTime),
      waitFor: ((s.waitFor as unknown[] | undefined) ?? []).filter((w): w is string => typeof w === "string"),
      mono: true,
    };
  });

/** A console link opened as the account gcloud is signed in with (`authuser`, replacing one already there), so the
 *  console does not pick the browser's first Google account; unchanged without an account or a console link. */
export const withAuthuser = (url: string, account: string): string => {
  if (!account || !page(url)) return url;
  const u = new URL(url);
  u.searchParams.set("authuser", account);
  return u.toString();
};

/** GET …/builds?pageSize=50 → one entry per trigger with its newest build, the newest trigger first. The API sorts by
 *  createTime, newest first, but the order is not relied on. */
export const triggersOf = (answer: unknown): Trigger[] => {
  const builds = (((answer as Json | null)?.builds as Json[] | undefined) ?? [])
    .slice()
    .sort((a, b) => text(b.createTime).localeCompare(text(a.createTime)));
  const seen = new Map<string, Trigger>();
  for (const build of builds) {
    const id = text(build.buildTriggerId);
    if (seen.has(id)) continue;
    const subs = (build.substitutions as Json | undefined) ?? {};
    seen.set(id, {
      id,
      name: text(subs.TRIGGER_NAME) || id,
      tone: toneOf(build.status),
      run: {
        started: text(build.startTime) || text(build.createTime),
        finished: text(build.finishTime),
        branch: text(subs.BRANCH_NAME),
        commit: text(subs.SHORT_SHA),
        url: page(build.logUrl),
        steps: stepsOf(build),
      },
    });
  }
  return [...seen.values()];
};
/** GET /v1/projects → the active projects as picker options, by project id: it is what the backend takes, it is unique
 *  and it is short enough for the picker (display names are neither). */
export const projectsOf = (answer: unknown) =>
  (((answer as Json | null)?.projects as Json[] | undefined) ?? [])
    .filter(p => p.lifecycleState === undefined || p.lifecycleState === "ACTIVE")
    .map(p => ({ id: text(p.projectId), name: text(p.projectId) }))
    .filter(p => p.id)
    .sort((a, b) => a.name.localeCompare(b.name));
/** The project's tone: failed wins, then running, then ok. */
export const worst = (triggers: Trigger[]): Tone =>
  (["fail", "busy", "ok"] as const).find(tone => triggers.some(x => x.tone === tone)) ?? "none";
/** A project id and location as typed in the settings, as a ref; null for anything the backend would refuse. */
export const refOf = (project: string, location: string): CloudRef | null => {
  const place = location.trim() || "global";
  return /^[a-z][a-z0-9-]{5,29}$/.test(project) && (place === "global" || /^[a-z][a-z0-9-]{3,29}$/.test(place))
    ? { project, location: place }
    : null;
};
/** A vault project's links as the settings hold them: a list, or one ref from before there could be several. Invalid
 *  and repeated entries are dropped. */
export const refsOf = (raw: unknown): CloudRef[] => {
  const list = Array.isArray(raw) ? raw : raw ? [raw] : [];
  const out: CloudRef[] = [];
  for (const r of list as Partial<CloudRef>[]) {
    const ref = refOf(String(r?.project ?? ""), String(r?.location ?? ""));
    if (ref && !out.some(o => sameRef(o, ref))) out.push(ref);
  }
  return out;
};
export const sameRef = (a: CloudRef, b: CloudRef) => a.project === b.project && a.location === b.location;
/** A ref as one short label: "orchard-prod · europe-west1". */
export const placeOf = (ref: CloudRef) => `${ref.project} · ${ref.location}`;
