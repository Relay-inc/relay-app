// Voice mode on the phone (beta, Settings › Labs on the phone): hands-free talk with the open conversation. Relay
// listens, sends what was said once you stop talking, waits for the turn, reads the start of the answer out loud, and
// listens again. "Hey relay, …" goes to the Desk agent instead (domain/mobile/desk.ts), which can move voice mode to
// another conversation. One loop polled every 250 ms, like the composer's mic (voice.ts), so a lost callback can't stall it.
import {
  earText,
  freshRecap,
  heardChoice,
  isStopWord,
  lastReply,
  pressAction,
  questionAloud,
  spokenDone,
  turnReply,
  turnsDone,
} from "../../domain/mobile/voice-mode";
import {
  cardWants,
  DESK_PREFIX,
  deskAddress,
  deskCommand,
  deskPrompt,
  deskReply,
  matchConversation,
  type DeskRow,
} from "../../domain/mobile/desk";
import { openConversation, titleOf, usePhoneStore } from "./phone";
import {
  phoneClose,
  phoneSend,
  speechButtons,
  speechCancel,
  speechHush,
  speechSpeak,
  speechStart,
  speechState,
} from "../../infrastructure/mobile";
import { useConversationsStore } from "../conversations/store";
import { answer, sendMsg } from "../conversations/actions";
import { isQuestion } from "../../domain/conversations/rules";
import type { Pending } from "../../domain/conversations/types";
import { useNavigationStore } from "../navigation/store";
import { makeStore } from "../make-store";
import { cancelVoice } from "./voice";
import { t, tn } from "../../shared/i18n";
import { nameOf } from "../../shared/plugins";

const BETA_KEY = "relay.phone.voiceMode";
const LAST_KEY = "relay.phone.voiceModeLast"; // the conversation voice mode last talked to, for the Quick Settings tile
const readBeta = () => {
  try {
    return localStorage.getItem(BETA_KEY) === "on";
  } catch {
    return false;
  }
};

type Phase = "off" | "listening" | "working" | "speaking";
type VoiceModeState = {
  /** the Labs switch: off hides the button and voice mode never starts */
  beta: boolean;
  phase: Phase;
  /** the conversation voice mode talks to */
  key: string;
  /** what was heard of the message being said, then the last message sent */
  heard: string;
  /** the last thing read out loud */
  said: string;
  /** why it stopped by itself: a key under phone.voice*, or a recognizer error */
  problem: "" | "permission" | "unavailable" | { error: string };
};
export const useVoiceModeStore = makeStore<VoiceModeState>(() => ({
  beta: readBeta(),
  phase: "off",
  key: "",
  heard: "",
  said: "",
  problem: "",
}));
const get = useVoiceModeStore.getState;
const set = useVoiceModeStore.setState;

/** Labs: voice mode on or off, kept on this phone. */
export function setVoiceModeBeta(on: boolean) {
  try {
    localStorage.setItem(BETA_KEY, on ? "on" : "off");
  } catch {
    /* no localStorage: on for this run only */
  }
  set({ beta: on });
  if (!on) void endVoiceMode();
}

/** The conversation voice mode last talked to on this phone, "" when none. */
export function lastVoiceConversation(): string {
  try {
    return localStorage.getItem(LAST_KEY) ?? "";
  } catch {
    return "";
  }
}

