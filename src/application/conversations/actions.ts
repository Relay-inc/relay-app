import { t, tn } from "../../shared/i18n";
import type { Img, Item, Pending, CardChoice } from "../../domain/conversations/types";
import {
  NEW,
  changesVault,
  decisionOf,
  hasStarted,
  pickedVault,
  sameVaultProjects,
  waitsForPickup,
} from "../../domain/conversations/rules";
import { push, releaseWaiting } from "../../domain/conversations/events";
import { goesNext, hold, joinHeld, takeHeld, type Held } from "../../domain/conversations/queue";
import { outgoing, planSend, refusesImages, sendRequest } from "../../domain/conversations/send";
import { fileName } from "../../domain/conversations/files";
import { WAIT, isView } from "../../domain/navigation/views";
import { isTerminal, termSid } from "../../domain/navigation/keys";
import { ORCH, isCoordKey } from "../../domain/orchestrator/rules";
import type { Settings } from "../../domain/settings/types";
import { bgTasksOf, repoWorkOf } from "../../domain/settings/machines";
import * as backend from "../../infrastructure/backend";
import { storage } from "../../infrastructure/storage";
import { useNavigationStore } from "../navigation/store";
import { addTerminal } from "../terminals/terminals";
import { select, toast, hideToast, closeProjectPanel, openDrawer } from "../navigation/navigation";
import { request } from "../navigation/requests";
import { chatAgent, chatCaps, chatTextOnly, picks } from "../agents/agents";
import { saveMainSettings, settings } from "../settings/settings";
import { useWorkspaceStore } from "../workspace/store";
import { findProjects, project as vaultProject, projectName } from "../workspace/vault";
import { setIcon } from "../workspace/icons";
import { useConversationsStore } from "./store";
import { useDraftsStore } from "./drafts";
import {
  chatsOf,
  displayTitle,
  label,
  machineChoice,
  machineRepo,
  projectOf,
  selectedProject,
  takesAside,
  takesPlugins,
  terminalOf,
  terminalSessions,
} from "./selectors";
import { newChat, newChatHere, saveChats } from "./chats";
import { loadCommands } from "./commands";
import { prepImages, releaseImages } from "./images";
import { fromPaths, pickedPaths } from "./attachments";
import { flush } from "./events";
import { endHandoff, handoffNote } from "./handoff";
import { answeredHere, pollAgents } from "./polls";
import { isPhoneShared, loadPhoneShared, phoneCommand, setPhoneShare } from "./phoneShare";
import { isPluginsCommand, pluginsPage } from "../../domain/agents/plugins";
import { captureOnClose, skipCapture } from "../today/capture";

// What the user does with a conversation: typing, images, sending and stopping, the cards and questions, routing it
// to a project, closing and reopening, and Cmd-K. Most act on the open conversation.
const cs = () => useConversationsStore.getState();
const set = useConversationsStore.setState;
const drafts = () => useDraftsStore.getState();
const setDrafts = useDraftsStore.setState;
const selected = () => useNavigationStore.getState().selected;
const note = (key: string, text: string) => {
  flush();
  set(draft => {
    push(draft, key, { kind: "note", text });
  });
};

/** Cmd-K › Reload skills and plugins is for an agent that takes them up while it runs. */
export const canReloadSkills = () => {
  const key = selected();
  return !isView(key) && !isTerminal(key) && !!chatCaps(key)?.reload;
};
/** The open conversation picks up skills and plugins changed on disk; the answer (done, or busy) comes as a note and
 *  its new slash commands as an event. One that has no process yet reads them when it starts: only the list is asked again. */
export async function reloadSkills() {
  const key = selected();
  try {
    if (await backend.agentReload(key)) return;
    await loadCommands();
    note(key, t("note.reloaded"));
  } catch (error) {
    note(key, String(error));
  }
}

// ---------- the composer: what is typed per conversation, images waiting for the next send
/** What is typed in the open conversation; kept per conversation across switching and restarts. */
export function setTyped(value: string) {
  const key = selected();
  if (value) dropSuggestion(key);
  setDrafts(draft => {
    if (value) draft.typed[key] = value;
    else delete draft.typed[key];
  });
  storage.set("typed", drafts().typed);
  // a draft is named after what is typed until it is sent: only then does typing change the conversations
  const conversation = cs().chats[key];
  if (!conversation?.draft) return;
  if (!conversation.mail)
    set(draft => {
      draft.chats[key].title = value.trim().slice(0, 48) || NEW;
    });
  storage.set("sel", value ? key : WAIT);
  saveChats();
}
/** Text into a conversation's composer from elsewhere (a card's "Start conversation"): the draft keeps its title. */
/** Takes the suggested next message into the field of the open conversation. */
export function acceptSuggestion() {
  const key = selected();
  const text = cs().suggestion[key];
  if (!text) return;
  typeInto(key, text);
}
export function dropSuggestion(key: string) {
  if (cs().suggestion[key] === undefined) return;
  set(draft => {
    delete draft.suggestion[key];
  });
}
export function typeInto(key: string, value: string) {
  if (value) dropSuggestion(key);
  setDrafts(draft => {
    draft.typed[key] = value;
  });
  storage.set("typed", drafts().typed);
  if (cs().chats[key]?.draft) {
    storage.set("sel", key);
    saveChats();
  }
}
/** Images pasted or dropped into the composer. Cmd-K keeps its own list: it uses `prepImages` itself. */
export async function attach(files: File[]) {
  // the conversation open when they were pasted, not the one open once they are read
  const key = selected();
  const images = await prepImages(files);
  if (!images.length) return;
  setDrafts(draft => {
    (draft.attached[key] ??= []).push(...images);
  });
}
/** Files by their path (dropped, picked, pasted after a Finder copy): pictures join the images, the rest wait as paths. */
export async function attachPaths(paths: string[], key = selected()) {
  const { images, files } = await fromPaths(paths);
  setDrafts(draft => {
    if (images.length) (draft.attached[key] ??= []).push(...images);
    const waiting = (draft.files[key] ??= []);
    waiting.push(...files.filter(path => !waiting.includes(path)));
  });
}
/** The + in the composer: the open dialog, its files attached by path. */
export const pickAndAttach = async () => attachPaths(await pickedPaths());
export function unattachFile(i: number) {
  const key = selected();
  setDrafts(draft => {
    draft.files[key]?.splice(i, 1);
  });
}
export function unattach(i: number) {
  const key = selected();
  const gone = drafts().attached[key]?.[i];
  if (!gone) return;
  releaseImages([gone]);
  setDrafts(draft => {
    draft.attached[key].splice(i, 1);
  });
}

