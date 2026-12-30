import { closeFocusedTerminal } from "./terminals/terminals";
import { reloadChanges } from "./navigation/changes";
import { inboxChanged } from "./inbox/inbox";
import { opened, chatTime, isLegacyGeneral, LEGACY_BOARD, isTerminal, boardKey } from "../domain/navigation/keys";
import { finishPendingPreps } from "./calendar/prep";
import { WAIT, PRS, MAIL, AUTO, PIPES, SERVERS, isView, pluginIdOf } from "../domain/navigation/views";
import { pipelineProjects } from "../domain/pipeline/rules";
import { shownPlugins } from "../domain/plugins/rules";
import type { Settings } from "../domain/settings/types";
import * as backend from "../infrastructure/backend";
import { adoptedProject } from "../domain/conversations/adopt";
import { storage } from "../infrastructure/storage";
import { t } from "../shared/i18n";
import { applyTheme } from "../infrastructure/window";
import { automationsOn, ghOn, initLanguage, isKey, mailOn, setSettingsState, settings } from "./settings/settings";
import { openInvite } from "./settings/servers";
import { MENU_COMMANDS, type CommandId } from "../domain/settings/shortcuts";
import { noteChanged } from "./navigation/pages";
import { loadSnapshot, pollSnapshot, project, refreshIcons, reloadIcons, checkFavicons } from "./workspace/vault";
import { followPhone, followTray, recordNow } from "./calendar/recording";
import { onboard, runSetup, takeSetup } from "./workspace/vault-setup";
import { useConversationsStore } from "./conversations/store";
import { useWorkspaceStore } from "./workspace/store";
import { saveChats, newChatHere } from "./conversations/chats";
import { chatFromDictation } from "./conversations/dictation";
import { listenToPill } from "./conversations/pill";
import { terminalOf } from "./conversations/selectors";
import { onAgentEvent, sawModel } from "./conversations/events";
import { ensureHistory, tailTerm, tailOutside } from "./conversations/history";
import {
  pollPending,
  pollAgents,
  pollSubs,
  agentsDue,
  agentsStale,
  fetchAgents,
  setSessions,
} from "./conversations/polls";
import { archiveChat, closedFromPhone, reopenLast, DELETED } from "./conversations/actions";
import { loadAgents, sawDefaults } from "./agents/agents";
import { useNavigationStore } from "./navigation/store";
import { select, newHere, watchUpdate } from "./navigation/navigation";
import { useBoardStore } from "./board/store";
import { checkBoards, resetBoard } from "./board/board";
import { loadPrs, resetPrs, loadProjectRepos, askRepo } from "./pull-requests/prs";
import { loadMails, resetMail, mailLinkClicked } from "./mail/mail";
import { startUsage, reloadUsage } from "./usage/usage";
import { loadMeetings, tick } from "./calendar/calendar";
import { syncPhoneToday } from "./today/phone";
import { listenToNudge, nudgeTick } from "./calendar/nudge";
import { loadTodayCards } from "./today/today";
import { loadTodayTime } from "./time/time";
import { listenToLinks } from "./deep-links";
import { listenToFileDrops } from "./conversations/attachments";
import { keepWorkspacesApart, watchLive } from "./navigation/workspaces";
import { loadPhoneShared } from "./conversations/phoneShare";
import { loadWorkers, onOrchEvent } from "./orchestrator/orchestrator";
import { loadAutomations, watchAutomations } from "./automations/automations";
import { onPipelineWorker, runPipelines } from "./pipeline/runner";
import { onPipeTool } from "./pipeline/tools";
import { onRelayCommand } from "./relay-commands";
import { startPhoneWork } from "./pipeline/phone-work";
import { loadRetries, onRetryEvent } from "./conversations/retry";
import { loadRecent, sidebarTab } from "./navigation/pages";

// The main window's start: listeners first, then settings, language and vault, then the conversations from earlier
// versions, then the polls. Every poll of the app starts here, once.
const selected = () => useNavigationStore.getState().selected;
const cs = () => useConversationsStore.getState();

// a plugin view the sidebar no longer shows: the plugin was switched off, removed, or has no view
const pluginDown = (key: string) => {
  const id = pluginIdOf(key);
  return id !== undefined && !shownPlugins(settings().plugins).some(plugin => plugin.id === id);
};
// a board the sidebar no longer shows: its integration was switched off or lost its token
const boardDown = (key: string) => {
  const view = opened(key);
  return view.kind === "board" && !useBoardStore.getState().ready.includes(view.provider);
};
const sameJson = (first: unknown, second: unknown) => JSON.stringify(first) === JSON.stringify(second);

