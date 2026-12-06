import { useState } from "react";
import { archived } from "../../../application/conversations/selectors";
import { deleteChat, reopen } from "../../../application/conversations/actions";
import { projectName } from "../../../application/workspace/vault";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";

const BUTTON =
  "btn h-6.5! px-2.25! rounded-[7px]! text-xs! font-medium whitespace-nowrap cursor-pointer disabled:opacity-50";

/** The archive: every closed conversation, newest first, with a search; Reopen puts one back in the sidebar, Delete
 *  takes it out of Relay (its transcript stays on disk). */
export function ArchiveView() {
  const { t, locale } = useT();
  const [query, setQuery] = useState("");
  const list = useDerived(() => archived(query));
  const when = (at: number) =>
    new Date(at).toLocaleDateString(locale, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
  return (
    <div className="flex flex-col gap-3">
      <input
        className="field min-w-0 placeholder:text-tertiary"
        type="search"
        placeholder={t("arch.search")}
        aria-label={t("arch.search")}
        value={query}
        spellCheck={false}
        onChange={e => setQuery(e.target.value)}
      />
      {list.length ? (
        <ul className="m-0 p-0 list-none">
          {list.map(chat => (
            <li key={chat.key} className="flex items-center gap-3 py-2.5 border-b border-separator">
              <div className="min-w-0 flex-1">
                <div className="text-[14px] truncate">{chat.title}</div>
                <div className="text-xs text-secondary mt-0.5 truncate">
                  {`${projectName(chat.project)} · ${when(chat.closed!)}`}
                </div>
              </div>
              <button className={BUTTON} onClick={() => reopen(chat.key)}>
                {t("arch.reopen")}
              </button>
              <button className={BUTTON} onClick={() => deleteChat(chat.key)}>
                {t("arch.delete")}
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <div className="text-secondary text-center py-6">{t(query ? "arch.noMatch" : "arch.none")}</div>
      )}
    </div>
  );
}