const POLL = 250;
// a message that never shows the conversation busy (refused, or a turn shorter than a poll) still ends after this
const NEVER_BUSY = 20_000;
// Claude Code's recap of the turn comes just before its end; give a late one this long before reading the answer's start
const RECAP_GRACE = 2500;
let timer: number | undefined;
let changed = 0; // when the heard text last changed
let sentAt = 0;
let sawBusy = false;
let recapBefore = ""; // the recap's detail when the message was sent: a different one belongs to this turn
let idleAt = 0; // when the turn was seen over
let announced = ""; // the card already read out, so it is said once
let thenListen = true; // after reading out: listen again, or (a card's notice) keep waiting for the turn
// a question card being answered by voice: the card, the question being asked, and what was answered so far
let quiz: { card: Pending; at: number; picked: string[][]; other: string[] } | null = null;
// the Desk agent: its conversation on the server for this voice session ("" before the first "hey relay"), and while it
// answers, the conversations its numbers mean
let desk = "";
let asked: string[] | null = null;
let deskTurns = 0; // its turns ended when asked: the answer is the turn after them
// a fast model: the Desk answers while you wait with nothing but the road in front of you
const DESK_MODEL = "haiku";
// a Desk that has not answered by then (no machine, a card it should not have asked) is given up on
const DESK_LIMIT = 30_000;

/** Start voice mode in the open conversation. */
export async function startVoiceMode() {
  const key = useNavigationStore.getState().selected;
  if (!key || !get().beta || get().phase !== "off") return;
  await cancelVoice(); // the composer's mic shares the recognizer
  try {
    localStorage.setItem(LAST_KEY, key);
  } catch {
    /* no localStorage: the tile opens the first conversation of the list */
  }
  set({ key, heard: "", said: "", problem: "" });
  announced = "";
  quiz = null;
  if (!(await listen())) return;
  timer = window.setInterval(tick, POLL);
  // earbud and remote buttons (Android); a phone without them just has the screen's buttons
  await speechButtons(true).catch(() => {});
}

/** End voice mode: nothing more is heard or said; what was sent stays sent. */
export async function endVoiceMode() {
  clearInterval(timer);
  timer = undefined;
  asked = null;
  quiz = null;
  // the Desk's conversation goes with the voice session: forgotten on the server, its transcript stays
  if (desk) void phoneClose(desk).catch(() => {});
  desk = "";
  if (get().phase === "off") return;
  set({ phase: "off" });
  await Promise.all([
    speechCancel().catch(() => {}),
    speechHush().catch(() => {}),
    speechButtons(false).catch(() => {}),
  ]);
}

/** Talk now: stop reading out loud, or skip waiting for the answer, and listen. */
export async function talkNow() {
  if (get().phase === "off" || get().phase === "listening") return;
  await speechHush().catch(() => {});
  await listen();
}

async function listen(): Promise<boolean> {
  set({ phase: "listening", heard: "" });
  changed = Date.now();
  try {
    await speechStart();
    return true;
  } catch (e) {
    const why = String(e);
    set({
      problem: why.includes("permission") ? "permission" : why.includes("unavailable") ? "unavailable" : { error: why },
    });
    await endVoiceMode();
    return false;
  }
}

async function say(text: string, listenAfter = true) {
  thenListen = listenAfter;
  set({ phase: "speaking", said: text });
  // no voice on this phone: the words still show, and it goes on as if they were said
  try {
    await speechSpeak(text);
  } catch {
    if (listenAfter) await listen();
    else set({ phase: "working" });
  }
}

let busyTick = false;
function tick() {
  // one poll at a time: a slow plugin call must not overlap the next
  if (busyTick) return;
  busyTick = true;
  void step()
    .catch(() => {})
    .finally(() => (busyTick = false));
}

type Heard = Awaited<ReturnType<typeof speechState>>;

async function step() {
  const { phase, key } = get();
  // the conversation went (back to the list, another one): voice mode goes with it
  if (useNavigationStore.getState().selected !== key) return endVoiceMode();
  if (phase === "off") return;
  const state = await speechState();
  for (const press of state.presses ?? []) {
    const action = pressAction(press, phase);
    // a tap with words heard sends them now; with nothing heard yet it does nothing
    if (action === "send" && state.text.trim()) changed = 0;
    if (action === "talk") return talkNow();
    if (action === "repeat" && get().said) {
      // the recognizer would hear the answer: it stops, and listens again after
      if (phase === "listening") await speechCancel().catch(() => {});
      return say(get().said, phase !== "working");
    }
  }
  if (phase === "listening") return stepListening(state);
  if (phase === "working") return stepWorking(key);
  if (state.speaking || get().phase !== "speaking") return;
  if (thenListen) await listen();
  else set({ phase: "working" });
}

