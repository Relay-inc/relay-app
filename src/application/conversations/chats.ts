import { newChatKey } from "../../domain/navigation/keys";
import type { PrepRun } from "../../domain/calendar/briefing";
import { activeWorkspace, chatsToStore, newChatEntry, pickedVault } from "../../domain/conversations/rules";
import { useNavigationStore } from "../navigation/store";
import { ORCH, ensureCoordinator, ensurePipeChat, ensureWorkerChat, pipeKey } from "../../domain/orchestrator/rules";
import type { Worker } from "../../domain/orchestrator/types";
import { storage } from "../../infrastructure/storage";
import { useConversationsStore } from "./store";
import { typedOf, useDraftsStore } from "./drafts";
import { settings } from "../settings/settings";
import { useWorkspaceStore } from "../workspace/store";

/** The conversations' metadata to localStorage (`chats`): a draft only once something is typed in it. */
export const saveChats = () =>
  storage.set(
    "chats",
    chatsToStore({ chats: useConversationsStore.getState().chats, typed: useDraftsStore.getState().typed }),
  );
/** A new draft conversation under a project (null: general, in the main vault), in one of its sidebar folders when
 *  `folder` is given; its key. It is stored once something is typed. Reminders, boards, the graph and a forked terminal
 *  session start here: what they hand over is the main vault's. */
export function newChat(project: string | null, folder = ""): string {
  const now = Date.now();
  const key = newChatKey(now);
  useConversationsStore.setState(draft => {
    draft.chats[key] = newChatEntry(key, project, now);
    if (folder) draft.chats[key].folder = folder;
  });
  return key;
}
/** A new conversation the user starts from the sidebar, the menu, Cmd-K or dictation: a general one runs in the
 *  workspace the sidebar shows. */
export function newChatHere(project: string | null, folder = ""): string {
  const key = newChat(project, folder);
  const vault = project
    ? undefined
    : pickedVault(
        activeWorkspace(settings(), useNavigationStore.getState().sidebar.workspace),
        useWorkspaceStore.getState().snap.vault?.vault ?? "",
      );
  if (vault)
    useConversationsStore.setState(draft => {
      draft.chats[key].vault = vault;
    });
  return key;
}
/** A new conversation that starts from something (a mail, a PR review): its title and a first note, which also keeps
 *  the title (no generated one). `fromMail` gives it the mail restrictions, `mail` goes in front of the first message
 *  the user sends, `provider` fixes its agent, `vault` is the vault folder a general one runs in when not the main one, `meeting` makes it that meeting's briefing, `continues` the
 *  conversation whose history goes along with the first message (handoff.ts). Its key. */
export function startChat(
  project: string | null,
  start: {
    title: string;
    note: string;
    fromMail?: boolean;
    mail?: string;
    provider?: string;
    vault?: string;
    meeting?: string;
    prep?: PrepRun;
    pr?: string;
    answers?: string;
    folder?: string;
    continues?: string;
  },
): string {
  const key = newChat(project, start.folder);
  useConversationsStore.setState(draft => {
    const conversation = draft.chats[key];
    conversation.title = start.title;
    if (start.fromMail) conversation.fromMail = true;
    if (start.mail) conversation.mail = start.mail;
    if (start.provider) conversation.provider = start.provider;
    if (start.vault) conversation.vault = start.vault;
    if (start.meeting) conversation.meeting = start.meeting;
    if (start.prep) conversation.prep = start.prep;
    if (start.pr) conversation.pr = start.pr;
    if (start.answers) conversation.answers = start.answers;
    if (start.continues) Object.assign(conversation, { continues: start.continues, handoff: true });
    draft.messages[key] = [{ kind: "note", text: start.note }];
  });
  return key;
}
/** A draft left behind with nothing in it (no messages, nothing typed) disappears; one with typed text stays. */
export function dropEmptyDraft(key: string) {
  const { chats, messages } = useConversationsStore.getState();
  if (chats[key]?.draft && !(messages[key] || []).length && !typedOf(key))
    useConversationsStore.setState(draft => {
      delete draft.chats[key];
    });
}
/** The conversation is open now: no longer unseen, and a route question of another one is dropped. */
export const markSeen = (key: string) =>
  useConversationsStore.setState(draft => {
    draft.unseen.delete(key);
    draft.routeChoice = draft.routeChoice?.key === key ? draft.routeChoice : null;
  });
/** Back to unread from the sidebar menu: bold again until it is opened. */
export const markUnseen = (key: string) =>
  useConversationsStore.setState(draft => {
    draft.unseen.add(key);
  });
/** The orchestrator's coordinator as a conversation: general, on its session's agent, never closed (application/orchestrator). */
export function ensureCoordinatorChat() {
  useConversationsStore.setState(draft => {
    ensureCoordinator(draft.chats, draft.sidOf[ORCH]?.provider);
  });
  saveChats();
}
/** The conversation of each project's board pipeline, under that project (application/pipeline). */
export function ensurePipeChats(pipelines: [project: string, agent: string | undefined][]) {
  let changed = false;
  useConversationsStore.setState(draft => {
    for (const [project, agent] of pipelines) {
      const provider = draft.sidOf[pipeKey(project)]?.provider ?? (agent || "claude");
      changed = ensurePipeChat(draft.chats, project, provider) || changed;
    }
  });
  if (changed) saveChats();
}
/** A conversation under its project for each worker the app did not know yet. */
export function adoptWorkers(workers: Worker[]) {
  let changed = false;
  useConversationsStore.setState(draft => {
    for (const worker of workers) changed = ensureWorkerChat(draft.chats, worker) || changed;
  });
  if (changed) saveChats();
}

/** A prep's snapshot has been put back (or there was nothing to put it in): forgotten, also in what is stored. */
export function clearPrep(key: string) {
  useConversationsStore.setState(draft => {
    if (draft.chats[key]) delete draft.chats[key].prep;
  });
  saveChats();
}
