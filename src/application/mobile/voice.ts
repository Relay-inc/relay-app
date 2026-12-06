// Voice in the phone's composer: Android's SpeechRecognizer (mobile/src-tauri/src/speech.rs) listens, and what it
// heard so far goes into the open conversation's field after what was typed before the mic, as it is said.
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

// shortcut: polled every 250 ms instead of events from the plugin (which need the plugin's own ACL); fine for a field
const POLL = 250;
let timer: number | undefined;
let base = "";
let key = "";

function poll() {
  void speechState()
    .then(heard => {
      // the conversation changed under it: stop writing into another one's field
      if (useNavigationStore.getState().selected !== key) {
        void cancelVoice();
        return;
      }
      setTyped(withHeard(base, heard.text));
      if (heard.listening) return;
      clearInterval(timer);
      set({ state: "off", problem: heard.error ? { error: heard.error } : "" });
    })
    .catch(() => {});
}

/** Start dictating into the open conversation's field, after what it holds now. */
export async function startVoice() {
  if (useVoiceStore.getState().state !== "off") return;
  key = useNavigationStore.getState().selected;
  base = useDraftsStore.getState().typed[key] ?? "";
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
