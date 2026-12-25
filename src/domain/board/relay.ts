import { limitOf, said, textOf, workspaceFolder, type RelayCall } from "../conversations/relay.ts";
import type { ActionConfig } from "../settings/types";
import type { Snapshot } from "../workspace/types";
import { matchesQuery } from "./filter.ts";
import { cardsIn } from "./rules.ts";
import type { BoardProvider, BoardRef, Card, CardView, Column, Opt } from "./types";

// What an agent gets of the user's boards through the `relay` command (commands/window.json), the same for every
// tracker, and what it may ask to change on them. A board goes by one name, tracker/project/board.

type Args = RelayCall["args"];
const MAX = 12000; // characters of one description or comment
const FEED = 50; // comments and changes of one card
const cut = (text = "") => (text.length > MAX ? `${text.slice(0, MAX)}\n[cut: ${text.length} characters]` : text);
const yes = (value: unknown) => ["yes", "true", "1"].includes(said(value).toLowerCase()) || value === true;
/** An id goes into the tracker's path, so nothing that could make it another one. */
const isId = (id: string) => /^[\w=-]+$/.test(id);

export const boardName = (ref: BoardRef) => `${ref.provider}/${ref.project}/${ref.board}`;
/** The board a call names, else the one linked to the project it is about. */
export function boardFor(args: Args, linked: BoardRef | undefined): BoardRef {
  const given = said(args.board);
  if (!given) {
    if (linked) return linked;
    throw new Error("that project has no board: give board, as board.list names them");
  }
  const [provider, project, board, ...rest] = given.split("/");
  if (![provider, project, board].every(part => part && isId(part)) || rest.length)
    throw new Error("board is tracker/project/board, as board.list names them");
  return { provider, project, board };
}
export function cardId(args: Args) {
  const id = textOf(args, "card");
  if (!isId(id)) throw new Error("card is the id from board.read or board.search");
  return id;
}
/** The boards linked to projects of the caller's workspace. */
export const linkedBoards = (
  snap: Pick<Snapshot, "projects" | "vault">,
  vault: string,
  boards: Record<string, BoardRef>,
) =>
  snap.projects
    .filter(p => boards[p.name] && (p.vault || workspaceFolder("", snap)) === workspaceFolder(vault, snap))
    .map(p => ({ key: p.name, project: p.label ?? p.name, ref: boards[p.name] }));

// what the user said about a tracker's own actions holds for its boards too: the same thing by another name
const SAME: Record<string, string[]> = {
  search: ["search"],
  card: ["task", "card", "issue", "comments"],
  create: ["create_task", "create_card", "create_issue"],
  move: ["move"],
  assign: ["assign"],
  label: ["update"],
  comment: ["comment"],
};
/** Whether the user keeps agents from doing this in this tracker (Settings › Integrations › Agent access). */
export function keptOut(config: ActionConfig["config"], provider: string, action: string) {
  const entry = config[provider];
  if (!entry || typeof entry === "string") return entry === "deny";
  if ((entry as Record<string, unknown>).access === false) return true;
  const own = (SAME[action] ?? []).map(id => entry[id]).filter(Boolean);
  return own.includes("deny") || (!own.length && entry["*"] === "deny");
}

/** The grouping a call asks for: the tracker's first when it names none. */
export function groupOf(provider: Pick<BoardProvider, "groupings">, args: Args) {
  const all = provider.groupings ?? [];
  const given = said(args.group).toLowerCase();
  if (!given) return all[0]?.id ?? "";
  if (!all.some(g => g.id === given))
    throw new Error(all.length ? `group is ${all.map(g => g.id).join(" or ")}` : "this tracker has one grouping");
  return given;
}
/** One of `options` by its id or its name. Two of the same name need the id. */
export function pick<T extends Opt>(what: string, options: T[], given: string): T {
  const named = options.filter(o => o.name.toLowerCase() === given.toLowerCase());
  const found = options.find(o => o.id === given) ?? (named.length === 1 ? named[0] : undefined);
  if (found) return found;
  const names = options.map(o => `${o.name} (${o.id})`).join(", ") || "there are none";
  throw new Error(`${named.length ? "more than one" : "no"} ${what} '${given}': ${names}`);
}

