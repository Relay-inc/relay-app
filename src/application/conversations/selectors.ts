import { t, tn, type Key } from "../../shared/i18n";
import { pipeStates } from "../pipeline/runner";
import * as rules from "../../domain/conversations/rules";
import type { Item } from "../../domain/conversations/types";
import type { Project } from "../../domain/workspace/types";
import { isTerminal, termSid } from "../../domain/navigation/keys";
import {
  WAIT,
  REM,
  PRS,
  MAIL,
  GRAPH,
  USAGE,
  INBOX_VIEW,
  COLLECTION_VIEW,
  SERVERS,
  ARCHIVE,
  AUTO,
  PIPES,
  isView,
  pluginIdOf,
  reviewOf,
} from "../../domain/navigation/views";
import { useWorkspaceStore } from "../workspace/store";
import { useAutomationsStore } from "../automations/automations";
import { counts as automationCounts } from "../../domain/automations/rules";
import { useNavigationStore } from "../navigation/store";
import { settings } from "../settings/settings";
import { usePullRequestsStore } from "../pull-requests/store";
import { useMailStore } from "../mail/store";
import { unread } from "../../domain/mail/rules";
import { boardOf } from "../navigation/navigation";
import { contextTint } from "../navigation/sidebar";
import { agentOf, chatAgent, chatCaps } from "../agents/agents";
import { otherVaultOf, projectLabel } from "../workspace/vault";
import { machinePick } from "../../domain/settings/machines";
import { ORCH, isOrchKey, pipeKey, pipeProject } from "../../domain/orchestrator/rules";
import { workerCounts } from "../orchestrator/orchestrator";
import { useConversationsStore } from "./store";
import { isPhoneShared, phoneCommands } from "./phoneShare";
import { useDraftsStore } from "./drafts";
import { useReviewStore } from "../today/review";
import { useGraphStore } from "../navigation/graph";
import { useInboxStore } from "../inbox/store";
import { useCollectionsStore } from "../collections/store";
import { activeFolder } from "../navigation/workspaces";
import { serversCrumb } from "../settings/servers";

// Reads over the conversations as they are now, in the UI language set last. Components call them inside
// `useDerived` (ui/hooks), which redraws when what they return changes.
const cs = () => useConversationsStore.getState();

export const displayTitle = (title: string) => rules.displayTitle(title, t);
export const projectOf = (key: string) => rules.projectOf(cs(), key);
export const label = (key: string) => rules.label(cs(), key, t);
/** The agent's session id behind a conversation (`claude --resume <id>`); empty while a new chat has none yet. */
export const sessionIdOf = (key: string) => cs().sidOf[key]?.sid ?? termSid(key);
/** Whether Remote Control can be turned on for a conversation: a Claude Code one on this Mac. */
export const canRemote = (key: string) =>
  !!cs().chats[key] && !isTerminal(key) && !isOrchKey(key) && !cs().machines[key] && !!chatCaps(key)?.bridge;
/** Whether it can be shared with the phone (`/share-phone`): not one about a mail, a terminal session, the
 *  orchestrator's or one on another machine. That a phone is paired is only known to the backend, which refuses. */
export const canPhoneShare = (key: string) =>
  rules.canPhoneShare(cs().chats[key], isTerminal(key), isOrchKey(key), !!cs().machines[key]);
/** The conversation's Remote Control session, while it is on. */
export const remoteOf = (key: string) => cs().remote[key];
/** A project's open conversations (null: the general ones), newest first. */
export const chatsOf = (project: string | null) => rules.chatsOf(cs(), project);
/** The sessions open in the terminal that the app did not start; `hidden` the ones closed here. */
export const terminalSessions = (hidden = false) =>
  rules.terminalSessions(cs(), useWorkspaceStore.getState().snap.sessions.items, settings().overrides, t, hidden);
export const terminalOf = (key: string) => terminalSessions().find(session => session.key === key);
/** Whether the conversation's agent answers side questions (`/btw`), in an app conversation. */
export const takesAside = (key: string) => !!cs().chats[key] && !!chatCaps(key)?.aside;
/** Whether `/plugin` in an app conversation opens its agent's Plugins page (`caps.plugins`). */
export const takesPlugins = (key: string) => !!cs().chats[key] && !!agentOf(chatAgent(key))?.caps.plugins;
/** The slash commands and skills of a conversation's agent, for the composer's completion, and Relay's own for an app
 *  conversation (phoneShare, /plugin). */
