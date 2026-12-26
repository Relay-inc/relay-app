// Voice in the phone's text fields: the phone's own recognizer (Android and iOS, mobile/src-tauri/src/speech.rs)
// listens, and what it heard so far goes into the field after what was typed before the mic, as it is said. The open
// conversation's composer by default, or any field given as a `Sink` (the Capture sheet's).
import { withHeard } from "../../domain/mobile/rules";
import { speechCancel, speechStart, speechState, speechStop } from "../../infrastructure/mobile";
import { useDraftsStore } from "../conversations/drafts";
import { setTyped } from "../conversations/actions";
import { useNavigationStore } from "../navigation/store";
import { makeStore } from "../make-store";

type VoiceState = {
  /** "listening" from the tap until stop, "finishing" while the last words come in. */
  state: "off" | "listening" | "finishing";
  /** Why it could not start or stopped by itself: a key under phone.voice*, or a recognizer error. */
  problem: "" | "permission" | "unavailable" | { error: string };
};
export const useVoiceStore = makeStore<VoiceState>(() => ({ state: "off", problem: "" }));
const set = useVoiceStore.setState;

/** A field the words go into: its text, a way to write it, and whether it still shows (else the mic stops). */
export type Sink = { read: () => string; write: (text: string) => void; alive: () => boolean };
const composer = (): Sink => {
  const key = useNavigationStore.getState().selected;
  return {
    read: () => useDraftsStore.getState().typed[key] ?? "",
    write: setTyped,
    alive: () => useNavigationStore.getState().selected === key,
  };
};

// shortcut: polled every 250 ms instead of events from the plugin (which need the plugin's own ACL); fine for a field
const POLL = 250;
let timer: number | undefined;
let base = "";
let sink: Sink;

function poll() {
  void speechState()
    .then(heard => {
      // the field went (another conversation, a closed sheet): stop writing into the wrong one
      if (!sink.alive()) {
        void cancelVoice();
        return;
      }
      if (useVoiceStore.getState().state === "off") return; // cancelled while this was asked
      sink.write(withHeard(base, heard.text));
      if (heard.listening) return;
      clearInterval(timer);
      set({ state: "off", problem: heard.error ? { error: heard.error } : "" });
    })
    .catch(() => {});
}

/** Start dictating into a field (the open conversation's by default), after what it holds now. */
export async function startVoice(into: Sink = composer()) {
  if (useVoiceStore.getState().state !== "off") return;
  sink = into;
  base = sink.read();
  set({ problem: "" });
  try {
    await speechStart();
  } catch (e) {
    const why = String(e);
    set({
      problem: why.includes("permission") ? "permission" : why.includes("unavailable") ? "unavailable" : { error: why },
    });
    return;
  }
  set({ state: "listening" });
  timer = window.setInterval(poll, POLL);
}

/** Stop and keep what was heard: the last words still come in (finishing) before it turns off. */
export async function stopVoice() {
  if (useVoiceStore.getState().state !== "listening") return;
  set({ state: "finishing" });
  await speechStop().catch(() => {});
}

/** Stop and drop the words still coming; the field keeps what it shows (leaving the conversation, sending). */
export async function cancelVoice() {
  if (useVoiceStore.getState().state === "off") return;
  clearInterval(timer);
  set({ state: "off" });
  await speechCancel().catch(() => {});
}
