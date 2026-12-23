import { t } from "../shared/i18n";
import { fill, prompts } from "../shared/prompts";
import {
  cannotSend,
  changing,
  chatFor,
  listChats,
  projectFor,
  readChat,
  stateOf,
  textOf,
  waitingFor,
  type RelayAnswer,
  type RelayCall,
} from "../domain/conversations/relay";
import { pickedVault } from "../domain/conversations/rules";
import * as backend from "../infrastructure/backend";
import { onAgents } from "./agents/agents";
import { archiveChat, moveChat, rename, reopenMany, sendMsg, stopChat } from "./conversations/actions";
import { startChat } from "./conversations/chats";
import { ensureHistory } from "./conversations/history";
import { label } from "./conversations/selectors";
import { useConversationsStore } from "./conversations/store";
import { useWorkspaceStore } from "./workspace/store";
import { projectName } from "./workspace/vault";

// The `relay` commands this window does for an agent, each with the use case the app's own buttons call. What they are
// named, take and default to is in commands/window.json; who may call one is decided before it gets here
// (src-tauri/src/actions.rs).
const cs = () => useConversationsStore.getState();
const snap = () => useWorkspaceStore.getState().snap;

const READS: Record<string, (call: RelayCall) => RelayAnswer | Promise<RelayAnswer>> = {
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

/** A change an agent asks for, looked at but not done: `shown` is what the user's card says of it. */
type Change = { shown: Record<string, unknown>; run: () => unknown };
/** An agent's message, with who wrote it: the one that gets it must not take it for the user's word. */
const written = (call: RelayCall, text: string) =>
  fill(prompts.conversation.fromConversation, { title: label(call.from).replace(/\s+/g, " "), text });

const WRITES: Record<string, (call: RelayCall) => Change> = {
  "conversation.start": call => {
    const text = textOf(call.args, "text");
    const project = projectFor(snap(), call);
    const agent = call.args.agent === undefined ? undefined : textOf(call.args, "agent").toLowerCase();
    if (agent && !onAgents().some(a => a.id === agent))
      throw new Error(
        `no agent '${agent}': ${onAgents()
          .map(a => a.id)
          .join(", ")}`,
      );
    const title = call.args.title === undefined ? text.slice(0, 48) : textOf(call.args, "title");
    return {
      shown: { title, project: project && projectName(project), ...(agent && { agent }), text },
      run: () => {
        const key = startChat(project, {
          title,
          note: t("note.startedBy", { title: label(call.from) }),
          fromMail: call.mail,
          provider: agent,
          vault: project ? undefined : pickedVault(call.vault, snap().vault?.vault ?? ""),
        });
        // not waited for: starting an agent can take minutes (a repo to clone), conversation.read shows how it goes
        void sendMsg(written(call, text), key);
        return { key, state: stateOf(cs(), key) };
      },
    };
  },
  "conversation.send": call => {
    const { key } = changing(cs(), snap(), call);
    const text = textOf(call.args, "text");
    const no = cannotSend(cs(), cs().chats[key], call.mail);
    if (no) throw new Error(no);
    return {
      shown: { conversation: label(key), text },
      run: async () => {
        // a conversation this window has not read yet would take this for its first message, and get a title for it
        await ensureHistory(key);
        if (call.mail)
          useConversationsStore.setState(draft => {
            draft.chats[key].fromMail = true;
          });
        const held = cs().status[key] === "busy";
        void sendMsg(written(call, text), key);
        return { key, sent: held ? "when its turn ends" : "now" };
      },
    };
  },
  "conversation.stop": call => {
    const { key } = changing(cs(), snap(), call);
    if (cs().status[key] !== "busy") throw new Error("it is not working");
    return { shown: { conversation: label(key) }, run: () => stopChat(key) };
  },
  "conversation.rename": call => {
    const { key } = changing(cs(), snap(), call, true);
    const title = textOf(call.args, "title");
    return { shown: { conversation: label(key), title }, run: () => rename(title, key) };
  },
  "conversation.move": call => {
    const { key } = changing(cs(), snap(), call, true);
    textOf(call.args, "project");
    const project = projectFor(snap(), call);
    return {
      shown: { conversation: label(key), project: project && projectName(project) },
      run: async () => {
        if (!(await moveChat(key, project, ""))) throw new Error(t("toast.otherVault"));
      },
    };
  },
  "conversation.archive": call => {
    const { key, closed } = changing(cs(), snap(), call);
    if (closed) throw new Error("it is archived already");
    return { shown: { conversation: label(key), state: stateOf(cs(), key) }, run: () => archiveChat(key) };
  },
  "conversation.reopen": call => {
    const { key, closed } = changing(cs(), snap(), call);
    if (!closed) throw new Error("it is not archived");
    return { shown: { conversation: label(key) }, run: () => reopenMany([key]) };
  },
};

async function answer(call: RelayCall): Promise<RelayAnswer> {
  const read = READS[call.action];
  if (read) return read(call);
  const write = WRITES[call.action];
  if (!write) throw new Error(`Relay's window has no ${call.action}`);
  const change = write(call);
  return { result: call.check ? change.shown : ((await change.run()) ?? "done") };
}
/** An agent's `relay` command, answered whatever happens (the backend waits for it). */
export async function onRelayCommand(call: RelayCall) {
  try {
    await backend.windowAnswer(call.id, true, JSON.stringify(await answer(call)));
  } catch (error) {
    await backend.windowAnswer(call.id, false, String((error as Error)?.message ?? error)).catch(() => {});
  }
}
