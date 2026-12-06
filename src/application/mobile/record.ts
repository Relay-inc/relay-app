import { clean, MAX_LABEL, MAX_NOTE, type MeetingRef, type RecordingMeta } from "../../domain/mobile/record";
import {
  recordMeta,
  recordStart,
  recordState,
  recordStop,
  recordSync,
  type RecorderState,
} from "../../infrastructure/mobile";
import { makeStore } from "../make-store";
import { t } from "../../shared/i18n";

// Recording a meeting on the phone (mobile/src-tauri/src/record.rs): the audio is recorded and sent in chunks by the
// plugin and Rust; this keeps what the screen shows and what the user adds while it runs (marks, typed lines), saved
// beside the audio at once so a crash loses none of it. The Mac transcribes (src/application/calendar/recording.ts).
type RecordState = {
  phase: "idle" | "recording" | "stopping";
  id: string;
  now: number; // epoch ms of the last tick: the timer is now - meta.started
  level: number; // 0 to 1
  meta: RecordingMeta;
  pending: number; // recordings that ended and are still on the phone
  waiting: string; // why the last send failed: the machine's vault is locked, no network
  error: string;
};
const blank = (): RecordingMeta => ({ started: 0, meeting: null, marks: [], notes: [] });
export const useRecordStore = makeStore<RecordState>(() => ({
  phase: "idle",
  id: "",
  now: 0,
  level: 0,
  meta: blank(),
  pending: 0,
  waiting: "",
  error: "",
}));
const set = useRecordStore.setState;
const get = useRecordStore.getState;

const TICK = 500;
const SYNC = 20_000;

/** The recorder as it is: a recording that goes on without the webview (it came back) is taken up again. */
function take(s: RecorderState) {
  set(draft => {
    draft.pending = s.pending;
    draft.now = Date.now();
    draft.level = s.level;
    if (!s.recording) {
      // the service ended without Stop (killed): what was recorded is sent like any other recording
      if (draft.phase === "recording") draft.phase = "idle";
      return;
    }
    if (draft.phase === "idle") {
      draft.id = s.id;
      draft.phase = "recording";
      draft.meta = { ...blank(), ...(s.meta as Partial<RecordingMeta> | null), started: s.started };
    }
  });
}

/** What is going on at start, and every `SYNC` ms after: the recorder, and what it has to send. */
export async function bootRecording() {
  await tick();
  void sync();
  setInterval(() => void sync(), SYNC);
  setInterval(() => void tick(), TICK);
}
const tick = () =>
  recordState()
    .then(take)
    .catch(() => {});

/** Send what is closed, then see what is left. A failure is not an error of the recording: it waits, and goes with the
 *  next round. */
export async function sync() {
  try {
    await recordSync();
    set(draft => void (draft.waiting = ""));
  } catch (e) {
    set(draft => void (draft.waiting = String(e)));
  }
  await tick();
}

const save = () => recordMeta(get().id, get().meta).catch(() => {});

/** Start recording; `meeting`: the calendar meeting it is of, when the phone knows it (else the Mac makes one). */
export async function startRecording(meeting: MeetingRef | null = null) {
  if (get().phase !== "idle") return;
  set(draft => void (draft.error = ""));
  try {
    const { id, started } = await recordStart();
    set(draft => {
      Object.assign(draft, {
        phase: "recording",
        id,
        now: Date.now(),
        level: 0,
        meta: { ...blank(), started, meeting },
      });
    });
    await save();
  } catch (e) {
    set(
      draft =>
        void (draft.error =
          String(e) === "permission" ? t("phone.record.permission") : t("phone.record.failed", { why: String(e) })),
    );
  }
}

/** Mark this moment, with a short label if given. */
export function mark(label = "") {
  if (get().phase !== "recording") return;
  set(draft => void draft.meta.marks.push({ at: Date.now(), label: clean(label, MAX_LABEL) }));
  void save();
}

/** A line typed during the meeting. */
export function note(text: string) {
  const line = clean(text, MAX_NOTE);
  if (get().phase !== "recording" || !line) return;
  set(draft => void draft.meta.notes.push({ at: Date.now(), text: line }));
  void save();
}

/** Stop: the open chunk is closed, then everything is sent. */
export async function stopRecording() {
  if (get().phase !== "recording") return;
  set(draft => void (draft.phase = "stopping"));
  try {
    await save();
    await recordStop();
  } finally {
    set(draft => {
      draft.phase = "idle";
      draft.level = 0;
    });
  }
  await sync();
}
