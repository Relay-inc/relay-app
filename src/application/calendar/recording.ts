import { t } from "../../shared/i18n";
import type { Meeting } from "../../domain/calendar/types";
import { meetingSpoken, voiceOf } from "../../domain/settings/voice";
import {
  meetingImport,
  meetingKept,
  meetingKeptDiscard,
  meetingRecordCancel,
  meetingRecordRetry,
  meetingRecordStart,
  meetingRecordStop,
  onTrayRecording,
  phoneRecordingDone,
  phoneRecordingJoin,
  phoneRecordings,
  pickPath,
  trayRecording,
} from "../../infrastructure/backend";
import type { LiveLine } from "../../infrastructure/backend";
export type { LiveLine };
import { settings } from "../settings/settings";
import { makeStore } from "../make-store";
import { toast } from "../navigation/navigation";
import { meetingLanguage, meetingNoteName, withEvent, withTitle, type Recording } from "../../domain/calendar/rules";
import { meetingNote } from "./calendar";
import { hhmm, notesIn, othersLabel, withNotes } from "../../domain/calendar/meeting-view";
import { meetingOf, noteLines, parsePhoneRecording, withLines, type PhoneRecording } from "../../domain/mobile/record";
import { noteFor, openMeetingView, remember } from "./meeting-view";
import * as backend from "../../infrastructure/backend";
import { attachRecording, generateDraft } from "./wrapup";
import { useCalendarStore } from "./store";

// Recording a meeting from its card on Today (src-tauri/src/meeting.rs): the microphone and what the Mac
// plays, then on Stop the audio and transcript in the vault and, unless switched off in Settings › Voice, a
// conversation that makes the meeting note and summarises it. One recording at a time; it keeps the meeting it is
// about, since a long meeting leaves the list of soon ones before it ends.
type RecordingState = {
  meeting: Meeting | null;
  title: string; // what the bar calls it: the meeting's, or for a kept recording after a restart its start time
  phase: "idle" | "recording" | "saving";
  secs: number;
  startedAt: number; // when it started (epoch ms), for the clock time of a line
  me: number;
  others: number;
  system: boolean; // the Mac's audio is in it
  heard: boolean; // the Mac's track was ever above silence: macOS gives silence, not an error, without the permission
  why: string; // why it is not
  progress: number;
  // while the final transcript is made after Stop with a model of its own: that model, and its windows done of all
  final: { model: string; done: number; total: number } | null;
  error: string;
  retry: string; // the kept recording (its folder) the error came after, so it can be tried again
  kept: string[]; // the recordings a failure kept, newest first: still there after a restart
  lines: LiveLine[]; // what live transcription heard so far, the latest ones
  upto: number; // seconds of the recording it transcribed
  lost: "" | "me" | "others"; // the track that gets nothing now, its device went (the microphone first)
  live: boolean; // false once the model stalled: the rest is transcribed after Stop
};
export const useRecordingStore = makeStore<RecordingState>(() => ({
  meeting: null,
  title: "",
  phase: "idle",
  secs: 0,
  startedAt: 0,
  me: 0,
  others: 0,
  system: false,
  heard: false,
  why: "",
  progress: 0,
  final: null,
  error: "",
  retry: "",
  kept: [],
  lines: [],
  upto: 0,
  lost: "",
  live: true,
}));
const set = (patch: Partial<RecordingState>) => useRecordingStore.setState(patch);
const rec = () => useRecordingStore.getState();

/** `fallback`: the meeting a relay://meeting link described, when the calendar does not have it. */
export async function startRecording(id: string, fallback?: Meeting) {
  const meeting = useCalendarStore.getState().list.find(x => x.id === id) ?? fallback;
  if (!meeting || rec().phase !== "idle") return;
  set({
    meeting,
    phase: "recording",
    secs: 0,
    startedAt: Date.now(),
    me: 0,
    others: 0,
    heard: false,
    progress: 0,
    error: "",
    retry: "",
    lines: [],
    upto: 0,
    lost: "",
    live: true,
  });
  openMeetingView(meeting);
  try {
    // the note's language, else Settings' (the meetings' own, else dictation's); neither: the recorder listens for it (src-tauri/src/meeting.rs)
    const note = await meetingNote(meeting).catch(() => null);
    const language = meetingLanguage(note?.text ?? null, meetingSpoken(voiceOf(settings().voice)));
    const { id, title, start, end, people, join } = meeting;
    const { system, why } = await meetingRecordStart(
      ({ secs, me = 0, others = 0, lines, upto, live, lost: gone = [] }) => {
        const lost = gone.includes("me") ? "me" : gone.includes("others") ? "others" : "";
        if (lost && lost !== rec().lost) toast(t(lost === "me" ? "rec.lostMe" : "rec.lostOthers"));
        set({
          secs,
          me,
          others,
          heard: rec().heard || others > 0,
          ...(lines?.length ? { lines: [...rec().lines, ...lines].sort((a, b) => a.at - b.at) } : {}),
          ...(upto !== undefined ? { upto } : {}),
          lost,
          ...(live === false ? { live: false } : {}),
        });
      },
      language,
      { id, title, start, end, people, join },
    );
    set({ system, why: why ?? "" });
  } catch (e) {
    // nothing recorded yet: a missing model is caught before the microphone opens, a microphone Windows keeps from
    // Relay when it opens
    const error = e === "model" ? t("rec.noModelStart") : e === "microphone" ? t("rec.micOff") : String(e);
    set({ phase: "idle", meeting: null, error });
  }
}

