import { lastVoiceConversation, startVoiceMode, useVoiceModeStore } from "./voice-mode";
import type { CardChoice, Pending } from "../../domain/conversations/types";
import { bootLock, mayApprove, useLockStore, whenOpen } from "./lock";
import type { PhoneConversation, PhoneMachine, PhonePush, PhoneServer } from "../../domain/mobile/types";
import { isLang, setLanguage } from "../../shared/i18n";
import { urlOk } from "../../shared/markdown";
import * as backend from "../../infrastructure/backend";
import {
  cancelScan,
  onLinks,
  phoneClose,
  phoneConversations,
  phoneInfo,
  phoneMachine,
  phoneServerUpdate,
  phoneServerVersion,
  phoneSetHosts,
  shareTargets,
  phoneOpen,
  phonePair,
  phonePushEndpoint,
  phonePushRegister,
  phonePushSend,
  scanCode,
  takeBack,
  widgetMeetingSet,
  widgetSet,
} from "../../infrastructure/mobile";
import { answer, sendFromSheet, sendMsg, typeInto } from "../conversations/actions";
import { buzz, slide } from "../motion";
import { onAgentEvent } from "../conversations/events";
import { ensureHistory } from "../conversations/history";
import { imageUrl } from "../conversations/images";
import { useDraftsStore } from "../conversations/drafts";
import { heldAgain, heldToKeep } from "../../domain/conversations/queue";
import { pollPending } from "../conversations/polls";
import { show, showAgent, zoom } from "../navigation/navigation";
import { useNavigationStore } from "../navigation/store";
import { makeStore } from "../make-store";
import { ageNow, closeWrap, meetingOf, refreshToday, useTodayStore } from "./today";
import { useConversationsStore } from "../conversations/store";
import { useAgentsStore } from "../agents/store";
import { startable } from "../../domain/agents/rules";
import { storage } from "../../infrastructure/storage";
import { nameOf } from "../../shared/plugins";
import { singleFlight } from "../../shared/single-flight";
import { closeReview, refreshWork, useWorkStore } from "./work";
import { withAddress, withoutAddress } from "../../domain/settings/machines";
import {
  keepRecent,
  macDoesNotAnswer,
  notPaired,
  openProblem,
  recentKeys,
  titleFor,
  type Left,
  type Row,
} from "../../domain/mobile/rules";
import { linkOf, widgetCounts, widgetMeeting } from "../../domain/mobile/widget";
import { DESK_PREFIX } from "../../domain/mobile/desk";
import { anyRunning } from "../../domain/conversations/tasks";
import { openCapture } from "./capture";
import { t } from "../../shared/i18n";
import { bootRecording, startRecording } from "./record";

// an error as text: what invoke and the plugins reject with is a string, an Error or a plain object
const text = (error: unknown) =>
  error instanceof Error ? error.message : typeof error === "string" ? error : JSON.stringify(error);

