import { pickedOf } from "../../domain/pipeline/rules";
import { projectsOf, refOf, refsOf, sameRef, type CloudRef, type Detected } from "../../domain/cloudbuild/rules";
import type { Message } from "../../domain/settings/types";
import * as backend from "../../infrastructure/backend";
import { t } from "../../shared/i18n";
import { useSettingsStore } from "./store";
import { save } from "./window";

// Settings for Cloud Build: gcloud's login on its page in Integrations (nothing is stored, like GitHub's gh), the GCP
// projects and locations per vault project in Settings › Projects, typed or found in the project's Terraform.

const current = () => useSettingsStore.getState().settings;

/** The account gcloud is signed in with, or why not; the status line and the Connect button follow it. */
export async function checkCloudbuild() {
  useSettingsStore.setState(draft => {
    draft.integrations.cloudbuild = { account: "", error: "" };
  });
  try {
    const account = await backend.gcloudStatus();
    useSettingsStore.setState(draft => {
      draft.integrations.cloudbuild.account = account;
    });
  } catch (error) {
    useSettingsStore.setState(draft => {
      draft.integrations.cloudbuild.error = String(error);
    });
  }
}
/** Every project the login can see (a few pages at most), as picker options. */
export async function cloudProjects() {
  const list = [];
  let page = "";
  // ponytail: 5 pages of 200 projects, a login with more should type the project id
  for (let n = 0; n < 5; n++) {
    const answer = (await backend.integrationCall(
      "cloudbuild",
      "GET",
      `/v1/projects?pageSize=200${page ? `&pageToken=${encodeURIComponent(page)}` : ""}`,
      null,
    )) as { nextPageToken?: string };
    list.push(...projectsOf(answer));
    page = answer.nextPageToken ?? "";
    if (!page) break;
  }
  return list.sort((a, b) => a.name.localeCompare(b.name));
}
/** The Check button: the account, then the projects it can see. */
export async function testCloudbuild(): Promise<Message> {
  await checkCloudbuild();
  const { account, error } = useSettingsStore.getState().integrations.cloudbuild;
  if (!account) return { text: error, ok: false };
  try {
    const projects = await cloudProjects();
    return { text: t("cb.connected", { account, n: projects.length }), ok: true };
  } catch (error) {
    return { text: String(error), ok: false };
  }
}
/** The GCP projects and locations linked to a vault project. */
export const linkedRefs = (vaultProject: string) => refsOf(current().cloudbuild?.[vaultProject]);
function setRefs(vaultProject: string, refs: CloudRef[]) {
  const cloudbuild = { ...current().cloudbuild };
  if (refs.length) cloudbuild[vaultProject] = refs;
  else delete cloudbuild[vaultProject];
  return save({ ...current(), cloudbuild });
}
/** Link one more GCP project and location (or several, from the Terraform); false when one is not a valid id. */
export function addCloudbuild(vaultProject: string, refs: { project: string; location: string }[]) {
  const add = refs.map(r => refOf(r.project, r.location));
  if (!add.length || add.some(r => !r)) return false;
  void setRefs(vaultProject, refsOf([...linkedRefs(vaultProject), ...add]));
  return true;
}
/** Unlink one GCP project and location. */
export const removeCloudbuild = (vaultProject: string, ref: CloudRef) =>
  setRefs(
    vaultProject,
    linkedRefs(vaultProject).filter(r => !sameRef(r, ref)),
  );
/** What the project's Terraform points Cloud Build at, in its checkouts on this Mac (the pipeline's, with the ones
 *  picked by hand), and only the GCP projects the gcloud login sees: a stale or mistyped id is never offered. */
export async function detectCloudbuild(vaultProject: string, seen: { id: string }[]): Promise<Detected[]> {
  const found = await backend.cloudbuildDetect(vaultProject, pickedOf(current().pipelines?.[vaultProject]));
  return found.filter(d => seen.some(p => p.id === d.project));
}
