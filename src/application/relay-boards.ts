import {
  assignOf,
  boardFor,
  boardName,
  cardId,
  groupOf,
  internalOf,
  keptOut,
  labelOf,
  linkedBoards,
  pick,
  readBoard,
  readCard,
} from "../domain/board/relay";
import type { BoardProvider, BoardRef, Ctx } from "../domain/board/types";
import { projectFor, said, textOf, type RelayAnswer, type RelayCall } from "../domain/conversations/relay";
import { provider } from "../shared/plugins";
import * as backend from "../infrastructure/backend";
import { readyBoards, reloadShown, startTicket } from "./board/board";
import { ctxOf } from "./board/ctx";
import { useConversationsStore } from "./conversations/store";
import { cardChanged } from "./navigation/panel";
import type { Change } from "./relay-commands";
import { settings } from "./settings/settings";
import { useWorkspaceStore } from "./workspace/store";
import { projectLabel } from "./workspace/vault";

// The `relay board.*` commands: the boards of every tracker by one set of actions, with the provider the board screen
// uses (packages/integration-*). What the user said about agents in one tracker holds here as well (`keptOut`).
const linked = (call: RelayCall) =>
  linkedBoards(useWorkspaceStore.getState().snap, call.vault, settings().boards ?? {});

/** The board and its tracker, when the tracker is connected and open to agents. */
async function boardOf(call: RelayCall): Promise<{ tracker: BoardProvider; ref: BoardRef; ctx: Ctx }> {
  const project =
    projectFor(useWorkspaceStore.getState().snap, call) ??
    useConversationsStore.getState().chats[call.from]?.project ??
    null;
  const ref = boardFor(call.args, linked(call).find(l => l.key === project)?.ref);
  const tracker = readyBoards().find(p => p.id === ref.provider);
  if (!tracker) throw new Error(`${provider(ref.provider)?.name ?? ref.provider} is not connected`);
  await mayUse(tracker, call);
  return { tracker, ref, ctx: ctxOf(tracker) };
}
const actionOf = (call: RelayCall) => call.action.split(".")[1];
async function mayUse(tracker: BoardProvider, call: RelayCall) {
  const { config } = await backend.actionConfig();
  if (keptOut(config, tracker.id, actionOf(call))) throw new Error(`the user does not allow this in ${tracker.name}`);
}
async function open(call: RelayCall) {
  const { config } = await backend.actionConfig();
  return readyBoards().filter(tracker => !keptOut(config, tracker.id, actionOf(call)));
}

async function cardOf(call: RelayCall) {
  const at = await boardOf(call);
  const id = cardId(call.args);
  const { detail } = at.tracker;
  if (!detail)
    throw new Error(`Relay does not open ${at.tracker.name}'s cards: board.read lists what it knows of them`);
  const view = detail.view(await detail.fetch(at.ctx, at.ref, id));
  const named = { ticket: `${view.number} ${view.title}`.trim(), tracker: at.tracker.name };
  /** Do it in the tracker, and show it where the app has the card or its board on screen. */
  const act = async (action: string, value: string, hidden?: boolean) => {
    if (!detail.act) throw new Error(`Relay does not change ${at.tracker.name}'s cards`);
    const now = await detail.act(at.ctx, at.ref, id, action, { value, files: [], hidden });
    if (now) cardChanged(at.tracker.id, id, now);
    reloadShown(at.tracker, at.ref);
    return "done";
  };
  return { ...at, id, view, named, act };
}

