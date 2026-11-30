import { useEffect, useState } from "react";
import {
  meetingsTargetOf,
  notionSchema,
  notionTargets,
  setMeetingField,
  setMeetingsTarget,
} from "../../../application/settings/notion";
import { useSettingsStore } from "../../../application/settings/store";
import { autoFields, candidates, type MeetingFields, type Schema } from "../../../domain/notion/meetings";
import { workspacesOf, type NotionRef } from "../../../domain/notion/rules";
import { Select } from "../../components/Select";
import { useT } from "../../hooks/useT";
import { ERROR_MESSAGE, SELECT } from "./blocks";
import { Field } from "./Field";
import { Section } from "./Section";

const NONE = "\u0001none"; // "Leave empty" in a field's picker; "" is automatic
const FIELDS: (keyof MeetingFields)[] = ["date", "relation", "attendees"];

/** Where every meeting's summary goes in Notion, and for a database which of its properties get the date, the project
 *  and the attendees: automatic unless picked. A project linked to a database of its own keeps using that one. */
export function NotionMeetings() {
  const { t } = useT();
  const cfg = useSettingsStore(s => s.settings.integrations.notion);
  const on = cfg?.on === true;
  const settings = useSettingsStore(s => s.settings);
  const target = meetingsTargetOf(settings);
  const [options, setOptions] = useState<NotionRef[] | null>(null);
  const [read, setRead] = useState<{ id: string; schema: Schema } | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    if (on) notionTargets().then(setOptions, e => setErr(String(e?.message ?? e)));
  }, [on]);
  const id = target?.kind === "data_source" ? target.id : "";
  useEffect(() => {
    if (target && id)
      notionSchema(target).then(
        schema => setRead({ id, schema }),
        e => setErr(String(e?.message ?? e)),
      );
    // the target is read again only when another database is picked
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);
  // the schema of the database picked now, not of the one before
  const schema = read && read.id === id ? read.schema : null;
  if (!on) return null;

  const workspaces = workspacesOf(cfg);
  const label = (o: NotionRef) => {
    const name = o.kind === "data_source" ? t("nt.database", { title: o.title }) : o.title;
    const ws = workspaces.length > 1 ? workspaces.find(w => w.id === o.workspace)?.name : "";
    return ws ? `${name} · ${ws}` : name;
  };
  const list = options ?? [];
  const all = target && !list.some(o => o.id === target.id) ? [target, ...list] : list;
  // automatic: the relation can only be told once a meeting's project page is known
  const auto = schema ? autoFields(schema, null) : null;
  const fieldRow = (field: keyof MeetingFields) => {
    if (!schema || !auto) return null;
    const pick = target?.fields?.[field];
    const names = candidates(schema)[field];
    const automatic =
      field === "relation" ? t("nt.f.autoRelation") : t("nt.f.auto", { name: auto[field] ?? t("nt.f.nothing") });
    return (
      <Field key={field} label={t(`nt.f.${field}`)} hint={t(`nt.f.${field}Help`)}>
        <Select
          className={SELECT}
          aria-label={t(`nt.f.${field}`)}
          options={[{ id: NONE, name: t("nt.f.leaveEmpty") }, ...names.map(n => ({ id: n, name: n }))]}
          value={pick === null ? NONE : (pick ?? "")}
          empty={automatic}
          onChange={v => setMeetingField(field, v === "" ? undefined : v === NONE ? null : v)}
        />
      </Field>
    );
  };
  return (
    <Section title={t("nt.meetings")} desc={t("nt.meetingsHelp")} rows>
      <Field label={t("nt.meetingsTo")}>
        <Select
          className={SELECT}
          aria-label={t("nt.meetingsTo")}
          options={all.map(o => ({ id: o.id, name: label(o) }))}
          value={target?.id ?? ""}
          empty={options ? t("nt.underProject") : t("pr.loading")}
          onChange={v => setMeetingsTarget(all.find(o => o.id === v) ?? null)}
        />
      </Field>
      {FIELDS.map(fieldRow)}
      {err && <span className={ERROR_MESSAGE}>{err}</span>}
    </Section>
  );
}