// The phone (mobile.html): pairing, the laptop's conversations on the machine, opening one. A conversation itself
// runs on the desktop's stores and use cases (application/conversations), against the phone's backend.
// named: the first message of a conversation started here, its title until the machine names it.
// unreachable: why the last refresh failed ("" when it worked), the list then is what the phone saw last.
// failure: why the conversation just opened could not be followed; `mac` when it is the laptop's Mac that is not there;
// `running` how it was opened, for Try again (absent when it is not an open that failed: a task that did not stop);
// `unread` when it is followed and only what was said before did not come
// opening: the conversation being opened and the step it is at, shown in its header (reading what was said, then
// reaching its agent, which may start it on the server)
// mac: what the last conversation shared from the Mac showed (null before one was opened); seen: when (seconds) the list last came
// closed: the conversations closed from the list, kept out of it until the machine stops listing them (or undo)
// tab: the screen on the bottom bar (Now: what needs you and what runs; Chats: the list; Today: the Mac's day; Work: the Mac's pipelines)
// left: per conversation where the user left it, for the catch-up card when it is opened again (the newest 50, kept
// in the webview's localStorage: the phone has no ui-state file, and a killed app still shows the card)
// undo: the one just closed, while its undo bar shows; it closes for real when the bar goes
// answers: per question card (its id) what is picked and typed so far, until it is answered or the app closes
type PhoneState = {
  paired: boolean | null;
  server: PhoneServer | null;
  machine: PhoneMachine | null;
  push: PhonePush | null;
  list: PhoneConversation[];
  named: Record<string, string>;
  error: string;
  unreachable: string;
  failure: { key: string; mac: boolean; text: string; running?: boolean; unread?: boolean } | null;
  opening: { key: string; step: "history" | "agent" } | null;
  mac: "online" | "offline" | null;
  seen: number;
  closed: string[];
  tab: "now" | "chats" | "today" | "work";
  left: Record<string, Left>;
  undo: { key: string; title: string } | null;
  answers: Record<string, CardDraft>;
  busy: boolean;
};
/** A question card half answered: the question it is at, and per question the options picked and the text of Other. */
export type CardDraft = { at: number; picked: Record<number, string[]>; other: Record<number, string> };
const LEFT_KEY = "phone-left";
function savedLeft(): Record<string, Left> {
  try {
    return keepRecent(JSON.parse(localStorage.getItem(LEFT_KEY) ?? "{}"));
  } catch {
    return {};
  }
}
// what the machine last answered, kept like `left`: the app opens on it at once and the first refresh replaces it.
// Only the list: whether the machine is there and its vault open is not known before it answers
const LIST_KEY = "phone-list";
type Kept = Pick<PhoneState, "list" | "seen">;
function savedList(): (Kept & { paired: true }) | null {
  try {
    const kept = JSON.parse(localStorage.getItem(LIST_KEY) ?? "null") as Kept | null;
    // which ones worked then says nothing about now
    return kept?.list.length
      ? { paired: true, seen: kept.seen, list: kept.list.map(c => ({ ...c, busy: false })) }
      : null;
  } catch {
    return null;
  }
}
function keepList(kept: Kept | null) {
  try {
    if (kept) localStorage.setItem(LIST_KEY, JSON.stringify(kept));
    else localStorage.removeItem(LIST_KEY);
  } catch {
    /* no localStorage: the next start waits for the machine */
  }
}
export const usePhoneStore = makeStore<PhoneState>(() => ({
  paired: null,
  server: null,
  machine: null,
  push: null,
  list: [],
  named: {},
  error: "",
  unreachable: "",
  failure: null,
  opening: null,
  mac: null,
  seen: 0,
  closed: [],
  tab: "now",
  left: savedLeft(),
  undo: null,
  answers: {},
  busy: false,
  ...savedList(),
}));
const set = usePhoneStore.setState;

/** Keep a question card's answer so far; null once it is answered. */
export const keepAnswer = (id: string, answer: CardDraft | null) =>
  set(draft => {
    if (answer) draft.answers[id] = answer;
    else delete draft.answers[id];
  });

/** A card's answer, felt when it went through. Allowing something may ask for the user first (the lock); cancelled, the
 *  card stays. */
export async function answerCard(card: Pending, choice: CardChoice) {
  if ((choice === "allow" || choice === "always") && !(await mayApprove())) return false;
  const answered = await answer(card, choice);
  if (answered) buzz();
  return answered;
}

// what lies over the screen now (a sheet, a menu), the last opened last: back closes that one first
const layers: (() => void)[] = [];
/** Back closes this layer while it is open. Returns what takes it off again. */
export function backCloses(close: () => void) {
  layers.push(close);
  backFollows();
  return () => {
    layers.splice(layers.indexOf(close), 1);
    backFollows();
  };
}

// Android's back button: it cancels a scan, closes a large picture, a sheet or a menu, and leaves a PR review, a subagent's page or a conversation; on the list it is the system's (closes the app)
let scanning = false;
let giveBack: Promise<() => Promise<void>> | null = null;
function back() {
  if (scanning) cancelScan().catch(() => {});
  else if (useNavigationStore.getState().zoom) zoom("");
  else if (layers.length) layers[layers.length - 1]();
  else if (useWorkStore.getState().review) slide("back", closeReview);
  else if (useTodayStore.getState().wrap) slide("back", closeWrap);
  else if (useNavigationStore.getState().agentPage) slide("back", () => showAgent(""));
  else if (useNavigationStore.getState().selected) slide("back", closeConversation);
}
function backIsOurs(ours: boolean) {
  if (ours && !giveBack) giveBack = takeBack(back).catch(() => async () => {});
  else if (!ours && giveBack) {
    giveBack.then(release => release()).catch(() => {});
    giveBack = null;
  }
}
const backFollows = () =>
  backIsOurs(
    !useLockStore.getState().locked &&
      (scanning ||
        !!layers.length ||
        !!useNavigationStore.getState().zoom ||
        !!useNavigationStore.getState().selected ||
        !!useWorkStore.getState().review ||
        !!useTodayStore.getState().wrap),
  );

