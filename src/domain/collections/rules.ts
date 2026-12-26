// Collections: a saved query over the notes' frontmatter, shown as a table or a board. The rows are the index's
// (related.rs `collection`: every note with its keys' values); this is the query on them. Nothing is written here: an
// edit goes through the note's own frontmatter (domain/workspace/properties.ts).
import { noteName } from "../navigation/pages.ts";
import { isoDate } from "../reminders/rules.ts";
import { SHIPPED, typeOf, type FieldKind, type Registry } from "../types/registry.ts";

/** A note as the index lists it: where it is, its title and `type:` ("" without one), the file's mtime (seconds), the
 *  `date:` (or the date its name starts with), the stage of a meeting (derived from its text), and every frontmatter
 *  key with its values (a link by the name it links to). */
export type Row = {
  p: string;
  t: string;
  k: string;
  at: number;
  date: string;
  stage: "" | "planned" | "briefed" | "wrapped";
  props: Record<string, string[]>;
  /** every note it links to (body and frontmatter, by name) and its frontmatter `tags:`, for a base's filters */
  links?: string[];
  tags?: string[];
};

export type CollectionId = "meetings" | "documents" | "people" | "projects" | "threads";
export const COLLECTIONS: CollectionId[] = ["meetings", "documents", "people", "projects", "threads"];

/** How a column draws its cells: the note's title (opens it), a date, a meeting's stage, links as chips, people as
 *  chips with initials, a status as a pill, plain text, or the file's mtime. */
export type ColumnKind = "followed" | "title" | "date" | "stage" | "links" | "people" | "status" | "text" | "time";
export type Column = { key: string; kind: ColumnKind };
export type Sort = { key: string; dir: "asc" | "desc" };
type Def = {
  /** the `type:` values it lists (lower case); "rest" is every typed note the others do not take */
  kinds: string[] | "rest";
  /** the registry type its columns and sort come from */
  type: string;
  /** the key a board groups by until one is picked */
  board: string;
  /** keys whose value is worked out from the note, not stored: shown, never written */
  derived: string[];
};
const col = (key: string, kind: ColumnKind): Column => ({ key, kind });
export const DEFS: Record<CollectionId, Def> = {
  meetings: { kinds: ["meeting"], type: "Meeting", board: "stage", derived: ["stage", "followed-up"] },
  documents: { kinds: "rest", type: "Document", board: "status", derived: ["type", "updated"] },
  people: { kinds: ["person"], type: "Person", board: "role", derived: [] },
  projects: {
    kinds: ["project", "product", "platform", "initiative", "feature"],
    type: "Project",
    board: "status",
    derived: ["type", "updated"],
  },
  threads: { kinds: ["thread"], type: "Thread", board: "status", derived: [] },
};
/** How a column draws by its key: the keys a collection works out itself, `date` and `status`, else by the kind of the
 *  type's field. */
const KEY_KIND: Record<string, ColumnKind> = {
  title: "title",
  type: "text",
  updated: "time",
  stage: "stage",
  "followed-up": "followed",
  date: "date",
  status: "status",
};
const FIELD_KIND: Record<FieldKind, ColumnKind> = {
  text: "text",
  date: "date",
  select: "status",
  link: "links",
  people: "people",
  check: "text",
};
/** A collection's columns and sort, from its type in the registry (the title by name when the type has none). */
export function defOf(collection: CollectionId, registry: Registry = SHIPPED) {
  const type = typeOf(registry, DEFS[collection].type);
  const fields = type?.fields ?? [];
  const kind = (key: string) => KEY_KIND[key] ?? FIELD_KIND[fields.find(f => f.key === key)?.kind ?? "text"] ?? "text";
  const columns = (type?.columns?.length ? type.columns : ["title"]).map(key => col(key, kind(key)));
  const sort: Sort = type?.sort ?? { key: "title", dir: "asc" };
  return { ...DEFS[collection], columns, sort };
}
/** How a column of a frontmatter key draws when no collection says (a base's column): by the kind any type gives the
 *  key in the registry, `date` and `status` by their name. */
