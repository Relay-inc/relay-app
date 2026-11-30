import { useEffect, useState } from "react";
import { notionTargets } from "../../../application/settings/notion";
import { useSettingsStore } from "../../../application/settings/store";
import { workspacesOf, type NotionRef } from "../../../domain/notion/rules";
import { Select } from "../../components/Select";
import { useT } from "../../hooks/useT";
import { ERROR_MESSAGE, FIELD_BASE, SELECT } from "./blocks";

/** A Notion page or database to pick, from every connected workspace: the most recently edited ones, or what the search
 *  box finds by title (Notion gives 100 per workspace, so an older page needs its name). The picked one stays in the list
 *  while it loads or when it is no longer shared. With more than one workspace, each option says which it is in. */
export function NotionPicker({
  label,
  value,
  empty,
  onPick,
}: {
  label: string;
  value: NotionRef | null;
  empty: string;
  onPick: (ref: NotionRef | null) => void;
}) {
  const { t } = useT();
  const cfg = useSettingsStore(s => s.settings.integrations.notion);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<{ query: string; refs: NotionRef[] } | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    // a pause after typing before asking Notion; an answer to an older query is dropped
    let live = true;
    const timer = setTimeout(
      () =>
        notionTargets(query.trim()).then(
          refs => live && setFound({ query, refs }),
          e => live && setErr(String(e?.message ?? e)),
        ),
      query ? 300 : 0,
    );
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [query]);
  const workspaces = workspacesOf(cfg);
  const name = (o: NotionRef) => {
    const title = o.kind === "data_source" ? t("nt.database", { title: o.title }) : o.title;
    const ws = workspaces.length > 1 ? workspaces.find(w => w.id === o.workspace)?.name : "";
    return ws ? `${title} · ${ws}` : title;
  };
  const list = found?.refs ?? [];
  const all = value && !list.some(o => o.id === value.id) ? [value, ...list] : list;
  return (
    <div className="flex flex-col items-end gap-1.5">
      <div className="flex gap-2">
        <input
          className={`${FIELD_BASE} h-7 w-36 text-xs`}
          type="search"
          aria-label={t("nt.find")}
          placeholder={t("nt.find")}
          value={query}
          onChange={e => setQuery(e.target.value)}
          spellCheck={false}
        />
        <Select
          className={SELECT}
          aria-label={label}
          options={all.map(o => ({ id: o.id, name: name(o) }))}
          value={value?.id ?? ""}
          empty={found ? (found.query && !found.refs.length ? t("nt.noMatch") : empty) : t("pr.loading")}
          onChange={id => onPick(all.find(o => o.id === id) ?? null)}
        />
      </div>
      {err && <span className={ERROR_MESSAGE}>{err}</span>}
    </div>
  );
}
