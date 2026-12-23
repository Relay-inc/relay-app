import { meetingsTargetOf } from "../settings/notion";
import { currentLocale, t } from "../../shared/i18n";
import { clockTime } from "../../shared/format";
import {
  bannerDue,
  briefingIn,
  meetingLanguage,
  prepChatOf,
  meetingNoteName,
  meetingDay,
  joinable,
  meetingPrompt,
  soon,
  type MeetingChat,
} from "../../domain/calendar/rules";
import type { Meeting } from "../../domain/calendar/types";
import { prepRunFor } from "../../domain/calendar/briefing";
import { digestOf, owedFrom } from "../../domain/today/day";
import { useWorkspaceStore } from "../workspace/store";
import { calendarOn as isCalendarOn } from "../../domain/settings/types";
import { meetingSpoken, voiceOf } from "../../domain/settings/voice";
import { WAIT } from "../../domain/navigation/views";
import * as backend from "../../infrastructure/backend";
import { isPrimary } from "../../infrastructure/window";
import { settings } from "../settings/settings";
import { findProjects } from "../workspace/vault";
import { select, toast } from "../navigation/navigation";
import { useAgentsStore } from "../agents/store";
import { agentOf } from "../agents/agents";
import { startChat } from "../conversations/chats";
import { useConversationsStore } from "../conversations/store";
import { sendMsg } from "../conversations/actions";
import { useCalendarStore } from "./store";

// The meetings of the next 12 hours, fetched by the backend from each calendar's secret iCal address every 5 minutes.
// Not a view of its own: the day's meetings are the strip on Today, and 5 minutes before the start a banner
// goes out. No events are created or answered from here, the calendar stays read-only.
const set = useCalendarStore.setState;
const cal = () => useCalendarStore.getState();
// the meetings whose banner went out, for this run of the app
const sent = new Set<string>();

export const calendarOn = () => isCalendarOn(settings());
export const soonMeetings = () => (calendarOn() ? soon(cal().list, cal().now) : []);
export const timeOf = (iso: string) => clockTime(iso, currentLocale());
/** Cmd-K: the loaded meetings (the day's, application/calendar) whose title, organizer or a guest holds `q`. */
export function findMeetings(q: string) {
  const needle = q.toLowerCase();
  if (!calendarOn()) return [];
  return cal().list.filter(meeting =>
    [meeting.title, meeting.organizer, ...meeting.people.map(person => person.name)].some(text =>
      text.toLowerCase().includes(needle),
    ),
  );
}

export async function loadMeetings() {
  if (!calendarOn()) {
    set(draft => {
      draft.list = [];
      draft.errors = [];
    });
    return;
  }
  try {
    const got = await backend.calendarMeetings();
    set(draft => {
      draft.list = got.meetings;
      draft.errors = got.errors;
    });
  } catch (error) {
    set(draft => {
      draft.errors = [String(error)];
    });
  }
  tick();
  void loadDayNotes();
}

// every 30 seconds: the countdown, and the banner. Also when the window has focus (unlike a finished turn's banner,
// application/conversations/events.ts): a meeting in 5 minutes matters whatever is on screen. A click opens Today.
export function tick() {
  if (!cal().list.length) return; // nothing counts down: no wake-up for the reads over this store
  const now = Date.now();
  set(draft => {
    draft.now = now;
  });
  if (!isPrimary()) return; // one banner, from the main window
  for (const meeting of bannerDue(cal().list, now, sent)) {
    sent.add(meeting.id);
    // a slot per meeting, so the next one's banner does not replace this one; a click opens Today
    backend.notify(
      WAIT,
      t("cal.banner", { time: timeOf(meeting.start) }),
      meeting.title.slice(0, 160),
      `meeting:${meeting.id}`,
    );
  }
}

/** The vault project a meeting is about: the one project its title names, else none (General). */
export function meetingProjectOf(meeting: Meeting) {
  const hits = findProjects(meeting.title);
  return hits.length === 1 ? hits[0] : null;
}
/** The meeting's link in the browser, only when it goes to a meeting service (checked again: the invite wrote it). */
export const joinMeeting = (link: string) => joinable(link) && backend.openUrl(link);

/** A conversation about a meeting, in General: a meeting note in the vault, or a briefing before it. The invite's text
 *  is from whoever sent it, so the conversation is marked like one about a mail (fromMail, see mark_tainted in
 *  src-tauri/src/lib.rs). It always starts on Claude, whatever the default agent; with Claude switched off it does not
 *  start. */