// the messages held while a turn runs, kept like `left`: the phone may stop the app before that turn ends
const HELD_KEY = "phone-held";
function keepHeld() {
  try {
    const held = heldAgain(JSON.parse(localStorage.getItem(HELD_KEY) ?? "{}"), imageUrl);
    useConversationsStore.setState(draft => {
      draft.held = held;
    });
  } catch {
    /* nothing kept that can be read */
  }
  useConversationsStore.subscribe((now, before) => {
    if (now.held === before.held) return;
    try {
      localStorage.setItem(HELD_KEY, JSON.stringify(heldToKeep(now.held)));
    } catch {
      /* no localStorage: they are there for this run only */
    }
  });
}

/** Start: the language of the phone, the conversations' events, the cards, and what the machine has. */
export async function bootPhone() {
  const [lang] = navigator.language.split("-");
  setLanguage(isLang(lang) ? lang : "en", navigator.language);
  bootLock();
  keepHeld();
  // the list first: the selection the desktop keeps (its start view) means nothing here
  show("");
  backend.onAgent((key, event, provider) => {
    // on a resync the event itself reads the transcript again, when there is one
    const reads = event.type === "resync" && !!useConversationsStore.getState().messages[key];
    onAgentEvent(key, event, provider);
    if (event.type !== "exit") connected(key, !reads);
  });
  // the earlier messages came after all: a later read of the transcript got through
  useConversationsStore.subscribe((now, before) => {
    const { failure } = usePhoneStore.getState();
    if (!failure?.unread || !before.loading.has(failure.key) || now.loading.has(failure.key)) return;
    if (now.messages[failure.key] !== before.messages[failure.key])
      set(draft => {
        draft.failure = null;
      });
  });
  useNavigationStore.subscribe(backFollows);
  // back on the phone: the open conversation may have gone on on the Mac. One followed through its host is read again
  // once its connection brought what it missed (a resync): before that it would show those twice
  document.addEventListener("visibilitychange", async () => {
    const key = useNavigationStore.getState().selected;
    if (document.visibilityState !== "visible" || !key) return;
    const followed = await backend.conversationAnswers(key).then(
      a => a.live,
      () => false,
    );
    if (!followed) ensureHistory(key, true).catch(() => {});
  });
  useWorkStore.subscribe(backFollows);
  useLockStore.subscribe(backFollows);
  useTodayStore.subscribe(backFollows);
  // the machine first: a link that arrives with the start (a widget, a notification) needs to know whether it is paired
  const booted = refresh();
  // a relay:// link: a notification or the widget's count (a conversation), the widgets' Now and Capture
  onLinks(async url => {
    const link = linkOf(url);
    await whenOpen();
    if (link?.to === "conversation") openConversation(link.key, true);
    else if (link)
      void booted.then(async () => {
        if (!usePhoneStore.getState().paired) return;
        if (useNavigationStore.getState().selected) closeConversation();
        setTab("now");
        if (link.to === "capture") openCapture();
        // the Quick Settings tile: voice mode where it was last used, else in the first conversation of the list
        if (link.to === "voice" && useVoiceModeStore.getState().beta) {
          const list = usePhoneStore.getState().list;
          const last = lastVoiceConversation();
          const key = list.some(c => c.key === last) ? last : list[0]?.key;
          if (!key) return;
          await openConversation(key, true);
          await startVoiceMode();
        }
        if (link.to === "record") {
          // the meeting from the snapshot (the widget only knows its id); gone from it, the Mac makes the meeting
          if (!meetingOf(useTodayStore.getState().data, link.meeting)) await refreshToday();
          const m = meetingOf(useTodayStore.getState().data, link.meeting);
          void startRecording(m ? { id: m.id, title: m.title, start: m.start, end: m.end } : null);
        }
      });
  }).catch(() => {});
  // what the home-screen widgets show follows the list and the cards
  usePhoneStore.subscribe(syncWidgets);
  useConversationsStore.subscribe(syncWidgets);
  useTodayStore.subscribe(syncMeetingWidget);
  setInterval(() => pollPending().catch(() => {}), 1000);
  void bootRecording();
  // the list keeps itself current while it shows
  setInterval(() => void poll(), 5000);
  document.addEventListener("visibilitychange", () => void poll());
  await booted;
  void refreshWork();
  void refreshToday();
}

