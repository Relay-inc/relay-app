import { useEffect, useState, type ReactNode } from "react";
import { still } from "../../../application/motion";
import { useT } from "../../hooks/useT";

/** How long a conversation may load before the skeleton shows (ms): a quick one does not flash it. */
const PATIENCE_MS = 150;
/** The skeleton's way out (ms), .dl-clear in ui/styles/delight.css. */
const CLEAR_MS = 90;

/** What a conversation shows once it is read: `children`, and until then (`loading`) a skeleton of messages. The
 *  skeleton clears first, then all of it rises into place. Key it by the conversation. */
export function LoadedHistory({ loading, children }: { loading: boolean; children: ReactNode }) {
  const { t } = useT();
  const [shown, setShown] = useState(false);
  const [cleared, setCleared] = useState(false);
  useEffect(() => {
    if (!loading) return;
    const timer = setTimeout(() => setShown(true), PATIENCE_MS);
    return () => clearTimeout(timer);
  }, [loading]);
  useEffect(() => {
    if (loading || !shown) return;
    const timer = setTimeout(() => setCleared(true), still() ? 0 : CLEAR_MS);
    return () => clearTimeout(timer);
  }, [loading, shown]);
  if (!loading && (!shown || cleared))
    return <div className={shown ? "flex flex-col gap-5 dl-rise" : "contents"}>{children}</div>;
  return (
    <div role="status">
      <span className="sr-only">{t("chat.loading")}</span>
      {shown ? <Skeleton leaving={!loading} /> : null}
    </div>
  );
}

const LINE = "h-2.5 rounded-sm bg-fill-2";
const BUBBLE = "h-10 self-end rounded-[14px_14px_4px_14px] bg-fill-2";
/** Messages in outline, enough of them for the height of a window: a question, its steps and an answer, thrice. */
function Skeleton({ leaving }: { leaving: boolean }) {
  return (
    <div aria-hidden className={`flex flex-col gap-5 ${leaving ? "dl-clear" : "animate-skel"}`}>
      {[0, 1, 2].map(i => (
        <div key={i} className="flex flex-col gap-5">
          <i className={`${BUBBLE} w-3/5`} />
          <i className={`${LINE} w-1/5`} />
          <div className="flex flex-col gap-3">
            <i className={`${LINE} w-full`} />
            <i className={`${LINE} w-11/12`} />
            <i className={`${LINE} w-3/5`} />
          </div>
          <i className={`${BUBBLE} w-2/5`} />
          <div className="flex flex-col gap-3">
            <i className={`${LINE} w-11/12`} />
            <i className={`${LINE} w-2/3`} />
          </div>
        </div>
      ))}
    </div>
  );
}
