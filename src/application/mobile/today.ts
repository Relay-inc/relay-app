import {
  macOnline,
  nextMeeting,
  type PhoneMeeting,
  type PhoneToday,
  type TodayCommand,
  type TodayResult,
} from "../../domain/mobile/today";
import { phoneToday, phoneTodayCommand } from "../../infrastructure/mobile";
import { makeStore } from "../make-store";

// The phone's Today (domain/mobile/today.ts): the Mac publishes its day to the machine, the phone reads it every few
// seconds and queues commands there. `data` is what the machine last said, `at` when the phone asked (so the Mac's age
// keeps counting here); a machine that does not answer leaves it as it was.
// sent: the commands queued from here, by id, with what they are about; wrap: the meeting whose Wrap-up is open;
// wrapped: the meetings whose wrap-up actions went (memory only), so they cannot be run twice from here.
type Data = { snapshot: PhoneToday | null; age: number | null; results: TodayResult[]; queued: string[]; at: number };
type TodayState = {
  data: Data | null;
  day: string;
  sent: Record<string, { kind: TodayCommand["kind"]; subject: string }>;
  wrap: string | null;
  wrapped: string[];
  error: string;
};
export const useTodayStore = makeStore<TodayState>(() => ({
  data: null,
  day: "",
  sent: {},
  wrap: null,
  wrapped: [],
  error: "",
}));
const set = useTodayStore.setState;
const get = useTodayStore.getState;

/** Read the Mac's Today from the machine. Never throws: the last one stays, the machine's own state is `refresh`'s. */
export async function refreshToday() {
  try {
    const got = await phoneToday();
    set(draft => {
      draft.data = { ...got, at: Date.now() };
      draft.error = "";
    });
  } catch (error) {
    set(draft => {
      draft.error = error instanceof Error ? error.message : String(error);
    });
  }
}

/** Seconds since the Mac published, counted on from when the phone asked; null before it ever did. */
export const ageNow = (data: Data | null) =>
  data?.age == null ? null : data.age + Math.floor((Date.now() - data.at) / 1000);
/** Whether the Mac publishes now: commands wait for it, so they are off when it does not. */
export const macUp = (data: Data | null) => macOnline(ageNow(data));

/** The Next-meeting card's meeting, from the last snapshot. */
export const upNext = (data: Data | null) => (data?.snapshot ? nextMeeting(data.snapshot, Date.now()) : null);

const newId = () => `p${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
/** Queue a command for the Mac; its id (to find the result by), or "" when the machine refused (`error` says why). */
export async function command(cmd: DistributiveOmit<TodayCommand, "id">, subject: string) {
  const full = { ...cmd, id: newId() } as TodayCommand;
  try {
    await phoneTodayCommand(full);
  } catch (error) {
    set(draft => {
      draft.error = error instanceof Error ? error.message : String(error);
    });
    return "";
  }
  set(draft => {
    draft.sent[full.id] = { kind: full.kind, subject };
  });
  void refreshToday();
  return full.id;
}
type DistributiveOmit<T, K extends keyof never> = T extends unknown ? Omit<T, K> : never;

/** Where a command is: waiting for the Mac, taken and running, or answered (with what the Mac said). */
export function commandState(id: string, data: Data | null): "queued" | "running" | "ok" | "failed" {
  const result = data?.results.find(r => r.id === id);
  if (result) return result.ok ? "ok" : "failed";
  return data?.queued.includes(id) ? "queued" : "running";
}
/** The commands of a kind about a subject (a reminder, a meeting, a day) sent from this phone, in order. */
export function commandsAbout(kind: TodayCommand["kind"], subject: string) {
  const sent = get().sent;
  return Object.keys(sent).filter(id => sent[id].kind === kind && sent[id].subject === subject);
}
/** The latest of them, "" without one. */
export const lastCommand = (kind: TodayCommand["kind"], subject: string) => commandsAbout(kind, subject).pop() ?? "";

export const pickDay = (day: string) =>
  set(draft => {
    draft.day = day;
  });
export const openWrap = (meeting: string) =>
  set(draft => {
    draft.wrap = meeting;
  });
export const closeWrap = () =>
  set(draft => {
    draft.wrap = null;
  });
export const markWrapped = (meeting: string) =>
  set(draft => {
    if (!draft.wrapped.includes(meeting)) draft.wrapped.push(meeting);
  });
/** A meeting by id, across the days of the snapshot. */
export const meetingOf = (data: Data | null, id: string): PhoneMeeting | undefined =>
  data?.snapshot?.days.flatMap(d => d.meetings).find(m => m.id === id);