// the numbers last handed to the widgets: they are told when they change, not on every store update
let widgetShown = "";
function syncWidgets() {
  const { paired, list, closed } = usePhoneStore.getState();
  if (!paired) return;
  const { pendingList, status, tasks } = useConversationsStore.getState();
  const rows: Row[] = list.map(c => ({
    key: c.key,
    title: c.key,
    waits: pendingList.some(p => p.project === c.key),
    busy: status[c.key] === "busy" || c.busy || anyRunning(tasks[c.key]),
  }));
  const { needs, working, key } = widgetCounts(rows, pendingList, closed);
  const shown = `${needs}/${working}/${key}`;
  if (shown === widgetShown) return;
  widgetShown = shown;
  widgetSet(needs, working, key).catch(() => {});
}

// the "Next meeting" widget: told when the meeting changes, and every 5 minutes with when the Mac last published
let meetingShown = "";
function syncMeetingWidget() {
  const { data } = useTodayStore.getState();
  const age = ageNow(data);
  if (!data?.snapshot || age === null) return; // nothing known yet: the widget keeps what it has
  const meeting = widgetMeeting(data.snapshot, Date.now());
  const updated = Date.now() - age * 1000;
  const shown = `${JSON.stringify(meeting)}/${Math.floor(updated / 300_000)}`;
  if (shown === meetingShown) return;
  meetingShown = shown;
  widgetMeetingSet(meeting, updated).catch(() => {});
}

// one at a time: with a machine that does not answer a round takes longer than the pause between them
const poll = singleFlight(async () => {
  const { paired, failure } = usePhoneStore.getState();
  const { selected } = useNavigationStore.getState();
  if (paired === false) return;
  // nobody looks: only an open conversation whose agent works still needs its connection back when it drops
  const works = useConversationsStore.getState().status[selected] === "busy" || !!failure?.running;
  if (document.visibilityState === "hidden" && !works) return;
  if (!selected) await Promise.allSettled([refresh(), refreshWork(), refreshToday()]);
  else if (paired && (await refreshList())) void reconnect();
});

/** Whether it is paired, the machine, and the conversations there. A machine that does not answer is not "not paired":
 *  the phone says so (`unreachable`) and keeps what it has, and the next refresh tries again. */
export async function refresh() {
  set(draft => {
    draft.busy = true;
  });
  try {
    const [server, machine] = await Promise.all([phoneInfo(), phoneMachine()]);
    // the machine answered: paired, and the header (vault locked) shows even when its conversations do not come
    set(draft => {
      Object.assign(draft, { paired: true, server, machine });
    });
    // voice mode's Desk is a conversation of its own on the machine, never one to open
    const list = (await phoneConversations()).filter(c => !c.key.startsWith(DESK_PREFIX));
    set(draft => {
      Object.assign(draft, { list, error: "", unreachable: "", seen: Math.floor(Date.now() / 1000) });
      // a closed one the machine no longer lists is done; the Mac stops offering one a moment after it closed it
      draft.closed = draft.closed.filter(key => key === draft.undo?.key || list.some(c => c.key === key));
    });
    syncAgents(list, server);
    keepList({ list, seen: usePhoneStore.getState().seen });
    syncPush().catch(() => {});
    syncTargets();
  } catch (error) {
    const why = text(error);
    if (notPaired(why)) keepList(null);
    set(draft => {
      if (notPaired(why)) Object.assign(draft, { paired: false, error: "", unreachable: "" });
      else draft.unreachable = why;
    });
  } finally {
    set(draft => {
      draft.busy = false;
    });
  }
}

