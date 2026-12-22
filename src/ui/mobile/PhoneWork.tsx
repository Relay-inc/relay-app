import { useState } from "react";
import {
  fraction,
  projectIn,
  shortPr,
  type WorkAgent,
  type WorkNeed,
  type WorkProject,
} from "../../domain/mobile/work";
import { slide } from "../../application/motion";
import {
  answerTicket,
  ignoreTicket,
  openReview,
  pickProject,
  setPaused,
  unignoreTicket,
  useWorkStore,
} from "../../application/mobile/work";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { Label } from "./PhoneParts";

/** Work (design: Work): the Mac's board pipelines, one at a time. Stage counts, what needs a person (ignore it, answer
 *  it), the agents with their progress and step, PRs ready to review (they open the review screen), what is up next, and
 *  Pause. It is what the Mac last published: nothing here starts an agent, the Mac's pipeline does what it is told. */
export function WorkBody() {
  const { t } = useT();
  const work = useWorkStore(s => s.work);
  const picked = useWorkStore(s => s.project);
  const error = useWorkStore(s => s.error);
  const notice = useWorkStore(s => s.notice);
  const done = useWorkStore(s => s.done);
  const project = projectIn(work, picked);
  if (!project)
    return (
      <>
        {error ? <p className="phone-error">{error}</p> : null}
        <section className="flex flex-col items-center gap-1 rounded-2xl bg-well px-4 py-6 text-center">
          <span className="grid size-11 place-items-center rounded-full bg-accent-soft text-accent-text">
            <Icon name="check" className="glyph size-5 stroke-2" />
          </span>
          <span className="mt-2 text-lg font-semibold">{t("phone.work.emptyTitle")}</span>
          <span className="max-w-72 text-sm leading-snug text-secondary">{t("phone.work.emptyHelp")}</span>
        </section>
      </>
    );
  const need = project.need.filter(n => !done.includes(`need:${project.project}:${n.ticket}`));
  const ignored = project.ignored.filter(x => !done.includes(`ignored:${project.project}:${x.id}`));
  const prs = (work?.prs ?? []).filter(pr => pr.project === project.project && !done.includes(`merge:${pr.id}`));
  return (
    <>
      {error ? <p className="phone-error">{error}</p> : null}
      {notice ? <p className="phone-error">{notice}</p> : null}
      {work && work.projects.length > 1 ? <Picker projects={work.projects} current={project.project} /> : null}
      <Counts project={project} />
      {project.paused || project.all ? (
        <p className="rounded-xl bg-soon/10 px-3.5 py-2.5 text-sm leading-snug">
          {t(project.all ? "phone.work.pausedAll" : "phone.work.paused")}
        </p>
      ) : null}
      {need.length ? (
        <section className="flex flex-col gap-2">
          <Label accent className="mx-1">
            {t("phone.work.needs", { n: need.length })}
          </Label>
          {need.map(n => (
            <NeedCard key={n.ticket} project={project.project} need={n} />
          ))}
        </section>
      ) : null}
      {project.agents.length ? (
        <section className="flex flex-col gap-2">
          <Label className="mx-1">{t("phone.work.agents", { n: project.agents.length })}</Label>
          {project.agents.map(a => (
            <Agent key={a.ticket} agent={a} />
          ))}
        </section>
      ) : null}
      {prs.length ? (
        <section className="flex flex-col gap-2">
          <Label className="mx-1">{t("phone.work.ready", { n: prs.length })}</Label>
          {prs.map(pr => (
            <button
              key={pr.id}
              className="flex min-h-14 items-center gap-3 rounded-2xl border border-separator-strong px-3.5 py-2.5 text-left active:bg-fill"
              onClick={() => slide("in", () => openReview(pr.id))}
            >
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="truncate text-base font-semibold">{pr.title}</span>
                <span className="truncate text-xs text-secondary">
                  {shortPr(pr)} · +{pr.additions} −{pr.deletions}
                </span>
              </div>
              <span className="text-sm font-semibold text-accent-text">{t("phone.work.review")}</span>
            </button>
          ))}
        </section>
      ) : null}
      {project.next.length ? (
        <section className="flex flex-col">
          <Label className="mx-1 mb-1">{t("phone.work.upNext", { n: project.next.length })}</Label>
          {project.next.map(n => (
            <div
              key={`${n.ref}${n.title}`}
              className="flex min-h-11 items-baseline gap-2 border-b border-separator px-1 py-2.5 last:border-b-0"
            >
              {n.ref ? <span className="text-sm text-secondary tabular-nums">#{n.ref}</span> : null}
              <span className="min-w-0 flex-1 truncate">{n.title}</span>
            </div>
          ))}
        </section>
      ) : null}
      {ignored.length ? (
        <section className="flex flex-col">
          <Label className="mx-1 mb-1">{t("phone.work.ignored", { n: ignored.length })}</Label>
          {ignored.map(x => (
            <Ignored key={x.id} project={project.project} id={x.id} refNo={x.ref} title={x.title} />
          ))}
        </section>
      ) : null}
      <PauseButton project={project} />
    </>
  );
}

function Picker({ projects, current }: { projects: WorkProject[]; current: string }) {
  return (
    <div role="tablist" className="-mx-4 flex flex-none gap-2 overflow-x-auto px-4">
      {projects.map(p => (
        <button
          key={p.project}
          role="tab"
          aria-selected={p.project === current}
          className={`h-10 flex-none rounded-full px-4 text-sm font-semibold ${p.project === current ? "bg-accent text-on-accent" : "bg-well text-label"}`}
          onClick={() => pickProject(p.project)}
        >
          {p.name}
        </button>
      ))}
    </div>
  );
}

function Counts({ project }: { project: WorkProject }) {
  const { t } = useT();
  const cells = [
    { n: project.counts.next, label: t("phone.work.stageNext") },
    { n: project.counts.building, label: t("phone.work.stageBuilding") },
    { n: project.counts.review, label: t("phone.work.stageReview") },
    { n: project.counts.done, label: t("phone.work.stageDone") },
  ];
  return (
    <div className="grid grid-cols-4 gap-2" aria-label={project.name}>
      {cells.map(cell => (
        <div key={cell.label} className="flex flex-col items-center gap-0.5 rounded-xl bg-well py-2.5">
          <span className="text-2xl font-bold tabular-nums">{cell.n}</span>
          <span className="text-xs text-secondary">{cell.label}</span>
        </div>
      ))}
    </div>
  );
}

function NeedCard({ project, need }: { project: string; need: WorkNeed }) {
  const { t } = useT();
  const busy = useWorkStore(s => !!s.busy);
  const [open, setOpen] = useState(false);
  const [words, setWords] = useState("");
  const send = (kind: "answer" | "approve" | "changes" | "retry", text: string) =>
    void answerTicket(project, need.ticket, kind, text);
  const plan = need.kind === "plan";
  // what the card says: the question itself, else why it is here
  const said = need.question || t(`phone.work.need.${need.kind}`);
  return (
    <div className="flex flex-col gap-2.5 rounded-2xl border-2 border-accent p-3.5">
      <div className="flex flex-col gap-1">
        <div className="flex items-baseline gap-2">
          {need.ref ? <span className="text-sm text-secondary tabular-nums">#{need.ref}</span> : null}
          <span className="min-w-0 flex-1 truncate text-base font-semibold">{need.title}</span>
        </div>
        <span className={`text-sm leading-snug whitespace-pre-line ${open ? "" : "line-clamp-4"}`}>{said}</span>
      </div>
      {open && need.kind !== "failed" && need.kind !== "moved" ? (
        <div className="flex flex-col gap-2">
          {!plan && need.options.length ? (
            <div className="flex flex-wrap gap-2">
              {need.options.map(option => (
                <button
                  key={option}
                  className="min-h-11 rounded-full border border-accent bg-accent-soft px-4 text-sm font-semibold text-accent-text disabled:opacity-50"
                  disabled={busy}
                  onClick={() => send("answer", option)}
                >
                  {option}
                </button>
              ))}
            </div>
          ) : null}
          <textarea
            rows={2}
            className="resize-none rounded-xl border border-separator-strong bg-bg px-3 py-2.5 text-base leading-snug outline-none placeholder:text-tertiary focus:border-accent"
            placeholder={t("phone.work.reply")}
            aria-label={t("phone.work.reply")}
            value={words}
            onChange={e => setWords(e.target.value)}
          />
          <div className="flex gap-2">
            {plan ? (
              <button
                className="h-11 flex-1 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
                disabled={busy}
                onClick={() => send("approve", words)}
              >
                {t("phone.work.approvePlan")}
              </button>
            ) : null}
            <button
              className={`h-11 flex-1 rounded-xl font-semibold disabled:opacity-50 ${plan ? "border border-separator-strong bg-bg" : "bg-accent text-on-accent"}`}
              disabled={busy || !words.trim()}
              onClick={() => send(plan ? "changes" : "answer", words.trim())}
            >
              {t(plan ? "phone.work.askChanges" : "phone.work.send")}
            </button>
          </div>
        </div>
      ) : null}
      <div className="flex gap-2">
        <button
          className="h-11 flex-1 rounded-xl border border-separator-strong bg-bg font-semibold disabled:opacity-50"
          disabled={busy}
          onClick={() => void ignoreTicket(project, need.ticket)}
        >
          {t("phone.work.ignore")}
        </button>
        {need.kind === "failed" ? (
          <button
            className="h-11 flex-1 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
            disabled={busy}
            onClick={() => send("retry", "")}
          >
            {t("phone.work.retry")}
          </button>
        ) : need.kind === "moved" ? null : (
          <button
            className="h-11 flex-1 rounded-xl bg-accent font-semibold text-on-accent"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {t(plan ? "phone.work.plan" : "phone.work.answer")}
          </button>
        )}
      </div>
    </div>
  );
}

function Agent({ agent }: { agent: WorkAgent }) {
  const { t } = useT();
  const bar = fraction(agent);
  const step = agent.phase === "build" ? agent.note : t(`phone.work.phase.${agent.phase}`);
  return (
    <div className="flex flex-col gap-2 rounded-2xl bg-well p-3.5">
      <div className="flex items-baseline gap-2">
        {agent.ref ? <span className="text-sm text-secondary tabular-nums">#{agent.ref}</span> : null}
        <span className="min-w-0 flex-1 truncate text-base font-semibold">{agent.title}</span>
        {agent.stuck ? <span className="text-xs font-semibold text-soon">{t("phone.work.stuck")}</span> : null}
      </div>
      {agent.total ? (
        <div
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={agent.total}
          aria-valuenow={agent.done}
          className="h-1.5 overflow-hidden rounded-full bg-fill-2"
        >
          <div
            className={`h-full rounded-full ${agent.stuck ? "bg-soon" : "bg-accent"}`}
            style={{ width: `${bar * 100}%` }}
          />
        </div>
      ) : null}
      <span className="truncate text-sm text-secondary">
        {[agent.total ? t("phone.work.steps", { done: agent.done, total: agent.total }) : "", step]
          .filter(Boolean)
          .join(" · ")}
      </span>
    </div>
  );
}

function Ignored({ project, id, refNo, title }: { project: string; id: string; refNo: string; title: string }) {
  const { t } = useT();
  const busy = useWorkStore(s => !!s.busy);
  return (
    <div className="flex min-h-11 items-center gap-2 border-b border-separator px-1 py-1.5 last:border-b-0">
      {refNo ? <span className="text-sm text-secondary tabular-nums">#{refNo}</span> : null}
      <span className="min-w-0 flex-1 truncate">{title}</span>
      <button
        className="h-11 px-3 text-sm font-semibold text-accent-text disabled:opacity-50"
        disabled={busy}
        onClick={() => void unignoreTicket(project, id)}
      >
        {t("phone.work.unignore")}
      </button>
    </div>
  );
}

function PauseButton({ project }: { project: WorkProject }) {
  const { t } = useT();
  const busy = useWorkStore(s => !!s.busy);
  return (
    <button
      className="h-12 rounded-2xl bg-well font-semibold disabled:opacity-50"
      disabled={busy || project.all}
      onClick={() => void setPaused(project.project, !project.paused)}
    >
      {t(project.paused ? "phone.work.resume" : "phone.work.pause")}
    </button>
  );
}
