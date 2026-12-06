import type { Meeting } from "../calendar/types";

// Recording a meeting on the phone: what the recording screen keeps (marks and typed lines, stamped with the time they
// were made) and the manifest it sends with the audio (mobile/src-tauri/src/record.rs). The Mac, which transcribes the
// audio, turns the manifest into the meeting and writes the marks into its note (src/application/calendar/recording.ts).

/** A Mark: a moment, with a short label when the user gave one. `at`: epoch ms. */
export type Mark = { at: number; label: string };
/** A line typed during the meeting. */
export type PhoneNote = { at: number; text: string };
/** The meeting it is of, as far as the phone knows it: a calendar meeting's id, title and times. */
export type MeetingRef = { id: string; title: string; start: string; end: string };
/** What the phone knows about a recording: kept beside the audio, and sent with it as the manifest. */
export type RecordingMeta = { started: number; meeting: MeetingRef | null; marks: Mark[]; notes: PhoneNote[] };

export const MAX_LABEL = 60;
export const MAX_NOTE = 500;

/** The one-line text of a label or note: whitespace folded, cut to `max`. */
export const clean = (text: string, max: number) => text.replace(/\s+/g, " ").trim().slice(0, max);

/** `at` ms after the start as m:ss, h:mm:ss from an hour on. */
export function clock(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const [h, m, sec] = [Math.floor(s / 3600), Math.floor((s % 3600) / 60), s % 60];
  const two = (n: number) => String(n).padStart(2, "0");
  return h ? `${h}:${two(m)}:${two(sec)}` : `${m}:${two(sec)}`;
}

// ---------- the manifest, read on the Mac
/** A recording the phone sent, checked: the fields of the wrong type are left out, marks and lines without a time are
 *  dropped. Null when it has no id. */
export type PhoneRecording = RecordingMeta & { id: string; chunks: number };
export function parsePhoneRecording(raw: unknown): PhoneRecording | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);
  const str = (v: unknown) => (typeof v === "string" ? v : "");
  if (typeof r.id !== "string" || !r.id) return null;
  const list = (v: unknown) =>
    (Array.isArray(v) ? v : []).filter((x): x is Record<string, unknown> => !!x && typeof x === "object");
  const m = r.meeting && typeof r.meeting === "object" ? (r.meeting as Record<string, unknown>) : null;
  return {
    id: r.id,
    chunks: num(r.chunks),
    started: num(r.started),
    meeting: m && str(m.id) ? { id: str(m.id), title: str(m.title), start: str(m.start), end: str(m.end) } : null,
    marks: list(r.marks)
      .filter(x => num(x.at) > 0)
      .map(x => ({ at: num(x.at), label: clean(str(x.label), MAX_LABEL) })),
    notes: list(r.notes)
      .filter(x => num(x.at) > 0 && clean(str(x.text), MAX_NOTE))
      .map(x => ({ at: num(x.at), text: clean(str(x.text), MAX_NOTE) })),
  };
}

/** The meeting the recording is of, on the Mac: the calendar's own when it has it (`known`), else what the phone said,
 *  else a meeting of its own, named after the time it started (as "Record a meeting now"), nobody invited. */
export function meetingOf(
  rec: PhoneRecording,
  known: Meeting | undefined,
  nowTitle: (time: string) => string,
): Meeting {
  if (known) return known;
  const start = new Date(rec.meeting?.start || rec.started || Date.now());
  const time = start.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const id = rec.meeting?.id ?? `now@${Math.floor(start.getTime() / 1000)}`;
  return {
    id,
    feed: rec.meeting ? "" : "now",
    title: rec.meeting?.title || nowTitle(time),
    start: start.toISOString(),
    end: rec.meeting?.end || new Date(start.getTime() + 3600e3).toISOString(),
    location: "",
    join: "",
    organizer: "",
    people: [],
  };
}

/** The marks and typed lines as lines of the meeting note's `## Notes` (`- [09:38] text`), in time order. `time`: the
 *  clock time of an instant, `marked`: the word for a Mark. */
export function noteLines(rec: PhoneRecording, time: (at: number) => string, marked: string) {
  return [
    ...rec.marks.map(m => ({ at: m.at, line: `- [${time(m.at)}] ${m.label ? `${marked}: ${m.label}` : marked}` })),
    ...rec.notes.map(n => ({ at: n.at, line: `- [${time(n.at)}] ${n.text}` })),
  ]
    .sort((a, b) => a.at - b.at)
    .map(x => x.line);
}

/** The notes with `lines` after them, those they already have left out (a recording taken twice writes once). */
export function withLines(notes: string, lines: string[]) {
  const have = new Set(notes.split("\n").map(l => l.trim()));
  return [notes.trim(), ...lines.filter(l => !have.has(l))].filter(Boolean).join("\n");
}
