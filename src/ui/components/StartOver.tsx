import { useState } from "react";
import { useT } from "../hooks/useT";

/** The start over button of a pipeline's or the orchestrator's conversation, in its title bar: asks in place first.
 *  `help`: what starting over does, its tooltip. */
export function StartOver({ help, onConfirm }: { help: string; onConfirm: () => void }) {
  const { t } = useT();
  const [asking, setAsking] = useState(false);
  if (!asking)
    return (
      <button
        className="h-7 px-2.5 rounded-lg border-0 bg-transparent text-xs text-secondary whitespace-nowrap hover:bg-fill-2 hover:text-label cursor-default"
        title={help}
        onClick={() => setAsking(true)}
      >
        {t("po.reset")}
      </button>
    );
  // the bar is narrow: the two buttons only, what Start over does is in their tooltip
  return (
    <span className="flex flex-none items-center gap-1.5 text-xs" title={help}>
      <button
        className="h-7 px-2.5 rounded-lg border-0 bg-accent text-on-accent font-medium whitespace-nowrap cursor-default"
        onClick={() => {
          setAsking(false);
          onConfirm();
        }}
      >
        {t("po.resetYes")}
      </button>
      <button
        className="h-7 px-2.5 rounded-lg border-0 bg-transparent text-secondary whitespace-nowrap hover:bg-fill-2 cursor-default"
        onClick={() => setAsking(false)}
      >
        {t("pp.cancel")}
      </button>
    </span>
  );
}
