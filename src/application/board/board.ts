import { t, currentLocale } from "../../shared/i18n";
import { PROVIDERS } from "../../shared/plugins";
import type { BoardProvider, BoardRef, Card, CardView, Column, Hit, View } from "../../domain/board/types";
import { refOf, colOf, sameRef, storageKey, isFolded, tidied, draftCard, type Board } from "../../domain/board/rules";
import { parsePresets, savePreset, type Facet, type Filters, type Preset } from "../../domain/board/filter";
import { moveCard } from "../../domain/board/moves";
import { branchName } from "../../domain/board/branch";
import { picturesOf } from "../../domain/pipeline/rules";
import { storage } from "../../infrastructure/storage";
import { settings } from "../settings/settings";
import { PRS } from "../../domain/navigation/views";
import { boardKey, cardKey, prKey } from "../../domain/navigation/keys";
import { useNavigationStore } from "../navigation/store";
import { closeTicket, openCard, openPr } from "../navigation/panel";
import { select, toast } from "../navigation/navigation";
import { useConversationsStore } from "../conversations/store";
import { label } from "../conversations/selectors";
import { usePullRequestsStore } from "../pull-requests/store";
import { newChat, startChat } from "../conversations/chats";
import { attachPaths, sendMsg, typeInto } from "../conversations/actions";
import * as backend from "../../infrastructure/backend";
import { useWorkspaceStore } from "../workspace/store";
import { projectLabel } from "../workspace/vault";
import { storedBoard, useBoardStore } from "./store";
import { useTodayStore } from "../today/store";
import { ctxOf, providerReady } from "./ctx";

// A provider's board as a kanban or a list (domain/board/rules.ts). The backend holds the token.
const bs = () => useBoardStore.getState();

export const checkBoards = async () => {
  const ids = await Promise.all(PROVIDERS.map(async x => ((await providerReady(x)) ? x.id : "")));
  useBoardStore.setState(draft => {
    draft.ready = ids.filter(Boolean);
  });
};
export const readyBoards = () => PROVIDERS.filter(x => bs().ready.includes(x.id));

export type Found = { provider: BoardProvider; hit: Hit };
// the trackers' answers this session, per query: the same query again (a backspace) shows them at once, then refreshes.
// ponytail: only emptied by resetBoard, a few KB per query typed
const searched = new Map<string, Found[]>();

/** Cmd-K before any tracker answers: the open cards already loaded (a board seen, the boards Today reads) whose
 *  number or title holds `q`, at most `max`. */
