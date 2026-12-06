// The phone's Capture sheet: what you dictated, typed or photographed, and where it goes. Nothing but a conversation
// can be started from the phone yet (`relay` actions and the vault's Inbox are not reachable), so every choice but
// "Start agent" is an instruction to an agent. All the templates are here.

export type CaptureTarget = "agent" | "inbox" | "reminder" | "ticket";
export const TARGETS: CaptureTarget[] = ["agent", "inbox", "reminder", "ticket"];

// Written for the agent, so always English. The note itself follows the instruction.
const INSTRUCTION: Record<Exclude<CaptureTarget, "agent">, string> = {
  inbox: "Save this as a note in the vault's Inbox folder, with my words as they are. Don't do anything else with it.",
  reminder:
    "Add this as a reminder. If I say when (a date or a time), use it as the reminder's date; if I don't, leave it without one. Don't do anything else with it.",
  ticket:
    "Shape this into a ticket: the problem, a rough solution, acceptance criteria. Say which project it belongs to if I name one, and ask me if you can't tell. Don't build anything.",
};

/** The first message: the instruction for the choice (none for Start agent: the words are the task), the words, then
 *  where the photos are on the machine (`paths`, one per photo in order). */
export function captureMessage(target: CaptureTarget, text: string, paths: string[]) {
  const parts = [target === "agent" ? "" : INSTRUCTION[target], text.trim()];
  if (paths.length)
    parts.push(
      `Photos from my phone, in the vault; look at them with your tools:\n${paths.map(p => `- ${p}`).join("\n")}`,
    );
  return parts.filter(Boolean).join("\n\n");
}

/** Something to send: words or at least one photo. */
export const canCapture = (text: string, photos: number) => !!text.trim() || photos > 0;
