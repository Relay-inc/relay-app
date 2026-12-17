import { pipeKey } from "../../../domain/orchestrator/rules";
import { pipeTone } from "../../../domain/pipeline/rules";
import { pauseAllPipelines, pausePipeline, pipeStates } from "../../../application/pipeline/runner";
import { select } from "../../../application/navigation/navigation";
import { settings } from "../../../application/settings/settings";
import { projectLabel } from "../../../application/workspace/vault";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";
import { Switch } from "../settings/Switch";
import { CHIP } from "../navigation/SidebarRow";

const TH = "font-medium py-1.5 px-2.5 border-b border-separator-strong";

/** Every switched-on pipeline in one place, so the sidebar needs no row per pipeline: its state, its agents, its own
 *  pause, and the pause for all of them. A row opens the pipeline's conversation. */
export function PipelinesView() {
  const { t, tn } = useT();
  const { rows, all } = useDerived(() => ({
    rows: pipeStates().map(state => ({ ...state, own: !!settings().pipelines?.[state.project]?.paused })),
    all: !!settings().pipelinesPaused,
  }));
  return (
    <div className="flex flex-col gap-3 pt-2">
      <div className="flex items-center gap-2.5">
        <span className="ml-auto text-xs text-secondary">{t("auto.runPipelines")}</span>
        <Switch id="pipes-all" on={!all} label={t("auto.runPipelines")} onToggle={on => void pauseAllPipelines(!on)} />
      </div>
      <table className="w-full table-fixed border-collapse text-[13px]">
        <thead>
          <tr className="text-xs text-secondary text-left">
            <th scope="col" className={`${TH} w-[40%]`}>
              {t("pv.project")}
            </th>
            <th scope="col" className={TH}>
              {t("pv.state")}
            </th>
            <th scope="col" className={TH}>
              {t("pv.agents")}
            </th>
            <th scope="col" className={`${TH} w-14`}>
              <span className="sr-only">{t("pv.runs")}</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map(row => {
            const tone = pipeTone(row);
            const state =
              tone === "wait"
                ? tn("po.waits", row.waits)
                : tone === "run"
                  ? t("pv.running")
                  : row.own
                    ? t("pp.paused")
                    : t("pp.pausedAll");
            return (
              <tr
                key={row.project}
                className={`border-b border-separator last:border-0 hover:bg-fill ${row.paused ? "text-secondary" : ""}`}
                onClick={() => void select(pipeKey(row.project))}
              >
                <th scope="row" className="text-left font-medium py-2 px-2.5">
                  <button
                    className="text-left bg-transparent border-0 p-0 font-medium text-inherit truncate max-w-full"
                    onClick={e => {
                      e.stopPropagation(); // the row opens it too: once
                      void select(pipeKey(row.project));
                    }}
                  >
                    {projectLabel(row.project)}
                  </button>
                </th>
                <td className="py-2 px-2.5 whitespace-nowrap truncate">
                  <span
                    className={`inline-flex items-center h-5 px-2 rounded-full text-[11px] font-medium ${CHIP[tone]}`}
                  >
                    {state}
                  </span>
                </td>
                <td className="py-2 px-2.5 whitespace-nowrap tabular-nums">
                  {row.running} / {row.parallel}
                </td>
                <td className="py-2 px-2.5" onClick={e => e.stopPropagation()}>
                  <Switch
                    id={`pipe-on-${row.project}`}
                    on={!row.own}
                    label={projectLabel(row.project)}
                    onToggle={on => void pausePipeline(row.project, !on)}
                  />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