// ---------- sending
// typing in a terminal conversation: fork it into an app conversation under the same project
async function forkTerminalAndSend(text: string): Promise<void> {
  const from = selected();
  const session = terminalOf(from);
  if (!session) return;
  const key = newChat(session.project);
  set(draft => {
    // terminal sessions are Claude Code's
    Object.assign(draft.chats[key], { title: session.title, fork: session.sid, draft: false, provider: "claude" });
    draft.forked.push(session.sid);
    draft.messages[key] = [...(draft.messages[from] || []), { kind: "note", text: t("note.forked") }];
  });
  storage.set("forkedTerms", cs().forked);
  // what was attached in the terminal conversation goes with the message
  setDrafts(draft => {
    if (draft.attached[from]) draft.attached[key] = draft.attached[from];
    if (draft.files[from]) draft.files[key] = draft.files[from];
    delete draft.attached[from];
    delete draft.files[from];
  });
  await select(key);
  return sendMsg(text);
}
// first message typed in a general conversation: if it names one project, it goes under that project
// (Cmd-K and the resend after the route question pass `forced`: they never move or ask here, nor does the orchestrator).
// True when several projects match and the user is asked instead.
function routeFirstMessage(key: string, text: string, forced?: string): boolean {
  const conversation = cs().chats[key];
  const first = !forced && key !== ORCH && !conversation.project && !(cs().messages[key] || []).length;
  if (!first) return false;
  // only a project of the vault it runs in: the vault picked for it stays the one it runs in
  const here = sameVaultProjects(useWorkspaceStore.getState().snap, conversation.vault).map(project => project.name);
  const hits = findProjects(text).filter(name => here.includes(name));
  if (hits.length === 1)
    set(draft => {
      draft.chats[key].project = hits[0];
      push(draft, key, { kind: "note", text: t("note.moved", { name: projectName(hits[0]) }) });
    });
  else if (hits.length > 1) {
    set(draft => {
      draft.routeChoice = { key, text, hits };
    });
    return true;
  }
  return false;
}
// the conversation's own state at its first send: no longer a draft, a title, an agent
function startConversation(key: string, text: string, files: string[]) {
  const provider = chatAgent(key);
  set(draft => {
    const conversation = draft.chats[key];
    if (conversation.title === NEW)
      conversation.title = (text || (files[0] ? fileName(files[0]) : t("chat.image"))).slice(0, 48);
    conversation.draft = false;
    conversation.at = Date.now();
    // chatAgent's pick, also over one made before the draft moved into a vault that runs Claude Code only
    conversation.provider = provider;
  });
  saveChats();
}
// first message: a short generated title replaces the typed start, unless the user renamed it meanwhile
function generateTitle(key: string, typedTitle: string, text: string) {
  backend
    .aiTitle(text, chatAgent(key))
    .then(title => {
      if (cs().chats[key]?.title !== typedTitle) return;
      set(draft => {
        draft.chats[key].title = title;
      });
      saveChats();
    })
    .catch(() => {});
}
// the message shows up and the conversation is busy until its turn ends. Claude Code and Codex say when they take a message
// up (a message sent during a turn often joins it): until then the message waits below the conversation
function queueMessage(key: string, text: string, images: Img[], files: string[]) {
  flush();
  const item: Item = {
    kind: "me",
    text,
    at: Date.now(),
    ...(images.length ? { imgs: images.map(image => image.url) } : {}),
    ...(files.length ? { files } : {}),
  };
  set(draft => {
    if (waitsForPickup(chatCaps(key))) (draft.waiting[key] ||= []).push(item);
    else push(draft, key, item);
    draft.status[key] = "busy";
    draft.queued[key] = (draft.queued[key] || 0) + 1;
  });
  if (key === selected()) request("scroll-bottom");
  return item;
}
// the messages on their way, per conversation: the end of a turn heard meanwhile is an older one's
const sending = new Map<string, number>();
// to the agent. Resolves with why it did not go, "" when it did: then nothing of it stays in the conversation, and the
// caller has the words
async function transmit(key: string, text: string, images: Img[], files: string[]): Promise<string> {
  const item = queueMessage(key, text, images, files);
  // a message sent before the limit reset replaces the retry waiting for it
  if (cs().retries[key]) backend.retryCancel(key);
  const conversation = cs().chats[key];
  const name = `${conversation?.project || t("general")}: ${displayTitle(conversation?.title || key)}`;
  // the agent only hears the project through the message: with the first one, and again after a move
  const { sent, told, context, tookMail, handoff } = outgoing(
    conversation,
    text,
    project => vaultProject(project)?.context,
  );
  if (tookMail) {
    set(draft => {
      delete draft.chats[key].mail;
    });
    saveChats();
  }
  sending.set(key, (sending.get(key) ?? 0) + 1);
  try {
    if ((images.length || files.length) && refusesImages(chatTextOnly(key), text))
      throw new Error("This command does not accept attachments.");
    // ponytail: a machine cannot read this Mac's paths; upload the files over the connection when that is needed
    if (files.length && (machineChoice(key).value || cs().machines[key])) throw new Error(t("file.remote"));
    await readyRepo(key);
    const history = handoff ? await handoffNote(key) : null;
    await backend.send(
      sendRequest({
        key,
        sent: (history?.text ?? "") + sent,
        files,
        images,
        name,
        conversation: history?.mail && conversation ? { ...conversation, fromMail: true } : conversation,
        model: picks("model", key).value,
        effort: picks("effort", key).value,
        provider: chatAgent(key),
        // where it runs, as the composer shows it; the backend only reads it at the first spawn
        machine: machineChoice(key).value,
        told,
        context,
      }),
    );
    if (handoff) endHandoff(key);
    if (told && cs().chats[key]) {
      set(draft => {
        draft.chats[key].told = told;
      });
      saveChats();
    }
    return "";
  } catch (error) {
    const waits = cs().waiting[key]?.indexOf(item) ?? -1;
    const shows = cs().messages[key]?.indexOf(item) ?? -1;
    // the transcript has it: only the answer that it arrived was lost
    if (waits < 0 && shows < 0 && waitsForPickup(chatCaps(key))) {
      if (handoff) endHandoff(key);
      return "";
    }
    set(draft => {
      if (waits >= 0) draft.waiting[key].splice(waits, 1);
      if (shows >= 0) draft.messages[key].splice(shows, 1);
      if (tookMail && draft.chats[key]) draft.chats[key].mail = conversation?.mail;
      draft.queued[key] = Math.max(0, (draft.queued[key] || 1) - 1);
      draft.status[key] = draft.queued[key] ? "busy" : "idle";
    });
    if (tookMail) saveChats();
    return String(error);
  } finally {
    const left = sending.get(key)! - 1;
    if (left) sending.set(key, left);
    else sending.delete(key);
  }
}
async function deliver(key: string, text: string, images: Img[], files: string[]) {
  const why = await transmit(key, text, images, files);
  if (why) giveBack(key, { text, imgs: images, files }, why);
}
// a message that did not go is the user's again: in the composer, or, with something new there, held until the user
// says so. Never sent again by itself: one that timed out may have arrived
function giveBack(key: string, item: Held, why: string) {
  const { typed, attached, files } = drafts();
  const free = !typed[key]?.trim() && !attached[key]?.length && !files[key]?.length;
  if (free) intoComposer(key, item);
  set(draft => {
    if (!free) (draft.held[key] ||= []).unshift({ ...item, wait: true });
    push(draft, key, { kind: "err", text: why });
  });
}
// a message into the field of its conversation, with its pictures and files; what is typed there already follows it
function intoComposer(key: string, item: Held) {
  typeInto(key, [item.text, drafts().typed[key]].filter(Boolean).join("\n\n"));
  setDrafts(draft => {
    if (item.imgs.length) (draft.attached[key] ??= []).push(...item.imgs);
    if (item.files.length) draft.files[key] = [...new Set([...(draft.files[key] ?? []), ...item.files])];
  });
}
/** A message from a sheet that stays open until it went: rejects with why it did not, and leaves the words to the sheet. */
export async function sendFromSheet(key: string, text: string) {
  await stopping.get(key);
  if (cs().status[key] === "busy") return set(draft => hold(draft, key, { text, imgs: [], files: [] }));
  const why = await transmit(key, text, [], []);
  if (why) throw why;
}
// The first start on a machine of a conversation whose project has a repo: that repo is cloned there, or fetched, before
// the message goes (a clone may take minutes), and its start gives the agent the folder. Once per conversation and run,
// a message sent meanwhile waits for the same. A failure only leaves a note: the conversation starts without the repo.
const readied = new Map<string, Promise<void>>();
function readyRepo(key: string) {
  const work = machineRepo(key);
  if (!work || work.started || cs().chats[key]?.fork) return readied.get(key);
  if (!readied.has(key))
    readied.set(
      key,
      backend.machineRepoEnsure(work.id, key, work.slug).then(
        () => {},
        error => note(key, t("note.repoNotReady", { repo: work.repo, machine: work.machine, error: String(error) })),
      ),
    );
  return readied.get(key);
}
// what is typed in the open conversation leaves the composer
function takeTyped() {
  const key = selected();
  setDrafts(draft => {
    delete draft.typed[key];
  });
  storage.set("typed", drafts().typed);
}
/** Send `forced`, or what is typed in the open conversation with its images and files. `to` sends to a conversation
 *  that is not open (Cmd-K) with its own: the composer, its attachments and the view stay as they are. */
