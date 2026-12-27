import { useEffect, useMemo, useState } from "react";
import type { ArchiveBucket } from "../../../domain/conversations/rules";
import { archived } from "../../../application/conversations/selectors";
import { deleteChats, reopen, reopenMany } from "../../../application/conversations/actions";
import { warmChatSearch } from "../../../application/conversations/search";
import { useNavigationStore } from "../../../application/navigation/store";
import { filterArchive, findInArchive } from "../../../application/navigation/navigation";
import { projectName } from "../../../application/workspace/vault";
import { useDerived } from "../../hooks/useDerived";
import { useSaid } from "../../hooks/useSaid";
import { useT } from "../../hooks/useT";
import { Excerpt } from "../../components/Excerpt";
import { Icon } from "../../components/Icon";

const BUTTON =
  "btn h-6.5! px-2.25! rounded-[7px]! text-xs! font-medium whitespace-nowrap cursor-pointer disabled:opacity-50";
const CHIP = "h-6.5 px-2.5 rounded-full text-xs whitespace-nowrap cursor-pointer";
const HEAD = "text-[11px] font-semibold tracking-wide uppercase text-secondary pt-3 pb-1";
const BUCKETS: ArchiveBucket[] = ["today", "week", "earlier"];
const BUCKET_LABEL = { today: "arch.today", week: "arch.week", earlier: "arch.earlier" } as const;

/** The archive: every archived conversation, newest first, under Today / This week / Earlier, with a search (titles,
 *  and what was said, with its line) and a chip per project. Reopen puts one back in the sidebar and resumes its session; Delete takes it out of Relay and sends a
 *  Claude Code transcript to the Trash once its Undo is gone. Ticked rows get both at once. */
export function ArchiveView() {
  const { t, tn, locale } = useT();
  const query = useNavigationStore(state => state.archiveFind);
  // the project filter, kept in the navigation store: right-click on a project opens the view filtered on it
  const archiveOf = useNavigationStore(state => state.archiveOf);
  const project = archiveOf ? archiveOf.project : undefined; // undefined: every project; null: Algemeen
  const [ticked, setTicked] = useState<Set<string>>(new Set());
  const all = useDerived(() => archived(""));
  const keys = useDerived(() => archived("").map(chat => chat.key));
  const { hits, searching } = useSaid(query, keys);
  const said = hits.map(hit => hit.key);
  const lines = new Map(hits.map(({ key, ...line }) => [key, line]));
  useEffect(warmChatSearch, []);
  const list = useDerived(() => archived(query, project, said));
  const projects = useMemo(() => [...new Set(all.map(chat => chat.project ?? null))], [all]);
  // a ticked row that left the list (reopened, deleted, filtered out) is no longer ticked
  const shown = new Set(list.map(chat => chat.key));
  const picked = [...ticked].filter(key => shown.has(key));
  const tick = (key: string) =>
    setTicked(old => {
      const next = new Set(old);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  const when = (at: number) =>
    new Date(at).toLocaleDateString(locale, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
  const chip = (value: string | null | undefined, label: string) => (
    <button
      key={value === undefined ? "\0all" : value === null ? "\0general" : value}
      className={`${CHIP} ${project === value ? "bg-label text-bg" : "border border-separator-strong text-label"}`}
      aria-pressed={project === value}
      onClick={() => filterArchive(value)}
    >
      {label}
    </button>
  );
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2.5">
        <input
          className="field min-w-48 flex-1 placeholder:text-tertiary"
          type="search"
          placeholder={t("arch.search")}
          aria-label={t("arch.search")}
          value={query}
          spellCheck={false}
          onChange={e => findInArchive(e.target.value)}
        />
        {projects.length > 1 ? (
          <div className="flex flex-wrap gap-1">
            {chip(undefined, t("arch.all"))}
            {projects.map(name => chip(name, name ? projectName(name) : t("general")))}
          </div>
        ) : null}
      </div>
      {picked.length ? (
        <div className="flex items-center gap-3 h-8.5 px-3 rounded-lg bg-accent-soft text-accent-text">
          <span className="font-semibold text-sm">{tn("arch.selected", picked.length)}</span>
          <span className="flex-1" />
          <button className={BUTTON} onClick={() => reopenMany(picked)}>
            {t("arch.reopen")}
          </button>
          <button className={`${BUTTON} text-late!`} onClick={() => deleteChats(picked)}>
            {t("arch.delete")}
          </button>
        </div>
      ) : null}
      {list.length ? (
        BUCKETS.map(bucket => {
          const rows = list.filter(chat => chat.bucket === bucket);
          if (!rows.length) return null;
          return (
            <section key={bucket}>
              <h3 className={HEAD}>{t(BUCKET_LABEL[bucket])}</h3>
              <ul className="m-0 p-0 list-none">
                {rows.map(chat => (
                  <li key={chat.key} className="flex items-center gap-3 py-2.5 border-b border-separator">
                    <input
                      type="checkbox"
                      className="accent-accent"
                      checked={ticked.has(chat.key)}
                      aria-label={t("arch.select", { title: chat.title })}
                      onChange={() => tick(chat.key)}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="text-[14px] truncate">{chat.title}</div>
                      {lines.has(chat.key) ? (
                        <div className="text-xs text-secondary mt-0.5 truncate">
                          <Excerpt {...lines.get(chat.key)!} />
                        </div>
                      ) : null}
                      <div className="text-xs text-secondary mt-0.5 truncate">
                        {`${chat.project ? projectName(chat.project) : t("general")} · ${when(chat.closed!)}`}
                      </div>
                    </div>
                    <button className={BUTTON} onClick={() => reopen(chat.key)}>
                      {t("arch.reopen")}
                    </button>
                    <button
                      className={`${BUTTON} w-7 px-0! grid place-items-center text-late!`}
                      title={t("arch.delete")}
                      aria-label={t("arch.delete")}
                      onClick={() => deleteChats([chat.key])}
                    >
                      <Icon name="trash" className="glyph size-3.5" />
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          );
        })
      ) : (
        <div className="text-secondary text-center py-6">
          {t(searching ? "nav.saidSearching" : query || project !== undefined ? "arch.noMatch" : "arch.none")}
        </div>
      )}
    </div>
  );
}
