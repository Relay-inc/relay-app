import { useEffect } from "react";
import {
  byProject,
  configOf,
  isEvent,
  lastResult,
  newAutomation,
  triggerWords,
} from "../../../domain/automations/rules";
import type { Listed, Result } from "../../../domain/automations/types";
import {
  editAutomation,
  openAutomation,
  runNow,
  setAutomationOn,
  useAutomationsStore,
} from "../../../application/automations/automations";
import { agentOf } from "../../../application/agents/agents";
import { pollMachines } from "../../../application/conversations/polls";
import { useConversationsStore } from "../../../application/conversations/store";
import { select } from "../../../application/navigation/navigation";
import { projectLabel } from "../../../application/workspace/vault";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";
import { Switch } from "../settings/Switch";
import { BETA_PILL } from "../settings/blocks";
import { AutomationSheet } from "./AutomationSheet";

/** A result's dot: filled for what has something (found, needs you, failed), a ring for nothing and skipped, a
 *  dashed ring for missed. */
const DOT: Record<Result, string> = {
  running: "border-[1.5px] border-accent",
  found: "bg-accent",
  "needs-you": "bg-soon",
  failed: "bg-late",
  nothing: "border-[1.5px] border-tertiary",
  skipped: "border-[1.5px] border-tertiary",
  missed: "border-[1.5px] border-dashed border-tertiary",
};
function ResultDot({ result }: { result: Result }) {
  const { t } = useT();
  return (
    <span className="inline-flex items-center gap-1.5 text-xs text-secondary">
      <i className={`size-2 rounded-full box-border ${DOT[result]}`} />
      {t(`auto.result.${result}`)}
    </span>
  );
}

/** Where an automation runs, by name; a machine the app does not know (yet) by what it is. */
function usePlace() {
  const { t } = useT();
  const machines = useConversationsStore(s => s.machineList);
  return (id?: string) => (id ? (machines.find(m => m.id === id)?.name ?? t("auto.server")) : t("auto.thisMac"));
}

/** The Automations view: per project its automations (trigger in words, where, next run, last result, on), the one
 *  opened with Run now, Edit and its runs, and the new/edit sheet. */
