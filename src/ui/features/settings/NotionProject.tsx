import { useEffect, useState } from "react";
import type { NotionRef } from "../../../domain/notion/rules";
import { linkNotion, notionTargets, notionWorkspaces } from "../../../application/settings/notion";
import { useSettingsStore } from "../../../application/settings/store";
import { Select } from "../../components/Select";
import { useT } from "../../hooks/useT";
import { ERROR_MESSAGE, SELECT } from "./blocks";
import { Field } from "./Field";

/** A project's Notion page or database, in its own card while Notion is on: agents read it with
 *  `relay notion.read project=…`. */
export function NotionProject({ name }: { name: string }) {
  const { t } = useT();
  const on = useSettingsStore(s => s.settings.integrations.notion?.on === true);
  const ref = useSettingsStore(s => s.settings.notion?.[name]);
  const [options, setOptions] = useState<NotionRef[] | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    if (on) notionTargets().then(setOptions, e => setErr(String(e?.message ?? e)));
  }, [on]);
  if (!on) return null;
  // the linked one stays pickable while the list loads or when it is no longer shared with Relay
  const list = options ?? [];
  const all = ref && !list.some(o => o.id === ref.id) ? [ref, ...list] : list;
  // with more than one workspace, each option says which it is in
  const workspaces = notionWorkspaces();
  const where = (o: NotionRef) => (workspaces.length > 1 ? workspaces.find(w => w.id === o.workspace)?.name : "");
  const shown = all.map(o => {
    const name = o.kind === "data_source" ? t("nt.database", { title: o.title }) : o.title;
    const ws = where(o);
    return { id: o.id, name: ws ? `${name} · ${ws}` : name };
  });
  return (
    <section className="rounded-xl border border-s-border px-4 py-3">
      <Field label="Notion" hint={t("nt.projectHelp")}>
        <Select
          className={SELECT}
          aria-label="Notion"
          options={shown}
          value={ref?.id ?? ""}
          empty={options ? t("bd.none") : t("pr.loading")}
          onChange={id => linkNotion(name, all.find(o => o.id === id) ?? null)}
        />
      </Field>
      {err && <span className={ERROR_MESSAGE}>{err}</span>}
    </section>
  );
}
