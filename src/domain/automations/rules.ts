import type { Key } from "../../shared/i18n";
import type { Automation, EventKind, Listed, Result, Trigger } from "./types";

// Automations without the app's state: a new one, its trigger in words, what the sheet refuses, the header's counts,
// and the settings map edited (settings.automations: project -> list).

type T = (key: Key, params?: Record<string, string | number>) => string;

/** A new automation: off nothing, weekdays at 09:00, Ask, an hour's grace. */
export const newAutomation = (now: number): Automation => ({
  id: `a${now.toString(36)}`,
  name: "",
  on: true,
  prompt: "",
  trigger: { kind: "weekdays", time: "09:00", day: 1 },
  precheck: "",
  model: "",
  permissions: "ask",
  grace: 60,
  repo: "",
});

export const EVENTS: EventKind[] = ["workflow-failed", "review-requested", "issue-labeled"];
export const isEvent = (trigger: Trigger): trigger is Trigger & { kind: EventKind } =>
  (EVENTS as string[]).includes(trigger.kind);

const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

/** The trigger in words, as the list and the detail say it: "Weekdays 09:00", "Mondays 07:00", "Hourly at :15". */
export function triggerWords(trigger: Trigger, t: T, locale = "en") {
  const { kind, time } = trigger;
  if (isEvent(trigger))
    return t(`auto.when.${trigger.kind}`, { branch: trigger.branch ?? "", label: trigger.label ?? "" });
  if (kind === "cron") return t("auto.when.cron", { cron: trigger.cron ?? "" });
  if (kind === "hourly") return t("auto.when.hourly", { min: time.slice(3) || "00" });
  if (kind === "weekly") {
    // 2023-01-01 was a Sunday: day 0
    const day = new Date(2023, 0, 1 + (trigger.day ?? 1)).toLocaleDateString(locale, { weekday: "long" });
    return t("auto.when.weekly", { day, time });
  }
  return t(kind === "daily" ? "auto.when.daily" : "auto.when.weekdays", { time });
}

/** Why the sheet cannot save it yet, null when it can. */
export function problem(a: Automation, project: string): Key | null {
  if (!a.name.trim()) return "auto.err.name";
  if (!project) return "auto.err.project";
  if (!a.prompt.trim()) return "auto.err.prompt";
  if (isEvent(a.trigger)) {
    if (a.trigger.kind === "workflow-failed" && !a.trigger.branch?.trim()) return "auto.err.branch";
    if (a.trigger.kind === "issue-labeled" && !a.trigger.label?.trim()) return "auto.err.label";
    return a.repo ? null : "auto.err.repo";
  }
  if (a.trigger.kind === "cron" ? !a.trigger.cron?.trim() : !TIME.test(a.trigger.time)) return "auto.err.when";
  if (!Number.isInteger(a.grace) || a.grace < 0) return "auto.err.grace";
  return null;
}

/** What the prompt (or the precheck) seems to need that a work machine does not have: mail and the trackers are
 *  answered by the app on this Mac, and there is no `gh` there. A guess from its words, so it only warns. */
export function missingThere({ prompt, precheck }: Pick<Automation, "prompt" | "precheck">): Key[] {
  const text = `${prompt}\n${precheck}`;
  const needs: [RegExp, Key][] = [
    [/\b(e-?mails?|inbox|mailbox|himalaya)\b/i, "auto.need.mail"],
    [/\b(productive|trello|linear|jira|slack)\b/i, "auto.need.tracker"],
    [/\bgh\s+(api|issue|pr|run|repo|search|workflow|release)\b/, "auto.need.gh"],
  ];
  return needs.filter(([word]) => word.test(text)).map(([, key]) => key);
}

export const lastResult = (a: Listed): Result | null => a.runs[0]?.result ?? null;
/** The header's summary: how many wait on the user (their last run needs them) and how many are on. */
export const counts = (list: Listed[]) => ({
  need: list.filter(a => lastResult(a) === "needs-you").length,
  on: list.filter(a => a.on).length,
});
/** The list per project, projects by name, each project's automations by name. */
export function byProject(list: Listed[]): [string, Listed[]][] {
  const groups = new Map<string, Listed[]>();
  for (const a of [...list].sort((x, y) => x.name.localeCompare(y.name)))
    groups.set(a.project, [...(groups.get(a.project) ?? []), a]);
  return [...groups].sort(([x], [y]) => x.localeCompare(y));
}

type Map = Record<string, Automation[]>;
/** The settings map with `a` saved under `project`, taken out of the project it was in before. */
export function saved(map: Map | undefined, project: string, a: Automation): Map {
  const out = removed(map, a.id);
  return { ...out, [project]: [...(out[project] ?? []), a] };
}
/** The settings map without automation `id`; a project left without any is dropped. */
export function removed(map: Map | undefined, id: string): Map {
  return Object.fromEntries(
    Object.entries(map ?? {})
      .map(([project, list]) => [project, list.filter(a => a.id !== id)] as const)
      .filter(([, list]) => list.length),
  );
}
/** The configured part of a listed automation (what the settings keep). */
export const configOf = ({ project: _p, next: _n, runs: _r, error: _e, ...a }: Listed): Automation => a;
