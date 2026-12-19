// The Desk in voice mode (beta): a few spoken commands Relay handles itself instead of sending them to the agent:
// "what's waiting?" and "switch to <conversation>". Pure; application/mobile/voice-mode.ts says the answers.
// The fixed phrases answer at once; anything else said after "hey relay" goes to the Desk agent, a hidden Claude
// conversation on the server that gets the state of every conversation with each question (deskPrompt) and answers
// in a spoken sentence or two, ending with "SWITCH <n>" to move voice mode (deskReply).
// relay-server starts a conversation keyed DESK_PREFIX bare (no tools, MCP servers or settings, a folder of its own).
import type { Pending } from "../conversations/types";

export type DeskCommand = { kind: "waiting" } | { kind: "switch"; name: string };

const clean = (text: string) =>
  text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s']/gu, " ")
    .replace(/\s+/g, " ")
    .trim();

const WAITING =
  /^(hey (?:relay|riley|reilly|rely|relais|re lay) )?(what'?s waiting|what is waiting|what needs me|what needs my attention|anything for me|wat wacht er|wat wacht|wat moet ik doen)$/;
const SWITCH =
  /^(hey (?:relay|riley|reilly|rely|relais|re lay) )?(switch to|go to|talk to|open the conversation|ga naar|wissel naar|praat met|open het gesprek) (.+)$/;

/** A Desk command in what was said, or null when it goes to the agent. */
export function deskCommand(said: string): DeskCommand | null {
  const text = clean(said);
  if (WAITING.test(text)) return { kind: "waiting" };
  const name = SWITCH.exec(text)?.[3]
    ?.replace(/^(the|de|het|about|over) /, "")
    .replace(/ (conversation|gesprek)$/, "");
  return name ? { kind: "switch", name } : null;
}

/** The conversation a spoken name means: the title sharing most words with it (a word counts when either starts with
 *  the other, so "billing" finds "Billing sync double balances"); null when none shares a word, or two tie. */
export function matchConversation(name: string, rows: readonly { key: string; title: string }[]): string | null {
  const words = clean(name).split(" ").filter(Boolean);
  let best: string | null = null;
  let bestScore = 0;
  let tie = false;
  for (const row of rows) {
    const title = clean(row.title).split(" ");
    const score = words.filter(word =>
      title.some(t => t.startsWith(word) || (t.length > 2 && word.startsWith(t))),
    ).length;
    if (score > bestScore) [best, bestScore, tie] = [row.key, score, false];
    else if (score && score === bestScore) tie = true;
  }
  return tie ? null : best;
}

/** What a waiting card wants, as a few words to say: its question, a plan, a command or a tool. */
export function cardWants(card: Pick<Pending, "tool_name" | "input">): {
  kind: "asks" | "plan" | "runs" | "uses";
  what: string;
} {
  const question = card.input.questions?.[0]?.question;
  if (question) return { kind: "asks", what: String(question) };
  if (card.tool_name === "ExitPlanMode") return { kind: "plan", what: "" };
  if (card.tool_name === "Bash") return { kind: "runs", what: "" };
  return { kind: "uses", what: card.tool_name };
}

/** The Desk agent's conversations start with this: the phone hides them from its list. */
export const DESK_PREFIX = "c:desk-";

// "relay" as phone speech recognition often hears it ("really" left out: "hey really…" can be meant for the agent)
const ADDRESS = /^hey,? (relay|riley|reilly|rely|relais|re-?lay)\b[\s,.:!?]*/i;

/** What was said to the Desk agent: the words after "hey relay", or null when it was not said to the Desk. */
export function deskAddress(said: string): string | null {
  const text = said.trim();
  if (!ADDRESS.test(text)) return null;
  return text.replace(ADDRESS, "").trim() || null;
}

/** One conversation as the Desk agent hears of it. */
export type DeskRow = { title: string; busy: boolean; current: boolean; waits: string; recap: string };

/** The message to the Desk agent: how to answer, the conversations numbered from 1, and what was said. */
export function deskPrompt(said: string, rows: readonly DeskRow[]): string {
  const lines = rows.map((row, i) =>
    [
      `${i + 1}. ${row.title}`,
      row.current ? " (voice mode is here)" : "",
      row.busy ? " · working" : " · idle",
      row.waits ? ` · waits on the user: ${row.waits}` : "",
      row.recap ? ` · last turn: ${row.recap}` : "",
    ].join(""),
  );
  return [
    "[Relay] You are Relay's Desk. The user talks to you by voice, hands-free (driving, cycling, walking), and hears",
    "your answer read aloud. Answer in one or two short spoken sentences: no markdown, no lists, no file paths. Use only",
    "the state below and run no tools. Answer in the language the user spoke. To move the user to a conversation, end",
    "with a line of its own: SWITCH <number>.",
    "",
    "Conversations:",
    ...(lines.length ? lines : ["(none)"]),
    "",
    `The user said: ${said}`,
  ].join("\n");
}

/** The Desk agent's answer: what to say, and the conversation (index into the rows) to move to, or null. */
export function deskReply(text: string, count: number): { say: string; to: number | null } {
  const found = /^\s*SWITCH:?\s*(\d+)\s*$/im.exec(text);
  const n = found ? Number(found[1]) : 0;
  const say = text.replace(/^\s*SWITCH:?\s*\d+\s*$/gim, "").trim();
  return { say, to: n >= 1 && n <= count ? n - 1 : null };
}
