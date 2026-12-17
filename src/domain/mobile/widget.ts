import type { Pending } from "../conversations/types.ts";
import { needsNow, sectionsOf, type Row } from "./rules.ts";
import type { PhoneToday } from "./today.ts";

// The Android home-screen widgets (mobile/src-tauri/gen/android Widgets.kt): the numbers they show and what a tap on
// them opens.

/** What "Needs you" shows: the cards that wait (as Now counts them), the conversations that run without one waiting, and
 *  the conversation to open on a tap when exactly one card waits (else the tap opens Now). */
export function widgetCounts(rows: Row[], cards: Pending[], closed: string[] = []) {
  const waiting = needsNow(cards, closed);
  return {
    needs: waiting.length,
    working: sectionsOf(rows, "", closed).running.length,
    key: waiting.length === 1 ? waiting[0].project : null,
  };
}

/** What "Next meeting" shows: the first meeting that has not ended, if it starts within a day. Epoch milliseconds, so the
 *  widget works out "in N min" when it draws. */
export type WidgetMeeting = { id: string; title: string; start: number; end: number };
export function widgetMeeting(today: PhoneToday, now: number): WidgetMeeting | null {
  const next = today.days
    .flatMap(d => d.meetings)
    .map(m => ({ id: m.id, title: m.title, start: Date.parse(m.start), end: Date.parse(m.end) }))
    .filter(m => m.end > now && m.start <= now + 24 * 3600_000)
    .sort((a, b) => a.start - b.start)[0];
  return next ?? null;
}

/** Where a relay:// link goes: a conversation (a notification, the widget's count), Now, the Capture sheet (the Capture
 *  widget), recording a meeting (the Next meeting widget), or voice mode (the Quick Settings tile); null for anything
 *  else. */
export type Link =
  | { to: "conversation"; key: string }
  | { to: "now" }
  | { to: "capture" }
  | { to: "record"; meeting: string }
  | { to: "voice" };
export function linkOf(url: string): Link | null {
  const conversation = /^relay:\/\/conversation\/(.+)$/.exec(url)?.[1];
  if (conversation) return { to: "conversation", key: decodeURIComponent(conversation) };
  if (/^relay:\/\/now\/?$/.test(url)) return { to: "now" };
  if (/^relay:\/\/capture\/?$/.test(url)) return { to: "capture" };
  if (/^relay:\/\/voice\/?$/.test(url)) return { to: "voice" };
  const record = /^relay:\/\/record\?meeting=([^&]+)$/.exec(url)?.[1];
  if (record) return { to: "record", meeting: decodeURIComponent(record) };
  return null;
}
