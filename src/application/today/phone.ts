import { briefingIn, meetingDay } from "../../domain/calendar/rules";
import { followedUp } from "../../domain/calendar/followup";
import { meetingStage } from "../../domain/calendar/rules";
import type { Meeting } from "../../domain/calendar/types";
import type { Reminder } from "../../domain/reminders/types";
import { todayIso } from "../../domain/reminders/rules";
import {
  briefingPoints,
  parseCommand,
  stageOf,
  type PhoneMeeting,
  type PhoneToday,
  type TodayCommand,
  type TodayResult,
} from "../../domain/mobile/today";
import { notesOfDays } from "../../domain/today/day";
import * as backend from "../../infrastructure/backend";
import { isPrimary } from "../../infrastructure/window";
import { calendarOn, meetingChat, meetingNote } from "../calendar/calendar";
import { canDraftMail, saveFollowup, startFollowup, discardFollowup, useFollowupStore } from "../calendar/followup";
import { useRecordingStore } from "../calendar/recording";
import { route, savedSteps, savedSummary } from "../calendar/wrapup";
import { reminderAction } from "../reminders/reminders";
import { timeFromSessionsOn } from "../settings/settings";
import { proposeTime } from "../time/time";
import { useWorkspaceStore } from "../workspace/store";
import { useTodayStore } from "./store";

// Today for the phone. The Mac builds a snapshot of the day around its meetings (yesterday to three days ahead), its
// reminders and the day's unbooked activity, and publishes it to the machines it has a phone on (relay-server's
// today_put). The same call brings back what the phone queued, which runs here with the use cases the Today view uses:
// check off a reminder, prep a meeting, "Time from sessions" for a day (a conversation: nothing is booked silently),
// a meeting's wrap-up steps (reminder, ticket) and its follow-up mail draft (a draft, never sent). A command names
// things by id and index, never by text: the Mac reads the steps from the meeting's own note.

type Base = Omit<PhoneMeeting, "stage">;
type World = { at: number; days: { date: string; meetings: Base[] }[]; meetings: Map<string, Meeting> };
let world: World | null = null;
const results: TodayResult[] = [];
let busy = false;
let phonesAt = 0;
let phones = false;
const WORLD_MS = 60_000;
// the feeds are downloaded in full: as often as the calendar itself reads them
const FEEDS_MS = 5 * 60_000;
let feeds: { at: number; first: string; got: Awaited<ReturnType<typeof backend.calendarDays>> } | null = null;
const PROBE_MS = 30_000;

const dayFrom = (back: number) => new Date(Date.now() + back * 864e5).toLocaleDateString("sv-SE");

// the meetings of the days around today, each with what its note says
async function build(): Promise<World> {
  const first = dayFrom(-1);
  if (!calendarOn()) feeds = null;
  // a feed that failed is asked again the next minute
  else if (feeds?.first !== first || feeds.got.errors.length || Date.now() - feeds.at > FEEDS_MS)
    feeds = { at: Date.now(), first, got: await backend.calendarDays(first, 5) };
  const got = feeds?.got ?? { meetings: [], errors: [] };
  // a day without a note named after it has none for its meetings: looking for one walks the whole vault
  const paths = useWorkspaceStore.getState().notes.paths;
  const days5 = [-1, 0, 1, 2, 3].map(dayFrom);
  const noted = new Set(notesOfDays(paths, days5).map(n => n.day));
  const mayHave = (m: Meeting) => !paths.size || noted.has(meetingDay(m.start)) || !days5.includes(meetingDay(m.start));
  const base = await Promise.all(
    got.meetings.map(async (m): Promise<Base> => {
      const text = mayHave(m) ? ((await meetingNote(m).catch(() => null))?.text ?? null) : null;
      const wrapped = meetingStage(text, false) === "wrapped" && text !== null;
      return {
        id: m.id,
        title: m.title,
        start: m.start,
        end: m.end,
        join: m.join,
        people: m.people.length,
        briefing: text ? briefingPoints(briefingIn(text)) : [],
        note: wrapped,
        wrap: wrapped ? { summary: savedSummary(text), steps: savedSteps(text), followed: followedUp(text) } : null,
      };
    }),
  );
  const days = days5.map(date => ({ date, meetings: base.filter(b => meetingDay(b.start) === date) }));
  return { at: Date.now(), days, meetings: new Map(got.meetings.map(m => [m.id, m])) };
}