export function AutomationsView() {
  const { t, locale } = useT();
  const list = useAutomationsStore(s => s.list);
  const openId = useAutomationsStore(s => s.open);
  const sheet = useAutomationsStore(s => s.sheet);
  const groups = useDerived(() => byProject(list));
  const place = usePlace();
  useEffect(() => void pollMachines(), []);
  const open = list.find(a => a.id === openId);
  const when = (ms: number) => {
    const d = new Date(ms);
    const today = d.toDateString() === new Date().toDateString();
    return d.toLocaleString(
      locale,
      today ? { hour: "2-digit", minute: "2-digit" } : { weekday: "short", hour: "2-digit", minute: "2-digit" },
    );
  };
  return (
    <div className="flex flex-col gap-3 pt-2">
      <div className="flex items-center">
        <span className={BETA_PILL} title={t("labs.automationsHelp")}>
          {t("set.beta")}
        </span>
        <button className="btn btn-primary ml-auto" onClick={() => editAutomation(newAutomation(Date.now()), "", true)}>
          {t("auto.new")}
        </button>
      </div>
      {!list.length ? <div className="text-secondary text-center py-6">{t("auto.none")}</div> : null}
      <div className="flex gap-5 items-start">
        <div className="flex-1 min-w-0 flex flex-col gap-5">
          {groups.map(([project, items]) => (
            <section key={project}>
              <h2 className="m-0 mb-2 text-[13px] font-semibold">{projectLabel(project)}</h2>
              <table className="w-full table-fixed border-collapse text-[13px]">
                <thead>
                  <tr className="text-xs text-secondary text-left">
                    <th scope="col" className="font-medium py-1.5 px-2.5 border-b border-separator-strong w-[42%]">
                      {t("auto.col.automation")}
                    </th>
                    <th scope="col" className="font-medium py-1.5 px-2.5 border-b border-separator-strong">
                      {t("auto.col.where")}
                    </th>
                    <th scope="col" className="font-medium py-1.5 px-2.5 border-b border-separator-strong">
                      {t("auto.col.next")}
                    </th>
                    <th scope="col" className="font-medium py-1.5 px-2.5 border-b border-separator-strong">
                      {t("auto.col.last")}
                    </th>
                    <th scope="col" className="border-b border-separator-strong w-14">
                      <span className="sr-only">{t("auto.on")}</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {items.map(a => {
                    const last = lastResult(a);
                    return (
                      <tr
                        key={a.id}
                        className={`border-b border-separator last:border-0 hover:bg-fill ${a.id === openId ? "bg-accent-soft!" : ""} ${a.on ? "" : "text-secondary"}`}
                        onClick={() => openAutomation(a.id)}
                      >
                        <th scope="row" className="text-left font-medium py-2 px-2.5">
                          <button
                            className="text-left bg-transparent border-0 p-0 font-medium text-inherit"
                            onClick={e => {
                              e.stopPropagation(); // the row opens it too: once, not open and closed again
                              openAutomation(a.id);
                            }}
                          >
                            {a.name}
                          </button>
                          <div className="font-normal text-xs text-secondary">{triggerWords(a.trigger, t, locale)}</div>
                          {a.on && a.error ? (
                            <div className="font-normal text-xs text-late whitespace-normal">{a.error}</div>
                          ) : null}
                        </th>
                        <td className="py-2 px-2.5 whitespace-nowrap truncate">{place(a.machine)}</td>
                        <td className="py-2 px-2.5 whitespace-nowrap truncate">
                          {a.next ? when(a.next) : t(a.on && isEvent(a.trigger) ? "auto.onEvent" : "auto.off")}
                        </td>
                        <td className="py-2 px-2.5 whitespace-nowrap truncate">
                          {last ? <ResultDot result={last} /> : null}
                        </td>
                        <td className="py-2 px-2.5 whitespace-nowrap truncate" onClick={e => e.stopPropagation()}>
                          <Switch
                            id={`auto-on-${a.id}`}
                            on={a.on}
                            label={a.name}
                            onToggle={on => void setAutomationOn(a.project, configOf(a), on)}
                          />
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </section>
          ))}
        </div>
        {open ? <Detail a={open} when={when} /> : null}
      </div>
      {sheet ? <AutomationSheet key={sheet.a.id} a={sheet.a} project={sheet.project} isNew={sheet.isNew} /> : null}
    </div>
  );
}

function Detail({ a, when }: { a: Listed; when: (ms: number) => string }) {
  const { t, locale } = useT();
  const place = usePlace();
  const agent = useDerived(() => agentOf(a.agent || "claude")?.name);
  const duration = (from: number, to: number | null) => {
    if (!to) return "";
    const s = Math.max(0, Math.round((to - from) / 1000));
    return ` · ${s >= 60 ? t("auto.minSec", { m: Math.floor(s / 60), s: s % 60 }) : t("auto.sec", { s })}`;
  };
  return (
    <aside className="w-90 flex-none border-l border-separator pl-5">
      <div className="flex items-center gap-2">
        <h1 className="m-0 text-lg font-semibold min-w-0 truncate">{a.name}</h1>
        <button className="btn-icon ml-auto" aria-label={t("auto.close")} onClick={() => openAutomation(a.id)}>
          ×
        </button>
      </div>
      <p className="mt-1 mb-3 text-xs text-secondary">
        {[
          projectLabel(a.project),
          triggerWords(a.trigger, t, locale),
          place(a.machine),
          [agent, t(`auto.perm.${a.permissions}`)].filter(Boolean).join(", "),
        ].join(" · ")}
      </p>
      <div className="flex gap-2 mb-3.5">
        <button className="btn" onClick={() => void runNow(a.id)}>
          {t("auto.runNow")}
        </button>
        <button className="btn" onClick={() => editAutomation(configOf(a), a.project)}>
          {t("auto.editBtn")}
        </button>
      </div>
      <div className="bg-well rounded-[10px] px-3 py-2.5 text-[12.5px] leading-snug whitespace-pre-wrap">
        {a.prompt}
      </div>
      <h3 className="mt-4.5 mb-0.5 text-[11px] font-semibold tracking-[.06em] uppercase text-secondary">
        {t("auto.runs")}
      </h3>
      {a.runs.length ? null : <div className="text-xs text-secondary py-2">{t("auto.noRuns")}</div>}
      {a.runs.map(run => (
        <div
          key={`${run.at}-${run.worker ?? ""}`}
          className="flex gap-2.5 py-2.5 border-b border-separator last:border-0"
        >
          <span className="w-24 flex-none pt-0.5">
            <ResultDot result={run.result} />
          </span>
          <div className="min-w-0 text-[13px]">
            {run.worker ? (
              <button
                className="bg-transparent border-0 p-0 text-left text-accent-text hover:underline"
                onClick={() => void select(run.worker!)}
              >
                {when(run.at) + duration(run.at, run.ended)}
              </button>
            ) : (
              <div>{when(run.at)}</div>
            )}
            {run.summary ? <div className="text-xs text-secondary mt-0.5">{run.summary}</div> : null}
          </div>
        </div>
      ))}
    </aside>
  );
}