export const commandsOf = (key: string) => [
  ...(cs().commands[chatAgent(key)] ?? []),
  ...(takesAside(key) ? [{ name: "btw", description: t("btw.desc"), argumentHint: "<question>" }] : []),
  ...(takesPlugins(key)
    ? [{ name: "plugin", description: t("cplug.cmd", { agent: agentOf(chatAgent(key))?.name ?? "" }) }]
    : []),
  ...(cs().chats[key] && !isOrchKey(key) ? phoneCommands() : []),
];
/** The project of the open conversation, terminal or app. */
export const selectedProject = () => {
  const selected = useNavigationStore.getState().selected;
  return isTerminal(selected) ? (terminalOf(selected)?.project ?? null) : projectOf(selected);
};
export const blockedAgents = () => rules.blockedAgents(cs());
// what agents and sessions wait on: the meetings are not in it (the card above Today's queue carries them)
export const waitCount = () => rules.waitCount(cs());
export const isWaiting = (key: string) => rules.isWaiting(cs(), key);
export const needsYou = (key: string) => rules.needsYou(cs(), key);
export const runningSubs = (key: string) => rules.runningSubs(cs(), key);
/** What was closed under a project, newest first, for "Heropen". */
export const closedOf = (project: string | null) => rules.closedOf(cs(), terminalSessions(true), project, t);
/** The archive view: every closed app conversation, newest first, filtered by what is typed in its search. `said`: those
 *  in which it was said, listed whatever their title. */
export const archived = (query: string, project?: string | null, said: string[] = []) => {
  const now = Date.now();
  return rules
    .archived(cs(), query, t, project, said)
    .map(conversation => ({ ...conversation, bucket: rules.archiveBucket(conversation.closed!, now) }));
};
/** The project a general conversation seems to be about, from its items and the projects as given, so a component
 *  memoises it on them (not on every keystroke). */
export const aboutItems = (items: Item[] | undefined, projects: Project[]) =>
  rules.aboutProject({ messages: { about: items ?? [] } }, "about", projects);
export const lastAi = (key: string) => rules.lastAi(cs().messages[key], t);

const VIEW_ICONS: Record<string, string> = {
  [WAIT]: "sun",
  [REM]: "list",
  [PRS]: "pr",
  [MAIL]: "mail",
  [GRAPH]: "graph",
  [INBOX_VIEW]: "inbox",
  [COLLECTION_VIEW]: "rows",
  [ORCH]: "agent",
  [SERVERS]: "server",
  [AUTO]: "clock",
  [PIPES]: "workflow",
};

// the phrase after the view's name in the title bar: what needs you now
function viewSummary(key: string) {
  if (key === WAIT) {
    // "Today" alone, or with how many agents and sessions wait on you (the badge's number)
    const n = waitCount();
    return n ? t("bar.needYouN", { n }) : "";
  }
  if (key === REM) {
    const reminders = useWorkspaceStore.getState().snap.reminders;
    return t("bar.remCount", { due: reminders.filter(r => r.days <= 0).length, total: reminders.length });
  }
  if (key === PRS) {
    const n = usePullRequestsStore.getState().list?.review.length ?? 0;
    return n ? t("bar.prsReview", { n }) : t("bar.prsNone");
  }
  if (key === MAIL) {
    const list = useMailStore.getState().list;
    if (!list) return "";
    const n = list.filter(unread).length;
    return n ? t("mail.unread", { n }) : t("bar.mailRead");
  }
  if (key === GRAPH) {
    const n = useGraphStore.getState().graphs[activeFolder()]?.nodes.length;
    return n ? t("bar.graphNotes", { n: n.toLocaleString() }) : "";
  }
  if (key === INBOX_VIEW) {
    const n = useInboxStore.getState().notes[activeFolder()]?.length;
    return n ? t("inbox.toFile", { n }) : "";
  }
  if (key === COLLECTION_VIEW) {
    const { name } = useCollectionsStore.getState();
    return name ? t("coll.viewOf", { name }) : "";
  }
  if (key === SERVERS) return serversCrumb();
  if (key === AUTO) {
    const { need, on } = automationCounts(useAutomationsStore.getState().list);
    return need ? t("auto.summaryNeed", { need, on }) : t("auto.summary", { on });
  }
  if (key === PIPES) {
    const waits = pipeStates().reduce((n, state) => n + state.waits, 0);
    return waits ? tn("po.waits", waits) : "";
  }
  if (key === ORCH) {
    const counts = workerCounts();
    return counts.running + counts.need + counts.done ? t("orch.counts", counts) : t("bar.orchIdle");
  }
  return "";
}

/** The middle column's title bar for a selection: the heading (a board's or view's name, else the project's label),
 *  the project and its image, the editable title, what the terminal button may do, and the project's tools. */
