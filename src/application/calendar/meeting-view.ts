import { t } from "../../shared/i18n";
import { workKey } from "../../domain/navigation/keys";
import { WAIT } from "../../domain/navigation/views";
import {
  eventOf,
  meetingDay,
  meetingNoteName,
  withBriefing,
  withEvent,
  withLanguage,
  briefingIn,
  type MeetingStage,
  meetingStage,
} from "../../domain/calendar/rules";
import { cleanNotes, newMeetingNote, notesIn, toggleTask, withNotes } from "../../domain/calendar/meeting-view";
import { sectionBody } from "../../domain/calendar/sections";
import type { Meeting } from "../../domain/calendar/types";
import { digestOf } from "../../domain/today/day";
import * as backend from "../../infrastructure/backend";
import { select, toast } from "../navigation/navigation";
import { useWorkspaceStore } from "../workspace/store";
import { recordingFilesIn } from "../../domain/calendar/wrapup";
import { loadDayNotes, meetingNote, meetingProjectOf } from "./calendar";
import { useRecordingStore } from "./recording";
import { useCalendarStore } from "./store";

// The Meeting view (a full view, `work:meeting:<event id>`): one meeting's briefing, typed notes and live transcript.
// Its note is the vault's meeting note, made when the first thing is written to it. Every write reads the note again
// first and changes only its own section (the briefing, the notes) or the frontmatter's `language:`, so an edit made
// elsewhere in between is not lost; a note changed while writing throws "changed", nothing written.
const set = useCalendarStore.setState;
const cal = () => useCalendarStore.getState();

/** A meeting by its event id: the calendar's, the one being recorded (an ad-hoc one is in no calendar), or the one a
 *  link or a click opened the view on. */
export const meetingById = (id: string): Meeting | undefined =>
  [...cal().list, useRecordingStore.getState().meeting].find(x => x?.id === id) ?? cal().opened[id];

/** The Meeting view on a meeting, from Today, the recording bar, a link or Cmd-K. */
export function openMeetingView(meeting: Meeting) {
  set(draft => {
    draft.opened[meeting.id] = meeting;
  });
  return select(workKey("meeting", meeting.id));
}
/** The same for a meeting known by its id only (the sidebar's row). */
export async function openMeetingId(id: string) {
  const meeting = meetingById(id);
  if (meeting) await openMeetingView(meeting);
}

/** The stage of the open meeting, from its note and whether it is being recorded. */
export function stageOf(id: string): MeetingStage {
  const rec = useRecordingStore.getState();
  const { note } = cal();
  return meetingStage(note?.id === id ? note.text : null, rec.phase === "recording" && rec.meeting?.id === id);
}

// one write at a time: the typing's saves queue up behind each other
let queue: Promise<unknown> = Promise.resolve();
// the notes as last read or written, per meeting: what an edit outside Relay is told from
const base = new Map<string, string>();
/** Reads the meeting's note into the store (null when it has none yet). `again`: a look at the note while the view is
 *  open (the recorder writes the language into it): what the notes were read as stays, so an edit made outside is
 *  still told from what is typed. */
export async function loadMeetingNote(meeting: Meeting, again = false) {
  if (!again) await queue; // a save still on its way from an earlier visit is read, not overwritten
  const found = await meetingNote(meeting).catch(() => null);
  if (!meetingById(meeting.id)) return;
  if (!again) base.set(meeting.id, found ? (notesIn(found.text) ?? "") : "");
  set(draft => {
    draft.note = found ? { id: meeting.id, ...found } : null;
    draft.noted = meeting.id;
    if (!again) draft.conflict = false;
  });
}
/** The note for a meeting whose view opens: what an earlier visit read does not count, the editor waits for this read. */
export function openMeetingNote(meeting: Meeting) {
  set(draft => void (draft.noted = ""));
  return loadMeetingNote(meeting);
}
/** Back to Today (Esc, and the view's back button). */
export const backToToday = () => select(WAIT);

/** Deletes the meeting (one recorded by mistake): its note, the audio and transcripts the note links, into the
 *  workspace's .trash/; then back to Today. The calendar's event stays where it is. */
export async function deleteMeeting(meeting: Meeting) {
  const note = await meetingNote(meeting).catch(() => null);
  if (note) {
    // a recording already gone (removed by hand) does not keep the note
    for (const path of recordingFilesIn(note.text)) await backend.trashPath(path).catch(() => {});
    try {
      await backend.trashPath(note.path);
    } catch (e) {
      return toast(String(e));
    }
  }
  set(draft => {
    delete draft.opened[meeting.id];
    delete draft.digests[meeting.id];
    if (draft.note?.id === meeting.id) draft.note = null;
  });
  base.delete(meeting.id);
  await backToToday();
  void loadDayNotes();
}