// what afconvert reads on the Mac (the audio of mp4 and mov too); Windows has no converter but for WAV
export const AUDIO = /Windows/i.test(navigator.userAgent)
  ? ["wav"]
  : ["m4a", "mp3", "wav", "aac", "caf", "aif", "aiff", "mp4", "mov"];

/** Attaches an audio file recorded elsewhere to the meeting: `file`, else one picked here, then transcribed and summarised as a recording
 *  of Relay's own, its lines all one neutral speaker (it is no microphone). Nothing while a recording or save runs. */
export async function importRecording(meeting: Meeting, file = "") {
  if (rec().phase !== "idle") return;
  const path = file || (await pickPath(false, "", AUDIO).catch(() => null));
  if (!path || rec().phase !== "idle") return;
  set({ meeting });
  await save(async (title, note, _me, _others, _speaker, onProgress) => {
    const text = (await meetingNote(meeting).catch(() => null))?.text ?? null;
    const language = meetingLanguage(text, meetingSpoken(voiceOf(settings().voice)));
    const { id, start, end, people, join } = meeting;
    return meetingImport(
      path,
      language,
      { id, title, start, end, people, join },
      title,
      note,
      t("rec.speaker"),
      onProgress,
    );
  });
}

// the recordings from the phone tried in this run: a failed one is tried again after a restart, not every half minute
const tried = new Set<string>();

/** A recording the phone sent (it reaches the vault through the mirror: src-tauri/src/phone_recording.rs) goes the way of
 *  an uploaded one: the meeting is the calendar's when the phone named it, else a meeting of its own, the marks and
 *  lines typed on the phone go into its notes (so the summary reads them), and the audio is transcribed and summarised.
 *  One at a time, and not while a recording or a save runs. */
export async function importPhoneRecording() {
  if (rec().phase !== "idle") return;
  const found = (await phoneRecordings().catch(() => [])).map(parsePhoneRecording);
  const phone = found.find((r): r is PhoneRecording => !!r && !tried.has(r.id));
  if (!phone) return;
  tried.add(phone.id);
  const path = await phoneRecordingJoin(phone.id).catch(() => null);
  if (!path || rec().phase !== "idle") return;
  const known = useCalendarStore.getState().list.find(x => x.id === phone.meeting?.id);
  const meeting = meetingOf(phone, known, time => t("rec.nowTitle", { time }));
  set({ meeting });
  await save(async (title, note, _me, _others, _speaker, onProgress) => {
    const lines = noteLines(phone, at => hhmm(new Date(at)), t("rec.marked"));
    if (lines.length) {
      const own = await noteFor(meeting);
      const text = withEvent(withNotes(own.text, withLines(notesIn(own.text) ?? "", lines)), meeting.id);
      if (text !== own.text)
        remember(meeting, {
          path: own.path,
          text,
          hash: (await backend.writeNote(own.path, text, own.hash, false)).hash,
        });
    }
    const body = (await meetingNote(meeting).catch(() => null))?.text ?? null;
    const language = meetingLanguage(body, meetingSpoken(voiceOf(settings().voice)));
    const { id, start, end, people, join } = meeting;
    return meetingImport(
      path,
      language,
      { id, title, start, end, people, join },
      title,
      note,
      t("rec.speaker"),
      onProgress,
    );
  });
  // written out, or kept as a recording the bar offers to retry: the phone's files are no longer needed
  if (!rec().error || rec().retry) await phoneRecordingDone(phone.id).catch(() => {});
}

/** Looks for recordings from the phone every half minute, and once at start. */
export function followPhone() {
  void importPhoneRecording();
  setInterval(() => void importPhoneRecording(), 30000);
}

/** A meeting that is not in the calendar: recorded now, named after the time it started, nobody invited. */
export function recordNow() {
  const now = new Date();
  const start = Math.floor(now.getTime() / 1000);
  const time = now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return startRecording(`now@${start}`, {
    id: `now@${start}`,
    feed: "now",
    title: t("rec.nowTitle", { time }),
    start: now.toISOString(),
    end: new Date(now.getTime() + 3600e3).toISOString(),
    location: "",
    join: "",
    organizer: "",
    people: [],
  });
}

/** Renames the meeting while it records: Stop, the note and the summary all read the title from here. */
export function renameRecording(title: string) {
  const { meeting, phase } = rec();
  if (!meeting || phase !== "recording") return;
  const next = withTitle(meeting, title);
  set({ meeting: next });
  useCalendarStore.setState(draft => {
    if (draft.opened[next.id]) draft.opened[next.id] = next;
  });
}

export async function stopRecording() {
  if (rec().phase === "recording") await save(meetingRecordStop);
}