export function kindOfKey(key: string, registry: Registry = SHIPPED): ColumnKind {
  const field = registry.types.flatMap(t => t.fields ?? []).find(f => f.key === key);
  return field ? FIELD_KIND[field.kind] : key === "date" ? "date" : key === "status" ? "status" : "text";
}
const TAKEN = new Set(Object.values(DEFS).flatMap(def => (def.kinds === "rest" ? [] : def.kinds)));
/** The stages a meeting board has lanes for, in the order of a meeting's life. */
export const STAGES = ["planned", "briefed", "wrapped"];
/** The values `status:` is offered with before the notes teach others. */
const STATUSES = ["Active", "Blocked", "Quiet", "Paused"];

/** One condition: a key is a value (any of its values), or a date key within a range (ISO dates, either end open). */
export type Filter = { key: string; is?: string; from?: string; to?: string; outside?: string; apart?: boolean };
/** The filter "Show all" opens a group of the Pages tree with: the group's own rule (domain/workspace/linked.ts) as one
 *  condition. A note is in when its `about:` or `context:` names `is`, outside the folder `outside` (whose notes the tree
 *  shows already) and not that note itself (`apart`: a context's group Projects is its own, so Documents has none of
 *  them); a person is also in when a note that is in names them in `with:`. */
export const LINKED = "linked";
/** Whether a collection can be shown as a calendar: its type in the registry has a date column. */
export const hasCalendar = (collection: CollectionId, registry: Registry = SHIPPED) =>
  defOf(collection, registry).columns.some(c => c.kind === "date");
/** A collection as it is shown: which, in which context (""= any), table, board or calendar, what narrows and orders
 *  it. */
export type View = {
  collection: CollectionId;
  context: string;
  layout: "table" | "board" | "calendar";
  filters: Filter[];
  sort: Sort | null;
  group: string;
};
export const newView = (collection: CollectionId, context = "", filters: Filter[] = []): View => ({
  collection,
  context,
  layout: "table",
  filters,
  sort: null,
  group: "",
});
export type SavedView = { name: string; view: View };

const same = (a: string, b: string) => noteName(a).trim().toLowerCase() === noteName(b).trim().toLowerCase();

/** The values a row has for a key. Derived keys come from the note's text or the file, the rest from the frontmatter;
 *  `date` falls back to what the file name starts with, `title` is the note's name. */
export function valuesOf(row: Row, key: string): string[] {
  if (key === "title") return [row.t];
  if (key === "type") return row.k ? [row.k] : [];
  if (key === "updated") return [new Date(row.at * 1000).toISOString().slice(0, 10)];
  if (key === "stage" && row.stage) return [row.stage];
  if (key === LINKED) return [...(row.props.about ?? []), ...(row.props.context ?? [])];
  if (key === "date") return row.props.date ?? (row.date ? [row.date] : []);
  return row.props[key] ?? [];
}
/** A key whose value the collection works out itself: its cells and cards do not edit or move. */
export const isDerived = (collection: CollectionId, key: string) => DEFS[collection].derived.includes(key);

/** The kind a column of `key` has in this collection (a key it does not list is plain text). */
export const columnOf = (collection: CollectionId, key: string, registry: Registry = SHIPPED): Column =>
  defOf(collection, registry).columns.find(c => c.key === key) ?? col(key, key === "date" ? "date" : "text");