// the settings window saved: follow it here
async function settingsChanged(next: Settings) {
  const was = settings();
  const languageChanged = next.language !== was.language;
  const integrationsChanged = !sameJson(next.integrations, was.integrations);
  const githubChanged = !sameJson(next.github, was.github);
  const mailChanged = !sameJson(next.mail, was.mail);
  const calendarChanged = !sameJson(next.calendar, was.calendar);
  setSettingsState(next);
  applyTheme(next.theme, next.accent, next.motion !== false);
  // a new language applies without a restart. The board drops its cache: task labels are built in the language
  if (integrationsChanged || languageChanged) resetBoard();
  if (languageChanged) await initLanguage();
  if (githubChanged) {
    resetPrs();
    if (!ghOn() && selected() === PRS) select(WAIT);
    loadPrs();
    loadProjectRepos();
  }
  if (mailChanged) {
    resetMail();
    if (!mailOn() && selected() === MAIL) select(WAIT);
    loadMails();
  }
  if (calendarChanged) loadMeetings();
  // every pipeline going on again from Settings › Projects: a pass now, not in five minutes
  if (was.pipelinesPaused && !next.pipelinesPaused) runPipelines();
  if (pluginDown(selected())) select(WAIT);
  if (!automationsOn() && selected() === AUTO) select(WAIT); // Automations switched off in Labs
  if (selected() === PIPES && !pipelineProjects(next.pipelines).length) select(WAIT); // the last pipeline switched off
  checkBoards().then(() => {
    if (boardDown(selected())) select(WAIT);
    loadSnapshot();
    loadTodayCards(); // a board linked or unlinked, a tracker switched on or off
  });
  // the agents bring the commands and skills of the vault with them
  loadAgents().then(reloadUsage);
}

export async function boot() {
  listenToBackend();
  await loadSettingsAndVault();
  await adoptEarlierConversations();
  finishPendingPreps(); // a prep the app was closed on: its snapshot goes back into the briefing
  await loadWorkers();
  watchAutomations(); // the Automations view and its sidebar badge
  await loadRetries();
  loadPhoneShared();
  await pickStartView();
  listenToLinks();
  // an invite link that launched Relay: Add a server › Join with it
  void openInvite();
  startPolls();
  if (takeSetup()) void runSetup();
}

function listenToBackend() {
  backend.onAgent((key, event, provider) => {
    if (event.type !== "resolved") return onAgentEvent(key, event, provider);
    sawDefaults(provider, event);
    sawModel(key, event.model, provider);
  });
  backend.onOpenChat(select);
  backend.onMailLink(mailLinkClicked);
  backend.onSettingsChanged(settingsChanged);
  // an invite link that opened Relay while it runs: Organisations and servers › Join, in the settings window
  backend.onVaultInvite(() => void openInvite());
  backend.onMenu(onMenu);
  watchUpdate();
  startPhoneWork(); // the pipelines for the phone's Work tab
  void backend.onPipeTool(onPipeTool); // a pipeline conversation's tools, done by the runner like the panel's buttons
  void backend.onRelayCommand(onRelayCommand); // what an agent asks of the app with `relay`
  backend.onOrch(event => {
    onOrchEvent(event);
    if (event.type === "worker") onPipelineWorker(event.worker);
    if (event.type === "worker" && event.worker.origin?.kind === "schedule") void loadAutomations(); // a run's result
  });
  backend.onRetry(onRetryEvent);
  backend.onVaultPulled(loadSnapshot); // the team's changes came into a shared vault
  watchLive(); // a shared vault's live channel, for the workspace menu
  keepWorkspacesApart();
  backend.onDictatedChat(chatFromDictation);
  listenToPill(); // the sidebar shows dictation from any app too
  listenToFileDrops();
}

// the Gesprek menu: Cmd-T in the current project, Cmd-Option-T general, Cmd-Shift-T the one closed last, Cmd-W closes
// the open conversation, Set Up Vault runs the setup interview, Record a Meeting Now starts one. Cmd-N (a new window) stays in the backend
function onMenu(item: string) {
  if (item === "new-general") select(newChatHere(null));
  else if (item === "new-project") newHere();
  else if (item === "reopen-chat") void reopenLast();
  else if (item === "close-chat") {
    // as in a terminal app: the key closes the terminal it is pressed in
    if (closeFocusedTerminal()) return;
    if (!isView(selected()) && !cs().chats[selected()]?.draft) archiveChat(selected());
  } else if (item === "run-setup") void runSetup();
  else if (item === "record-now") void recordNow();
}

