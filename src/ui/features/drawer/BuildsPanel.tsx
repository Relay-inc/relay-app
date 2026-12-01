import { Fragment, useEffect, useState } from "react";
import type { Tone } from "../../../domain/buddy/rules";
import { clock, currentOf, reachedOf, rowsOf, secsOf, type Row, type StepState } from "../../../domain/builds/steps";
import { buildsOf, loadBuildSteps, markBuildsSeen, readBuilds, type Build } from "../../../application/builds/builds";
import { openInBuddy, useBuddyStore } from "../../../application/buddy/buddy";
import { openBuild, useCloudStore } from "../../../application/cloudbuild/cloudbuild";
import { Glyph } from "../../components/Glyph";
import { Icon } from "../../components/Icon";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";
import { BUDDY_MARK } from "../buddy/mark";
import { CLOUDBUILD_MARK } from "../buddy/cloudmark";

const TONE_TEXT: Record<Tone, string> = { ok: "text-ok", fail: "text-late", busy: "text-soon", none: "text-tertiary" };
const SEGMENT: Record<StepState, string> = {
  done: "bg-ok",
  running: "bg-soon",
  failed: "bg-late",
  pending: "bg-separator-strong",
  skipped: "bg-separator-strong",
};
const when = (iso: string) =>
  iso ? new Date(iso).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" }) : "";
const hhmm = (at: number) => new Date(at).toLocaleTimeString(undefined, { timeStyle: "short" });

/** The time at mount, and every second while `live`: a running build's durations count up. */
function useNow(live: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!live) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [live]);
  return now;
}

function StepIcon({ state }: { state: StepState }) {
  const base = "size-3.5 flex-none";
  if (state === "running")
    return (
      <span className={`${base} grid place-items-center text-soon`}>
        <span className="size-2.5 rounded-full border-2 border-current border-r-transparent animate-spin"></span>
      </span>
    );
  const shape = {
    done: <path d="M5 12.5l4.5 4.5L19 7" />,
    failed: <path d="M7 7l10 10M17 7L7 17" />,
    pending: <circle cx="12" cy="12" r="6.5" />,
    skipped: <path d="M7 12h10" />,
  }[state];
  const tone = state === "done" ? "text-ok" : state === "failed" ? "text-late" : "text-tertiary";
  return (
    <svg
      className={`${base} ${tone} fill-none stroke-current`}
      viewBox="0 0 24 24"
      strokeWidth={state === "done" || state === "failed" ? 2.2 : 1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {shape}
    </svg>
  );
}

function StepLine({ row, buddy }: { row: Row; buddy: boolean }) {
  const { t } = useT();
  const failed = row.state === "failed";
  const dim = row.state === "pending" || row.state === "skipped";
  return (
    <li
      className={
        failed
          ? "flex flex-col gap-0.5 px-1 pt-1 pb-1.5 my-0.5 bg-raised border border-separator rounded-lg"
          : `h-7 flex items-center gap-2.5 px-1 ${dim ? "text-secondary" : ""}`
      }
    >
      <span
        className={`flex items-center gap-2.5 ${failed ? "h-5.5 font-medium" : "flex-1 min-w-0 h-full"} ${row.state === "running" ? "font-medium" : ""}`}
      >
        <StepIcon state={row.state} />
        <span className={`flex-1 min-w-0 truncate ${row.mono ? "font-mono text-xs" : ""}`}>{row.name}</span>
        {row.secs !== null && (
          <span
            className={`font-mono text-xs tabular-nums ${failed ? "text-late" : row.state === "running" ? "text-label" : "text-secondary"}`}
          >
            {clock(row.secs)}
          </span>
        )}
        {row.waits.length > 0 && <span className="text-xs">{t("builds.waits", { ids: row.waits.join(", ") })}</span>}
        {row.notRun && <span className="text-xs">{t("builds.notRun")}</span>}
      </span>
      {failed && (
        <span className="ml-6 text-xs text-secondary">{t(buddy ? "builds.failedBuddy" : "builds.failedCloud")}</span>
      )}
    </li>
  );
}

/** One pipeline or trigger: collapsed a status line and a bar with a segment per step, opened the list of steps. */
function BuildRow({ project, build }: { project: string; build: Build }) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const buddy = build.source === "buddy";
  const busy = build.tone === "busy";
  const now = useNow(busy && !!build.started);
  const steps = build.steps ?? [];
  const rows = rowsOf(steps, busy, now);
  const current = busy ? currentOf(steps) : null;
  const total = secsOf(build.started, build.finished, now);
  const meta = [build.place, when(build.at), build.branch, build.by].filter(Boolean).join(" · ");
  const toggle = () => {
    if (!open) void loadBuildSteps(project, build);
    setOpen(!open);
  };
  // the rows that run side by side, in one box with a line on the left
  const parts: Row[][] = [];
  for (const row of rows) {
    const last = parts[parts.length - 1];
    if (last && row.group > 0 && last[0].group === row.group) last.push(row);
    else parts.push([row]);
  }
  const failedStep = rows.some(row => row.state === "failed");
  const where = buddy ? "Buddy" : "Cloud";
  const go = () => (buddy ? openInBuddy(build.url) : void openBuild(build.url));

  return (
    <section className={`rounded-xl px-2 py-2.5 flex flex-col gap-2 ${open ? "bg-fill-2" : "hover:bg-fill-2"}`}>
      <button
        type="button"
        className="flex items-start gap-2.5 w-full text-left cursor-default"
        aria-expanded={open}
        title={t(buddy ? `bd.tone.${build.tone}` : `cb.tone.${build.tone}`)}
        onClick={toggle}
      >
        <span className={`mt-1 size-3 flex-none grid place-items-center ${TONE_TEXT[build.tone]}`}>
          {busy ? (
            <span className="size-3 rounded-full border-2 border-current border-r-transparent animate-spin"></span>
          ) : (
            <span className="size-2 rounded-full bg-current"></span>
          )}
        </span>
        <span className="flex-1 min-w-0 flex flex-col gap-0.5">
          <span className="flex justify-between gap-2">
            <span className="truncate text-[13px] font-medium">{build.name || t("cb.manual")}</span>
            {total !== null && <span className="font-mono text-xs text-secondary tabular-nums">{clock(total)}</span>}
          </span>
          <span className="flex items-center gap-1.5 text-xs text-secondary">
            <Glyph svg={buddy ? BUDDY_MARK : CLOUDBUILD_MARK} className="size-3 flex-none" viewBox="0 0 24 24" />
            <span className="truncate">{meta}</span>
          </span>
        </span>
        <Icon
          name="chevron"
          className={`glyph mt-0.5 size-3.5 flex-none text-tertiary transition-transform duration-150 ${open ? "" : "-rotate-90"}`}
        />
      </button>
      {rows.length > 0 && (
        <div className="ml-5.5 mr-6 flex gap-0.75" aria-hidden="true">
          {rows.map((row, i) => (
            <span key={i} className={`flex-1 h-1 rounded-xs ${SEGMENT[row.state]}`}></span>
          ))}
        </div>
      )}
      {!open && current && (
        <span className="ml-5.5 text-xs text-secondary">
          {t("builds.step", { n: current.n, total: current.total, name: "{name}" })
            .split("{name}")
            .map((part, i) => (
              <Fragment key={i}>
                {i > 0 && <span className="font-mono text-label">{current.step.name}</span>}
                {part}
              </Fragment>
            ))}
        </span>
      )}
      {open && (
        <>
          {rows.length === 0 && (
            <span className="ml-5.5 text-xs text-secondary">{t(busy ? "pr.loading" : "builds.noSteps")}</span>
          )}
          <ol className="ml-4.5 flex flex-col">
            {parts.map((part, i) =>
              part.length > 1 ? (
                <li key={i} className="flex">
                  <span className="w-0.5 my-1.5 rounded-xs bg-separator-strong" aria-hidden="true"></span>
                  <ol className="flex-1 flex flex-col">
                    {part.map((row, j) => (
                      <StepLine key={j} row={row} buddy={buddy} />
                    ))}
                  </ol>
                </li>
              ) : (
                <StepLine key={i} row={part[0]} buddy={buddy} />
              ),
            )}
          </ol>
          <div className="ml-5.5 flex items-center justify-between gap-2">
            <span className="text-xs text-secondary">
              {build.started &&
                t("builds.started", {
                  time: hhmm(Date.parse(build.started)),
                  n: current?.n ?? (reachedOf(steps) || steps.length),
                  total: steps.length,
                })}
            </span>
            <button
              type="button"
              className={`btn h-7 px-3 text-[12.5px] inline-flex items-center gap-1.5 cursor-pointer ${failedStep ? "btn-primary" : ""}`}
              onClick={go}
            >
              {t(failedStep ? `builds.openStep${where}` : `builds.open${where}`)}
              <Icon name="out" className="glyph size-3" />
            </button>
          </div>
        </>
      )}
    </section>
  );
}

