import { useEffect, useState, type ReactNode } from "react";
import { EVENTS, isEvent, missingThere, problem } from "../../../domain/automations/rules";
import type { Automation, EventKind, Permissions, TriggerKind } from "../../../domain/automations/types";
import {
  automationRepos,
  closeSheet,
  deleteAutomation,
  nextRuns,
  saveAutomation,
} from "../../../application/automations/automations";
import { pollMachines } from "../../../application/conversations/polls";
import { useConversationsStore } from "../../../application/conversations/store";
import { agentOf, onAgents } from "../../../application/agents/agents";
import { projectsByLabel } from "../../../application/workspace/vault";
import { useDerived } from "../../hooks/useDerived";
import { useDialog } from "../../hooks/useDialog";
import { useT } from "../../hooks/useT";

const KINDS: TriggerKind[] = ["hourly", "daily", "weekdays", "weekly", "cron"];
const PERMISSIONS: Permissions[] = ["ask", "edits", "full"];
const MONO = "font-mono text-xs";

function Row({
  label,
  htmlFor,
  children,
  last = false,
}: {
  label: string;
  htmlFor?: string;
  children: ReactNode;
  last?: boolean;
}) {
  return (
    <div
      className={`grid grid-cols-[132px_minmax(0,1fr)] gap-3 items-start py-2 ${last ? "" : "border-b border-separator"}`}
    >
      {htmlFor ? (
        <label className="text-[13px] text-secondary pt-1.5" htmlFor={htmlFor}>
          {label}
        </label>
      ) : (
        <span className="text-[13px] text-secondary pt-1.5">{label}</span>
      )}
      <div className="min-w-0">{children}</div>
    </div>
  );
}
const Hint = ({ children }: { children: ReactNode }) => (
  <div className="text-xs text-secondary mt-1.5 leading-snug">{children}</div>
);

/** New or edit an automation: name, project, prompt, when, the precheck, model, permissions and the missed-run grace.
 *  The agent is one that can be an orchestrator worker (`caps.orch`), which is what a run is. */