// what the phone knows of the agents, for the picks and the names: which one each conversation runs on, the ones besides
// Claude Code that start there with their models, and the one a new conversation starts on (the last picked)
const NEW_AGENT = "phone.agent";
function syncAgents(list: PhoneConversation[], server: PhoneServer | null) {
  const providers = startable(server?.agents, nameOf);
  const picked = storage.get(NEW_AGENT, "claude");
  useAgentsStore.setState(draft => {
    for (const c of list) draft.of[c.key] = c.provider;
    draft.status = { default: providers.some(p => p.id === picked) ? picked : "claude", providers };
  });
}
/** The agent new conversations start on. */
export function setNewAgent(id: string) {
  storage.set(NEW_AGENT, id);
  useAgentsStore.setState(draft => {
    draft.status.default = id;
  });
}

/** Only the conversations, again: a conversation moved to another login at its limit shows that while it is open. Whether
 *  the machine answered. */
export async function refreshList() {
  try {
    const list = (await phoneConversations()).filter(c => !c.key.startsWith(DESK_PREFIX));
    set(draft => {
      draft.list = list;
    });
    syncAgents(list, usePhoneStore.getState().server);
    return true;
  } catch {
    return false; // the next one tries again
  }
}

/** The machine's addresses replaced; the problem as text, "" when it worked. */
async function saveHosts(hosts: string[]) {
  const problem = await phoneSetHosts(hosts).then(() => "", text);
  if (!problem)
    set(draft => {
      if (draft.machine) draft.machine.hosts = hosts;
    });
  refresh();
  return problem;
}
/** Add an address typed by the user to the machine's. */
export function addAddress(input: string) {
  const hosts = usePhoneStore.getState().machine?.hosts ?? [];
  const next = withAddress(hosts, input);
  if ("error" in next)
    return Promise.resolve(t(next.error === "invalid" ? "mc.addrErrInvalid" : "mc.addrErrDuplicate"));
  return saveHosts(next.hosts);
}
export const removeAddress = (host: string) =>
  saveHosts(withoutAddress(usePhoneStore.getState().machine?.hosts ?? [], host));

/** The ntfy app on this phone's topic (`topic` is its https URL; ntfy:// is the app's own link). Rejects when the app
 *  is not there. */
export const openNotifications = (topic: string) => backend.openUrl(topic.replace(/^https:/, "ntfy:"));
/** A link tapped in the app (a conversation's markdown): the webview never navigates, a web or mail link opens in the
 *  phone's browser or mail app, any other href does nothing. */
export function onPhoneLink(e: MouseEvent) {
  const anchor = e.target instanceof Element ? e.target.closest("a") : null;
  if (!anchor?.href) return;
  e.preventDefault();
  if (urlOk(anchor.href)) void backend.openUrl(anchor.href).catch(() => {});
}

// the endpoint the machine was last told: it can change at any time (also while the app was closed), so each refresh
// compares it with what the distributor has and tells the machine when it differs (at start: always, when there is one)
let told: string | null = null;
async function syncPush() {
  const endpoint = await phonePushEndpoint();
  const url = endpoint ?? "";
  if (url !== (told ?? "")) {
    await phonePushSend(url);
    told = url;
  }
  set(draft => {
    if (draft.push) draft.push.endpoint = endpoint;
    else if (endpoint) draft.push = { distributor: true, endpoint };
  });
  return endpoint;
}

/** Turn on notifications through UnifiedPush: register with the distributor (ntfy) and wait a few seconds for the
 *  endpoint it gives, which goes to the machine. Without a distributor `push.distributor` is false. */
export async function enableNotifications() {
  const push = await phonePushRegister();
  set(draft => {
    draft.push = push;
  });
  for (let n = 0; push.distributor && n < 10; n++) {
    if (await syncPush()) return;
    await new Promise(resolve => setTimeout(resolve, 500));
  }
}

/** Pair with the line from the laptop. True when it worked. */
export async function pair(line: string) {
  set(draft => {
    Object.assign(draft, { busy: true, error: "" });
  });
  try {
    await phonePair(line.trim(), "phone");
    // a new server knows no endpoint of this phone yet
    told = null;
    await refresh();
    return true;
  } catch (error) {
    set(draft => {
      draft.error = text(error);
    });
    return false;
  } finally {
    set(draft => {
      draft.busy = false;
    });
  }
}

