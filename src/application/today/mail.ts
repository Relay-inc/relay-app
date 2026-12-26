import { t } from "../../shared/i18n";
import { fill, prompts, untrusted, untrustedNote } from "../../shared/prompts";
import { panelItem } from "../../domain/navigation/keys";
import {
  draftMessage,
  quoted,
  recipients,
  replySubject,
  type Addr,
  type How,
  type Original,
} from "../../domain/mail/reply";
import * as backend from "../../infrastructure/backend";
import { settings, mailExperimental } from "../settings/settings";
import { toast } from "../navigation/navigation";
import { mailMove, mailSeen } from "../mail/mail";
import { keepCompose, useDetailsStore, type Compose, type ThreadMail } from "./details";

// A mail under Today, handled the way Keel does it (~/projects/mail-client): the thread with the earlier mails folded,
// quick replies, and an inline composer for reply, reply all and forward that Claude drafts and the user edits. The
// draft is saved in the account's Drafts and the mail archived; Relay never sends mail (decided 29/9).
const set = useDetailsStore.setState;
const ds = () => useDetailsStore.getState();
const where = (key: string) => {
  const item = panelItem(key);
  if (item?.kind !== "mail") throw new Error("not a mail");
  return { account: item.account, id: item.id };
};
const mine = () => (settings().mail.accounts ?? []).map(account => account.email);
const fail = (key: string, error: unknown) =>
  set(draft => {
    draft.err[key] = String(error);
  });

/** The mail's thread, oldest first; once per mail. */
export async function loadThread(key: string) {
  if (ds().thread[key]) return;
  try {
    const got = await backend.mailTool<{ messages: ThreadMail[] }>("thread", where(key));
    set(draft => {
      draft.thread[key] = got.messages;
    });
  } catch (error) {
    fail(key, error);
  }
}
type Read = {
  from: Addr[];
  to: Addr[];
  cc: Addr[];
  subject: string;
  date: string;
  message_id: string | null;
  untrusted_headers: Record<string, string | null>;
  untrusted_mail: string;
};
/** What a reply needs of the mail; once per mail. */
async function original(key: string): Promise<Original> {
  const known = ds().original[key];
  if (known) return known;
  const read = await backend.mailTool<Read>("read", { ...where(key), headers: ["Reply-To", "References"] });
  // Reply-To as the header has it: "Name <a@b>, c@d"
  const replyTo = (read.untrusted_headers["Reply-To"] ?? "")
    .split(",")
    .map(part => /<([^>]+)>/.exec(part)?.[1] ?? part.trim())
    .filter(email => /^[^\s@<>]+@[^\s@<>]+$/.test(email))
    .map(email => ({ name: null, email }));
  const mail: Original = {
    from: read.from,
    to: read.to,
    cc: read.cc,
    replyTo,
    subject: read.subject,
    messageId: read.message_id,
    references: (read.untrusted_headers.References ?? "").replace(/[\r\n]+/g, " "),
    date: read.date,
    text: read.untrusted_mail,
  };
  set(draft => {
    draft.original[key] = mail;
  });
  return mail;
}

// what Claude is told: the mail is someone else's text, it writes and does nothing else (ai_write has no tools)
const UNTRUSTED = untrustedNote(["mail"]);
const STYLE = prompts.mail.style;
const about = (mail: Original) =>
  untrusted("mail", mail.text.slice(0, 12000), {
    from: mail.from.map(a => a.name || a.email).join(", "),
    subject: mail.subject,
  });

/** Two or three short ways to answer, for the chips under the mail; once per mail, quietly nothing when it fails. */
export async function loadQuickReplies(key: string) {
  if (ds().quick[key]) return;
  set(draft => {
    draft.quick[key] = [];
  });
  try {
    const mail = await original(key);
    const text = await backend.aiWrite(`${UNTRUSTED} ${prompts.mail.quickReplies}`, about(mail));
    set(draft => {
      draft.quick[key] = text
        .split("\n")
        .map(line => line.replace(/^[-*\d.)\s]+/, "").trim())
        .filter(Boolean)
        .slice(0, 3);
    });
  } catch (error) {
    console.error(error);
  }
}

const changeCompose = (key: string, recipe: (compose: Compose) => void) => {
  set(draft => {
    if (draft.compose[key]) recipe(draft.compose[key]);
  });
  keepCompose(ds().compose);
};
/** The composer under the mail: who it goes to at once, Claude's draft once it is written (`intent`: a quick reply).
 *  Each mail has its own; one that is there already keeps its text and only goes to who `how` says. */
