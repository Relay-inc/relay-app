import { textOf, type RelayAnswer, type RelayCall } from "../domain/conversations/relay";
import { briefingIn, meetingLanguage, meetingStage, prepChatOf } from "../domain/calendar/rules";
import { todayIso } from "../domain/reminders/rules";
import { audioFile, dayOf, dayView, entryFor, slotFor, snoozeDays, timeView } from "../domain/today/relay";
import { t } from "../shared/i18n";
import { agentOf } from "./agents/agents";
import { useAgentsStore } from "./agents/store";
import { chatAbout, meetingNote, meetingProjectOf } from "./calendar/calendar";
import { meetingById } from "./calendar/meeting-view";
import {
  AUDIO,
  cancelRecording,
  importRecording,
  keptMeeting,
  keptStart,
  loadKept,
  recordNow,
  retryRecording,
  startRecording,
  stopRecording,
  useRecordingStore,
} from "./calendar/recording";
import { generateDraft, useWrapupStore } from "./calendar/wrapup";
import { useConversationsStore } from "./conversations/store";
import { abs } from "./navigation/pages";
import type { Change } from "./relay-commands";
import { settings, timeFromSessionsOn } from "./settings/settings";
import { linesOf } from "./time/time";
import { dismiss, moveTo, putOff, reopen, snooze, todayModel, wake } from "./today/today";
import { projectLabel } from "./workspace/vault";

// The `relay today.*` and `meeting.*` commands: the user's own day. The backend keeps them to conversations of the
// user's own workspace (actions.rs `refused`), since the queue holds items of every one.
const chats = () => useConversationsStore.getState().chats;
/** Whether a conversation read mail; one this window has no record of counts as one that did. */
const mailChat = (key: string) => chats()[key]?.fromMail ?? !chats()[key];
// every item, whatever context the user filters Today by
const day = () => todayModel(Date.now(), "");

function meetingOf(call: RelayCall) {
  const id = textOf(call.args, "id");
  const meeting = meetingById(id);
  if (meeting?.id !== id) throw new Error(`no meeting '${id}' today: calendar.meetings has them`);
  return meeting;
}

const recorder = () => useRecordingStore.getState();
/** One recording at a time, a save included. */
function free() {
  const { phase, meeting } = recorder();
  if (phase !== "idle")
    throw new Error(
      `a recording is ${phase === "saving" ? "being saved" : "running"}: ${meeting?.title ?? "meeting.recordings"}`,
    );
}
/** The recording that runs. */
function running() {
  const { phase, meeting, secs } = recorder();
  if (phase !== "recording") throw new Error("nothing is being recorded");
  return { meeting: meeting?.title ?? "", minutes: Math.round(secs / 60), recording: meeting?.id };
}
/** The recording the user said yes to, not one that started while the card waited. */
function sameRecording(shown: RelayCall["shown"]) {
  if (shown && shown.recording !== running().recording)
    throw new Error("another recording runs now than the user's card named: ask again");
}
const SAVING = "started: meeting.recordings shows when it is saved, meeting.read the draft of the summary";

export const TODAY_READS: Record<string, (call: RelayCall) => RelayAnswer | Promise<RelayAnswer>> = {
  "today.queue": () => ({ result: dayView(day(), mailChat, projectLabel) }),
  "today.time": async call => {
    if (!timeFromSessionsOn()) throw new Error("the user switched Time from sessions off");
    const date = dayOf(call.args, todayIso());
    const lines = await linesOf(date);
    // a title is all a line has of its conversation: one that a mail's conversation shares stays out too
    const all = Object.values(chats());
    const mayName = (title: string) =>
      all.some(chat => chat.title === title) && !all.some(chat => chat.title === title && chat.fromMail);
    return { result: timeView(date, lines, projectLabel, mayName) };
  },
  "meeting.recordings": async () => {
    await loadKept();
    const { phase, meeting, title, secs, progress, error, kept } = recorder();
    return {
      result: {
        state: phase,
        ...(phase !== "idle" && { id: meeting?.id ?? null, meeting: meeting?.title ?? title }),
        ...(phase === "recording" && { seconds: Math.round(secs) }),
        ...(phase === "saving" && { saved: `${Math.round(progress * 100)}%` }),
        ...(error && { error }),
        not_saved: kept.map(recording => ({
          recording,
          meeting: keptMeeting(recording)?.title ?? null,
          start: keptMeeting(recording)?.start ?? keptStart(recording).toISOString(),
        })),
      },
    };
  },
  "meeting.read": async call => {
    const meeting = meetingOf(call);
    const note = await meetingNote(meeting).catch(() => null);
    const rec = useRecordingStore.getState();
    const recording = rec.phase === "recording" && rec.meeting?.id === meeting.id;
    const wrap = useWrapupStore.getState().wraps[meeting.id];
    const project = meetingProjectOf(meeting);
    return {
      result: {
        id: meeting.id,
        title: meeting.title,
        start: meeting.start,
        end: meeting.end,
        project: project && projectLabel(project),
        stage: meetingStage(note?.text ?? null, recording),
        has_briefing: !!note && !!briefingIn(note.text),
        language: meetingLanguage(note?.text ?? null, "") || null,
        note: note && abs(note.path, settings().vault),
        preparation: prepChatOf(chats(), meeting.id),
        wrap_up: wrap
          ? {
              state: wrap.phase,
              ...(wrap.error && { error: wrap.error }),
              summary: wrap.summary,
              next_steps: wrap.steps.map(({ text, route, due }) => ({ text, route, due })),
              decisions: wrap.decisions.map(decision => decision.text),
            }
          : null,
      },
    };
  },
};