export async function sendMsg(forced?: string, to?: string, toImgs: Img[] = [], toFiles: string[] = []): Promise<void> {
  // the turn before is being stopped: this one goes after that, and stays typed until then
  const before = selected();
  if (stopping.has(to ?? before)) {
    await stopping.get(to ?? before);
    if (!to && selected() !== before) return forced === undefined ? undefined : sendMsg(forced, before);
  }
  // Relay's own commands, typed in the open conversation: handled here, the agent never hears them
  const share = forced === undefined && !to ? phoneCommand(drafts().typed[selected()] ?? "") : null;
  if (share !== null) {
    const key = selected();
    takeTyped();
    return note(key, await sharePhone(key, share));
  }
  // `/plugin`: the agent's own panel needs a terminal, Relay's Plugins page does the same
  if (forced === undefined && !to && takesPlugins(selected()) && isPluginsCommand(drafts().typed[selected()] ?? "")) {
    takeTyped();
    return void backend.openSettingsWindow(pluginsPage(chatAgent(selected())));
  }
  const open = selected();
  const plan = planSend(
    {
      typed: drafts().typed,
      attached: drafts().attached[open] ?? [],
      files: drafts().files[open] ?? [],
      outside: cs().outside,
    },
    open,
    forced,
    to,
    toImgs.length + toFiles.length,
    takesAside(selected()),
  );
  if (plan.kind === "nothing") return;
  if (plan.kind === "wait-outside") return note(plan.key, t("work.waitOutside"));
  // a first message that asks for its project stays typed until that is answered (routeTo)
  if (plan.kind === "send" && cs().chats[plan.key] && routeFirstMessage(plan.key, plan.text, forced)) return;
  if (plan.take) takeTyped();
  if (plan.kind === "btw") return askBtw(plan.key, plan.question);
  if (plan.kind === "fork") return forkTerminalAndSend(plan.text);
  const { key, text } = plan;
  const isFirst = !(cs().messages[key] || []).length;
  const images = to ? toImgs : (drafts().attached[key] ?? []);
  const files = to ? toFiles : (drafts().files[key] ?? []);
  if (cs().chats[key]) startConversation(key, text, files);
  if (cs().chats[key] && text && isFirst && !isCoordKey(key)) generateTitle(key, cs().chats[key].title, text);
  if (!to)
    setDrafts(draft => {
      delete draft.attached[key];
      delete draft.files[key];
    });
  // a turn is running: Relay holds the message, the agent hears it when the turn ends
  if (cs().status[key] === "busy") return set(draft => hold(draft, key, { text, imgs: images, files }));
  await deliver(key, text, images, files);
}
// the held messages go to the agent as one message, the next turn
async function sendHeld(key: string, items: Held[]) {
  const { text, images, files } = joinHeld(items);
  await deliver(key, text, images, files);
}
/** A turn ended: what was held in the meantime is its successor. */
export function sendQueued(key: string) {
  const items = cs().held[key];
  // one on its way starts a turn of its own: that one's end sends these
  if (!goesNext(items) || sending.has(key)) return;
  set(draft => {
    const stay = items.filter(item => item.wait);
    if (stay.length) draft.held[key] = stay;
    else delete draft.held[key];
  });
  void sendHeld(
    key,
    items.filter(item => !item.wait),
  );
}
// `/btw`: the question goes to the agent's side channel at once, also while a turn runs. Its card keeps the earlier
// pairs of the aside, which go along as history; nothing of it reaches the conversation
let asked = 0;
async function askBtw(key: string, question: string) {
  const id = `btw-${Date.now().toString(36)}-${asked++}`;
  const history = (cs().btw[key] ?? [])
    .filter(p => p.answer && !p.error)
    .map(p => ({ question: p.question, response: p.answer! }));
  set(draft => {
    (draft.btw[key] ||= []).push({ id, question });
  });
  const conversation = cs().chats[key];
  try {
    await backend.sideQuestion({
      project: key,
      question,
      id,
      history,
      name: `${conversation?.project || t("general")}: ${displayTitle(conversation?.title || key)}`,
      model: picks("model", key).value,
      effort: picks("effort", key).value,
      provider: chatAgent(key),
      machine: machineChoice(key).value,
      about: conversation?.project ?? null,
      vault: (!conversation?.project && conversation?.vault) || null,
    });
  } catch (error) {
    set(draft => {
      const pair = draft.btw[key]?.find(p => p.id === id);
      if (pair) Object.assign(pair, { answer: String(error), error: true });
    });
  }
}
/** Close the `/btw` card of a conversation. */
export const closeBtw = (key: string) =>
  set(draft => {
    delete draft.btw[key];
  });
