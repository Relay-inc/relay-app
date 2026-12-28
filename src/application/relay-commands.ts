import { t } from "../shared/i18n";
import { fill, prompts } from "../shared/prompts";
import {
  cannotSend,
  changing,
  chatFor,
  foundChats,
  listChats,
  NO_MAIL,
  projectFor,
  readChat,
  searchable,
  stateOf,
  textOf,
  waitingFor,
  workspaceFolder,
  type RelayAnswer,
  type RelayCall,
} from "../domain/conversations/relay";
import { noMarkers } from "../domain/conversations/files";
import { pickedVault } from "../domain/conversations/rules";
import { pageTree, projectPage } from "../domain/navigation/pages";
import {
  listProjects,
  newContext,
  newProject,
  newState,
  projectOf,
  readProject,
  reposOf,
} from "../domain/workspace/relay";
import * as backend from "../infrastructure/backend";
import { agentOf, chatAgent, onAgents } from "./agents/agents";
import { useAgentsStore } from "./agents/store";
import { archiveChat, moveChat, rename, reopenMany, sendMsg, stopChat } from "./conversations/actions";
import { startChat } from "./conversations/chats";
import { ensureHistory } from "./conversations/history";
import { searchChats } from "./conversations/search";
import { label } from "./conversations/selectors";
import { useConversationsStore } from "./conversations/store";
import { abs, nameOf, workspacePaths } from "./navigation/pages";
import { BOARD_READS, BOARD_WRITES } from "./relay-boards";
import { PAGE_READS, PAGE_WRITES } from "./relay-pages";
import { PR_READS, PR_WRITES } from "./relay-prs";
import { TODAY_READS, TODAY_WRITES } from "./relay-today";
import { useWorkspaceStore } from "./workspace/store";
import { loadSnapshot, projectName } from "./workspace/vault";

// The `relay` commands this window does for an agent, each with the use case the app's own buttons call. What they are
// named, take and default to is in commands/window.json; who may call one is decided before it gets here
// (src-tauri/src/actions.rs).
const cs = () => useConversationsStore.getState();
const snap = () => useWorkspaceStore.getState().snap;
/** The workspace a call comes from, and a path of it as an absolute one: an agent may run in a repo. */
const folderOf = (call: RelayCall) => workspaceFolder(call.vault, snap());
const absolute = (call: RelayCall, path: string) => abs(path, folderOf(call));

const READS: Record<string, (call: RelayCall) => RelayAnswer | Promise<RelayAnswer>> = {
  "conversation.list": call => ({ result: listChats(cs(), snap(), call, t) }),
  "conversation.search": async call => {
    const query = textOf(call.args, "query");
    const keys = searchable(cs(), snap(), call).map(chat => chat.key);
    // foundChats looks again at which may be searched: one may have read mail meanwhile
    return { result: foundChats(cs(), snap(), call, await searchChats(query, keys), t) };
  },
  "conversation.read": async call => {
    const { key } = chatFor(cs(), snap(), call);
    await ensureHistory(key);
    // looked up again: it may have moved or read mail while its transcript was read
    const chat = chatFor(cs(), snap(), call);
    return { result: readChat(cs(), snap(), chat, call.args, t), mail: !!chat.fromMail };
  },
  "conversation.waiting": call => ({ result: waitingFor(cs(), snap(), call.vault, t) }),
  "project.list": async call => {
    const [repos, kinds] = await Promise.all([backend.projectRepos(), backend.projectKinds(folderOf(call))]);
    return { result: listProjects(snap(), call, repos, kinds) };
  },
  "project.read": async call => {
    const project = projectOf(snap(), call);
    const paths = workspacePaths(folderOf(call));
    const { note } = projectPage(pageTree(paths), paths, nameOf(project.name));
    return { result: readProject(project, await backend.projectRepos(), note && absolute(call, note)) };
  },
};

/** A change an agent asks for, looked at but not done: `shown` is what the user's card says of it. */
export type Change = { shown: Record<string, unknown>; run: () => unknown };
/** An agent's message, with who wrote it: the one that gets it must not take it for the user's word. */
const written = (call: RelayCall, text: string) =>
  fill(prompts.conversation.fromConversation, {
    title: label(call.from).replace(/\s+/g, " "),
    text: noMarkers(text),
  });

const WRITES: Record<string, (call: RelayCall) => Change | Promise<Change>> = {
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
    if (call.mail && !agentOf(agent ?? useAgentsStore.getState().status.default)?.caps.control)
      throw new Error(NO_MAIL);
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
    const no = cannotSend(cs(), cs().chats[key], call.mail, !!agentOf(chatAgent(key))?.caps.control);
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
    return {
      shown: { conversation: label(key) },
      run: async () => {
        if (!(await stopChat(key))) throw new Error("it could not be stopped");
      },
    };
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
  "project.create": async call => {
    const made = newProject(snap(), call, await backend.projectKinds(folderOf(call)));
    return {
      shown: made,
      run: async () => {
        const note = await backend.createProject(folderOf(call), made.context, made.name, made.kind, made.state);
        await loadSnapshot();
        return { project: made.name, note: absolute(call, note) };
      },
    };
  },
  "project.create_context": call => {
    const name = newContext(snap(), call);
    return {
      shown: { name },
      run: async () => {
        const note = await backend.createContext(folderOf(call), name);
        await loadSnapshot();
        return { context: name, note: absolute(call, note) };
      },
    };
  },
  "project.set_state": call => {
    const project = projectOf(snap(), call);
    const state = newState(project, call.args);
    return {
      shown: { project: projectName(project.name), state, now: project.state },
      run: async () => {
        await backend.setProjectState(folderOf(call), nameOf(project.name), state);
        await loadSnapshot();
      },
    };
  },
  "project.set_repos": async call => {
    const project = projectOf(snap(), call);
    const repos = reposOf(call.args);
    const now = (await backend.projectRepos())[project.name] ?? [];
    return {
      shown: { project: projectName(project.name), repos, now },
      run: () => backend.setProjectRepos(project.name, repos),
    };
  },
};

async function answer(call: RelayCall): Promise<RelayAnswer> {
  const read =
    READS[call.action] ??
    PAGE_READS[call.action] ??
    TODAY_READS[call.action] ??
    PR_READS[call.action] ??
    BOARD_READS[call.action];
  if (read) return read(call);
  const write =
    WRITES[call.action] ??
    PAGE_WRITES[call.action] ??
    TODAY_WRITES[call.action] ??
    PR_WRITES[call.action] ??
    BOARD_WRITES[call.action];
  if (!write) throw new Error(`Relay's window has no ${call.action}`);
  const change = await write(call);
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