/** The project's Buddy pipelines and Cloud Build triggers in one list, each with its last run; a row opens its steps,
 *  and its button the run in the browser. Opening the tab counts as having seen the failed ones (the title bar stops
 *  calling for them). */
export function BuildsPanel({ project }: { project: string }) {
  const { t } = useT();
  const builds = useDerived(() => buildsOf(project));
  const errs = [useBuddyStore(s => s.pipes[project]?.err), useCloudStore(s => s.builds[project]?.err)].filter(Boolean);
  const buddyLoaded = useBuddyStore(s => !!s.pipes[project]?.list);
  const cloudLoaded = useCloudStore(s => !!s.builds[project]?.list);
  const readAt = Math.max(
    useBuddyStore(s => s.pipes[project]?.at ?? 0),
    useCloudStore(s => s.builds[project]?.at ?? 0),
  );
  const loaded = buddyLoaded || cloudLoaded;
  useEffect(() => {
    void readBuilds(project, true);
  }, [project]);
  useEffect(() => markBuildsSeen(project), [project, builds]);
  const busy = builds.filter(build => build.tone === "busy").length;
  const failed = builds.filter(build => build.tone === "fail").length;

  return (
    <div className="flex flex-col gap-0.5 overflow-y-auto -mx-1 px-1">
      <div className="flex items-baseline justify-between px-2 pb-1">
        <span className="font-semibold text-[13px]">
          {t("drawer.builds")}
          {busy > 0 && ` · ${t("builds.busy", { n: busy })}`}
          {failed > 0 && ` · ${t("builds.failed", { n: failed })}`}
        </span>
        <span className="text-xs text-secondary">
          {busy > 0 ? t("builds.live") : readAt > 0 && t("builds.updated", { time: hhmm(readAt) })}
        </span>
      </div>
      {errs.map(err => (
        <div key={err} className="px-2 py-1.5 text-xs text-late whitespace-pre-line">
          {err}
        </div>
      ))}
      {!loaded && !errs.length && <div className="px-2 py-1.5 text-xs text-secondary">{t("pr.loading")}</div>}
      {loaded && !builds.length && <div className="px-2 py-1.5 text-xs text-secondary">{t("builds.empty")}</div>}
      {builds.map(build => (
        <BuildRow key={build.key} project={project} build={build} />
      ))}
    </div>
  );
}