/** Pair with the code the laptop shows, read with the camera. True when it worked; cancelling the camera is no error. */
export async function scanToPair() {
  scanning = true;
  backFollows();
  const line = await scanCode().catch((error: unknown) => {
    const why = text(error);
    if (!/cancel/i.test(why))
      set(draft => {
        draft.error = why === "camera" ? t("phone.cameraRefused") : why;
      });
    return null;
  });
  scanning = false;
  backFollows();
  return line === null ? false : pair(line);
}

/** Open a conversation: what it said so far, and live. One without an agent yet starts with the first message. */
export async function openConversation(key: string, running: boolean) {
  set(draft => {
    draft.failure = null;
    draft.opening = { key, step: "history" };
  });
  show(key);
  const step = (next: "agent") =>
    set(draft => {
      if (draft.opening?.key === key) draft.opening.step = next;
    });
  // side by side: a long transcript takes a while on a slow line, and the agent is there meanwhile. The transcript is
  // always read again: turns taken on the Mac since the phone last had it are only in it
  const [unread, lost] = await Promise.all([
    ensureHistory(key, true).then(() => (step("agent"), ""), text),
    running ? phoneOpen(key).then(() => "", text) : "",
  ]);
  const why = lost || unread;
  const mac = macDoesNotAnswer(why);
  set(draft => {
    if (draft.opening?.key !== key) return; // left, or another one opened
    draft.opening = null;
    if (why) draft.failure = { key, mac, text: why, running, unread: running && !lost };
    // a conversation shared from the Mac that opened: the Mac is there
    if (mac) draft.mac = "offline";
    else if (!why && draft.list.find(c => c.key === key)?.shared) draft.mac = "online";
  });
}

/** Something came from a conversation that did not open: it is followed after all (the backend goes on trying, and a
 *  message or an answer follows it first). `read`: what was said before is still to come. */
function connected(key: string, read: boolean) {
  const { failure, opening } = usePhoneStore.getState();
  if (failure?.key !== key || failure.running === undefined || failure.unread || opening) return;
  set(draft => {
    if (failure.mac) draft.mac = "online";
    draft.failure = null;
  });
  if (!read) return;
  ensureHistory(key, true).catch((error: unknown) =>
    set(draft => {
      if (useNavigationStore.getState().selected === key)
        draft.failure = { key, mac: false, text: text(error), running: true, unread: true };
    }),
  );
}

let reconnecting = false;
/** The machine answers again: the open conversation it could not reach is followed, without a tap on Try again. */
async function reconnect() {
  const { failure, opening } = usePhoneStore.getState();
  if (!failure?.running || failure.unread || opening || reconnecting || openProblem(failure.text) !== "offline") return;
  reconnecting = true;
  await phoneOpen(failure.key).then(
    () => connected(failure.key, true),
    () => {},
  );
  reconnecting = false;
}

/** Try again to open the conversation that failed to, the way it was opened. */
export function retryOpen() {
  const failure = usePhoneStore.getState().failure;
  if (failure?.running !== undefined) void openConversation(failure.key, failure.running);
}

/** Stop one of the open conversation's background tasks; why it could not shows under the conversation and its agent's
 *  page, as a failure to follow it does. */
export function stopPhoneTask(id: string) {
  const key = useNavigationStore.getState().selected;
  backend.taskStop(key, id).catch((error: unknown) => {
    const why = text(error);
    set(draft => {
      draft.failure = { key, mac: macDoesNotAnswer(why), text: why };
    });
  });
}

// a new conversation, keyed the way the desktop keys one (c:<time>). `title` is what it is called until the machine names it
function newConversation(title: string) {
  const key = `c:${Date.now().toString(36)}`;
  set(draft => {
    draft.named[key] = title.split(/\s+/).join(" ").slice(0, 80);
  });
  useAgentsStore.setState(draft => {
    draft.of[key] = draft.status.default;
  });
  return key;
}
/** Start a conversation with its first message, which is its title until the machine names it. */
export async function startConversation(text: string) {
  const key = newConversation(text);
  await openConversation(key, false);
  await sendMsg(text, key);
}

