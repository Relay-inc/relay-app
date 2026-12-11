import { removed, saved } from "../../domain/automations/rules";
import type { Automation, Listed, Trigger } from "../../domain/automations/types";
import * as backend from "../../infrastructure/backend";
import { makeStore } from "../make-store";
import { toast } from "../navigation/navigation";
import { saveMainSettings, settings } from "../settings/settings";

// The Automations view: the list the backend gives (settings plus next run and history), which one is open, and the
// sheet. Kept in the settings like the board pipelines; the backend's scheduler reads them from there.

/** `sheet`: the automation being made or edited and its project, null while closed. */
type AutomationsState = {
  list: Listed[];
  open: string;
  sheet: { a: Automation; project: string; isNew: boolean } | null;
};
export const useAutomationsStore = makeStore<AutomationsState>(() => ({ list: [], open: "", sheet: null }));

export async function loadAutomations() {
  const list = await backend.automations().catch(() => null);
  if (list)
    useAutomationsStore.setState(draft => {
      draft.list = list;
    });
}
/** At start: the list, again whenever a run starts or a worker changes (its result). */
export function watchAutomations() {
  void loadAutomations();
  void backend.onAutomations(() => void loadAutomations());
}

export const openAutomation = (id: string) =>
  useAutomationsStore.setState(draft => {
    draft.open = draft.open === id ? "" : id;
  });
export const editAutomation = (a: Automation, project: string, isNew = false) =>
  useAutomationsStore.setState(draft => {
    draft.sheet = { a, project, isNew };
  });
export const closeSheet = () =>
  useAutomationsStore.setState(draft => {
    draft.sheet = null;
  });

async function store(map: Record<string, Automation[]>) {
  const failed = await saveMainSettings({ ...settings(), automations: map });
  if (failed) toast(failed);
  else await loadAutomations();
  return !failed;
}
export const saveAutomation = (project: string, a: Automation) => store(saved(settings().automations, project, a));
export const deleteAutomation = (id: string) => store(removed(settings().automations, id));
export const setAutomationOn = (project: string, a: Automation, on: boolean) => saveAutomation(project, { ...a, on });
export const runNow = (id: string) =>
  backend
    .automationRun(id)
    .then(loadAutomations)
    .catch(error => toast(String(error)));
/** The project's checkouts a run can work in. */
export const automationRepos = (project: string) => backend.pipelineRepos(project, []).catch(() => []);
/** A trigger's next three runs (ms), or why it is no trigger. */
export const nextRuns = (trigger: Trigger) => backend.automationNext(trigger).catch((error: unknown) => String(error));
