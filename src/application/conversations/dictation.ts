import { dictationCancel, dictationDownload, dictationStart, dictationStop } from "../../infrastructure/backend";
import { makeStore } from "../make-store";
import { select } from "../navigation/navigation";
import { useNavigationStore } from "../navigation/store";
import { newChatHere } from "./chats";
import { sendMsg } from "./actions";

/** The composer's dictation (src-tauri/src/dictation.rs): `offer` asks to download the speech model first. */
export type DictationPhase = "idle" | "offer" | "downloading" | "recording" | "transcribing";
type DictationState = {
  phase: DictationPhase;
  level: number;
  progress: number;
  error: string;
  key: string; // the conversation it started in: the text goes there, and the sidebar's recording row links to it
  startedAt: number;
  live: string; // the words so far while it records (live text, the composer's only); "" without it
};

export const useDictationStore = makeStore<DictationState>(() => ({
  phase: "idle",
  level: 0,
  progress: 0,
  error: "",
  key: "",
  startedAt: 0,
  live: "",
}));
const set = (patch: Partial<DictationState>) => useDictationStore.setState(patch);
const phase = () => useDictationStore.getState().phase;

/** `live`: the words so far go to the store's `live` while it records (the composer asks; Settings › Voice and the
 *  model decide whether any come). */
export async function startDictation(live = false) {
  if (phase() !== "idle") return;
  set({
    phase: "recording",
    level: 0,
    error: "",
    key: useNavigationStore.getState().selected,
    startedAt: Date.now(),
    live: "",
  });
  try {
    await dictationStart(
      level => set({ level }),
      live ? text => phase() === "recording" && set({ live: text }) : undefined,
    );
  } catch (e) {
    set(e === "model" ? { phase: "offer" } : { phase: "idle", error: String(e) });
  }
}

/** Stops recording and resolves with what was said ("" for nothing). */
export async function stopDictation() {
  if (phase() !== "recording") return "";
  set({ phase: "transcribing", level: 0 });
  try {
    return await dictationStop();
  } catch (e) {
    set({ error: String(e) });
    return "";
  } finally {
    set({ phase: "idle", live: "" });
  }
}

export function cancelDictation() {
  if (phase() === "recording") dictationCancel();
  if (phase() === "recording" || phase() === "offer") set({ phase: "idle", level: 0, live: "" });
}

export async function downloadModel() {
  set({ phase: "downloading", progress: 0, error: "" });
  try {
    await dictationDownload(null, progress => set({ progress }));
    set({ phase: "idle" });
  } catch (e) {
    set({ phase: "offer", error: String(e) });
  }
}

export const dismissDictationError = () => set({ error: "" });

/** What was said with the new-conversation shortcut from any app: a new conversation in General, sent at once. */
export async function chatFromDictation(text: string) {
  await select(newChatHere(null));
  await sendMsg(text);
}
