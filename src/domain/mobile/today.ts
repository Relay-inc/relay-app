// The phone's Today: what the Mac publishes (a snapshot of the day around its meetings and reminders), what the phone
// asks it to do (commands), and what it reports back (results). Both sides are the same webview code, so the shapes
// live here. The server relays them as opaque JSON (relay-server's today_put / today_get / today_cmd).

export type Stage = "upcoming" | "recording" | "ended";
/** A meeting as the phone shows it. `note`: its note has a summary (wrapped up on the Mac); `wrap` is that summary and
 *  its next steps, only for an ended meeting with a note. `briefing`: the first points of its briefing. */
export type PhoneMeeting = {
  id: string;
  title: string;
  start: string; // RFC 3339
  end: string;
  join: string;
  people: number;
  stage: Stage;
  briefing: string[];
  note: boolean;
  wrap: { summary: string; steps: string[]; followed: boolean } | null;
};
export type PhoneReminder = { id: string; text: string; date: string; overdue: boolean };
/** `today`: YYYY-MM-DD on the Mac; `days`: yesterday to three days ahead; `activity`: minutes of today's work that look
 *  unbooked (null: Time from sessions is off). */
export type PhoneToday = {
  today: string;
  days: { date: string; meetings: PhoneMeeting[] }[];
  reminders: PhoneReminder[];
  activity: number | null;
};

export type StepRoute = "reminder" | "ticket";
/** What the phone may ask: a step's `index` is its place in the meeting note's Next Steps, never its text (the Mac
 *  reads the text from its own note). */
export type TodayCommand =
  | { id: string; kind: "done"; reminder: string }
  | { id: string; kind: "prep"; meeting: string }
  | { id: string; kind: "fill"; date: string }
  | {
      id: string;
      kind: "wrapup";
      meeting: string;
      steps: { index: number; route: StepRoute; due?: string }[];
      mail: boolean;
    };
/** What the Mac made of a command: `actions` one line per step or the mail of a wrap-up. */
export type TodayResult = {
  id: string;
  ok: boolean;
  text: string;
  actions?: { key: string; ok: boolean; text: string }[];
};
/** What the Mac made of a meeting's wrap-ups (`ids`, in the order they were sent), per action: the last word on each. */
export const wrapActions = (results: TodayResult[], ids: string[]) =>
  new Map(
    ids.flatMap(id => results.find(r => r.id === id)?.actions ?? []).map(action => [action.key, action] as const),
  );

const DAY = /^\d{4}-\d\d-\d\d$/;
const str = (v: unknown, max = 200): v is string => typeof v === "string" && v.length > 0 && v.length <= max;

/** A command as the server passed it, checked (it came over the network): null when it is none of the ones above. */
export function parseCommand(raw: unknown): TodayCommand | null {
  const c = raw as Record<string, unknown> | null;
  if (!c || !str(c.id, 64)) return null;
  const id = c.id;
  if (c.kind === "done" && str(c.reminder, 64)) return { id, kind: "done", reminder: c.reminder };
  if (c.kind === "prep" && str(c.meeting)) return { id, kind: "prep", meeting: c.meeting };
  if (c.kind === "fill" && typeof c.date === "string" && DAY.test(c.date)) return { id, kind: "fill", date: c.date };
  if (c.kind === "wrapup" && str(c.meeting) && Array.isArray(c.steps) && c.steps.length <= 20) {
    const steps = c.steps.flatMap(s => {
      const step = s as { index?: unknown; route?: unknown; due?: unknown };
      if (!Number.isInteger(step.index) || (step.route !== "reminder" && step.route !== "ticket")) return [];
      const due = typeof step.due === "string" && DAY.test(step.due) ? step.due : undefined;
      return [{ index: step.index as number, route: step.route as StepRoute, ...(due ? { due } : {}) }];
    });
    return { id, kind: "wrapup", meeting: c.meeting, steps, mail: c.mail === true };
  }
  return null;
}

/** Where a meeting is by the clock: the recorded one is recording, one past its end is ended. */
export const stageOf = (m: { id: string; end: string }, now: number, recordingId: string | null): Stage =>
  recordingId === m.id ? "recording" : Date.parse(m.end) <= now ? "ended" : "upcoming";

/** The first points of a briefing: its bullets, checkbox and markdown dropped, each cut at 120 characters. */
export function briefingPoints(briefing: string | null, max = 4) {
  return (briefing ?? "")
    .split("\n")
    .flatMap(line => {
      const m = /^\s*[-*] (?:\[[ xX]\] )?(.+)$/.exec(line);
      const text = m?.[1]
        .replace(/\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g, (_, a, b) => b ?? a)
        .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
        .replace(/[*_`]/g, "")
        .trim();
      return text ? [text.length > 120 ? `${text.slice(0, 119)}…` : text] : [];
    })
    .slice(0, max);
}

/** The Mac answers within this many seconds of its last publish; older and it is offline (it publishes every few seconds). */
export const MAC_FRESH = 20;
export const macOnline = (age: number | null) => age !== null && age <= MAC_FRESH;

/** The next meeting that has not ended, across the days (the Now screen's card). `minutes`: until it starts, 0 while it runs. */
export function nextMeeting(today: PhoneToday, now: number) {
  const all = today.days.flatMap(d => d.meetings).filter(m => m.stage !== "ended");
  all.sort((a, b) => Date.parse(a.start) - Date.parse(b.start));
  const m = all[0];
  return m ? { meeting: m, minutes: Math.max(0, Math.ceil((Date.parse(m.start) - now) / 60000)) } : null;
}
