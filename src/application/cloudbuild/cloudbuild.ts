import { placeOf, refsOf, triggersOf, withAuthuser, type CloudRef, type Trigger } from "../../domain/cloudbuild/rules";
import * as backend from "../../infrastructure/backend";
import { makeStore } from "../make-store";
import { settings } from "../settings/settings";

// Cloud Build in the main window: a vault project's linked GCP projects (settings.cloudbuild) show a button in its title
// bar, its dot the worst status of the triggers, its menu each trigger with its last build. Read-only: every call is a
// GET the backend allowlists (packages/integration-cloudbuild), with gcloud's login.

type CloudState = {
  builds: Record<string, { list: Trigger[] | null; err: string; at: number }>; // per vault project
};
export const useCloudStore = makeStore<CloudState>(() => ({ builds: {} }));
const set = useCloudStore.setState;

/** The GCP projects and locations linked to a vault project, while Cloud Build is switched on; empty otherwise. */
export const cloudOf = (project: string): CloudRef[] => {
  const s = settings();
  return s.integrations?.cloudbuild?.on === true ? refsOf(s.cloudbuild?.[project]) : [];
};

// ponytail: refreshed when the title bar shows or the menu opens, at most once a minute; no background polling
const FRESH = 60_000;
/** The project's triggers and their last builds, unless they arrived less than a minute ago. One call per linked
 *  project and location, side by side: the last 50 builds there, so a trigger with none among them is not listed. A
 *  ref that fails leaves the others' triggers and names itself in the error. */
export async function loadBuilds(project: string, force = false) {
  const refs = cloudOf(project);
  const had = useCloudStore.getState().builds[project];
  if (!refs.length || (!force && had && Date.now() - had.at < FRESH)) return;
  set(draft => {
    draft.builds[project] = { list: had?.list ?? null, err: "", at: Date.now() };
  });
  const answers = await Promise.allSettled(
    refs.map(async ref => {
      const path = `/v1/projects/${ref.project}/locations/${ref.location}/builds?pageSize=50`;
      const list = triggersOf(await backend.integrationCall("cloudbuild", "GET", path, null));
      return refs.length > 1 ? list.map(trigger => ({ ...trigger, place: placeOf(ref) })) : list;
    }),
  );
  const list = answers.flatMap(a => (a.status === "fulfilled" ? a.value : []));
  const errs = answers.flatMap((a, i) =>
    a.status === "rejected" ? [refs.length > 1 ? `${placeOf(refs[i])}: ${a.reason}` : String(a.reason)] : [],
  );
  const failedAll = errs.length === refs.length;
  set(draft => {
    draft.builds[project] = { list: failedAll ? (had?.list ?? null) : list, err: errs.join("\n"), at: Date.now() };
  });
}
// gcloud is asked for its account once; a failure (not signed in) is remembered too and opens the link unchanged
let account: Promise<string> | null = null;
/** A build's log in the browser, as the account gcloud is signed in with; only the Google Cloud console (domain/cloudbuild keeps the rest out). */
export const openBuild = async (url: string) => {
  if (!url) return;
  account ??= backend.gcloudStatus().catch(() => "");
  return backend.openUrl(withAuthuser(url, await account));
};
