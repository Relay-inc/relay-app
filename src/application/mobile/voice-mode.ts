// Voice mode on the phone (beta, Settings › Labs on the phone): hands-free talk with the open conversation. Relay
// listens, sends what was said once you stop talking, waits for the turn, reads the start of the answer out loud, and
// listens again. One loop polled every 250 ms, like the composer's mic (voice.ts), so a lost callback can't stall it.
import { earText, freshRecap, isStopWord, lastReply, spokenDone } from "../../domain/mobile/voice-mode";
import { speechCancel, speechHush, speechSpeak, speechStart, speechState } from "../../infrastructure/mobile";
import { useConversationsStore } from "../conversations/store";
import { sendMsg } from "../conversations/actions";
import { useNavigationStore } from "../navigation/store";
import { makeStore } from "../make-store";
import { cancelVoice } from "./voice";
import { t } from "../../shared/i18n";

const BETA_KEY = "relay.phone.voiceMode";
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

/** Start voice mode in the open conversation. */
export async function startVoiceMode() {
  const key = useNavigationStore.getState().selected;
  if (!key || !get().beta || get().phase !== "off") return;
  await cancelVoice(); // the composer's mic shares the recognizer
  set({ key, heard: "", said: "", problem: "" });
  announced = "";
  if (await listen()) timer = window.setInterval(tick, POLL);
}

/** End voice mode: nothing more is heard or said; what was sent stays sent. */
export async function endVoiceMode() {
  clearInterval(timer);
  timer = undefined;
  if (get().phase === "off") return;
  set({ phase: "off" });
  await Promise.all([speechCancel().catch(() => {}), speechHush().catch(() => {})]);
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

async function step() {
  const { phase, key } = get();
  // the conversation went (back to the list, another one): voice mode goes with it
  if (useNavigationStore.getState().selected !== key) return endVoiceMode();
  if (phase === "listening") return stepListening();
  if (phase === "working") return stepWorking(key);
  if (phase === "speaking") {
    const state = await speechState();
    if (state.speaking || get().phase !== "speaking") return;
    if (thenListen) await listen();
    else set({ phase: "working" });
  }
}

async function stepListening() {
  const state = await speechState();
  if (get().phase !== "listening") return;
  if (state.text !== get().heard) {
    set({ heard: state.text });
    changed = Date.now();
  }
  if (!state.listening && state.error) {
    set({ problem: { error: state.error } });
    return endVoiceMode();
  }
  if (!spokenDone(state.text, Date.now() - changed)) return;
  const text = state.text.trim();
  await speechCancel().catch(() => {});
  if (isStopWord(text)) return endVoiceMode();
  set({ phase: "working" });
  sentAt = Date.now();
  sawBusy = false;
  idleAt = 0;
  recapBefore = useConversationsStore.getState().recap[get().key]?.detail.trim() ?? "";
  await sendMsg(text);
}

async function stepWorking(key: string) {
  const conversations = useConversationsStore.getState();
  const card = conversations.pendingList.find(p => p.project === key);
  // a question or a permission waits on the screen: said once, then voice mode waits for it to be answered there
  if (card) {
    if (announced !== card.id) {
      announced = card.id;
      await say(t("phone.voiceMode.card"), false);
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