/** The snapshot now: the clock's stages and the reminders are read fresh, the meetings' notes as last built. */
function snapshot(w: World): PhoneToday {
  const now = Date.now();
  const rec = useRecordingStore.getState();
  const recording = rec.phase === "recording" ? (rec.meeting?.id ?? null) : null;
  const reminders = (useWorkspaceStore.getState().snap.reminders as Reminder[]).filter(r => r.days <= 0);
  return {
    today: todayIso(),
    days: w.days.map(d => ({
      date: d.date,
      meetings: d.meetings.map(m => ({ ...m, stage: stageOf(m, now, recording) })),
    })),
    reminders: reminders.map(r => ({ id: r.id, text: r.title || r.text, date: r.date, overdue: r.days < 0 })),
    activity: timeFromSessionsOn() ? useTodayStore.getState().timeMin : null,
  };
}

const tomorrow = () => dayFrom(1);
async function wrapUp(cmd: Extract<TodayCommand, { kind: "wrapup" }>): Promise<TodayResult> {
  const meeting = world?.meetings.get(cmd.meeting);
  if (!meeting) return { id: cmd.id, ok: false, text: "meeting not found" };
  const note = await meetingNote(meeting).catch(() => null);
  const steps = note ? savedSteps(note.text) : [];
  const actions: NonNullable<TodayResult["actions"]> = [];
  for (const step of cmd.steps) {
    const key = `step:${step.index}`;
    const text = steps[step.index];
    if (!text) {
      actions.push({ key, ok: false, text: "step not found" });
      continue;
    }
    try {
      const made = await route(meeting, { text, route: step.route, due: step.due ?? tomorrow() });
      actions.push({ key, ok: true, text: made.result });
    } catch (error) {
      actions.push({ key, ok: false, text: String(error instanceof Error ? error.message : error) });
    }
  }
  if (cmd.mail) {
    if (!canDraftMail()) actions.push({ key: "mail", ok: false, text: "no mail account" });
    else {
      await startFollowup(meeting);
      const mail = useFollowupStore.getState().mails[meeting.id];
      if (mail?.phase === "ready") await saveFollowup(meeting);
      const left = useFollowupStore.getState().mails[meeting.id];
      const why = mail?.phase === "error" ? mail.error : (left?.error ?? "");
      if (left) discardFollowup(meeting.id);
      actions.push({ key: "mail", ok: !why && !left?.error, text: why || "draft saved" });
    }
  }
  return { id: cmd.id, ok: actions.every(a => a.ok), text: "", actions };
}

async function run(cmd: TodayCommand): Promise<TodayResult> {
  try {
    if (cmd.kind === "done") {
      const reminder = (useWorkspaceStore.getState().snap.reminders as Reminder[]).find(r => r.id === cmd.reminder);
      if (!reminder) return { id: cmd.id, ok: false, text: "reminder not found" };
      await reminderAction(reminder, "done");
      return { id: cmd.id, ok: true, text: "" };
    }
    if (cmd.kind === "prep") {
      const meeting = world?.meetings.get(cmd.meeting);
      if (!meeting) return { id: cmd.id, ok: false, text: "meeting not found" };
      await meetingChat(meeting.id, "prep", meeting);
      return { id: cmd.id, ok: true, text: "" };
    }
    if (cmd.kind === "fill") {
      await proposeTime(cmd.date);
      return { id: cmd.id, ok: true, text: "" };
    }
    return await wrapUp(cmd);
  } catch (error) {
    return { id: cmd.id, ok: false, text: String(error instanceof Error ? error.message : error) };
  }
}

/** One round: nothing without a phone on a machine (asked every 30 s), else the snapshot out and the commands in, which
 *  run one after another; what they made of it goes out with the next round. Never throws. */
export async function syncPhoneToday() {
  if (busy || !isPrimary()) return;
  busy = true;
  try {
    if (!phones && Date.now() - phonesAt < PROBE_MS) return;
    phonesAt = Date.now();
    phones = (await backend.todaySync(null, [])) !== null;
    if (!phones) return;
    if (!world || Date.now() - world.at > WORLD_MS) world = await build();
    const out = results.splice(0);
    let got;
    try {
      got = await backend.todaySync(snapshot(world), out);
    } catch (error) {
      results.unshift(...out);
      throw error;
    }
    // unpaired since the last round: ask again in 30 seconds
    if (got === null) {
      phones = false;
      return;
    }
    for (const raw of got) {
      const cmd = parseCommand(raw);
      const id = (raw as { id?: unknown } | null)?.id;
      const rejected = (raw as { rejected?: unknown } | null)?.rejected;
      // the Mac's own check of the phone's signature (src-tauri/src/share.rs) refused it
      if (typeof rejected === "string" && typeof id === "string")
        results.push({ id, ok: false, text: `not run: ${rejected}` });
      else if (cmd) results.push(await run(cmd));
      else if (typeof id === "string") results.push({ id, ok: false, text: "unknown command" });
    }
    // the phone sees the effect (a reminder gone, a conversation begun) without waiting a minute
    if (got.length) world = null;
  } catch (error) {
    console.error("phone today", error);
  } finally {
    busy = false;
  }
}
