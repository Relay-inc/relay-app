import { WAIT } from "../../../domain/navigation/views";
import { goBack, select } from "../../../application/navigation/navigation";
import { openNote } from "../../../application/workspace/vault";
import { useNavigationStore } from "../../../application/navigation/store";
import { useT } from "../../hooks/useT";

const BUTTON = "h-7 px-2.5 rounded-md border border-separator text-[13px] text-label hover:bg-fill";

/** In the place of a page that can't be drawn: why, the way back, and the note in its own app. */
export function PageBroken({ target, error, className }: { target: string; error: string; className: string }) {
  const { t } = useT();
  const back = useNavigationStore(s => s.back);
  return (
    <div className={`${className} flex flex-col items-start gap-3 p-8`}>
      <div role="alert" className="text-label">
        {t("page.broken")}
      </div>
      <div className="err-box self-stretch">{error}</div>
      <div className="flex gap-2">
        <button className={BUTTON} onClick={() => void (back ? goBack() : select(WAIT))}>
          {t("page.backDefault")}
        </button>
        <button className={BUTTON} onClick={() => void openNote(target)}>
          {t("note.open")}
        </button>
      </div>
    </div>
  );
}