const cardRow = (card: Card) => ({
  card: card.id,
  number: card.number || null,
  title: card.title,
  assignee: card.whoName || card.who || null,
  ...(card.me && { mine: true }),
  due: card.due,
  ...(card.priority && { priority: card.priority }),
  ...(card.status && { status: card.status }),
  ...(card.list && { list: card.list }),
  ...(card.labels?.length && { labels: card.labels }),
  ...(card.subtasks && { open_subtasks: card.subtasks.open }),
});
/** The board's columns with their cards, at most `limit` in all: `count` says how many a column has. */
export function readBoard(
  provider: BoardProvider,
  ref: BoardRef,
  group: string,
  columns: Column[],
  cards: Card[],
  args: Args,
) {
  const query = said(args.query);
  const who = said(args.who).toLowerCase();
  const only = said(args.column) && pick("column", columns, said(args.column)).id;
  const wanted = cards.filter(
    card =>
      (!query || matchesQuery(card, query)) &&
      (!who ||
        (who === "me"
          ? !!card.me
          : who === "none"
            ? !card.who
            : [card.who, card.whoName].some(name => name?.toLowerCase() === who))),
  );
  let room = limitOf(args.limit, 500, 100);
  return {
    board: boardName(ref),
    ...(provider.groupings && { group, groups: provider.groupings.map(g => g.id) }),
    columns: columns
      .filter(column => !only || column.id === only)
      .map(column => {
        const all = cardsIn(provider, { group }, wanted, column.id);
        const shown = all.slice(0, room);
        room -= shown.length;
        return { id: column.id, name: column.name, count: all.length, cards: shown.map(cardRow) };
      }),
  };
}

export const readCard = (view: CardView, ref: BoardRef, id: string) => ({
  board: boardName(ref),
  card: id,
  number: view.number || null,
  title: view.title,
  url: view.url,
  closed: view.closed,
  status: view.status?.name ?? null,
  assignee: (view.assignees ?? (view.assignee ? [view.assignee] : [])).map(person => person.name).join(", ") || null,
  due: view.due || null,
  labels: view.labels,
  place: [view.folder ?? view.board, view.list].filter(Boolean).join(" › "),
  created: view.created,
  creator: view.creator,
  parent: view.parent && { card: view.parent.id, number: view.parent.number, title: view.parent.title },
  subtasks: view.subtasks?.map(({ id, number, title, closed, who }) => ({ card: id, number, title, closed, who })),
  description: cut(view.description),
  files: (view.files ?? []).map(({ name, size, url }) => ({ name, size, url })),
  // newest first, as the ticket window has them
  earlier_activity: Math.max(0, view.feed.length - FEED),
  activity: view.feed
    .slice(0, FEED)
    .map(({ at, who, change, html }) => ({ at, who, ...(change && { change }), text: cut(html) })),
  people: view.people?.map(person => person.name),
});

/** Who a call wants on a card, or off it: a tracker with members adds and removes one, the others have one assignee. */
export function assignOf(view: CardView, args: Args): { action: string; value: string; name: string } {
  const given = textOf(args, "person");
  const remove = yes(args.remove);
  if (view.assignees) {
    const { id, name } = pick("person", remove ? view.assignees : (view.people ?? []), given);
    return { action: remove ? "member-remove" : "member-add", value: id, name };
  }
  if (given.toLowerCase() === "none") return { action: "assignee", value: "", name: "" };
  const { id, name } = pick("person", view.people ?? [], given);
  if (remove && view.assignee?.id !== id) throw new Error(`it is not assigned to ${name}`);
  return { action: "assignee", value: remove ? "" : id, name: remove ? "" : name };
}
export function labelOf(view: CardView, args: Args) {
  if (!view.editLabels) throw new Error("Relay does not change labels in this tracker");
  const label = textOf(args, "label");
  const remove = yes(args.remove);
  if (view.labels.includes(label) !== remove) throw new Error(remove ? "it does not have that label" : "it has it");
  return { action: remove ? "label-remove" : "label-add", label };
}
/** A comment stays the team's own unless the call says the client may see it. */
export const internalOf = (args: Args) =>
  !["no", "false", "0"].includes(said(args.internal).toLowerCase()) && args.internal !== false;