// the menu bar's items with a key (src-tauri/src/lib.rs build_menu), by their command in Settings › Shortcuts
const MENU_ITEMS: Partial<Record<CommandId, string>> = {
  "app.newProject": "new-project",
  "app.newGeneral": "new-general",
  "app.reopenChat": "reopen-chat",
  "app.closeChat": "close-chat",
};
/** A Windows window has no menu bar: the main window hands its keys here and they do what the menu item does on
 *  macOS. Whether the key was one of them. */
export function menuKey(e: KeyboardEvent) {
  const id = MENU_COMMANDS.find(command => isKey(e, command));
  if (!id) return false;
  if (id === "app.newWindow") void backend.newWindow();
  else if (id === "app.settings") void backend.openSettingsWindow();
  else onMenu(MENU_ITEMS[id] ?? "");
  return true;
}

async function loadSettingsAndVault() {
  try {
    setSettingsState(await backend.getSettings());
  } catch {
    /* older backend */
  }
  await initLanguage();
  applyTheme(settings().theme, settings().accent, settings().motion !== false);
  // no vault yet, or the configured one is gone: choose one before anything reads it
  const vaultStatus = await backend.vaultStatus();
  if (!vaultStatus.ok) {
    await onboard(vaultStatus);
    setSettingsState(await backend.getSettings());
  }
  await loadSnapshot();
  await refreshIcons();
  backend.onIconsChanged(reloadIcons);
  backend.onReposChanged(loadProjectRepos);
  backend.onChangesChanged(reloadChanges);
  backend.onInboxChanged(inboxChanged);
  backend.onRepoUnlinked(askRepo);
}

// conversations from earlier versions: general:<id>, plain project names
async function adoptLegacyKeys() {
  const oldGenerals = storage.get<Record<string, { title: string; at: number }>>("gens", {});
  // a conversation deleted from the archive keeps its session on disk: it is not one that lost its record
  const deleted = new Set(storage.get<string[]>(DELETED, []));
  const keys = (await backend.chats()).filter(key => !deleted.has(key));
  const rebuilt = keys.filter(key => !cs().chats[key] && !isLegacyGeneral(key));
  // a conversation without a record is a sign the saved list was lost: log it (ui-state.log), and put those that name
  // their project in their first message back under it, archived
  const named = rebuilt.length ? await backend.chatProjects(rebuilt).catch(() => ({}) as Record<string, string>) : {};
  if (rebuilt.length)
    storage.log(`boot: ${rebuilt.length} conversations without a saved record, rebuilt: ${rebuilt.join(", ")}`);
  useConversationsStore.setState(draft => {
    for (const key of keys) {
      if (draft.chats[key]) continue;
      if (isLegacyGeneral(key)) {
        draft.chats[key] = {
          key,
          project: null,
          title: oldGenerals[key]?.title || "Algemeen gesprek",
          at: oldGenerals[key]?.at || chatTime(key),
        };
      } else if (project(key)) draft.chats[key] = { key, project: key, title: "Gesprek", at: 0 };
      else
        draft.chats[key] = {
          key,
          project: adoptedProject(named[key], useWorkspaceStore.getState().snap.projects),
          title: "Gesprek",
          at: chatTime(key),
          // into the Archive, not the sidebar: whether it was archived went with the record, and most are
          closed: chatTime(key) || Date.now(),
        };
    }
  });
}

// the agent of each conversation with a session, from sessions.json (entries from before the providers are Claude's)
async function adoptProviders() {
  const providers = await backend.chatProviders().catch(() => ({}) as Record<string, string>);
  useConversationsStore.setState(draft => {
    for (const [key, provider] of Object.entries(providers)) {
      if (draft.chats[key]) draft.chats[key].provider = provider;
    }
  });
}