async function stepListening(state: Heard) {
  if (get().phase !== "listening") return;
  // a question answered on the screen (or gone) while it was being asked: what is said next is a message again
  if (quiz && !useConversationsStore.getState().pendingList.some(p => p.id === quiz!.card.id)) quiz = null;
  if (state.text !== get().heard) {
    set({ heard: state.text });
    if (changed) changed = Date.now();
  }
  if (!state.listening && state.error) {
    set({ problem: { error: state.error } });
    return endVoiceMode();
  }
  if (!spokenDone(state.text, Date.now() - changed)) return;
  const text = state.text.trim();
  await speechCancel().catch(() => {});
  if (isStopWord(text)) return endVoiceMode();
  const command = deskCommand(text);
  if (command?.kind === "waiting") return say(waitingText());
  if (command?.kind === "switch") return switchTo(command.name);
  const question = deskAddress(text);
  if (question) return askDesk(question);
  if (quiz) return answerAloud(quiz, text);
  waitForTurn();
  await sendMsg(text);
}

// what was sent (a message, a question's answer) starts the wait for the turn's end
function waitForTurn() {
  set({ phase: "working" });
  sentAt = Date.now();
  sawBusy = false;
  idleAt = 0;
  recapBefore = useConversationsStore.getState().recap[get().key]?.detail.trim() ?? "";
}

const askAloud = (card: Pending, at: number) =>
  say(
    questionAloud(card.input.questions![at], {
      option: (n, label) => t("phone.voiceMode.option", { n, label }),
      other: t("phone.voiceMode.ownWords"),
    }),
  );

// one question of the card answered: the next is asked, or after the last the card is answered as the screen would
async function answerAloud(open: NonNullable<typeof quiz>, said: string) {
  const { card, at } = open;
  const choice = heardChoice(said, card.input.questions![at]);
  if (!choice) return askAloud(card, at);
  open.picked[at] = choice.picked;
  open.other[at] = choice.other;
  if (at + 1 < card.input.questions!.length) {
    open.at = at + 1;
    return askAloud(card, open.at);
  }
  quiz = null;
  waitForTurn();
  // refused, or nothing in it to send: the card stays on the screen, answerable there
  const sent = await answer(card, { picked: open.picked, other: open.other }).catch(() => false);
  if (!sent) return say(t("phone.voiceMode.answerFailed"), false);
  const answers = open.picked.map((labels, i) => labels.join(", ") || open.other[i]);
  await say(t("phone.voiceMode.answered", { answer: answers.join("; ") }), false);
}

async function stepWorking(key: string) {
  if (asked) return stepDesk(asked);
  const conversations = useConversationsStore.getState();
  const card = conversations.pendingList.find(p => p.project === key);
  // a question is asked out loud and answered by voice (answerAloud); a permission or a plan waits on the screen: said
  // once, then voice mode waits for it to be answered there
  if (card && isQuestion(card) && card.input.questions?.length) {
    if (announced === card.id) return; // being asked, or its answer is on its way
    announced = card.id;
    quiz = { card, at: 0, picked: [], other: [] };
    return askAloud(card, 0);
  }
  if (card) {
    if (announced !== card.id) {
      announced = card.id;
      await say(t("phone.voiceMode.card", { agent: nameOf(card.provider) }), false);
    }
    return;
  }
  const busy = conversations.status[key] === "busy";
  if (busy) sawBusy = true;
  if (busy || (!sawBusy && Date.now() - sentAt < NEVER_BUSY)) return;
  idleAt ||= Date.now();
  const recap = freshRecap(conversations.recap[key], recapBefore);
  if (!recap && Date.now() - idleAt < RECAP_GRACE) return;
  const reply = recap || earText(lastReply(conversations.messages[key] ?? []));
  await say(reply || t("phone.voiceMode.noReply"));
}

