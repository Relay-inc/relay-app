import type { NotionRef } from "./rules";

// Where a meeting goes in Notion and which fields of a database row it fills. A "Meetings go to" target in Settings
// holds every meeting (the usual setup: one Meetings database related to Clients or Projects); a project's own link
// still decides when it is a database (its rows go there) or when no target is set (pages go under the project's page).
// A database row gets its title, and where the schema allows: the meeting's date, a relation to the project's page and
// the attendees. Each field is picked automatically unless Settings says which property, or to leave it empty.

/** A field's setting: absent picks automatically, null leaves it empty, a name is that property. */
export type FieldPick = string | null | undefined;
export type MeetingFields = { date?: FieldPick; relation?: FieldPick; attendees?: FieldPick };
/** Settings `integrations.notion.meetings`: where every meeting goes, and the fields picked by hand. */
export type MeetingsTarget = NotionRef & { fields?: MeetingFields };

type Prop = { type?: string; relation?: { data_source_id?: string } };
export type Schema = Record<string, Prop>;
/** A data source's properties, from its schema answer. */
export const schemaOf = (answer: unknown): Schema =>
  ((answer as { properties?: Schema } | null)?.properties ?? {}) as Schema;

/** Where a meeting goes: its parent, and the project page a row should be related to. Null when it goes nowhere. */
export function meetingParent(project: NotionRef | null, meetings: MeetingsTarget | null) {
  if (project?.kind === "data_source") return { parent: project as NotionRef, relateTo: null };
  if (meetings) {
    // a page in another workspace can't be related to
    const same = project && (project.workspace ?? "") === (meetings.workspace ?? "");
    return { parent: meetings as NotionRef, relateTo: meetings.kind === "data_source" && same ? project : null };
  }
  return project ? { parent: project, relateTo: null } : null;
}

const ofType = (schema: Schema, ...types: string[]) =>
  Object.entries(schema)
    .filter(([, p]) => types.includes(p.type ?? ""))
    .map(([name]) => name);
/** The properties a field can be, for the pickers in Settings. */
export const candidates = (schema: Schema) => ({
  date: ofType(schema, "date"),
  relation: ofType(schema, "relation"),
  attendees: ofType(schema, "rich_text", "multi_select"),
});
const ATTENDEES = /attend|participant|people|with|guest|deelnem|aanwez|teilnehm|particip/i;
/** What each field picks automatically: the only date property; the relation whose database holds the project's page
 *  (`projectSource`, the data source the page is in); a text property named like attendees. */
export function autoFields(schema: Schema, projectSource: string | null) {
  const c = candidates(schema);
  const strip = (id = "") => id.replace(/-/g, "");
  return {
    date: c.date.length === 1 ? c.date[0] : null,
    relation:
      (projectSource && c.relation.find(n => strip(schema[n].relation?.data_source_id) === strip(projectSource))) ??
      null,
    attendees: ofType(schema, "rich_text").find(n => ATTENDEES.test(n)) ?? null,
  };
}
/** The field each one fills: the one picked by hand when it is still in the schema with a fitting type, else the
 *  automatic one; null leaves it empty. */
export function pickedFields(schema: Schema, picks: MeetingFields = {}, projectSource: string | null = null) {
  const auto = autoFields(schema, projectSource);
  const c = candidates(schema);
  const one = (pick: FieldPick, ok: string[], fallback: string | null) =>
    pick === null ? null : pick !== undefined ? (ok.includes(pick) ? pick : null) : fallback;
  return {
    date: one(picks.date, c.date, auto.date),
    relation: one(picks.relation, c.relation, auto.relation),
    attendees: one(picks.attendees, c.attendees, auto.attendees),
  };
}

/** A row's properties besides its title: the meeting's start and end, the project page, the attendees' names. */
export function rowProperties(
  schema: Schema,
  fields: ReturnType<typeof pickedFields>,
  meeting: { start: string; end: string; people: { name: string; email: string }[] },
  project: NotionRef | null,
) {
  const out: Record<string, unknown> = {};
  if (fields.date) out[fields.date] = { date: { start: meeting.start, end: meeting.end } };
  if (fields.relation && project) out[fields.relation] = { relation: [{ id: project.id }] };
  const names = meeting.people.map(p => p.name || p.email).filter(Boolean);
  if (fields.attendees && names.length)
    out[fields.attendees] =
      schema[fields.attendees].type === "multi_select"
        ? { multi_select: names.map(name => ({ name: name.replace(/,/g, " ").slice(0, 100) })) }
        : { rich_text: [{ text: { content: names.join(", ").slice(0, 2000) } }] };
  return out;
}