export async function meetingChat(id: string, how: MeetingChat, fallback?: Meeting) {
  // a briefing asked before opens again instead of a second one
  const prep = how === "prep" ? prepChatOf(useConversationsStore.getState().chats, id) : null;
  if (prep) return select(prep);
  const meeting = cal().list.find(x => x.id === id) ?? fallback;
  if (meeting) await chatAbout(meeting, how);
}
/** A meeting's note, when the vault has it (read fresh: the note may change in Obsidian or by an agent at any time). */
export async function meetingNote(meeting: Meeting) {
  // the note that carries the event's id, whatever it is called now; else the name the prompts give it
  const named = await backend.noteByEvent(meetingDay(meeting.start), meeting.id).catch(() => null);
  const note = (await backend.readNote(named ?? meetingNoteName(meeting)).catch(() => null)) as {
    path: string;
    text: string;
    hash: string;
  } | null;
  return note && typeof note.text === "string" ? note : null;
}
/** The same for a meeting already in hand: a recording outlives the meeting's place in the list. Gives the
 *  conversation's key; without `open` what the user looks at stays. */
export async function chatAbout(meeting: Meeting, how: MeetingChat, open = true) {
  if (useAgentsStore.getState().loaded && !agentOf("claude")?.on) return void toast(t("cal.needClaude"));
  // the briefing's fixed shape in the meeting's language; what the note already holds goes along, so a re-run keeps it,
  // and what of it is the user's (points, ticked steps) stays with the conversation until it is merged back (calendar/prep)
  let prep;
  let keep = null;
  const note = await meetingNote(meeting).catch(() => null);
  // where the note is, or goes: the conversation writes there, not in a folder of its choosing
  const folder = note ? "" : await backend.noteHome("meeting", meetingDay(meeting.start)).catch(() => "");
  const path = note?.path ?? (folder ? `${folder}/${meetingNoteName(meeting)}.md` : undefined);
  if (how === "prep") {
    const existing = note ? (briefingIn(note.text) ?? "") : "";
    const code = meetingLanguage(note?.text ?? null, meetingSpoken(voiceOf(settings().voice))) ?? "nl";
    // the project's Notion page, when Notion is on and the project is linked to a page (a database has nothing to read)
    const project = meetingProjectOf(meeting);
    const linked = project && settings().integrations.notion?.on === true ? settings().notion?.[project] : undefined;
    const notion = linked?.kind === "page" ? (project ?? "") : "";
    // the team's meetings about it, when every meeting goes to a Meetings database in the same workspace
    const target = meetingsTargetOf();
    const teamMeetings =
      !!notion && target?.kind === "data_source" && (target.workspace ?? "") === (linked?.workspace ?? "");
    prep = {
      language: new Intl.DisplayNames(["en"], { type: "language" }).of(code) ?? code,
      code,
      existing,
      notion,
      teamMeetings,
    };
    keep = prepRunFor(existing, { id: meeting.id, title: meeting.title, start: meeting.start }, note?.text ?? null);
  }
  // under the meeting's project, so its prep and its note sit with the project's other work
  const key = startChat(meetingProjectOf(meeting), {
    provider: "claude",
    title: `${how === "prep" ? t("cal.prepTitle") : ""}${meeting.title}`.slice(0, 48),
    note: t("note.meetingStarted", { title: meeting.title }),
    fromMail: true,
    meeting: how === "prep" ? meeting.id : undefined,
    prep: keep ?? undefined,
  });
  if (open) await select(key);
  void sendMsg(meetingPrompt(meeting, how, timeOf, undefined, prep, path), key);
  return key;
}

// ---------- what the notes say, for Today's day strip, now card and wrap-ups owed. Read when Today opens and with the
// meeting refresh every 5 minutes (never on the 30-second tick): one note per meeting of today, and the last days'
// meeting notes by their file names.
let notesGen = 0;
export async function loadDayNotes() {
  const mine = ++notesGen;
  const midnight = new Date().setHours(0, 0, 0, 0);
  const today = cal().list.filter(m => Date.parse(m.start) < midnight + 864e5 && Date.parse(m.end) > midnight);
  const digests = Object.fromEntries(
    await Promise.all(
      today.map(async m => [m.id, digestOf((await meetingNote(m).catch(() => null))?.text ?? null)] as const),
    ),
  );
  const days = [1, 2].map(back => new Date(midnight - back * 864e5).toLocaleDateString("sv-SE"));
  const paths = [...useWorkspaceStore.getState().notes.paths].filter(
    path => /^Calendar\/\d{4}-\d\d-\d\d /.test(path) && days.includes(path.slice(9, 19)),
  );
  const earlier = (
    await Promise.all(
      paths.map(async path => {
        const note = (await backend.readNote(path).catch(() => null)) as { text?: string } | null;
        return typeof note?.text === "string" ? owedFrom(path, note.text, path.slice(9, 19)) : null;
      }),
    )
  ).flatMap(owed => owed ?? []);
  if (mine !== notesGen) return;
  set(draft => {
    draft.digests = digests;
    draft.earlier = earlier;
  });
}