export const TODAY_WRITES: Record<string, (call: RelayCall) => Change | Promise<Change>> = {
  "today.snooze": call => {
    const entry = entryFor(day().queue, call.args);
    const days = snoozeDays(call.args, todayIso());
    return {
      shown: { item: entry.title, until: todayIso(days), ...(entry.kind === "reminder" && { moves: "the reminder" }) },
      run: () => snooze(entry, days),
    };
  },
  "today.hide": call => {
    const entry = entryFor(day().queue, call.args);
    return { shown: { item: entry.title }, run: () => dismiss(entry.id) };
  },
  "today.bring_back": call => {
    const id = textOf(call.args, "id");
    const { snoozed, done } = day();
    const asleep = snoozed.find(item => item.id === id);
    const hidden = done.find(item => item.id === id && item.reopen);
    if (!asleep && !hidden) throw new Error(`'${id}' is not snoozed or hidden: today.queue lists both`);
    return { shown: { item: (asleep ?? hidden)!.title }, run: () => (asleep ? wake(id) : reopen(id)) };
  },
  "today.plan": call => {
    const { queue, slots } = day();
    const entry = entryFor(queue, call.args);
    const slot = slotFor(slots, call.args);
    const at = slots.find(s => s.key === slot);
    return {
      shown: {
        item: entry.title,
        to: at ? new Date(at.start).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : slot,
        ...(slot === "tomorrow" && entry.kind === "reminder" && { moves: "the reminder" }),
      },
      run: () => (slot === "later" ? putOff(entry.id) : moveTo(entry, slot)),
    };
  },
  "meeting.prepare": call => {
    const meeting = meetingOf(call);
    const there = prepChatOf(chats(), meeting.id);
    if (there) throw new Error(`it is prepared in conversation ${there} already`);
    if (useAgentsStore.getState().loaded && !agentOf("claude")?.on) throw new Error(t("cal.needClaude"));
    return {
      shown: { meeting: meeting.title, start: meeting.start },
      run: async () => ({ key: await chatAbout(meeting, "prep", false) }),
    };
  },
  "meeting.wrap_up": async call => {
    const meeting = meetingOf(call);
    const phase = useWrapupStore.getState().wraps[meeting.id]?.phase;
    // the user may have changed that draft: it is not written over
    if (phase && phase !== "error") throw new Error("it has a draft already: meeting.read shows it");
    const note = await meetingNote(meeting).catch(() => null);
    if (note && meetingStage(note.text, false) === "wrapped") throw new Error("its note has a summary already");
    return {
      shown: { meeting: meeting.title },
      run: () => {
        // not waited for: a long transcript takes minutes
        void generateDraft(meeting);
        return "started: meeting.read shows the draft, the user accepts it in the meeting's Wrap-up";
      },
    };
  },
  "meeting.record": call => {
    free();
    // no id: what is said now, in no calendar
    const meeting = call.args.id === undefined ? null : meetingOf(call);
    return {
      shown: { meeting: meeting?.title ?? "none, from now on", records: "the microphone and what this computer plays" },
      run: async () => {
        await (meeting ? startRecording(meeting.id, meeting) : recordNow());
        const { phase, meeting: now, error } = recorder();
        if (phase !== "recording") throw new Error(error || "the recording did not start");
        return { recording: now?.id };
      },
    };
  },
  "meeting.stop_recording": call => ({
    shown: running(),
    run: () => {
      sameRecording(call.shown);
      // not waited for: the transcript takes minutes
      void stopRecording();
      return SAVING;
    },
  }),
  "meeting.cancel_recording": call => ({
    shown: { ...running(), throws_away: "the audio and the transcript, for good" },
    run: () => {
      sameRecording(call.shown);
      return cancelRecording();
    },
  }),
  "meeting.retry_recording": async call => {
    free();
    const folder = textOf(call.args, "recording");
    await loadKept();
    if (!recorder().kept.includes(folder)) throw new Error(`no recording '${folder}': meeting.recordings lists them`);
    return {
      shown: { meeting: keptMeeting(folder)?.title ?? keptStart(folder).toLocaleString() },
      run: () => {
        void retryRecording(folder);
        return SAVING;
      },
    };
  },
  "meeting.import_recording": call => {
    free();
    const meeting = meetingOf(call);
    const file = audioFile(call.args, AUDIO);
    return {
      shown: { meeting: meeting.title, file },
      run: () => {
        void importRecording(meeting, file);
        return SAVING;
      },
    };
  },
};