// the stops on their way, per conversation: whether each went through
const stopping = new Map<string, Promise<boolean>>();
export const isStopping = (key: string) => stopping.has(key);
/** Stop a conversation's running turn, the open one's without `key`. What is held stays held, until the user sends or
 *  clears it. Resolves false when the stop did not get through: the turn goes on, with why. */
export function stopChat(key = selected()): Promise<boolean> {
  if (!stopping.has(key))
    stopping.set(
      key,
      stop(key).finally(() => stopping.delete(key)),
    );
  return stopping.get(key)!;
}
async function stop(key: string) {
  flush();
  // idle at once: the agent's exit then ends no turn, so it is no interruption
  set(draft => {
    draft.status[key] = "idle";
  });
  const why = await backend.stop(key).then(() => "", String);
  flush();
  set(draft => {
    if (why) {
      draft.status[key] = draft.queued[key] ? "busy" : "idle";
      push(draft, key, { kind: "err", text: t("note.notStopped", { error: why }) });
      return;
    }
    releaseWaiting(draft, key);
    draft.queued[key] = 0;
    draft.status[key] = "idle";
    push(draft, key, { kind: "note", text: t("note.stopped") });
  });
  return !why;
}
/** Sign the conversation's agent in: the backend runs the agent's own login and answers once it is done. */
export const signIn = (key: string) => backend.agentLogin(key);

// ---------- the messages held while a turn runs, in the open conversation
/** Stops the turn and, once it stopped, sends this held message as the next one; the others stay held, and all of them
 *  when it could not be stopped. */
