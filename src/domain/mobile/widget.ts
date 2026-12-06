import type { Pending } from "../conversations/types.ts";
import { needsNow, sectionsOf, type Row } from "./rules.ts";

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

/** Where a relay:// link goes: a conversation (a notification, the widget's count), Now, or the Capture sheet (the
 *  Capture widget); null for anything else. */
export type Link = { to: "conversation"; key: string } | { to: "now" } | { to: "capture" };
export function linkOf(url: string): Link | null {
  const conversation = /^relay:\/\/conversation\/(.+)$/.exec(url)?.[1];
  if (conversation) return { to: "conversation", key: decodeURIComponent(conversation) };
  if (/^relay:\/\/now\/?$/.test(url)) return { to: "now" };
  if (/^relay:\/\/capture\/?$/.test(url)) return { to: "capture" };
  return null;
}