/** The recordings that were kept, for the bar to offer when the app starts (the failure that kept them is long gone). */
export async function loadKept() {
  const kept = await meetingKept().catch(() => []);
  keptMeetings = Object.fromEntries(
    kept.flatMap(k => (k.meeting ? [[k.folder, { feed: "", location: "", organizer: "", ...k.meeting }]] : [])),
  );
  set({ kept: kept.map(k => k.folder) });
}
// the meetings of the kept recordings (their meeting.json), so a retry starts the summary like a normal save
let keptMeetings: Record<string, Meeting> = {};
/** What a kept recording is of, by its folder; none for one made before Relay noted that. */
export const keptMeeting = (folder: string): Meeting | undefined => keptMeetings[folder];

/** Throws a kept recording away for good (the bar's Discard): only hiding it would bring it back with the next
 *  `loadKept`. */
export async function discardKept(folder: string) {
  await meetingKeptDiscard(folder).catch(e => toast(String(e)));
  await loadKept();
}

/** When a kept recording started, from its folder's name (20261029-152600). */
export const keptStart = (folder: string) => {
  const [, y, mo, d, h, mi] = /^(\d{4})(\d\d)(\d\d)-(\d\d)(\d\d)/.exec(folder) ?? [];
  return new Date(+y, +mo - 1, +d, +h, +mi);
};

/** Transcribes a recording a failed stop kept (default: the one that just failed), once more. */
export async function retryRecording(folder = rec().retry) {
  if (rec().phase === "idle" && folder) await save(meetingRecordRetry.bind(null, folder), folder);
}

// `folder`: a retry, whose meeting comes from its meeting.json (none for a recording kept by an older Relay)
async function save(write: typeof meetingRecordStop, folder = "") {
  const meeting = rec().meeting ?? (folder ? keptMeetings[folder] : undefined) ?? null;
  if (!meeting && !folder) return;
  set({
    phase: "saving",
    title: meeting?.title || (folder ? keptStart(folder).toLocaleString() : t("wait.meetingUntitled")),
    progress: 0,
    final: null,
    error: "",
    retry: "",
  });
  const had = new Set(rec().kept);
  let recording: Recording;
  try {
    // the transcript names the meeting's note: the one it has (renamed or not), else the one attachRecording makes
    const note = meeting ? ((await noteNameOf(meeting)) ?? meetingNoteName(meeting)) : null;
    // the call's side is named after the attendee in a 1:1, as the live view does; a voice the diarizer told apart is
    // "Speaker" and a number
    const others = meeting ? othersLabel(meeting.people, t("rec.others")) : t("rec.others");
    recording = await write(
      meeting?.title || t("wait.meetingUntitled"),
      note,
      t("rec.me"),
      others,
      t("rec.speaker"),
      ({ share, done, total, model }) => set({ progress: share, final: model ? { model, done, total } : null }),
    );
    set({ phase: "idle", meeting: null, final: null });
    loadKept();
  } catch (e) {
    // the backend kept the recording and says where after the reason
    await loadKept();
    set({
      phase: "idle",
      final: null,
      // the one this save kept (an import is named by the meeting's start, so not always the newest), unless it was a
      // retry or nothing was kept (an import of a file that could not be read)
      retry: folder || rec().kept.find(k => !had.has(k)) || "",
      error: String(e).startsWith("model") ? t("rec.noModel") : String(e),
    });
    return;
  }
  // the files go into the meeting's note; then, unless switched off in Settings › Voice, its Wrap-up writes the draft
  // summary (a retried recording comes here too, with the meeting its meeting.json kept)
  if (!meeting) return toast(t("rec.saved", { path: recording.transcript }));
  await attachRecording(meeting, recording).catch(e => toast(String(e)));
  if (voiceOf(settings().voice).summarize) {
    void generateDraft(meeting, recording);
    openMeetingView(meeting);
  } else toast(t("rec.saved", { path: recording.transcript }));
}

const noteNameOf = async (meeting: Meeting) =>
  (await meetingNote(meeting).catch(() => null))?.path.split("/").pop()?.replace(/\.md$/, "") ?? null;

export async function cancelRecording() {
  if (rec().phase !== "recording") return;
  await meetingRecordCancel().catch(() => {});
  set({ phase: "idle", meeting: null });
}
/** The menu bar icon follows the recording: a red dot and the meeting on top while one runs, with Open meeting and Stop
 *  recording, which only the window that records acts on. Called once per window at boot. */
export function followTray() {
  useRecordingStore.subscribe((now, before) => {
    const title = (s: RecordingState) =>
      s.phase === "recording" ? s.meeting?.title || t("wait.meetingUntitled") : null;
    if (title(now) !== title(before)) void trayRecording(title(now)).catch(() => {});
  });
  void onTrayRecording(action => {
    const { meeting, phase } = rec();
    if (phase !== "recording" || !meeting) return;
    if (action === "stop") void stopRecording();
    else openMeetingView(meeting);
  });
}

export const dismissRecordingError = () => set({ error: "", retry: "", meeting: null });