export async function sendHeldNow(index: number) {
  const key = selected();
  const item = cs().held[key]?.[index];
  if (!item || !(await stopChat(key))) return;
  // edited or removed meanwhile, or another one went first
  const at = cs().held[key]?.indexOf(item) ?? -1;
  if (at < 0 || cs().status[key] === "busy") return;
  set(draft => {
    takeHeld(draft, key, at);
  });
  void sendHeld(key, [item]);
}
/** Back into the field, with its pictures and files; what is typed there already follows it. */
export function editHeld(index: number) {
  const key = selected();
  const item = cs().held[key]?.[index];
  if (!item) return;
  set(draft => {
    takeHeld(draft, key, index);
  });
  intoComposer(key, item);
}
export function removeHeld(index: number) {
  const key = selected();
  const item = cs().held[key]?.[index];
  if (!item) return;
  releaseImages(item.imgs);
  set(draft => {
    takeHeld(draft, key, index);
  });
}
/** After a stop: all of them as one message. */
export function sendAllHeld() {
  const key = selected();
  const items = cs().held[key];
  if (!items?.length) return;
  set(draft => {
    delete draft.held[key];
  });
  void sendHeld(key, items);
}
export function clearHeld() {
  const key = selected();
  cs().held[key]?.forEach(item => releaseImages(item.imgs));
  set(draft => {
    delete draft.held[key];
  });
}
/** The settings saved, or a toast with why not. Whether it worked. */
async function saveOrSay(next: Settings) {
  const failed = await saveMainSettings(next);
  if (failed) toast(failed);
  return !failed;
}
/** The agent of the open conversation, before it starts. The orchestrator's is kept in the settings too: Relay itself
 *  may write its first turn (a worker's report). */
export function setAgent(id: string) {
  const key = selected();
  if (!cs().chats[key]) return;
  set(draft => {
    draft.chats[key].provider = id;
  });
  saveChats();
  if (key === ORCH) void saveOrSay({ ...settings(), orch: { ...settings().orch, agent: id } });
}
/** Where the orchestrator's new workers run: "" this Mac, or a machine id. */
export const setWorkersOn = (id: string) =>
  void saveOrSay({ ...settings(), orch: { ...settings().orch, machine: id } });
/** Moves the open conversation, between two turns, to another place: "" this Mac, or a machine id. Its next message
 *  goes on there; a note says where it went, or the error why it did not. Back to this Mac with repo work left on the
 *  machine, a bar asks first (`answerRepoWork`); `choice` is that answer. With background tasks still running, a bar
 *  asks whether to wait or to stop them (`answerBgTasks`); `stopTasks` is that answer. */
export async function moveConversation(to: string, choice: "push" | "move" | null = null, stopTasks = false) {
  const key = selected();
  const conversation = cs().chats[key];
  if (!conversation) return;
  const place = to ? (cs().machineList.find(machine => machine.id === to)?.name ?? to) : t("composer.thisMac");
  try {
    await backend.moveConversation(key, to, !!conversation.fromMail, conversation.project, choice, stopTasks);
    note(key, t("note.movedTo", { name: place }));
  } catch (error) {
    const work = repoWorkOf(error);
    const bg = bgTasksOf(error);
    set(draft => {
      if (work) draft.repoWork[key] = { ...work, to, stopTasks };
      else if (bg) draft.bgTasks[key] = { ...bg, to, choice };
      else push(draft, key, { kind: "err", text: String(error) });
    });
  }
  await pollAgents();
}
/** The bar's answer for the open conversation: push the repo work to its branch and move, move anyway, or (null) stay. */
export async function answerRepoWork(choice: "push" | "move" | null) {
  const key = selected();
  const work = cs().repoWork[key];
  if (!work || !choice)
    return set(draft => {
      delete draft.repoWork[key];
    });
  // the bar waits while the work is pushed and the conversation moves
  set(draft => {
    draft.repoWork[key].busy = true;
  });
  await moveConversation(work.to, choice, !!work.stopTasks);
  // moved, or failed with the error under the log: the bar goes, unless the move was refused again (a new bar)
  set(draft => {
    if (draft.repoWork[key]?.busy) delete draft.repoWork[key];
  });
}
/** The bar's answer for the open conversation's background tasks: stop them and move (true), or wait (false): the bar
 *  goes and the user moves it again later. */
export async function answerBgTasks(stop: boolean) {
  const key = selected();
  const bg = cs().bgTasks[key];
  if (!bg || !stop)
    return set(draft => {
      delete draft.bgTasks[key];
    });
  set(draft => {
    draft.bgTasks[key].busy = true;
  });
  await moveConversation(bg.to, bg.choice, true);
  set(draft => {
    if (draft.bgTasks[key]?.busy) delete draft.bgTasks[key];
  });
}
/** The vault the open general conversation is to run in, before it starts (a vault folder). A project's conversation
 *  runs in its project's vault: the pick is fixed there. */
export function setVault(folder: string) {
  const key = selected();
  const conversation = cs().chats[key];
  if (!conversation || conversation.project || hasStarted(cs(), key)) return;
  set(draft => {
    const vault = pickedVault(folder, useWorkspaceStore.getState().snap.vault?.vault ?? "");
    if (vault) draft.chats[key].vault = vault;
    else delete draft.chats[key].vault;
  });
  saveChats();
}
/** Where the open conversation is to run, before it starts: "" this Mac, or a machine id. */
export function setMachine(id: string) {
  const key = selected();
  setDrafts(draft => {
    draft.machine[key] = id;
  });
}
/** A conversation's title, the open one's (edited in place) without `key`. Empty keeps the old one. */
export function rename(title: string, key = selected()) {
  if (!cs().chats[key] || !title.trim()) return;
  set(draft => {
    draft.chats[key].title = title.trim();
  });
  saveChats();
}

// ---------- a general conversation that names several projects: the user picks one, or keeps it general
export function routeTo(name: string) {
  const choice = cs().routeChoice;
  if (!choice) return;
  set(draft => {
    draft.routeChoice = null;
    if (name) {
      draft.chats[choice.key].project = name;
      push(draft, choice.key, { kind: "note", text: t("note.moved", { name: projectName(name) }) });
    }
  });
  // it is still in the field, perhaps changed since
  const text = drafts().typed[choice.key]?.trim() || choice.text;
  takeTyped();
  sendMsg(text);
}
/** Whether moving conversation `key` to project `to` takes it into another vault after it started: refused, it keeps
 *  running in the vault it started in (src-tauri `fence`). */
