import { t } from "../../shared/i18n";
import type { AgentEvent } from "../../domain/agents/types";
import { storage } from "../../infrastructure/storage";
import { applyAgentEvent, learnWindow, type Effect } from "../../domain/conversations/events";
import { WAIT } from "../../domain/navigation/views";
import { isRelayTurn, pipeProject } from "../../domain/orchestrator/rules";
import * as backend from "../../infrastructure/backend";
import { isActive, isFocused } from "../../infrastructure/window";
import { useNavigationStore } from "../navigation/store";
import { loadSnapshot } from "../workspace/vault";
import { useConversationsStore } from "./store";
import { label } from "./selectors";
import { saveChats } from "./chats";
import { imageUrl } from "./images";
import { captureWhenIdle } from "../today/capture";
import { rereadHistory } from "./history";
// actions import this file back: fine, each only calls the other from a function
import { isStopping, sendQueued } from "./actions";
import { finishPrep } from "../calendar/prep";
import { showArtifact } from "../artifacts/artifacts";

// The agent processes' events, through the pure reducer (domain/conversations/events.ts). Stream deltas are the hot
// path: the text deltas of one animation frame go into the store as one update, so a delta redraws the streaming
// message once per frame. Any other event first applies what is buffered, then itself, at once: a turn end in a
// window in the background (no frames there) still gives its banner.

/** A banner while the window is in the background, a click opens that conversation (src-tauri/src/notify.rs). With
 *  more than one Relay window, the active one sends it. */
export async function notify(key: string, body: string) {
  if (!isActive() || (await isFocused())) return;
  backend.notify(
    key,
    key === WAIT ? t("nav.today") : label(key),
    body
      .replace(/[#*`>_]+/g, "")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 160),
  );
}

// a pipeline's conversation answering Relay's digest: the digest gave its own banner when a ticket waits on the user
const digestReply = (key: string) =>
  !!pipeProject(key) &&
  isRelayTurn(
    [...(useConversationsStore.getState().messages[key] ?? [])].reverse().find(i => i.kind === "me")?.text ?? "",
  );

function run(effects: Effect[]) {
  const once = new Set<string>();
  for (const effect of effects) {
    if (effect.kind === "notify") {
      if (!digestReply(effect.key)) notify(effect.key, effect.body);
    } else if (effect.kind === "artifact") showArtifact(effect.key, effect.url);
    else if (effect.kind === "send-held") sendQueued(effect.key);
    else if (!once.has(effect.kind)) {
      once.add(effect.kind);
      if (effect.kind === "save-chats") saveChats();
      else if (effect.kind === "snapshot") loadSnapshot();
    }
  }
}

// a conversation key, its event and the provider whose process sent it
type Received = [string, AgentEvent, string];
const apply = (events: Received[]) => run(reduce(events));
function reduce(events: Received[]): Effect[] {
  if (!events.length) return [];
  const effects: Effect[] = [];
  const env = { t, selected: useNavigationStore.getState().selected, now: Date.now(), imageUrl };
  useConversationsStore.setState(draft => {
    for (const [key, event, provider] of events) effects.push(...applyAgentEvent(draft, key, event, env, provider));
  });
  return effects;
}

let buffered: Received[] = [];
let frame = 0;
/** Apply the text deltas still waiting for a frame: a use case that writes a conversation first calls this, so the
 *  answer so far lands before what it writes. */
export function flush() {
  cancelAnimationFrame(frame);
  frame = 0;
  const events = buffered;
  buffered = [];
  apply(events);
}
// the model each conversation's process runs on, and the window each model last reported (stored as `windows`)
const models = new Map<string, string>();
let windows = storage.get<Record<string, number>>("windows", {});
/** A `resolved` event: the model a conversation runs on. Its meter takes the window that model reported before,
 *  which this turn only names when it ends. */
export function sawModel(key: string, model: string, provider: string) {
  models.set(key, model);
  if (windows[model]) onAgentEvent(key, { type: "context", window: windows[model] }, provider);
}
/** The backend's `agent` event for one conversation. */
export function onAgentEvent(key: string, event: AgentEvent, provider = "claude") {
  const learned = learnWindow(windows, models.get(key), event);
  if (learned !== windows) storage.set("windows", (windows = learned));
  if (event.type === "resync") {
    flush();
    const effects = reduce([[key, event, provider]]);
    // the read first: a held message this sends then counts as new to it, and stays
    rereadHistory(key);
    run(effects);
    return;
  }
  if ((event.type === "text" || event.type === "thinking") && event.delta) {
    buffered.push([key, event, provider]);
    frame ||= requestAnimationFrame(flush);
    return;
  }
  flush();
  // what still streamed in after the user's stop marked the turn as running again: it is over, not interrupted
  if ((event.type === "turn_end" || event.type === "exit") && isStopping(key))
    useConversationsStore.setState(draft => {
      draft.status[key] = "idle";
    });
  apply([[key, event, provider]]);
  // a conversation left alone after a turn is read for the vault (application/today/capture)
  captureWhenIdle(key, event.type === "turn_end");
  // a meeting's prep has written its briefing: what was the user's in the old one goes back into it
  if (event.type === "turn_end") void finishPrep(key);
}