/** Whether a row belongs to a collection by its `type:`. */
export function inCollection(row: Row, collection: CollectionId, grouped = false, apart = false) {
  const kinds = DEFS[collection].kinds;
  const kind = row.k.toLowerCase();
  // a tree group's documents are every note that is no meeting, thread or person (an untyped one too)
  if (grouped && collection === "documents")
    return apart ? !TAKEN.has(kind) : !["meeting", "thread", "person"].includes(kind);
  return kinds === "rest" ? !!kind && !TAKEN.has(kind) : kinds.includes(kind);
}
const matches = (row: Row, f: Filter) => {
  const values = valuesOf(row, f.key);
  if (f.is !== undefined) return values.some(v => same(v, f.is!));
  // the day alone: a date with a time is on its day
  return values.some(v => (!f.from || v.slice(0, 10) >= f.from) && (!f.to || v.slice(0, 10) <= f.to));
};

function linkedTest(rows: Row[], f: Filter, collection: CollectionId) {
  const name = f.is ?? "";
  const out = (row: Row) => (f.outside && row.p.startsWith(`${f.outside}/`)) || same(row.t, name);
  const points = (row: Row) => !out(row) && valuesOf(row, LINKED).some(v => same(v, name));
  const named = new Set(
    rows.filter(points).flatMap(row => (row.props.with ?? []).map(v => noteName(v).trim().toLowerCase())),
  );
  return (row: Row) => points(row) || (collection === "people" && !out(row) && named.has(row.t.trim().toLowerCase()));
}

/** The rows of a collection in a context (its `context:` names it; "" for any), the base the filters narrow. */
export const scoped = (rows: Row[], view: Pick<View, "collection" | "context"> & { filters?: Filter[] }) =>
  rows.filter(
    row =>
      inCollection(
        row,
        view.collection,
        !!view.filters?.some(f => f.key === LINKED),
        !!view.filters?.some(f => f.key === LINKED && f.apart),
      ) &&
      (!view.context || (row.props.context ?? []).some(c => same(c, view.context))),
  );

/** The order of names in a list: one collator, since localeCompare with options makes a new one for every comparison. */
export const { compare: byName } = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
/** What a view lists: its scope, then every filter, ordered by its sort (the collection's own until one is picked). A row
 *  without a value for the sort key goes last, whichever way it runs. */
export function evaluate(rows: Row[], view: View, registry: Registry = SHIPPED): Row[] {
  const sort = view.sort ?? defOf(view.collection, registry).sort;
  const test = view.filters.map(f =>
    f.key === LINKED ? linkedTest(rows, f, view.collection) : (row: Row) => matches(row, f),
  );
  const kept = scoped(rows, view).filter(row => test.every(f => f(row)));
  const first = (row: Row) => valuesOf(row, sort.key)[0] ?? "";
  return kept.sort((a, b) => {
    const [x, y] = [first(a), first(b)];
    if (!x !== !y) return x ? -1 : 1;
    const order = sort.key === "updated" ? a.at - b.at : byName(x, y);
    return (sort.dir === "asc" ? order : -order) || byName(a.t, b.t);
  });
}

/** The key a board groups by: the picked one, else the collection's own. */
export const boardKey = (view: View) => view.group || DEFS[view.collection].board;

/** Today as the local date (yyyy-mm-dd), what a collection's "today" is: at 00:30 in Brussels it is already today, while
 *  UTC is still on yesterday. */
export const localToday = (now = new Date()) => isoDate(now.getFullYear(), now.getMonth(), now.getDate());

/** A meeting's stage as the board sorts it: one that is over (its date before `today`) and not wrapped is "unwrapped". */
export const stageOf = (row: Row, today = localToday()): string =>
  row.stage && row.stage !== "wrapped" && row.date && row.date < today ? "unwrapped" : row.stage;

export type Lane = { value: string; rows: Row[] };
/** A board's lanes: the values the key has, a row with several in each of them, one lane for the rows with none last.
 *  A meeting's stage has its three lanes always; a status has the usual four before the notes' own. */