export function AutomationSheet({
  a: start,
  project: from,
  isNew,
}: {
  a: Automation;
  project: string;
  isNew: boolean;
}) {
  const { t, locale } = useT();
  const [a, setA] = useState(start);
  const [project, setProject] = useState(from);
  const [repos, setRepos] = useState<{ slug: string; path: string }[]>([]);
  const [next, setNext] = useState<number[] | string>([]);
  const [busy, setBusy] = useState(false);
  // Full access runs unwatched on a schedule: switching to it takes the word FULL typed, not a click
  const [typed, setTyped] = useState("");
  const projects = useDerived(() => projectsByLabel(locale));
  const by = a.agent || "claude";
  // the one picked stays in the list when it was switched off since: a run then fails and says so
  const agents = useDerived(() => {
    const able = onAgents().filter(x => x.caps.orch);
    const picked = agentOf(by);
    return (picked && !able.includes(picked) ? [picked, ...able] : able).map(x => ({ id: x.id, name: x.name }));
  });
  const models = useDerived(() => agentOf(by)?.models ?? []);
  const machines = useConversationsStore(s => s.machineList);
  useEffect(() => void pollMachines(), []);
  const event = isEvent(a.trigger);
  const missing = a.machine ? missingThere(a) : [];
  const set = (patch: Partial<Automation>) => setA(x => ({ ...x, ...patch }));
  const setWhen = (patch: Partial<Automation["trigger"]>) => setA(x => ({ ...x, trigger: { ...x.trigger, ...patch } }));

  useEffect(() => {
    let live = true;
    if (project) void automationRepos(project).then(list => live && setRepos(list));
    return () => void (live = false);
  }, [project]);
  // the next three runs, or why the trigger is none
  useEffect(() => {
    let live = true;
    if (event) return;
    void nextRuns(a.trigger).then(list => live && setNext(list));
    return () => void (live = false);
  }, [a.trigger, event]);
  const fmt = (ms: number) =>
    new Date(ms).toLocaleString(locale, {
      weekday: "short",
      day: "numeric",
      month: "short",
      hour: "2-digit",
      minute: "2-digit",
    });

  const why =
    problem(a, project) ??
    (a.permissions === "full" && start.permissions !== "full" && typed.trim() !== "FULL" ? "auto.fullConfirm" : null);
  const save = async () => {
    if (why || busy) return;
    setBusy(true);
    if (await saveAutomation(project, { ...a, name: a.name.trim() })) closeSheet();
    setBusy(false);
  };
  const title = t(isNew ? "auto.new" : "auto.edit");
  const dialog = useDialog<HTMLFormElement>(title, closeSheet);
  return (
    <div
      className="fixed inset-0 z-50 grid place-items-center bg-black/30"
      onClick={e => {
        if (e.target === e.currentTarget) closeSheet();
      }}
    >
      <form
        {...dialog}
        className="outline-0 w-170 max-w-[calc(100vw-48px)] max-h-[calc(100vh-48px)] overflow-auto flex flex-col px-6 pt-5 pb-4 bg-bg border border-separator rounded-[14px] shadow-lg text-sm text-label"
        onSubmit={e => {
          e.preventDefault();
          void save();
        }}
      >
        <h2 className="m-0 mb-1 text-lg font-semibold">{title}</h2>
        <p className="m-0 mb-1.5 text-xs text-secondary">{t("auto.sheetHint")}</p>

        <Row label={t("auto.name")} htmlFor="auto-name">
          <input
            id="auto-name"
            className="field w-full"
            value={a.name}
            autoFocus
            onChange={e => set({ name: e.target.value })}
          />
        </Row>
        <Row label={t("auto.project")} htmlFor="auto-project">
          <select id="auto-project" className="field w-full" value={project} onChange={e => setProject(e.target.value)}>
            <option value="">{t("auto.pickProject")}</option>
            {projects.map(p => (
              <option key={p.name} value={p.name}>
                {p.label}
              </option>
            ))}
          </select>
        </Row>
        <Row label={t("auto.prompt")} htmlFor="auto-prompt">
          <textarea
            id="auto-prompt"
            className="field w-full h-20! py-2 leading-snug resize-none"
            value={a.prompt}
            onChange={e => set({ prompt: e.target.value })}
          />
          <Hint>{t("auto.lastHint")}</Hint>
        </Row>
        <Row label={t("auto.when")}>
          <div className="flex flex-wrap items-center gap-1.5">
            <div className="seg" role="radiogroup" aria-label={t("auto.when")}>
              {KINDS.map(kind => (
                <button
                  key={kind}
                  type="button"
                  role="radio"
                  aria-checked={a.trigger.kind === kind}
                  className={a.trigger.kind === kind ? "on" : ""}
                  onClick={() => setWhen({ kind })}
                >
                  {t(`auto.kind.${kind}`)}
                </button>
              ))}
              <button
                type="button"
                role="radio"
                aria-checked={event}
                className={event ? "on" : ""}
                onClick={() => event || setWhen({ kind: "workflow-failed" })}
              >
                {t("auto.kind.github")}
              </button>
            </div>
            {event ? (
              <>
                <select
                  aria-label={t("auto.event")}
                  className="field"
                  value={a.trigger.kind}
                  onChange={e => setWhen({ kind: e.target.value as EventKind })}
                >
                  {EVENTS.map(kind => (
                    <option key={kind} value={kind}>
                      {t(`auto.event.${kind}`)}
                    </option>
                  ))}
                </select>
                {a.trigger.kind === "workflow-failed" ? (
                  <input
                    aria-label={t("auto.branch")}
                    className={`field w-40 ${MONO}`}
                    placeholder={t("auto.branch")}
                    value={a.trigger.branch ?? ""}
                    spellCheck={false}
                    onChange={e => setWhen({ branch: e.target.value })}
                  />
                ) : a.trigger.kind === "issue-labeled" ? (
                  <input
                    aria-label={t("auto.label")}
                    className="field w-40"
                    placeholder={t("auto.label")}
                    value={a.trigger.label ?? ""}
                    onChange={e => setWhen({ label: e.target.value })}
                  />
                ) : null}
              </>
            ) : a.trigger.kind === "cron" ? (
              <input
                aria-label={t("auto.kind.cron")}
                className={`field w-40 ${MONO}`}
                placeholder="0 9 * * 1-5"
                value={a.trigger.cron ?? ""}
                onChange={e => setWhen({ cron: e.target.value })}
              />
            ) : (
              <>
                {a.trigger.kind === "weekly" ? (
                  <select
                    aria-label={t("auto.day")}
                    className="field"
                    value={a.trigger.day ?? 1}
                    onChange={e => setWhen({ day: Number(e.target.value) })}
                  >
                    {[1, 2, 3, 4, 5, 6, 0].map(day => (
                      <option key={day} value={day}>
                        {new Date(2023, 0, 1 + day).toLocaleDateString(locale, { weekday: "long" })}
                      </option>
                    ))}
                  </select>
                ) : null}
                <span className="text-[13px] text-secondary ml-1">{t("auto.at")}</span>
                <input
                  aria-label={t("auto.time")}
                  className="field w-24"
                  type="time"
                  value={a.trigger.time}
                  onChange={e => setWhen({ time: e.target.value })}
                />
              </>
            )}
          </div>
          <Hint>
            {event
              ? t("auto.eventHint")
              : typeof next === "string"
                ? next
                : t("auto.next", { list: next.map(fmt).join(" · ") })}
          </Hint>
        </Row>
        <Row label={t("auto.precheck")} htmlFor="auto-precheck">
          <input
            id="auto-precheck"
            className={`field w-full ${MONO}`}
            value={a.precheck}
            spellCheck={false}
            onChange={e => set({ precheck: e.target.value })}
          />
          <Hint>{t("auto.precheckHint")}</Hint>
        </Row>
        <Row label={t("auto.where")} htmlFor="auto-repo">
          <div className="flex gap-2">
            <select
              id="auto-repo"
              className="field min-w-0 flex-1"
              value={a.repo}
              onChange={e => set({ repo: e.target.value })}
            >
              <option value="">{t("auto.noRepo")}</option>
              {repos.map(r => (
                <option key={r.path} value={r.path}>
                  {r.slug}
                </option>
              ))}
            </select>
            {machines.length ? (
              <select
                aria-label={t("composer.runOn")}
                className="field"
                value={a.machine ?? ""}
                onChange={e => set({ machine: e.target.value })}
              >
                <option value="">{t("auto.thisMac")}</option>
                {machines.map(m => (
                  // only Claude Code runs there (relay-server orch.rs)
                  <option key={m.id} value={m.id} disabled={by !== "claude" || !m.runs.includes("claude")}>
                    {m.name}
                  </option>
                ))}
              </select>
            ) : (
              <span className="field flex items-center text-secondary">{t("auto.thisMac")}</span>
            )}
          </div>
          {a.machine ? <Hint>{t("auto.machineHint")}</Hint> : null}
          {missing.length ? (
            <div role="status" className="text-xs text-soon mt-1.5 leading-snug">
              {t("auto.missing", { list: missing.map(key => t(key)).join(", ") })}
            </div>
          ) : null}
        </Row>
        <Row label={t("auto.agent")}>
          <div className="flex gap-2">
            <select
              aria-label={t("auto.agent")}
              className="field"
              value={by}
              // a model is one agent's: the other starts on its own default
              onChange={e =>
                set({ agent: e.target.value, model: "", machine: e.target.value === "claude" ? a.machine : "" })
              }
            >
              {agents.map(x => (
                <option key={x.id} value={x.id}>
                  {x.name}
                </option>
              ))}
            </select>
            <select
              aria-label={t("auto.model")}
              className="field"
              value={a.model}
              onChange={e => set({ model: e.target.value })}
            >
              <option value="">{t("auto.modelDefault")}</option>
              {models.map(m => (
                <option key={m.id} value={m.id}>
                  {m.label}
                </option>
              ))}
            </select>
          </div>
        </Row>
        <Row label={t("auto.permissions")}>
          <div className="seg w-fit" role="radiogroup" aria-label={t("auto.permissions")}>
            {PERMISSIONS.map(p => (
              <button
                key={p}
                type="button"
                role="radio"
                aria-checked={a.permissions === p}
                className={a.permissions === p ? "on" : ""}
                onClick={() => set({ permissions: p })}
              >
                {t(`auto.perm.${p}`)}
              </button>
            ))}
          </div>
          <Hint>{t(`auto.permHint.${a.permissions}`)}</Hint>
          {a.permissions === "full" && start.permissions !== "full" ? (
            <input
              aria-label={t("auto.fullConfirm")}
              className={`field w-40 mt-2 ${MONO}`}
              placeholder="FULL"
              value={typed}
              onChange={e => setTyped(e.target.value)}
            />
          ) : null}
        </Row>
        {event ? null : (
          <Row label={t("auto.missed")} last>
            <div className="flex items-center gap-2 text-[13px]">
              {t("auto.graceBefore")}
              <input
                aria-label={t("auto.graceLabel")}
                className="field w-16"
                type="number"
                min={0}
                value={a.grace}
                onChange={e => set({ grace: Number(e.target.value) })}
              />
              {t("auto.graceAfter")}
            </div>
          </Row>
        )}

        <div className="flex items-center gap-2 mt-3">
          <label className="flex items-center gap-1.5 text-[13px]">
            <input type="checkbox" checked={a.on} onChange={e => set({ on: e.target.checked })} />
            {t("auto.on")}
          </label>
          {!isNew ? (
            <button
              type="button"
              className="btn text-late!"
              onClick={() => void deleteAutomation(a.id).then(ok => ok && closeSheet())}
            >
              {t("auto.delete")}
            </button>
          ) : null}
          {why ? <span className="text-xs text-secondary ml-2">{t(why)}</span> : null}
          <button type="button" className="btn ml-auto" onClick={closeSheet}>
            {t("pages.cancel")}
          </button>
          <button type="submit" className="btn btn-primary disabled:opacity-50" disabled={!!why || busy}>
            {t(isNew ? "pages.create" : "auto.save")}
          </button>
        </div>
      </form>
    </div>
  );
}