const leavesVault = (key: string, to: string | null) =>
  !isTerminal(key) &&
  hasStarted(cs(), key) &&
  changesVault(useWorkspaceStore.getState().snap, cs().chats[key]?.project ?? null, to, cs().chats[key]?.vault);
const refuseMove = () => toast(t("toast.otherVault"), undefined, undefined, 6000);
/** The bar that asks whether a general conversation is about a project: yes moves it, no hides the question. */
export function moveTo(project: string | null) {
  const key = selected();
  if (leavesVault(key, project)) return refuseMove();
  set(draft => {
    if (project) {
      draft.chats[key].project = project;
      push(draft, key, { kind: "note", text: t("note.moved", { name: projectName(project) }) });
    } else draft.dismissed.add(key);
  });
  if (project) saveChats();
}
/** A conversation dragged in the sidebar to a project (null for Algemeen) and a folder there ("" for none). Under
 *  another project it gets the note the project panel gives, and its next message tells the agent. A terminal session
 *  moves through the settings' overrides and sits in no folder. False when it was refused. */
export async function moveChat(key: string, project: string | null, folder: string) {
  if (isTerminal(key)) {
    if (terminalOf(key)?.project === project) return true;
    const next = structuredClone(settings());
    next.overrides[termSid(key)] = project;
    return saveOrSay(next);
  }
  const conversation = cs().chats[key];
  if (!conversation || (conversation.project === project && (conversation.folder ?? "") === folder)) return true;
  if (leavesVault(key, project)) {
    refuseMove();
    return false;
  }
  set(draft => {
    const moved = draft.chats[key];
    if (moved.project !== project)
      push(draft, key, { kind: "note", text: t("note.moved", { name: projectName(project) }) });
    moved.project = project;
    if (folder) moved.folder = folder;
    else delete moved.folder;
  });
  saveChats();
  return true;
}
/** The Cmd-K question's project offer, answered once: move the open conversation there, or keep it general (""). */
export function answerAsk(project: string) {
  set(draft => {
    delete draft.chats[selected()].ask;
  });
  moveTo(project || null);
  saveChats();
}

// ---------- permission and question cards
/** A card's answer. Resolves false when a question had nothing answered (the card stays). */
export async function answer(request: Pending, choice: CardChoice) {
  const decision = decisionOf(request, choice);
  if (!decision) return false;
  await backend.answer(request.id, decision);
  answeredHere.add(request.id);
  set(draft => {
    if (typeof choice === "string") {
      const { command, file_path } = request.input;
      push(draft, request.project, {
        kind: choice === "deny" ? "denied" : "allowed",
        text: String(command ?? file_path ?? request.tool_name),
        at: Date.now(),
      });
    }
    draft.pendingList = draft.pendingList.filter(x => x.id !== request.id);
  });
  return true;
}
/** A waiting background session: hide it here, stop it, or open it in the terminal. */
export async function backgroundAction(action: "hide" | "stop" | "attach", id: string) {
  if (action === "hide") {
    set(draft => {
      draft.hidden.push(id);
    });
    storage.set("hiddenAgents", cs().hidden);
    return;
  }
  await backend.backgroundSession(action, id);
  if (action === "stop")
    set(draft => {
      draft.agentsList = draft.agentsList.filter(agent => agent.id !== id);
    });
}
/** Share a conversation with the phone through Relay, or stop: the note to show, the backend's refusal included. */
export function sharePhone(key: string, on: boolean) {
  const conversation = cs().chats[key];
  return setPhoneShare(key, on, displayTitle(conversation?.title || ""), !!conversation?.fromMail);
}
/** The phone closed a conversation shared with it: archived here too, as this Mac's own Archive (stopped, session
 *  kept, its undo bar). The backend no longer shares it, so the composer's mark goes. */
export async function closedFromPhone(key: string) {
  await loadPhoneShared();
  await archiveChat(key);
}
/** The sidebar's and the bar's one tap for `/share-phone` and `/unshare-phone`; the answer is a toast. */
export async function togglePhoneShare(key: string) {
  toast(await sharePhone(key, !isPhoneShared(key)));
}
/** Remote Control (the terminal's /remote-control): continue the conversation from claude.ai or the phone, or stop that.
 *  The answer arrives as an agent event; the indicator follows it. */
export function toggleRemote(key: string) {
  backend.remoteControl(key, !cs().remote[key]).catch(e => toast(String(e)));
}
/** The terminal button: a terminal session opens in iTerm. An app conversation resumes in the project's terminal
 *  drawer, or in iTerm with `external` (Option-click) or without a project (the drawer belongs to a project). */
export function openTerminal(external = false) {
  const key = selected();
  if (key === WAIT || cs().chats[key]?.fromMail) return;
  if (isTerminal(key)) {
    const session = terminalOf(key);
    if (session) backend.backgroundSession("attach", session.id);
    return;
  }
  const project = projectOf(key);
  const name = `${projectName(project)}: ${label(key)}`;
  if (external || !project)
    backend.openTerminal(key, null, name, project, (!project && cs().chats[key]?.vault) || null);
  else {
    openDrawer("terminal");
    addTerminal(project, { key, name, title: label(key) }).catch(e => toast(String(e)));
  }
  set(draft => {
    releaseWaiting(draft, key);
    draft.queued[key] = 0;
    draft.status[key] = "idle";
  });
}