export function lanes(rows: Row[], key: string, collection: CollectionId, today = ""): Lane[] {
  const seen = new Map<string, Row[]>();
  const stage = key === "stage" && collection === "meetings";
  if (stage) for (const s of STAGES) seen.set(s, []);
  if (key === "status") for (const s of STATUSES) seen.set(s, []);
  const none: Row[] = [];
  for (const row of rows) {
    const values = stage && today ? [stageOf(row, today)].filter(Boolean) : valuesOf(row, key);
    if (!values.length) none.push(row);
    for (const value of values) {
      const lane = [...seen.keys()].find(v => same(v, value)) ?? value;
      seen.set(lane, [...(seen.get(lane) ?? []), row]);
    }
  }
  const out = [...seen].map(([value, rows]) => ({ value, rows })).filter(l => l.value !== "unwrapped" || l.rows.length);
  return none.length || !out.length ? [...out, { value: "", rows: none }] : out;
}

/** Table rows under group headers when a key is picked: [{group, rows}], one group "" without one. */
export function grouped(rows: Row[], key: string, collection: CollectionId, today = ""): Lane[] {
  if (!key) return [{ value: "", rows }];
  return lanes(rows, key, collection, today).filter(l => l.rows.length);
}

/** A view's `.relay/views` file keeps only what a view is; a file somebody edited by hand is read back as far as it fits. */
export function readView(value: unknown): View | null {
  const v = value as Partial<View> | null;
  if (!v || typeof v !== "object" || !COLLECTIONS.includes(v.collection as CollectionId)) return null;
  const filters = Array.isArray(v.filters)
    ? v.filters.filter(f => f && typeof f.key === "string").map(f => ({ ...f }))
    : [];
  const sort =
    v.sort && typeof v.sort.key === "string" ? { key: v.sort.key, dir: v.sort.dir === "asc" ? "asc" : "desc" } : null;
  return {
    collection: v.collection as CollectionId,
    context: typeof v.context === "string" ? v.context : "",
    layout:
      v.layout === "board" || (v.layout === "calendar" && hasCalendar(v.collection as CollectionId))
        ? v.layout
        : "table",
    filters,
    sort: sort as Sort | null,
    group: typeof v.group === "string" ? v.group : "",
  };
}

/** A date range that is "this quarter", "this month" or "last 30 days" from `today` (ISO), as a filter on `key`. */
export function range(key: string, preset: "month" | "quarter" | "days30", today: string): Filter {
  const [y, m] = today.split("-").map(Number);
  const pad = (n: number) => String(n).padStart(2, "0");
  const end = (yy: number, mm: number) => `${yy}-${pad(mm)}-${pad(new Date(Date.UTC(yy, mm, 0)).getUTCDate())}`;
  if (preset === "month") return { key, from: `${y}-${pad(m)}-01`, to: end(y, m) };
  if (preset === "quarter") {
    const q = Math.floor((m - 1) / 3) * 3 + 1;
    return { key, from: `${y}-${pad(q)}-01`, to: end(y, q + 2) };
  }
  const from = new Date(Date.parse(`${today}T00:00:00Z`) - 30 * 86_400_000).toISOString().slice(0, 10);
  return { key, from, to: today };
}

/** The names a links cell offers: the notes of the type the key points at (`about` the projects, `context` the contexts,
 *  `with` the people) and what the rows already name under it, sorted. With `target` (the registry field's types) only
 *  the notes of those types. */
export function linkOptions(rows: Row[], key: string, target?: string[]): string[] {
  const kinds =
    target?.map(t => t.toLowerCase()) ??
    (key === "with" ? ["person"] : key === "context" ? ["context"] : DEFS.projects.kinds);
  const names = new Map<string, string>();
  const add = (name: string) => names.has(name.toLowerCase()) || names.set(name.toLowerCase(), name);
  for (const row of rows) if (kinds !== "rest" && kinds.includes(row.k.toLowerCase())) add(row.t);
  if (!target) for (const row of rows) for (const value of row.props[key] ?? []) add(value);
  return [...names.values()].sort(byName);
}
