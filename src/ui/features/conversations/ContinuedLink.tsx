import { reopen } from "../../../application/conversations/actions";
import { continuedOf } from "../../../application/conversations/continue";
import { select } from "../../../application/navigation/navigation";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";

/** A quiet centred line that opens the other half of a conversation that went on with another agent: `from` the one
 *  before, above the log; `next` the one after, below it. */
export function ContinuedLink({ of, side }: { of: string; side: "from" | "next" }) {
  const { t } = useT();
  const other = useDerived(() => continuedOf(of)[side]);
  if (!other) return null;
  return (
    <button
      className="self-center text-center text-sm text-secondary hover:underline"
      onClick={() => (other.closed ? reopen(other.key) : select(other.key))}
    >
      {t(side === "from" ? "continue.from" : "continue.next", { title: other.title, agent: other.agent })}
    </button>
  );
}