/** The meeting's note, made in the vault's meeting-note shape when it has none. */
export async function noteFor(meeting: Meeting) {
  const found = await meetingNote(meeting);
  if (found) return found;
  // in the vault's folder for meeting notes (Calendar/Meetings/<year>/ unless it sets another), made when missing
  const root = useWorkspaceStore.getState().notes.root;
  const folder = await backend.noteHome("meeting", meetingDay(meeting.start));
  const path = await backend.createNote(`${root}/${folder}`, meetingNoteName(meeting), false);
  const empty = (await backend.readNote(path)) as { hash: string };
  const project = meetingProjectOf(meeting);
  const context = useWorkspaceStore.getState().snap.projects.find(p => p.name === project)?.context || null;
  const text = newMeetingNote(
    meeting,
    meeting.title || t("wait.meetingUntitled"),
    new Date().toLocaleDateString("sv-SE"),
    undefined,
    project,
    context,
  );
  const { hash } = await backend.writeNote(path, text, empty.hash, false);
  return { path, text, hash };
}
export const remember = (meeting: Meeting, note: { path: string; text: string; hash: string }) =>
  set(draft => {
    draft.note = { id: meeting.id, ...note };
    draft.digests[meeting.id] = digestOf(note.text); // Today's strip follows what is written here
    draft.noted = meeting.id;
    draft.error = "";
  });

/** The typed notes into the note's `## Notes`. Where they were changed outside Relay since they were read, nothing is
 *  written and the view says so (`conflict`), unless `force` (Keep mine). */
export function saveNotes(meeting: Meeting, typed: string, force = false) {
  const run = async () => {
    set(draft => void (draft.saving = true));
    try {
      await write();
    } finally {
      set(draft => void (draft.saving = false));
    }
  };
  const write = async () => {
    const body = sectionBody(cleanNotes(typed));
    for (let tries = 0; tries < 2; tries++) {
      const note = await noteFor(meeting);
      const theirs = notesIn(note.text) ?? "";
      if (!force && theirs !== (base.get(meeting.id) ?? "")) return set(draft => void (draft.conflict = true));
      const text =
        theirs === body && eventOf(note.text) ? note.text : withEvent(withNotes(note.text, body), meeting.id);
      try {
        const { hash } = text === note.text ? note : await backend.writeNote(note.path, text, note.hash, false);
        base.set(meeting.id, notesIn(text) ?? "");
        remember(meeting, { path: note.path, text, hash });
        return set(draft => void (draft.conflict = false));
      } catch (error) {
        if (String(error) !== "changed") return set(draft => void (draft.error = String(error)));
      }
    }
    set(draft => void (draft.conflict = true)); // changed twice while writing: let the user look
  };
  return (queue = queue.then(run).catch(error => set(draft => void (draft.error = String(error)))));
}

/** The language of the meeting's transcription into its note's `language:` ("" for Auto): the frontmatter only. */
export function saveLanguage(meeting: Meeting, code: string) {
  const run = async () => {
    const note = await noteFor(meeting);
    const text = withLanguage(note.text, code);
    if (text === note.text) return remember(meeting, note);
    const { hash } = await backend.writeNote(note.path, text, note.hash, false);
    remember(meeting, { path: note.path, text, hash });
  };
  return (queue = queue.then(run).catch(error => set(draft => void (draft.error = String(error)))));
}

/** The briefing of the meeting's note replaced by `body` (or by what `body` makes of the briefing as it is now), the
 *  note read again right before; null when the note or its briefing is gone. A note changed in between throws
 *  "changed" (nothing written). */
export async function saveBriefing(meeting: Meeting, body: string | ((now: string) => string)) {
  const note = await meetingNote(meeting);
  const now = note && briefingIn(note.text);
  if (!note || now === null) return null;
  const text = withEvent(withBriefing(note.text, typeof body === "string" ? body : body(now)), meeting.id);
  const { hash } = await backend.writeNote(note.path, text, note.hash, false);
  remember(meeting, { path: note.path, text, hash });
  return { path: note.path, text, hash };
}
/** A task of the briefing ticked or unticked (the `n`th `- [ ]`): My points on the Live step, the lists of the briefing. */
export const toggleBriefingTask = (meeting: Meeting, n: number) =>
  saveBriefing(meeting, now => toggleTask(now, n)).catch(error => set(draft => void (draft.error = String(error))));

/** A point of My points added after `after` (its task number), the text of one changed, one taken out: written into the
 *  briefing section only, the note read again right before. */
export const changeBriefing = (meeting: Meeting, edit: (briefing: string) => string) =>
  saveBriefing(meeting, edit).catch(error => set(draft => void (draft.error = String(error))));