// ---------- archiving hides a conversation from the sidebar. An app conversation stops but keeps its session, a
// terminal session keeps running in the terminal. Both come back via the undo bar, right-click > Recently archived or
// the Archive view, and an app conversation resumes its session. Deleting goes further, see deleteChats.
async function hide(key: string, capture = true) {
  if (isTerminal(key)) {
    set(draft => {
      draft.forked.push(termSid(key));
    });
    storage.set("forkedTerms", cs().forked);
    return null;
  }
  if (!cs().chats[key]) return null;
  // the sidebar greys the row out while this runs
  set(draft => {
    draft.closing.add(key);
  });
  let worktrees;
  try {
    await backend.stop(key);
    // the git worktrees this conversation made go with it, the ones with work git would lose stay
    worktrees = await backend.dropWorktrees(key).catch(() => null);
  } finally {
    set(draft => {
      draft.closing.delete(key);
    });
  }
  set(draft => {
    draft.chats[key].closed = Date.now();
    delete draft.status[key];
    delete draft.queued[key];
    delete draft.waiting[key];
    delete draft.held[key];
    delete draft.taken[key];
  });
  saveChats();
  // what it leaves for the vault, written straight in (application/today/capture); a deleted one leaves nothing
  if (capture) captureOnClose(key);
  else skipCapture(key);
  return worktrees;
}
const worktreeNote = (removed: number, kept: number) =>
  (removed ? ` · ${tn("toast.worktreesRemoved", removed)}` : "") +
  (kept ? ` · ${tn("toast.worktreesKept", kept)}` : "");
/** When the selected conversation leaves the sidebar: the next one in its project, else the waiting view. */
async function selectNeighbour(key: string) {
  const project = isTerminal(key) ? null : projectOf(key);
  const neighbour = project ? chatsOf(project)[0] : undefined;
  await select(neighbour ? neighbour.key : WAIT);
}
export async function archiveChat(key: string) {
  if (cs().closing.has(key) || isCoordKey(key)) return; // the coordinators are permanent
  const title = isTerminal(key) ? terminalOf(key)?.title : label(key);
  if (cs().retries[key]) backend.retryCancel(key);
  const worktrees = await hide(key);
  toast(t("toast.archived", { title: title ?? "" }) + worktreeNote(worktrees?.removed ?? 0, worktrees?.kept ?? 0), () =>
    reopen(key),
  );
  if (selected() === key) await selectNeighbour(key);
}
/** Right-click on Algemeen or a project > archive all: every open conversation and terminal session under it, one undo. */
export async function archiveAll(project: string | null) {
  const keys = [
    ...chatsOf(project).map(conversation => conversation.key),
    ...terminalSessions()
      .filter(session => session.project === project)
      .map(session => session.key),
  ];
  let removed = 0;
  let kept = 0;
  // all of them grey out at once, each goes when its turn is done
  set(draft => {
    for (const key of keys) if (draft.chats[key]) draft.closing.add(key);
  });
  for (const key of keys) {
    const worktrees = await hide(key);
    removed += worktrees?.removed ?? 0;
    kept += worktrees?.kept ?? 0;
  }
  toast(tn("toast.archivedAll", keys.length) + worktreeNote(removed, kept), () => {
    const sids = keys.filter(isTerminal).map(termSid);
    set(draft => {
      draft.forked = draft.forked.filter(sid => !sids.includes(sid));
      for (const key of keys) if (draft.chats[key]) delete draft.chats[key].closed;
    });
    storage.set("forkedTerms", cs().forked);
    saveChats();
    hideToast();
  });
  if (keys.includes(selected())) await select(WAIT);
}
export async function reopen(key: string) {
  if (isTerminal(key)) {
    set(draft => {
      draft.forked = draft.forked.filter(sid => sid !== termSid(key));
    });
    storage.set("forkedTerms", cs().forked);
  } else if (cs().chats[key]) {
    set(draft => {
      delete draft.chats[key].closed;
    });
    saveChats();
  }
  hideToast();
  await select(key);
}
/** The Archive view's Reopen for several at once: they go back in the sidebar, the view stays. */
export function reopenMany(keys: string[]) {
  set(draft => {
    for (const key of keys) if (draft.chats[key]) delete draft.chats[key].closed;
  });
  saveChats();
  toast(tn("toast.reopenedAll", keys.length));
}
/** The keys of the deleted conversations (UI state): a session the backend still knows would otherwise be taken for
 *  a conversation that lost its record and put back at the next start (boot.ts `adoptLegacyKeys`).
 *  ponytail: the list only grows, a key is a dozen bytes; forget the session in the backend if it ever matters */
export const DELETED = "deletedChats";
/** How long Delete's Undo stays; after it a Claude Code transcript goes to the Trash. */
const UNDO_MS = 8000;
/** Delete: conversations leave Relay for good, open or archived, with one Undo. An open one stops first like an
 *  archived one, but leaves nothing for the vault. Once the Undo is gone its agent's session files on this Mac move to
 *  the Trash (backend `trashConversation`), where Finder can still put them back; a work machine's, a terminal
 *  session's and those of an agent without such files (`caps.files`) stay on disk. Terminal sessions and the coordinators are not deleted here.
 *  ponytail: quitting within the Undo leaves the transcript on disk; the conversation stays deleted */