/** What the New sheet begins with: the first message of a conversation that could not start, which no list has. */
export function unstarted() {
  const { list } = usePhoneStore.getState();
  const typed = Object.entries(useDraftsStore.getState().typed);
  return typed.find(([key, text]) => text.trim() && key.startsWith("c:") && !list.some(c => c.key === key));
}

/** A sheet's message into a new conversation (`where` null, `title` what it is called until the machine names it) or
 *  into one of the list, which opens once it went; what is typed or attached there stays. Rejects with why it did not go. */
export async function deliver(message: string, title: string, where: string | null) {
  const key = where ?? newConversation(title);
  await sendFromSheet(key, message);
  void openConversation(key, true);
}

/** A conversation's title on the phone: the machine's, the one started here, the first thing said in it, else
 *  "Conversation". Never its key: a card can name a conversation the list does not have. */
export const titleOf = (key: string) => {
  const { list, named } = usePhoneStore.getState();
  const first = useConversationsStore.getState().messages[key]?.find(item => item.kind === "me")?.text;
  return titleFor(
    [list.find(c => c.key === key)?.title, named[key], first?.split(/\s+/).join(" ").slice(0, 80)],
    t("phone.untitled"),
  );
};

/** The screen on the bottom bar. */
export const setTab = (tab: PhoneState["tab"]) =>
  set(draft => {
    draft.tab = tab;
  });

/** Back to the list. */
export function closeConversation() {
  const key = useNavigationStore.getState().selected;
  const seen = useConversationsStore.getState().messages[key]?.length ?? 0;
  set(draft => {
    draft.failure = null;
    draft.opening = null;
    if (key) draft.left = keepRecent({ ...draft.left, [key]: { at: Date.now(), seen } });
  });
  try {
    localStorage.setItem(LEFT_KEY, JSON.stringify(usePhoneStore.getState().left));
  } catch {
    /* no localStorage: the card then shows for this run only */
  }
  show("");
  refresh();
}

let undoTimer = 0;
/** Close a conversation from the list, as the laptop's close: it leaves the list at once, with an undo bar; when the
 *  bar goes (a few seconds, or another one closed) it stops and its session stays, and one shared from the Mac closes
 *  on the Mac too. */
export function closeFromList(key: string) {
  finishClose();
  set(draft => {
    draft.closed.push(key);
    draft.undo = { key, title: titleOf(key) };
  });
  undoTimer = window.setTimeout(finishClose, 5000);
}
/** The undo bar's button: the conversation is back in the list, nothing was stopped. */
export function undoClose() {
  clearTimeout(undoTimer);
  set(draft => {
    draft.closed = draft.closed.filter(key => key !== draft.undo?.key);
    draft.undo = null;
  });
}
async function finishClose() {
  clearTimeout(undoTimer);
  const key = usePhoneStore.getState().undo?.key;
  if (!key) return;
  set(draft => {
    draft.undo = null;
  });
  const failed = await phoneClose(key).then(() => "", text);
  // what was typed in it goes with it
  if (!failed && useDraftsStore.getState().typed[key]) typeInto(key, "");
  await refresh();
  // not closed (the Mac does not answer, say): back in the list, with why
  if (failed)
    set(draft => {
      draft.closed = draft.closed.filter(k => k !== key);
      draft.error = failed;
    });
}

// Android's share sheet offers "New conversation" and the 3 conversations left most recently as direct targets (the
// id is what comes back as the share's `where`); told again only when they change
let targets = "";
function syncTargets() {
  const { list, left } = usePhoneStore.getState();
  const keys = recentKeys(list, left);
  const next = [["new", t("phone.share.newConversation")], ...keys.map(key => [key, titleOf(key)])];
  const sig = JSON.stringify(next);
  if (sig === targets) return;
  targets = sig;
  shareTargets(
    next.map(([id]) => id),
    next.map(([, label]) => label),
  ).catch(() => {
    targets = "";
  });
}

/** The machine's relay-server version against the phone's: `update` when it takes the phone's version from here. */
export const serverVersion = () => phoneServerVersion();
/** The machine updated to the phone's version (it fetches the official release itself), then everything asked again;
 *  or `busy`, the conversations it would stop there without `force`. */
export async function updateServer(force = false) {
  const done = await phoneServerUpdate(force);
  if ("version" in done) void refresh();
  return done;
}
