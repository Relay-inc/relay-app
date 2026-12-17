// The Desk in voice mode (beta): a few spoken commands Relay handles itself instead of sending them to the agent:
// "what's waiting?" and "switch to <conversation>". Pure; application/mobile/voice-mode.ts says the answers.
// shortcut: fixed phrases in English and Dutch, not an agent that understands any wording; a Desk agent on the server is
// the upgrade if these turn out too rigid.
import type { Pending } from "../conversations/types";

export type DeskCommand = { kind: "waiting" } | { kind: "switch"; name: string };

const clean = (text: string) =>
  text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s']/gu, " ")
    .replace(/\s+/g, " ")
    .trim();

const WAITING =
  /^(hey relay )?(what'?s waiting|what is waiting|what needs me|what needs my attention|anything for me|wat wacht er|wat wacht|wat moet ik doen)$/;
const SWITCH =
  /^(hey relay )?(switch to|go to|talk to|open the conversation|ga naar|wissel naar|praat met|open het gesprek) (.+)$/;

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
