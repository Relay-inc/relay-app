import { t } from "../shared/i18n";
import {
  chatFor,
  listChats,
  readChat,
  waitingFor,
  type RelayAnswer,
  type RelayCall,
} from "../domain/conversations/relay";
import * as backend from "../infrastructure/backend";
import { ensureHistory } from "./conversations/history";
import { useConversationsStore } from "./conversations/store";
import { useWorkspaceStore } from "./workspace/store";

// The `relay` commands this window does for an agent, each with the use case the app's own buttons call. What they are
// named, take and default to is in commands/window.json; who may call one is decided before it gets here
// (src-tauri/src/actions.rs).
const cs = () => useConversationsStore.getState();
const snap = () => useWorkspaceStore.getState().snap;

const COMMANDS: Record<string, (call: RelayCall) => RelayAnswer | Promise<RelayAnswer>> = {
  "conversation.list": call => ({ result: listChats(cs(), snap(), call, t) }),
  "conversation.read": async call => {
    const { key } = chatFor(cs(), snap(), call);
    await ensureHistory(key);
    // looked up again: it may have moved or read mail while its transcript was read
    const chat = chatFor(cs(), snap(), call);
    return { result: readChat(cs(), snap(), chat, call.args, t), mail: !!chat.fromMail };
  },
  "conversation.waiting": call => ({ result: waitingFor(cs(), snap(), call.vault, t) }),
};

/** An agent's `relay` command, answered whatever happens (the backend waits for it). */
export async function onRelayCommand(call: RelayCall) {
  try {
    const command = COMMANDS[call.action];
    if (!command) throw new Error(`Relay's window has no ${call.action}`);
    await backend.windowAnswer(call.id, true, JSON.stringify(await command(call)));
  } catch (error) {
    await backend.windowAnswer(call.id, false, String((error as Error)?.message ?? error)).catch(() => {});
  }
}