export function knownTickets(q: string, max = 8): Found[] {
  const needle = q.toLowerCase().replace(/^#/, "");
  const out = new Map<string, Found>();
  const add = (provider: BoardProvider | undefined, ref: BoardRef, cards: Card[], where: string) => {
    if (!provider || !readyBoards().includes(provider)) return;
    for (const card of cards) {
      if (out.size >= max) return;
      if (card.state === "done") continue;
      if (!card.title.toLowerCase().includes(needle) && !card.number.toLowerCase().includes(needle)) continue;
      out.set(`${provider.id}:${card.id}`, {
        provider,
        hit: { id: card.id, title: card.title, number: card.number, ref, where },
      });
    }
  };
  for (const provider of PROVIDERS) {
    const state = boardState(provider);
    add(provider, refOf(provider, state), state.cards, state.projects?.find(x => x.id === state.project)?.name ?? "");
  }
  for (const [project, board] of Object.entries(useTodayStore.getState().boards))
    add(
      PROVIDERS.find(x => x.id === board.provider),
      board.ref,
      board.cards,
      projectLabel(project),
    );
  return [...out.values()];
}

/** Cmd-K: the cards matching `q` in every connected tracker that searches, in the order of the sidebar. `show` gets
 *  the list each time a tracker answers, so a slow one holds no other back; a tracker that fails is left out. */
export async function searchTickets(q: string, show: (found: Found[]) => void) {
  const cached = searched.get(q);
  if (cached) show(cached);
  const providers = readyBoards().filter(provider => provider.search);
  const per = providers.map(provider => (cached ?? []).filter(found => found.provider === provider));
  await Promise.all(
    providers.map((provider, i) =>
      provider.search!(ctxOf(provider), q).then(
        hits => {
          per[i] = hits.map(hit => ({ provider, hit }));
          show(per.flat());
        },
        e => console.error(e),
      ),
    ),
  );
  searched.set(q, per.flat());
}

/** The provider's board as it is shown (every provider has one from the start, application/board/store.ts). */
const boardState = (provider: BoardProvider): Board => bs().states[provider.id];
const change = (provider: BoardProvider, recipe: (state: Board) => void) =>
  useBoardStore.setState(draft => {
    recipe(draft.states[provider.id]);
  });

// ---------- search, filters, layout and presets
/** The search and the filters; a filter value no card has is dropped, it would hide every card. */
export const setFilter = (provider: BoardProvider, filter: { q?: string; filters?: Filters }) =>
  change(provider, state => {
    if (filter.q !== undefined) state.q = filter.q;
    if (filter.filters) state.filters = tidied(state, filter.filters);
  });
/** Switch one value of a facet on or off. */
export function toggleFilter(provider: BoardProvider, facet: Facet, value: string) {
  const now = boardState(provider).filters[facet] ?? [];
  setFilter(provider, {
    filters: {
      ...boardState(provider).filters,
      [facet]: now.includes(value) ? now.filter(v => v !== value) : [...now, value],
    },
  });
}
/** Clear one facet, or every filter. */
export const clearFilters = (provider: BoardProvider, facet?: Facet) =>
  setFilter(provider, { filters: facet ? { ...boardState(provider).filters, [facet]: [] } : {} });
export function setView(provider: BoardProvider, view: Board["view"]) {
  change(provider, state => {
    state.view = view;
  });
  storage.setRaw(`${storageKey(provider)}View`, view);
}

// presets: filter sets saved under a name, per board, in this app's storage
const presetsKey = (provider: BoardProvider, board = boardState(provider).board) =>
  `${storageKey(provider)}Presets:${board}`;
function savePresets(provider: BoardProvider, presets: Preset[]) {
  storage.setRaw(presetsKey(provider), JSON.stringify(presets));
  change(provider, state => {
    state.presets = presets;
  });
}
export const savePresetAs = (provider: BoardProvider, name: string) =>
  savePresets(provider, savePreset(boardState(provider).presets, name.trim(), boardState(provider).filters));
export const deletePreset = (provider: BoardProvider, name: string) =>
  savePresets(
    provider,
    boardState(provider).presets.filter(p => p.name !== name),
  );
export const applyPreset = (provider: BoardProvider, preset: Preset) =>
  setFilter(provider, { filters: preset.filters });
/** A saved view of the tracker: its filters, and its layout and grouping when the board has them. */
export function applyView(provider: BoardProvider, view: View) {
  if (!view.filters) return;
  if (view.layout) setView(provider, view.layout);
  setFilter(provider, { filters: view.filters });
  if (view.group && view.group !== boardState(provider).group && provider.groupings?.some(g => g.id === view.group))
    pickGroup(provider, view.group);
}

/** Fold a column or open it again; the choice is kept per column id across sessions. */
export function toggleFold(provider: BoardProvider, column: Column) {
  const folded = !isFolded(bs().folded[provider.id], column);
  useBoardStore.setState(draft => {
    (draft.folded[provider.id] ??= {})[column.id] = folded;
  });
  storage.setRaw(`${storageKey(provider)}Fold`, JSON.stringify(bs().folded[provider.id]));
}

/** New credentials or a new language: start over. The fresh boards go on counting from the old ones, so a load the
 *  old board started cannot become live again when the reload brings `gen` to the same number. */
export function resetBoard() {
  useBoardStore.setState(draft => {
    for (const provider of PROVIDERS)
      draft.states[provider.id] = storedBoard(provider, draft.states[provider.id].gen + 1);
    draft.resets++;
  });
  PROVIDERS.forEach(provider => provider.reset?.());
  searched.clear();
}

// ---------- loading
// one load at a time: a newer choice makes the answer of an older one irrelevant
async function run(provider: BoardProvider, load: (live: () => boolean) => Promise<void>) {
  let generation = 0;
  change(provider, state => {
    generation = ++state.gen;
    state.busy = true;
    state.err = "";
  });
  const live = () => generation === boardState(provider).gen;
  try {
    await load(live);
  } catch (e) {
    if (live())
      change(provider, state => {
        state.err = String(e);
      });
  }
  if (live())
    change(provider, state => {
      state.busy = false;
    });
}
async function loadCards(provider: BoardProvider, live: () => boolean, boardId: string) {
  const state = boardState(provider);
  const ref = { ...refOf(provider, state), board: boardId };
  const ctx = ctxOf(provider);
  // the views are extra: a board still shows when they don't load
  const [columns, cards, views] = boardId
    ? await Promise.all([
        provider.columns(ctx, ref, state.group || undefined),
        provider.cards(ctx, ref),
        provider.views?.(ctx, ref).catch(() => []) ?? [],
      ])
    : [[], [], []];
  if (!live()) return;
  change(provider, draft => {
    draft.board = boardId;
    draft.columns = columns;
    draft.cards = cards;
    draft.views = views;
    draft.presets = parsePresets(storage.getRaw(presetsKey(provider, boardId)) || null);
    draft.filters = tidied(draft);
    draft.loadedAt = Date.now();
  });
  const key = storageKey(provider);
  storage.setRaw(`${key}Project`, boardState(provider).project);
  storage.setRaw(`${key}Board`, boardId);
}

// the board linked to the vault project last shown, when it is another one than what the state shows: switch to it
function followLinkedBoard(provider: BoardProvider) {
  const lastProject = useNavigationStore.getState().lastProject;
  const linked = lastProject ? settings().boards?.[lastProject] : undefined;
  const state = boardState(provider);
  if (linked?.provider !== provider.id) return;
  if (linked.project === state.project && linked.board === state.board) return;
  change(provider, draft => {
    draft.project = linked.project;
    draft.board = linked.board;
    draft.boards = [];
    draft.columns = [];
    draft.cards = [];
    draft.views = [];
  });
}

/** Show the provider's board fresh from the tracker: the board linked to the vault project last shown when there is one. */
export function showBoard(provider: BoardProvider, reload = false) {
  if (reload)
    change(provider, state => {
      state.projects = null;
    });
  followLinkedBoard(provider);
  run(provider, async live => {
    const projects = boardState(provider).projects ?? (await provider.projects(ctxOf(provider)));
    if (!live()) return;
    // the board linked to a vault project counts even when the tracker's list leaves its project out (Productive lists
    // only the projects you are a member of): it is listed under the vault project's name
    const lastProject = useNavigationStore.getState().lastProject;
    const linked = lastProject ? settings().boards?.[lastProject] : undefined;
    change(provider, state => {
      const linkedHere = linked?.provider === provider.id && linked.project === state.project;
      state.projects =
        linkedHere && !projects.some(project => project.id === state.project)
          ? [...projects, { id: state.project, name: projectLabel(lastProject!) }]
          : projects;
      if (!state.projects.some(project => project.id === state.project)) {
        state.project = "";
        state.board = "";
      }
    });
    const project = boardState(provider).project;
    const boardList = project ? await provider.boards(ctxOf(provider), project) : [];
    if (!live()) return;
    change(provider, state => {
      state.boards = boardList;
    });
    const keepBoard = boardList.some(board => board.id === boardState(provider).board);
    await loadCards(provider, live, keepBoard ? boardState(provider).board : boardList[0]?.id || "");
  });
}
export function pickProject(provider: BoardProvider, projectId: string) {
  run(provider, async live => {
    const boardList = projectId ? await provider.boards(ctxOf(provider), projectId) : [];
    if (!live()) return;
    change(provider, state => {
      state.project = projectId;
      state.boards = boardList;
      state.columns = [];
      state.cards = [];
      state.views = [];
    });
    await loadCards(provider, live, boardList[0]?.id || "");
  });
}
export const pickBoard = (provider: BoardProvider, boardId: string) =>
  run(provider, live => loadCards(provider, live, boardId));
/** A card changed outside the board screen (an agent's `relay board.*`): the board loads again if it is the one shown. */
export function reloadShown(provider: BoardProvider, ref: BoardRef) {
  const state = boardState(provider);
  if (state.loadedAt && sameRef(ref, refOf(provider, state))) void pickBoard(provider, ref.board);
}
/** Lay the columns out by another grouping: only the columns load again, the cards carry their column in each. */
export function pickGroup(provider: BoardProvider, group: string) {
  run(provider, async live => {
    const state = boardState(provider);
    const columns = state.board ? await provider.columns(ctxOf(provider), refOf(provider, state), group) : [];
    if (!live()) return;
    change(provider, draft => {
      draft.group = group;
      draft.columns = columns;
    });
    storage.setRaw(`${storageKey(provider)}Group`, group);
  });
}

// ---------- cards
const moves = new Map<string, Promise<Card>>();
/** A card dropped on a column: moved when that is another column than its own (domain/board/moves.ts). */
export function dropCard(provider: BoardProvider, id: string, column: string) {
  const state = boardState(provider);
  const card = state.cards.find(x => x.id === id);
  if (!card || column === colOf(provider, state, card)) return;
  const context = ctxOf(provider);
  moveCard(
    {
      board: () => boardState(provider),
      change: recipe => change(provider, recipe),
      move: (ref, moved, to, group) => provider.move(context, ref, moved, to, group),
      failed: e => t("kb.moveFailed", { e: String(e) }),
      queue: moves,
    },
    provider,
    card,
    column,
  );
}
// ---------- a new card: the New task dialog, then the card at the end of its column at once, in the tracker after
/** Open the New task dialog for a column, the board's first when none is given. */
export function openComposer(provider: BoardProvider, column = boardState(provider).columns[0]?.id ?? "") {
  if (!provider.create || !column) return;
  useBoardStore.setState(draft => {
    draft.composing = { provider: provider.id, column };
  });
}
export const closeComposer = () =>
  useBoardStore.setState(draft => {
    draft.composing = null;
  });
let drafts = 0;
/** Make the card in the tracker. It shows at once at the end of its column, and is replaced by the tracker's card
 *  when it answers. A failure takes it away again and says why in a toast. A reload in between drops the answer. */
export async function createCard(provider: BoardProvider, column: string, title: string, description: string) {
  const state = boardState(provider);
  if (!provider.create || !title.trim()) return;
  const id = `new:${++drafts}`;
  const { gen, group } = state;
  const ref = refOf(provider, state);
  change(provider, draft => {
    draft.cards.push(draftCard(provider, draft, id, title.trim(), column));
  });
  const live = () => boardState(provider).gen === gen;
  try {
    const made = await provider.create(ctxOf(provider), ref, {
      title: title.trim(),
      description,
      column,
      group: group || undefined,
    });
    if (live())
      change(provider, draft => {
        draft.cards = draft.cards.map(card => (card.id === id ? made : card));
      });
  } catch (e) {
    if (live())
      change(provider, draft => {
        draft.cards = draft.cards.filter(card => card.id !== id);
      });
    toast(t("kb.createFailed", { e: String(e) }));
  }
}

export const openBoardCard = (provider: BoardProvider, id: string) =>
  openCard(provider, refOf(provider, boardState(provider)), id);
/** A card Cmd-K found: the ticket window opens over its tracker's board (whichever board that shows), it has no other place. */
export async function openFoundCard(provider: BoardProvider, hit: Pick<Hit, "id" | "ref">) {
  await select(boardKey(provider.id));
  return openCard(provider, hit.ref, hit.id);
}
/** The ticket lists the conversation under Linked. */
function rememberChat(card: string, key: string) {
  useBoardStore.setState(draft => {
    draft.ticketChats[card] = [...(draft.ticketChats[card] ?? []), key];
  });
  storage.set("ticketChats", bs().ticketChats);
}
export type TicketText = { number: string; title: string; url?: string; labels?: string[] };
/** "Start conversation" in the ticket window: a new conversation under the board's vault project (or `project`, a card
 *  under Today comes from a board that need not be on screen), with the card's number, title and link typed in its
 *  composer, and the team's branch for it: the agent works in a git worktree on <type>/<number>-<slug> (the branch is
 *  reused when it exists) and the PR carries the number and the link. The draft keeps its title. */
export async function ticketChat(
  provider: BoardProvider,
  ticket: TicketText,
  project?: string,
  pictures: [string, string][] = [],
) {
  // remembered, so the ticket lists it under Linked
  const { modal: card, cardRefs } = useNavigationStore.getState().panel;
  // the card's own board decides, it need not be the one on screen (a relay://ticket link opens any card)
  project ||= projectOfRef(cardRefs[card]) || linkedProject(provider);
  const key = newChat(project || null);
  if (card) rememberChat(card, key);
  closeTicket();
  await select(key);
  typeInto(key, await ticketBrief(key, ticket, project));
  // the ticket's pictures as attached images: the agent cannot open the tracker's links.
  if (pictures.length) await attachPaths(await backend.ticketPictures(provider.id, pictures).catch(() => []), key);
}

/** The same for an agent (`relay board.start`): sent at once, and what the user looks at stays. */
export async function startTicket(
  provider: BoardProvider,
  id: string,
  view: CardView,
  project: string,
  by: { from: string; mail: boolean },
) {
  const pictures = picturesOf(view);
  const files = pictures.length ? await backend.ticketPictures(provider.id, pictures).catch(() => []) : [];
  const key = startChat(project, {
    title: `${view.number} ${view.title}`.trim(),
    note: t("note.startedBy", { title: label(by.from) }),
    fromMail: by.mail,
  });
  rememberChat(cardKey(provider.id, id), key);
  void sendMsg(await ticketBrief(key, view, project), key, [], files);
  return key;
}

// the ticket as typed in, and the branch to work on: the agent makes the worktree itself (as it does in any
// conversation, Relay removes it when the conversation closes). Without a checkout on this Mac, or without a project,
// only the ticket; with several the agent asks which first.
async function ticketBrief(key: string, ticket: TicketText, project: string) {
  const head = [`${ticket.number} ${ticket.title}`.trim(), ticket.url].filter(Boolean).join("\n");
  const repos = project ? await backend.gitRepos(key, project).catch(() => []) : [];
  if (!repos.length) return head;
  const branch = branchName(ticket.number, ticket.title, ticket.labels);
  const vars = { branch, number: ticket.number, url: ticket.url ?? "", repos: repos.map(repo => repo.name).join(", ") };
  return `${head}\n\n${t(repos.length > 1 ? "ticket.branchAsk" : "ticket.branch", vars)}`;
}

// ---------- which vault project a board belongs to: a vault project has at most one board
/** Every vault project as [name, label], by label, for the link picker. */
export const vaultProjects = (): [string, string][] =>
  useWorkspaceStore
    .getState()
    .snap.projects.map((project): [string, string] => [project.name, projectLabel(project.name)])
    .sort((a, b) => a[1].localeCompare(b[1], currentLocale()));
/** The vault project a board is linked to, "" when none. */
export const projectOfRef = (ref: BoardRef | undefined) =>
  (ref && Object.entries(settings().boards || {}).find(([, linked]) => sameRef(linked, ref))?.[0]) || "";
/** The vault project the board on screen is linked to, "" when none. */
export const linkedProject = (provider: BoardProvider) =>
  Object.entries(settings().boards || {}).find(([, ref]) => sameRef(ref, refOf(provider, boardState(provider))))?.[0] ??
  "";

// ---------- what a ticket links to
/** The conversations Start conversation began from the card (those still there), and the pull requests of the board's
 *  vault project whose title names the card's number (#212, ENG-12). */
export function ticketLinks(provider: BoardProvider, card: string, number: string) {
  const chats = useConversationsStore.getState().chats;
  const conversations = (bs().ticketChats[card] ?? [])
    .filter(key => chats[key])
    .map(key => ({ key, title: label(key), project: chats[key].project ?? "" }));
  const project = linkedProject(provider);
  const list = usePullRequestsStore.getState().list;
  const token = /^\d+$/.test(number) ? `#${number}` : number;
  // ponytail: a title match only, so a PR that names the ticket in its body or branch is missed. The PR list's
  // detail (body, headRefName) would catch those, at a fetch per PR
  const named = new RegExp(`(^|[^\\w#-])${token.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?![\\w-])`, "i");
  const prs =
    project && number && list
      ? [
          ...new Map(
            [...list.mine, ...list.review]
              .filter(pr => pr.project === project && named.test(pr.title))
              .map(pr => [pr.url, pr]),
          ).values(),
        ]
      : [];
  return { conversations, prs };
}
/** A linked conversation or pull request from the ticket: the window closes and it opens. */
export async function openLinked(link: { conversation: string } | { repo: string; number: number }) {
  closeTicket();
  if ("conversation" in link) return select(link.conversation);
  await select(PRS);
  return openPr(prKey(link.repo, link.number));
}