async function adoptEarlierConversations() {
  await adoptLegacyKeys();
  await adoptProviders();
  saveChats();
  // the cards that wait and the conversation left open come first: the sessions below take a Claude process
  pollPending();
  setInterval(pollPending, 700);
  if (cs().chats[selected()]) void ensureHistory(selected()).catch(() => {});
  loadAgents();
  const untitled = Object.values(cs().chats).filter(conversation =>
    ["Gesprek", "Algemeen gesprek"].includes(conversation.title),
  );
  // for their titles. No transcript that cannot be read (its work machine is away) stops the start, here or below
  for (const conversation of untitled) void ensureHistory(conversation.key).catch(() => {});
  await pollAgents().catch(() => {});
  await checkBoards();
  loadTodayCards();
  loadTodayTime(); // after the sessions are known
}

// the open view is gone (conversation removed, board or integration switched off): start on the waiting view
const selectedIsGone = () => {
  const key = selected();
  return (
    (!isView(key) && !cs().chats[key] && !terminalOf(key)) ||
    boardDown(key) ||
    pluginDown(key) ||
    (key === PRS && !ghOn()) ||
    (key === MAIL && !mailOn()) ||
    (key === AUTO && !automationsOn()) ||
    (key === PIPES && !pipelineProjects(settings().pipelines).length)
  );
};

async function pickStartView() {
  // the one board before the providers
  if (selected() === LEGACY_BOARD)
    useNavigationStore.setState(draft => {
      draft.selected = boardKey("productive");
    });
  // Organisations and servers moved to the settings window: a main window left on it starts on Today
  if (selectedIsGone() || selected() === SERVERS)
    useNavigationStore.setState(draft => {
      draft.selected = WAIT;
    });
  void select(selected()).catch(() => {});
}

// a terminal conversation that is open in the app: new transcript lines and its busy state every 2 s
async function followOpenTerminal() {
  if (document.hidden || !isTerminal(selected())) return;
  const [, agentsList] = await Promise.all([tailTerm(selected()), fetchAgents()]);
  setSessions({ agentsList });
}

// while one runs outside: its transcript every 2 s, and the providers' sessions every 4 s to see the turn end
async function followOutsideTurns() {
  const keys = Object.keys(cs().outside);
  if (!keys.length) return;
  for (const key of keys) await tailOutside(key).catch(() => {});
  if (agentsStale()) pollAgents();
}

function startPolls() {
  // each time takes a Claude process: once a minute while nobody can see the window
  setInterval(() => agentsDue(document.hidden) && pollAgents(), 10000);
  document.addEventListener("visibilitychange", () => void (document.hidden || pollAgents()));
  pollSubs();
  setInterval(pollSubs, 2000);
  setInterval(followOpenTerminal, 2000);
  setInterval(followOutsideTurns, 2000);
  setInterval(pollSnapshot, 30000);
  backend.onNoteChanged(noteChanged); // which notes exist, and an open page merges a change made outside
  backend.onRemindersChanged(loadSnapshot);
  followTray();
  followPhone();
  backend.onRemoteChat(({ key, title, provider }) => {
    useConversationsStore.setState(draft => {
      draft.chats[key] ??= { key, project: null, title: title || t("chat.untitled"), at: chatTime(key), provider };
    });
    saveChats();
  });
  backend.onPhoneClose(closedFromPhone);
  setInterval(checkFavicons, 60 * 60000); // a project new in work-state gets its icon within the hour
  if (selected() !== PRS) loadPrs(); // select() already loads it when the view is open
  setInterval(loadPrs, 5 * 60000);
  startUsage(); // plan limits for the sidebar, tokens while the view is open
  if (selected() !== MAIL) loadMails();
  setInterval(loadMails, 5 * 60000);
  // the Pages tab's Recent: the notes conversations touched this week, read while that tab shows
  if (sidebarTab() === "pages") loadRecent();
  setInterval(() => sidebarTab() === "pages" && loadRecent(), 5 * 60000);
  loadMeetings(); // the meetings about to start, under Waiting, with a banner 5 minutes before
  setInterval(loadMeetings, 5 * 60000);
  setInterval(loadTodayCards, 5 * 60000); // the user's cards under Today
  setInterval(loadTodayTime, 5 * 60000); // the day's time to book
  setInterval(tick, 30000);
  setInterval(syncPhoneToday, 5000); // Today for the phone: the snapshot out, the phone's commands in
  void listenToNudge(); // a meeting that started without a recording: a window that asks to record it
  setInterval(nudgeTick, 30000);
  runPipelines(); // the board pipelines: ended runs on the board, PRs in review, new tickets
  setInterval(runPipelines, 5 * 60000);
}