// the Desk: what waits on you across every conversation, said in a few sentences (the first three cards by name)
const WANTS = {
  asks: "phone.desk.asks",
  plan: "phone.desk.plan",
  runs: "phone.desk.runs",
  uses: "phone.desk.uses",
} as const;
function waitingText(): string {
  const { list, closed } = usePhoneStore.getState();
  const cards = useConversationsStore.getState().pendingList.filter(card => !closed.includes(card.project));
  const working = list.filter(c => c.busy).length;
  if (!cards.length && !working) return t("phone.desk.nothing");
  const parts = cards.length ? [tn("phone.desk.need", cards.length)] : [];
  for (const card of cards.slice(0, 3)) {
    const wants = cardWants(card);
    parts.push(t(WANTS[wants.kind], { title: titleOf(card.project), what: wants.what }));
  }
  if (cards.length > 3) parts.push(tn("phone.desk.more", cards.length - 3));
  if (working) parts.push(tn("phone.desk.working", working));
  return parts.join(" ");
}

// the Desk: voice mode moves to the conversation named, and goes on there
async function switchTo(name: string) {
  const rows = usePhoneStore.getState().list.map(c => ({ key: c.key, title: titleOf(c.key) }));
  const target = matchConversation(name, rows);
  if (!target) return say(t("phone.desk.notFound", { name }));
  await moveTo(target);
  return say(t("phone.desk.switched", { title: titleOf(target) }));
}

async function moveTo(target: string) {
  if (target === get().key) return;
  quiz = null;
  // the key first: the old conversation's screen ends voice mode only while it is still its key
  set({ key: target });
  await openConversation(target, true);
}

// what a waiting card wants, in words for the Desk agent
const WAITS = {
  asks: "asks: ",
  plan: "a plan to approve",
  runs: "permission to run a command",
  uses: "permission to use ",
};

// "hey relay, …": the question goes to the Desk agent with the state of every conversation
async function askDesk(question: string) {
  const { list, closed } = usePhoneStore.getState();
  const { pendingList, recap } = useConversationsStore.getState();
  const rows = list.filter(c => !closed.includes(c.key));
  const described: DeskRow[] = rows.map(c => {
    const card = pendingList.find(p => p.project === c.key);
    const wants = card && cardWants(card);
    return {
      title: titleOf(c.key),
      busy: !!c.busy,
      current: c.key === get().key,
      waits: wants ? WAITS[wants.kind] + wants.what : "",
      recap: recap[c.key]?.detail.trim().slice(0, 200) ?? "",
    };
  });
  desk ||= `${DESK_PREFIX}${Date.now().toString(36)}`;
  deskTurns = turnsDone(useConversationsStore.getState().messages[desk] ?? []);
  asked = rows.map(c => c.key);
  set({ phase: "working" });
  sentAt = Date.now();
  try {
    await phoneSend(desk, deskPrompt(question, described), DESK_MODEL);
  } catch {
    asked = null;
    await say(t("phone.desk.noAnswer"));
  }
}

async function stepDesk(keys: string[]) {
  const items = useConversationsStore.getState().messages[desk] ?? [];
  if (Date.now() - sentAt > DESK_LIMIT) {
    asked = null;
    return say(t("phone.desk.noAnswer"));
  }
  if (turnsDone(items) <= deskTurns) return;
  const reply = turnReply(items, deskTurns);
  asked = null;
  const answer = deskReply(reply, keys.length);
  if (answer.to !== null) await moveTo(keys[answer.to]);
  const words = earText(answer.say, 400);
  await say(
    words ||
      (answer.to !== null ? t("phone.desk.switched", { title: titleOf(keys[answer.to]) }) : t("phone.desk.noAnswer")),
  );
}