export const BOARD_READS: Record<string, (call: RelayCall) => RelayAnswer | Promise<RelayAnswer>> = {
  "board.list": async call => {
    const trackers = await open(call);
    const id = said(call.args.tracker).toLowerCase();
    if (!id) {
      const on = (ref: BoardRef) => trackers.some(tracker => tracker.id === ref.provider);
      return {
        result: {
          trackers: trackers.map(tracker => ({ tracker: tracker.id, name: tracker.name })),
          linked: linked(call)
            .filter(l => on(l.ref))
            .map(l => ({ project: l.project, board: boardName(l.ref) })),
        },
      };
    }
    const tracker = trackers.find(x => x.id === id);
    if (!tracker) throw new Error(`no tracker '${id}': ${trackers.map(x => x.id).join(", ") || "none is connected"}`);
    const ctx = ctxOf(tracker);
    const projects = await tracker.projects(ctx);
    const within = said(call.args.in);
    if (!within) return { result: { in: projects } };
    const project = pick("project", projects, within);
    const boards = await tracker.boards(ctx, project.id);
    return {
      result: boards.map(b => ({
        board: boardName({ provider: tracker.id, project: project.id, board: b.id }),
        name: b.name,
      })),
    };
  },
  "board.read": async call => {
    const { tracker, ref, ctx } = await boardOf(call);
    const group = groupOf(tracker, call.args);
    const [columns, cards] = await Promise.all([
      tracker.columns(ctx, ref, group || undefined),
      tracker.cards(ctx, ref),
    ]);
    return { result: readBoard(tracker, ref, group, columns, cards, call.args) };
  },
  "board.search": async call => {
    const query = textOf(call.args, "query");
    const trackers = (await open(call)).filter(tracker => tracker.search);
    const failed: string[] = [];
    const found = await Promise.all(
      trackers.map(tracker =>
        tracker.search!(ctxOf(tracker), query).then(
          hits =>
            hits.map(({ id, title, number, ref, where }) => ({
              board: boardName(ref),
              card: id,
              number,
              title,
              where,
            })),
          e => {
            failed.push(`${tracker.name}: ${e}`);
            return [];
          },
        ),
      ),
    );
    return { result: { cards: found.flat(), ...(failed.length && { failed }) } };
  },
  "board.card": async call => {
    const { view, ref, id } = await cardOf(call);
    return { result: readCard(view, ref, id) };
  },
};

export const BOARD_WRITES: Record<string, (call: RelayCall) => Change | Promise<Change>> = {
  "board.create": async call => {
    const { tracker, ref, ctx } = await boardOf(call);
    if (!tracker.create) throw new Error(`Relay makes no cards in ${tracker.name}`);
    const [title, description] = [textOf(call.args, "title"), said(call.args.description)];
    const group = groupOf(tracker, call.args);
    const columns = await tracker.columns(ctx, ref, group || undefined);
    const wanted = said(call.args.column);
    const column = wanted ? pick("column", columns, wanted) : columns[0];
    if (!column) throw new Error("that board has no columns");
    return {
      shown: {
        tracker: tracker.name,
        board: linked(call).find(l => boardName(l.ref) === boardName(ref))?.project ?? boardName(ref),
        column: column.name,
        title,
        ...(description && { description }),
      },
      run: async () => {
        const input = { title, description, column: column.id, group: group || undefined };
        const made = await tracker.create!(ctx, ref, input);
        reloadShown(tracker, ref);
        return { board: boardName(ref), card: made.id, number: made.number || null };
      },
    };
  },
  "board.move": async call => {
    const { tracker, ref, ctx } = await boardOf(call);
    const id = cardId(call.args);
    const group = groupOf(tracker, call.args);
    const [columns, cards] = await Promise.all([
      tracker.columns(ctx, ref, group || undefined),
      tracker.cards(ctx, ref),
    ]);
    const card = cards.find(x => x.id === id);
    if (!card) throw new Error("that card is not on this board: board.read lists its cards");
    const column = pick("column", columns, textOf(call.args, "column"));
    return {
      shown: { ticket: `${card.number} ${card.title}`.trim(), tracker: tracker.name, to: column.name },
      run: async () => {
        await tracker.move(ctx, ref, card, column.id, group || undefined);
        reloadShown(tracker, ref);
        return "moved";
      },
    };
  },
  "board.comment": async call => {
    const { named, act, tracker } = await cardOf(call);
    const text = textOf(call.args, "text");
    const internal = internalOf(call.args);
    return {
      shown: { ...named, text, ...(tracker.clients && { client_sees_it: internal ? "no" : "yes" }) },
      run: () => act("comment", text, internal),
    };
  },
  "board.assign": async call => {
    const { named, act, view } = await cardOf(call);
    const { action, value, name } = assignOf(view, call.args);
    return {
      shown: { ...named, ...(action === "member-remove" ? { take_off: name } : { assignee: name || "nobody" }) },
      run: () => act(action, value),
    };
  },
  "board.label": async call => {
    const { named, act, view } = await cardOf(call);
    const { action, label } = labelOf(view, call.args);
    return {
      shown: { ...named, [action === "label-add" ? "add_label" : "remove_label"]: label },
      run: () => act(action, label),
    };
  },
  "board.start": async call => {
    const { named, view, id, ref, tracker } = await cardOf(call);
    const own = linked(call);
    const project =
      projectFor(useWorkspaceStore.getState().snap, call) ??
      own.find(l => boardName(l.ref) === boardName(ref))?.key ??
      null;
    if (!project) throw new Error("that board is linked to no project: give project");
    return {
      shown: { ...named, project: projectLabel(project) },
      run: async () => ({ key: await startTicket(tracker, id, view, project, call) }),
    };
  },
};