export async function deleteChats(keys: string[]) {
  const list = keys.filter(key => cs().chats[key] && !isTerminal(key) && !isCoordKey(key) && !cs().closing.has(key));
  if (!list.length) return;
  const wasSelected = list.includes(selected()) ? selected() : null;
  const wasOpen = list.filter(key => !cs().chats[key].closed);
  const titles = list.map(label);
  const trashes = list.some(key => chatCaps(key)?.files);
  for (const key of wasOpen) {
    if (cs().retries[key]) backend.retryCancel(key);
    await hide(key, false);
  }
  const kept = list.map(key => ({ key, conversation: cs().chats[key], messages: cs().messages[key] }));
  if (wasSelected) await selectNeighbour(wasSelected);
  set(draft => {
    for (const key of list) {
      delete draft.chats[key];
      delete draft.messages[key];
      draft.partial.delete(key);
    }
  });
  storage.set(DELETED, [...storage.get<string[]>(DELETED, []), ...list]);
  saveChats();
  let undone = false;
  const trash = window.setTimeout(() => {
    if (undone) return;
    for (const key of list) backend.trashConversation(key).catch(error => console.error("trash", error));
  }, UNDO_MS + 500);
  const text =
    (list.length === 1 ? t("toast.deleted", { title: titles[0] }) : tn("toast.deletedAll", list.length)) +
    (trashes ? ` · ${t("toast.toTrash")}` : "");
  toast(
    text,
    () => {
      undone = true;
      clearTimeout(trash);
      set(draft => {
        for (const { key, conversation, messages } of kept) {
          draft.chats[key] = conversation;
          if (messages) draft.messages[key] = messages;
          // one deleted while open comes back open
          if (wasOpen.includes(key)) delete draft.chats[key].closed;
        }
      });
      storage.set(
        DELETED,
        storage.get<string[]>(DELETED, []).filter(deleted => !list.includes(deleted)),
      );
      saveChats();
      hideToast();
      if (wasSelected) void select(wasSelected);
    },
    undefined,
    UNDO_MS,
  );
}
/** Cmd-Shift-T: the conversation archived last comes back, like a browser tab. */
export async function reopenLast() {
  const closed = Object.values(cs().chats).filter(conversation => conversation.closed);
  const last = closed.sort((newer, older) => older.closed! - newer.closed!)[0];
  if (last) await reopen(last.key);
}
// Escape on a running turn: the first press warns, a second within 2s stops it like the stop button
let escAt = 0;
export function escStop() {
  if (Date.now() - escAt < 2000) {
    escAt = 0;
    hideToast();
    stopChat();
    return;
  }
  escAt = Date.now();
  toast(t("toast.escStop"), undefined, undefined, 2000);
}
/** Ctrl-C like in the terminal: stops a running turn, otherwise clears what is typed. */
export const ctrlC = () => (cs().status[selected()] === "busy" ? stopChat() : setTyped(""));

// ---------- Cmd-K: a question that becomes a new general conversation in the background, the open screen stays.
// It always starts general; the projects it names are offered once in the conversation afterwards.
export function quickSend(text: string, imgs: Img[], files: string[] = []) {
  const key = newChatHere(null);
  const hits = findProjects(text);
  if (hits.length)
    set(draft => {
      draft.chats[key].ask = hits;
    });
  sendMsg(text, key, imgs, files);
  toast(
    t("toast.started", { text: (text || (files[0] ? fileName(files[0]) : t("chat.image"))).slice(0, 60) }),
    () => {
      hideToast();
      select(key);
    },
    t("toast.open"),
  );
}

// ---------- the panel under the title: the conversation's project, and that project's icon and name
type ProjectFields = { img?: string; emoji: string; label: string };
// the conversation moves to the project: a terminal session through the settings' overrides, an app conversation directly
function assignProject(next: Settings, project: string | null) {
  const key = selected();
  if (isTerminal(key)) next.overrides[termSid(key)] = project;
  else if (cs().chats[key]) {
    set(draft => {
      draft.chats[key].project = project;
    });
    saveChats();
  }
}
// the label stays in the app's settings, the icon goes to the vault; cleared, the favicon run guesses again
async function saveProjectFields(next: Settings, project: string, fields: ProjectFields) {
  if (fields.label) next.projects[project] = { label: fields.label };
  else delete next.projects[project];
  const was = useWorkspaceStore.getState().icons[project];
  if (fields.img && fields.img !== was?.img) await setIcon(project, "img", fields.img);
  else if (!fields.img && fields.emoji && fields.emoji !== was?.icon) await setIcon(project, "emoji", fields.emoji);
  else if (!fields.img && !fields.emoji && (was?.img || was?.icon)) await setIcon(project, "reset");
}
/** The open conversation to `project`, and the icon and name of the project it was under. `img` an image data url,
 *  else `emoji`; empty both resets the icon so the favicon run guesses again. Resolves with an error to show, or "". */
export async function saveProjectPanel(project: string | null, fields?: ProjectFields): Promise<string> {
  if (leavesVault(selected(), project)) return t("toast.otherVault");
  const was = settings();
  const next = structuredClone(was);
  const iconProject = selectedProject(); // the project the icon fields belong to
  assignProject(next, project);
  if (iconProject && fields) {
    try {
      await saveProjectFields(next, iconProject, fields);
    } catch (error) {
      return String(error);
    }
  }
  const failed = await saveMainSettings(next, was);
  if (failed) return failed;
  closeProjectPanel();
  return "";
}

// ---------- the agents of the open conversation, above the composer
/** The finished agents of the open conversation, folded away or shown. */
export function toggleSubsDone() {
  const key = selected();
  set(draft => {
    if (draft.subsOpen.has(key)) draft.subsOpen.delete(key);
    else draft.subsOpen.add(key);
  });
}

// ---------- the background tasks of the open conversation, above the composer
/** Stop one of the open conversation's background tasks; its end comes back as events. */
export function stopTask(id: string) {
  backend.taskStop(selected(), id).catch(() => {});
}
/** Ask for what a background task printed; the answer comes back as the event `task_output`. */
export function readTaskOutput(id: string) {
  backend.taskOutput(selected(), id).catch(() => {});
}
