import { said, textOf, type RelayCall } from "../conversations/relay.ts";
import { isAgentItem } from "./kinds/index.ts";
import type { Entry } from "./kinds/types";
import type { Placed, Slot } from "./plan";
import type { TimeLine } from "../time/blocks";

// What an agent gets of the user's day through the `relay` command (commands/window.json): the queue under Today, and
// what it may ask to change about it. Only for the user's own workspace: the queue holds items of all of them.

type Args = RelayCall["args"];
const iso = (ms: number) => new Date(ms).toISOString();

export type Day = {
  now: number;
  queue: Entry[];
  slots: Slot[];
  placed: Record<string, Placed>;
  owed: { id: string; title: string; start: string }[];
  snoozed: { id: string; title: string; until: string }[];
  done: { id: string; title: string; reopen: boolean }[];
};
/** Whether an item's words are a mail's: the mail itself, or a conversation that read one. `mailChat` tells the latter
 *  by its key. An agent's question that is gone does not say whose it was, so it counts as one. */
export function fromMail(id: string, mailChat: (key: string) => boolean, subject?: Entry["subject"]) {
  if (id.startsWith("mail:")) return true;
  if (subject?.type === "ask") return mailChat(subject.chat);
  if (subject?.type === "worker") return mailChat(subject.worker.key);
  if (id.startsWith("chat:")) return mailChat(id.slice("chat:".length));
  return id.startsWith("ask:") || id.startsWith("worker:");
}

export function dayView(day: Day, mailChat: (key: string) => boolean, label: (project: string) => string) {
  const titled = (id: string, title: string, subject?: Entry["subject"]) =>
    fromMail(id, mailChat, subject) ? { title: null, mail: true } : { title };
  const later = (at?: Placed) => (at ? { slot: at.slot, planned: iso(at.start) } : { slot: "tomorrow" });
  return {
    queue: day.queue.map(({ id, kind, title, where, why, project, status, est, subject }) => ({
      id,
      kind,
      ...titled(id, title, subject),
      // read it with mail.read
      ...(subject.type === "mail" && { mail_id: subject.mail.id, account: subject.mail.account }),
      ...(!fromMail(id, mailChat, subject) && { where, why }),
      project: project && label(project),
      status,
      minutes: est,
      ...later(day.placed[id]),
    })),
    slots: day.slots.map(slot => ({ slot: slot.key, from: iso(slot.start), to: iso(slot.end) })),
    wrap_ups_owed: day.owed.map(({ id, title, start }) => ({ id, title, start })),
    snoozed: day.snoozed.map(({ id, title, until }) => ({ id, ...titled(id, title), until })),
    done: day.done.map(({ id, title, reopen }) => ({ id, ...titled(id, title), can_come_back: reopen })),
  };
}

/** The item a call takes off the queue or moves in it. Never one an agent waits on: only the user puts that away. */
export function entryFor(queue: Entry[], args: Args) {
  const id = textOf(args, "id");
  const entry = queue.find(e => e.id === id);
  if (!entry) throw new Error(`no item '${id}' in the queue: today.queue has them`);
  if (isAgentItem(entry)) throw new Error("an agent waits for the user there: only the user puts that away");
  return entry;
}
/** The days from `today` (yyyy-mm-dd) to the day an item is snoozed until: 1 to 365, a week when it is left out. */
export function snoozeDays(args: Args, today: string) {
  const until = said(args.until);
  if (!until) return 7;
  const at = Date.parse(`${until}T00:00:00Z`);
  // Date.parse takes 2026-02-31 in some engines: the day must come back as it was given
  if (!/^\d{4}-\d\d-\d\d$/.test(until) || Number.isNaN(at) || iso(at).slice(0, 10) !== until)
    throw new Error("until is a day, YYYY-MM-DD");
  const days = Math.round((at - Date.parse(`${today}T00:00:00Z`)) / 86_400_000);
  if (days < 1 || days > 365) throw new Error("until is a day from tomorrow to a year from now");
  return days;
}
/** Where a call plans an item: a slot of the day, "later" (the end of the queue) or "tomorrow". */
export function slotFor(slots: Slot[], args: Args) {
  const slot = textOf(args, "slot");
  if (slot !== "later" && slot !== "tomorrow" && !slots.some(s => s.key === slot))
    throw new Error(`no slot '${slot}': one of today.queue's slots, later or tomorrow`);
  return slot;
}
/** A day argument, `today` when it is left out. */
export function dayOf(args: Args, today: string) {
  const date = said(args.date) || today;
  if (!/^\d{4}-\d\d-\d\d$/.test(date) || Number.isNaN(Date.parse(date))) throw new Error("date is YYYY-MM-DD");
  return date;
}
/** `mayName`: whether a conversation's title may be given; the others only count as minutes. */
export const timeView = (
  date: string,
  lines: TimeLine[],
  label: (project: string) => string,
  mayName: (title: string) => boolean,
) => ({
  date,
  minutes: lines.reduce((sum, line) => sum + line.minutes, 0),
  projects: lines.map(line => ({
    project: label(line.project),
    minutes: line.minutes,
    conversations: line.titles.filter(mayName),
  })),
});
/** The audio file a call names: a whole path, of a kind Relay can read. */
export function audioFile(args: Args, kinds: string[]) {
  const path = textOf(args, "path");
  if (!path.startsWith("/") || path.split("/").includes("..")) throw new Error("path is a whole path, without ..");
  if (!kinds.includes(path.split(".").pop()!.toLowerCase()))
    throw new Error(`an audio file is one of ${kinds.join(", ")}`);
  return path;
}