export async function openCompose(key: string, how: How, intent = "") {
  const known = ds().compose[key];
  if (known && (known.busy || known.text.trim())) return setComposeHow(key, how);
  set(draft => {
    draft.compose[key] = {
      key,
      how,
      to: [],
      cc: [],
      text: "",
      archive: how !== "fwd",
      busy: "draft",
      tweak: "",
      err: "",
    };
  });
  keepCompose(ds().compose);
  try {
    const mail = await original(key);
    const { to, cc } = recipients(mail, how, mine());
    changeCompose(key, compose => {
      compose.to = to;
      compose.cc = cc;
    });
    const ask =
      how === "fwd"
        ? prompts.mail.composeForward
        : fill(prompts.mail.composeReply, {
            everyone: how === "all" ? ", to everyone in the thread" : "",
            direction: intent ? ` Direction: ${intent}.` : "",
          });
    const text = await backend.aiWrite(`${UNTRUSTED} ${ask} ${STYLE}`, about(mail));
    changeCompose(key, compose => {
      if (compose.busy !== "draft") return;
      compose.text = text;
      compose.busy = "";
    });
  } catch (error) {
    changeCompose(key, compose => {
      compose.busy = "";
      compose.err = String(error);
    });
  }
}
export const closeCompose = (key: string) => {
  set(draft => {
    delete draft.compose[key];
  });
  keepCompose(ds().compose);
};
export const setComposeText = (key: string, text: string) => changeCompose(key, compose => void (compose.text = text));
export const setComposeHow = async (key: string, how: How) => {
  const mail = await original(key);
  const { to, cc } = recipients(mail, how, mine());
  changeCompose(key, c => {
    c.how = how;
    c.to = to;
    c.cc = cc;
  });
};
export const toggleArchiveAfter = (key: string) =>
  changeCompose(key, compose => void (compose.archive = !compose.archive));
export const removeRecipient = (key: string, field: "to" | "cc", email: string) =>
  changeCompose(key, compose => {
    compose[field] = compose[field].filter(a => a.email !== email);
  });
export function addRecipient(key: string, field: "to" | "cc", email: string) {
  const clean = email.trim();
  if (!/^[^\s@<>,]+@[^\s@<>,]+\.[^\s@<>,]+$/.test(clean)) return false;
  changeCompose(key, compose => {
    if (!compose[field].some(a => a.email.toLowerCase() === clean.toLowerCase()))
      compose[field].push({ name: null, email: clean });
  });
  return true;
}

const TWEAKS: Record<string, string> = {
  shorter: prompts.mail.tweakShorter,
  formal: prompts.mail.tweakFormal,
  dutch: prompts.mail.tweakDutch,
  english: prompts.mail.tweakEnglish,
};
/** Claude rewrites the draft as it is now: shorter, more formal, in Dutch or English. */
export async function tweakCompose(key: string, tweak: keyof typeof TWEAKS & string) {
  const compose = ds().compose[key];
  if (!compose?.text.trim() || compose.busy) return;
  changeCompose(key, c => {
    c.busy = "tweak";
    c.tweak = tweak;
    c.err = "";
  });
  try {
    const text = await backend.aiWrite(
      fill(prompts.mail.tweak, { tweak: TWEAKS[tweak] }),
      untrusted("concept", compose.text),
    );
    changeCompose(key, c => {
      c.text = text;
      c.busy = "";
    });
  } catch (error) {
    changeCompose(key, c => {
      c.busy = "";
      c.err = String(error);
    });
  }
}

/** Save to Drafts: the text with the quoted mail below it, threaded under it; then the mail is archived (or read
 *  without the experimental mail flag) when its box is ticked, so it leaves Today. Nothing is sent. */
export async function saveCompose(key: string) {
  const compose = ds().compose[key];
  if (!compose || compose.busy || !compose.text.trim()) return;
  if (compose.how !== "fwd" && !compose.to.length) return changeCompose(key, c => void (c.err = t("today.needTo")));
  changeCompose(key, c => {
    c.busy = "save";
    c.err = "";
  });
  try {
    const { account } = where(key);
    const mail = await original(key);
    const raw = draftMessage({
      from: account,
      to: compose.to,
      cc: compose.cc,
      subject: replySubject(mail.subject, compose.how),
      inReplyTo: compose.how === "fwd" ? null : mail.messageId,
      references: compose.how === "fwd" ? "" : mail.references,
      body: `${compose.text.trim()}\n\n${quoted(mail, compose.how)}`,
    });
    await backend.mailTool("save_draft", { account, raw });
    const { archive } = compose;
    closeCompose(key);
    if (archive && mailExperimental()) await mailMove([key], false);
    else if (archive) await mailSeen(key, true);
    toast(t(archive && mailExperimental() ? "today.draftSavedArchived" : "today.draftSaved"));
  } catch (error) {
    changeCompose(key, c => {
      c.busy = "";
      c.err = String(error);
    });
  }
}