export function chatBar(key: string) {
  const onView = isView(key);
  const session = !onView && isTerminal(key) ? terminalOf(key) : undefined;
  // the project of the open conversation or terminal session, null for a general one and for a view
  const projectName = session ? session.project : onView ? null : projectOf(key);
  const conversation = cs().chats[key];
  const board = boardOf(key);
  // a project's board or PRs opened from its title bar reads as that project's: its name first, the view as the subtitle
  const tool = onView ? useNavigationStore.getState().tool : null;
  const toolProject = projectName ?? tool?.project ?? null;
  const context = toolProject
    ? useWorkspaceStore.getState().snap.projects.find(p => p.name === toolProject)?.context
    : "";
  const VIEW_NAMES: Record<string, Key> = {
    [PRS]: "nav.prs",
    [USAGE]: "nav.usage",
    [MAIL]: "nav.mail",
    [GRAPH]: "nav.graph",
    [INBOX_VIEW]: "nav.inbox",
    [REM]: "nav.reminders",
    [WAIT]: "nav.today",
    [ORCH]: "nav.orch",
    [SERVERS]: "nav.servers",
    [ARCHIVE]: "nav.archive",
    [AUTO]: "nav.automations",
    [PIPES]: "nav.pipelines",
  };
  // a review of Today's work in progress: named by its PR, under its project
  const review = reviewOf(key) ? useReviewStore.getState().reviews[reviewOf(key)] : undefined;
  const pluginId = pluginIdOf(key);
  const viewName = board
    ? board.name
    : pluginId !== undefined
      ? (settings().plugins?.find(plugin => plugin.id === pluginId)?.name ?? "")
      : VIEW_NAMES[key]
        ? t(VIEW_NAMES[key])
        : key === COLLECTION_VIEW
          ? t(`coll.title.${useCollectionsStore.getState().view.collection}`)
          : review
            ? `${t("today.kind.review")} ${review.title}`
            : "";
  return {
    heading: tool ? projectLabel(tool.project) : viewName || projectLabel(projectName),
    onView,
    session: session ? { busy: session.status === "busy" } : null,
    projectName,
    img: toolProject ? (useWorkspaceStore.getState().icons[toolProject]?.img ?? "") : "",
    tint: context ? contextTint(context) : ("" as const),
    icon: tool ? "" : pluginId !== undefined ? "puzzle" : (VIEW_ICONS[key] ?? ""),
    title: session ? session.title : label(key),
    renamable: !!conversation,
    // the orchestrator's coordinator reads like a view: its name and what runs, no title, no project to move it to
    coordinator: key === ORCH,
    // a pipeline's conversation: its reset button in the bar
    pipe: pipeProject(key),
    // the terminal would resume a conversation that touched mail without the app's restrictions
    locked: !!conversation?.fromMail,
    // Remote Control is on for this conversation: the session to open on claude.ai
    remote: conversation ? (cs().remote[key] ?? null) : null,
    // shared with the phone through Relay (/share-phone): the bar's menu stops it
    phoneShared: isPhoneShared(key),
    noTerm: onView ? true : session ? session.kind !== "background" : agentOf(chatAgent(key))?.caps.terminal === false,
    // the view's second crumb: the project's view name when opened from a project, else a one-phrase summary
    sub: tool ? viewName : viewSummary(key),
    // the project's tools: its panel (drawer tabs), and the pipeline's conversation in the bar's menu
    tools: toolProject
      ? {
          project: toolProject,
          pipeline: !!settings().pipelines?.[toolProject] && !!settings().boards?.[toolProject],
          pipeOpen: key === pipeKey(toolProject),
          back: !!tool,
        }
      : null,
  };
}
/** The repo a conversation works in on a machine: its project's first repo, while it runs or is to start on a
 *  machine (`id`, named `machine`). Null on this Mac or for a project without repos. */
export function machineRepo(key: string) {
  const project = cs().chats[key]?.project;
  const slug = project ? usePullRequestsStore.getState().repos[project]?.[0] : undefined;
  if (!slug) return null;
  const where = machineChoice(key);
  const bound = cs().machines[key];
  const id = where.started ? bound?.id : where.value;
  if (!id) return null;
  const machine = (where.started ? bound?.machine : where.list.find(choice => choice.id === id)?.name) ?? id;
  return { slug, repo: slug.split("/").pop()!, id, machine, started: where.started };
}
/** The other vault a conversation runs in, its project's or the one picked for it: its name, null for the main vault.
 *  The conversation stays in it (src-tauri `fence`). */
export const sharedVault = (key: string) => otherVaultOf(cs().chats[key]);
/** The composer's vault pick for a conversation not started yet (rules.vaultPick). */
export const vaultChoice = (key: string) =>
  rules.vaultPick(cs().chats[key], settings(), useWorkspaceStore.getState().snap);
/** Where the orchestrator's new workers run, for its composer: the machines and the one picked ("" this Mac), null with
 *  no machine paired. Its own conversation stays on this Mac. */
export function workersOn() {
  const list = cs().machineList;
  const picked = settings().orch?.machine ?? "";
  return list.length ? { list, value: list.some(machine => machine.id === picked) ? picked : "" } : null;
}
/** The composer's "runs on" pick: the machines, the one picked ("" this Mac, null nothing to pick) and why only this
 *  Mac can run it (null when a machine can). Before the first message it is where the conversation will start, after
 *  it where it runs: picking another place then moves it (`moveConversation`). */
export function machineChoice(key: string) {
  const conversation = cs().chats[key];
  const list = cs().machineList;
  const started = !!cs().sidOf[key];
  // the orchestrator's conversations run on this Mac in this version: nothing to pick
  if (isOrchKey(key)) return { list, value: null, why: null, started, agent: "" };
  const agent = chatAgent(key);
  const why = rules.machineBlock(chatCaps(key), !!conversation?.fromMail, !!sharedVault(key));
  if (started) return { list, value: list.length ? (cs().machines[key]?.id ?? "") : null, why, started, agent };
  return {
    list,
    value: machinePick(list, useDraftsStore.getState().machine[key], why ? null : agent),
    why,
    started,
    agent,
  };
}
