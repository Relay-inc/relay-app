import { lastAi } from "../../../../application/conversations/selectors";
import { useDerived } from "../../../hooks/useDerived";
import { Markdown } from "../../../components/Markdown";
import type { SectionProps } from "./types";

/** A run that waits on the user: its report (what it did, then what it asks), else what its conversation last said. */
export function WorkerSection({ entry }: SectionProps<"worker">) {
  const { worker } = entry.subject;
  const said = useDerived(() => lastAi(worker.key));
  const report = worker.report;
  const text = report ? [report.summary, report.questions?.trim()].filter(Boolean).join("\n\n") : said;
  return <Markdown text={text} className="md-panel text-sm leading-relaxed text-secondary max-w-170" />;
}
