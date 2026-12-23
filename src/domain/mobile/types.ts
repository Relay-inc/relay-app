import type { Choice } from "@relay/agent-core";

/** A conversation of the laptop on the paired machine, as the phone lists it. `sid`: its Claude session there, null
 *  until the machine saw it. */
export type PhoneConversation = {
  key: string;
  title: string | null; // the first thing said in it, where the machine saw it
  provider: string;
  model: string;
  effort: string;
  account?: string; // the Claude login it runs on now (the server moves it at a limit): its folder there, "" the server's own
  sid: string | null;
  shared: boolean; // it runs on the laptop's own Mac (/share-phone), not on the server
  busy: boolean; // a turn runs now, as the server saw it
};
/** Where the paired machine is: `hosts` in the order they are tried, `via` the one that answered last, `ntfy` the
 *  topic its notifications go to (null without the mirror's key). */
export type PhoneMachine = { hosts: string[]; port: number; via: string | null; ntfy: string | null };
/** UnifiedPush on this phone: `distributor` whether an app that delivers it (ntfy) is installed, `endpoint` the URL it
 *  gave Relay (null until it did). */
export type PhonePush = { distributor: boolean; endpoint: string | null };
/** The machine the phone is paired with, as it says. `mirror_open`: the laptop's vault there is unlocked. `agents`: the
 *  ones besides Claude Code by id, `starts` when a conversation can start on it there (absent on an older server). */
export type PhoneServer = {
  host: string;
  version: string;
  mirror_open: boolean;
  agents?: Record<string, { starts?: boolean; models?: Choice[]; efforts?: Choice[] }>;
};
