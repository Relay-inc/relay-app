import { VIEW, isTerminal } from "../navigation/keys.ts";
import type { ConversationsState, DraftsState } from "./state";
import type { Chat, Img } from "./types";
import { withFiles } from "./files.ts";

/** What sending does, decided before anything changes. `take`: what is typed leaves the composer, which it only does
 *  once the text really goes (a turn running outside the app keeps it typed). */
type SendPlan =
  | { kind: "nothing" } // nothing to send, or the waiting view
  | { kind: "fork"; text: string; take: boolean } // a terminal session: forked into an app conversation, then sent
  | { kind: "wait-outside"; key: string } // a turn runs in a process outside the app: a second one would fork the transcript
  | { kind: "btw"; key: string; question: string; take: boolean } // `/btw <question>`: a side question, never a message
  | { kind: "send"; key: string; text: string; take: boolean };

/** The question of `/btw <question>`, null for any other text. */
export const btwQuestion = (text: string) => /^\/btw\s+(\S[\s\S]*)$/.exec(text.trim())?.[1] ?? null;

/** `forced` text, or what is typed in the open conversation (`selected`) with its images and files; `to` a conversation
 *  that is not open (Cmd-K) with `toImages` attachments of its own. `aside`: the conversation's agent takes `/btw`. */
export function planSend(
  state: Pick<DraftsState, "typed"> & { attached: Img[]; files: string[] } & Pick<ConversationsState, "outside">,
  selected: string,
  forced?: string,
  to?: string,
  toImages = 0,
  aside = false,
): SendPlan {
  const fromComposer = forced === undefined;
  const text = forced ?? (state.typed[selected] ?? "").trim();
  const take = fromComposer && !!text;
  if ((!text && !(to ? toImages : state.attached.length + state.files.length)) || (!to && selected === VIEW.wait))
    return { kind: "nothing" };
  if (!to && isTerminal(selected)) return { kind: "fork", text, take };
  const key = to ?? selected;
  if (key in state.outside) return { kind: "wait-outside", key };
  const question = aside && !to ? btwQuestion(text) : null;
  if (question) return { kind: "btw", key, question, take };
  return { kind: "send", key, text, take };
}

/** What the agent gets for `text`: a mail or card to read in front (`tookMail`), and the project to tell it about with
 *  the first message and again after a move (`told` with its `context`; the backend puts the project line in front,
 *  agent_core::envelope), and whether the history of the conversation it goes on from comes along (`handoff`). A slash
 *  command must stay at the start: these wait for the next ordinary message. */
export function outgoing(
  conversation: Pick<Chat, "project" | "told" | "mail" | "handoff"> | undefined,
  text: string,
  contextOf: (project: string) => string | undefined,
) {
  if (/^\/\S+/.test(text)) return { sent: text, told: "", context: "", tookMail: false, handoff: false };
  const name = conversation?.project;
  const told = name && conversation.told !== name ? name : "";
  const context = (told && contextOf(told)) || "";
  const mail = conversation?.mail;
  return {
    sent: mail ? `${mail}\n\n${text}` : text,
    told,
    context,
    tookMail: !!mail,
    handoff: !!conversation?.handoff,
  };
}
/** Commands that take no attachments (the agent's `textOnly`), refused before they reach the agent. */
export const refusesImages = (textOnly: string[], text: string) => {
  const command = /^\/(\S+)/.exec(text)?.[1];
  return !!command && textOnly.includes(command);
};

/** What goes to the backend for one message, for every agent alike: the attached files, notes included, follow the
 *  text as their paths, which the agent reads (nothing of them is inlined). */
export function sendRequest(i: {
  key: string;
  sent: string;
  files: string[];
  images: Img[];
  name: string;
  conversation: Pick<Chat, "fork" | "fromMail" | "project" | "vault"> | undefined;
  model: string;
  effort: string;
  provider: string;
  machine: string | null;
  told: string;
  context: string;
}) {
  const { conversation } = i;
  return {
    project: i.key,
    text: withFiles(i.sent, i.files),
    images: i.images.map(image => ({ media_type: image.mt, data: image.data })),
    name: i.name,
    fork: conversation?.fork ?? null,
    mail: !!conversation?.fromMail,
    model: i.model,
    effort: i.effort,
    provider: i.provider,
    machine: i.machine,
    told: i.told || null,
    about: conversation?.project ?? null,
    context: i.context || null,
    // the vault picked for a general conversation, a project's runs in its project's vault
    vault: (!conversation?.project && conversation?.vault) || null,
  };
}
