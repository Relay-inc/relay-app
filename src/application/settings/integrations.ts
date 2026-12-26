import { pt, t, tn } from "../../shared/i18n";
import { PROVIDERS } from "../../shared/plugins";
import type { BoardProvider } from "../../domain/board/types";
import {
  NO_MAIL_DRAFT,
  type BoardForm,
  type IntegrationConfig,
  type MailAcct,
  type MailCfg,
  type MailNew,
  type Message,
  type Settings,
} from "../../domain/settings/types";
import { droppedPasswords } from "../../domain/settings/mail";
import * as backend from "../../infrastructure/backend";
import { ctxOf } from "../board/ctx";
import { checkCloudbuild } from "./cloudbuild";
import { notionWorkspaces } from "./notion";
import { save, store } from "./window";
import { useSettingsStore, type SettingsState } from "./store";

// Settings › Integrations: every integration is listed (the board providers, GitHub, Buddy, Cloud Build, Aikido, Mail, Calendar) and its page
// is on the right. On means in the sidebar (Calendar: under Today); Disconnect switches it off and, when asked, empties
// its keychain entries, Connect switches it on again. The state lives here, so it survives picking another one. That includes what is typed (the board form,
// the GitHub owners, the mail add fields): kept as typed, read and emptied by the save use cases.
const st = () => useSettingsStore.getState();
const current = () => st().settings;
type Integrations = SettingsState["integrations"];
const change = (recipe: (draft: Integrations) => void) =>
  useSettingsStore.setState(draft => {
    recipe(draft.integrations);
  });
const fail = (error: unknown): Message => ({ text: String(error), ok: false });

/** When the page is first shown: which providers have a token, and GitHub's login. */
export async function loadIntegrations() {
  // Buddy and Aikido are no boards, but their secrets sit in the keychain the same way (packages/integration-buddy, -aikido)
  const entries = await Promise.all(
    [...PROVIDERS.map(provider => provider.id), "buddy", "aikido", "notion"].map(
      async id => [id, await backend.integrationHasToken(id).catch(() => false)] as const,
    ),
  );
  change(draft => {
    draft.tokens = Object.fromEntries(entries);
    draft.loaded = true;
  });
  checkGithub();
  checkCloudbuild();
}
/** Whether each provider can take its credentials from Claude Code, asked once when the page shows. */
export function askMcp() {
  if (st().integrations.mcpAsked) return;
  change(draft => {
    draft.mcpAsked = true;
  });
  for (const provider of PROVIDERS)
    backend
      .integrationMcp(provider.id)
      .catch(() => ({ supported: false, found: false }))
      .then(mcp =>
        change(draft => {
          draft.mcp[provider.id] = mcp;
        }),
      );
}

/** An integration on or off: on for the sidebar, its settings and keychain entries stay. */
export async function switchIntegration(id: string, on: boolean) {
  const next = structuredClone(current());
  if (id === "github") next.github.on = on;
  else if (id === "mail") next.mail = { ...next.mail, on };
  else if (id === "calendar") next.calendar = { ...next.calendar, on };
  else next.integrations[id] = { ...next.integrations[id], on };
  try {
    await store(next);
    change(draft => {
      if (id === "mail") draft.mail.edit.on = on;
      draft.listMessage = null;
    });
  } catch (error) {
    change(draft => {
      draft.listMessage = fail(error);
    });
  }
}

/** Disconnect: off, as Remove was, and with `forget` the secrets out of the keychain (a board's or Buddy's token, Aikido's client, Mail's
 *  passwords, Calendar's iCal addresses; GitHub and Cloud Build have none). A failing delete leaves it connected. */
export async function disconnectIntegration(id: string, forget: boolean) {
  try {
    if (forget) await forgetSecrets(id);
  } catch (error) {
    return change(draft => {
      draft.listMessage = fail(error);
    });
  }
  await switchIntegration(id, false);
}
async function forgetSecrets(id: string) {
  const provider = PROVIDERS.find(x => x.id === id);
  if (provider) return clearBoard(provider);
  if (id === "notion") {
    // one token per workspace (src-tauri/src/notion.rs); the list itself stays, so Connect brings them back once added again
    for (const w of notionWorkspaces()) await backend.notionRemove(w.id);
    change(draft => {
      draft.tokens.notion = false;
    });
  } else if (id === "buddy" || id === "aikido") {
    // without an account "" empties every secret of the provider (Aikido: client ID and secret)
    await backend.integrationToken(id, "");
    change(draft => {
      draft.tokens[id] = false;
    });
  } else if (id === "mail")
    // only the passwords the app keeps itself (guided accounts, service relay-mail)
    await backend.mailForget(
      st()
        .integrations.mail.edit.accounts.filter(account => account.keychain_service === "relay-mail")
        .map(account => account.email),
    );
  else if (id === "calendar") for (const feed of feeds()) await backend.calendarConnect(feed.email, ""); // an empty address empties its entry
}

// ---------- the board providers
/** Set up: every secret in the keychain and every field that is not optional. */
export const boardSetUp = (provider: BoardProvider, settings: Settings = current()) =>
  !!st().integrations.tokens[provider.id] &&
  provider.settings.fields.every(
    field => field.optional || field.secret || settings.integrations[provider.id]?.[field.key],
  );
export const isBoardOn = (provider: BoardProvider) => {
  const on = current().integrations[provider.id]?.on;
  return on === true || (on === undefined && boardSetUp(provider));
};
const said = (provider: BoardProvider, message: Message) =>
  change(draft => {
    draft.messages[provider.id] = message;
  });
/** A board form field as typed (BoardForm ids). */
export const setBoardField = (id: string, value: string | boolean) =>
  change(draft => {
    draft.form[id] = value;
  });
/** A form value as text: what was typed, else the fallback (a checkbox's value is not text). */
export const formText = (form: BoardForm, id: string, fallback: unknown = "") => {
  const value = form[id];
  return typeof value === "string" ? value : String(fallback ?? "");
};
// what the form holds for this provider, as the config to save and the secrets to put in the keychain
function readForm(provider: BoardProvider, form: BoardForm) {
  const config: IntegrationConfig = { ...current().integrations[provider.id], on: true };
  const secrets: Record<string, string> = { token: formText(form, `tok-${provider.id}`).trim() };
  for (const field of provider.settings.fields) {
    const id = `f-${provider.id}-${field.key}`;
    if (field.check) config[field.key] = !!(form[id] ?? config[field.key]);
    else if (field.secret) secrets[field.key] = formText(form, id).trim();
    else config[field.key] = formText(form, id, config[field.key]).trim();
  }
  return { config, secrets };
}
// saves the token and the config, then one call to the provider to show they work together. Whether it was saved
async function saveBoard(provider: BoardProvider, config: IntegrationConfig, secrets: Record<string, string> = {}) {
  try {
    for (const [account, token] of Object.entries(secrets)) {
      if (token) await backend.integrationToken(provider.id, token, account);
    }
    const hasToken = await backend.integrationHasToken(provider.id);
    change(draft => {
      draft.tokens[provider.id] = hasToken;
    });
    await store({ ...current(), integrations: { ...current().integrations, [provider.id]: config } });
  } catch (error) {
    said(provider, fail(error));
    return false;
  }
  try {
    said(provider, { text: await provider.settings.test(ctxOf(provider, current().integrations)), ok: true });
  } catch (error) {
    said(provider, fail(error));
  }
  return true;
}
/** Save the provider's form. Afterwards the form shows what is stored: the secrets are emptied, the rest follows the
 *  saved config. Secrets the provider refuses as typed stay, with the reason, and so does all of it when saving fails. */
export async function saveBoardForm(provider: BoardProvider) {
  const { config, secrets } = readForm(provider, st().integrations.form);
  const wrong = provider.settings.check?.(secrets);
  if (wrong) return said(provider, { text: pt(provider, wrong), ok: false });
  said(provider, { text: t("int.busy"), ok: true });
  if (!(await saveBoard(provider, config, secrets))) return;
  change(draft => {
    for (const id of Object.keys(draft.form))
      if (id === `tok-${provider.id}` || id.startsWith(`f-${provider.id}-`)) delete draft.form[id];
  });
}
/** Token and config from elsewhere (Productive: Claude Code's MCP config). */
export async function importBoard(provider: BoardProvider) {
  try {
    const imported = await backend.integrationImport(provider.id);
    await saveBoard(provider, { ...current().integrations[provider.id], ...imported });
  } catch (error) {
    said(provider, fail(error));
  }
}
export async function clearBoard(provider: BoardProvider) {
  await backend.integrationToken(provider.id, "");
  change(draft => {
    draft.tokens[provider.id] = false;
    draft.messages[provider.id] = { text: t("int.cleared"), ok: true };
  });
}

// ---------- GitHub: no token of our own, the app uses gh's login. The status is the account gh is signed in with
export async function checkGithub() {
  change(draft => {
    draft.github.login = "";
    draft.github.error = "";
  });
  try {
    const login = await backend.githubStatus();
    change(draft => {
      draft.github.login = login;
    });
  } catch (error) {
    change(draft => {
      draft.github.error = String(error);
    });
  }
}
/** The owners as typed; null shows the saved ones. */
export const setGithubOwners = (owners: string | null) =>
  change(draft => {
    draft.github.owners = owners;
  });
/** The owners whose PRs are listed, as typed. Once saved, the field shows the saved ones again. */
export async function saveGithub() {
  const owners = (st().integrations.github.owners ?? current().github.owners).trim();
  try {
    await store({ ...current(), github: { ...current().github, owners } });
    change(draft => {
      draft.github.owners = null;
      draft.github.message = { text: t("set.saved"), ok: true };
    });
  } catch (error) {
    change(draft => {
      draft.github.message = fail(error);
    });
  }
}

// ---------- Mail: the accounts as edited (`mail.edit`), saved with Save or at once when an account is added
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
/** A mail add field as typed. */
export const setMailDraft = (key: keyof MailNew, value: string) =>
  change(draft => {
    draft.mail.draft[key] = value;
  });
const loadMail = () =>
  change(draft => {
    const mail = current().mail;
    draft.mail.edit = { ...mail, accounts: mail?.accounts ?? [] };
  });
const mailSaid = (message: Message | null) =>
  change(draft => {
    draft.mail.message = message;
  });
export const setMailAccount = (email: string) =>
  change(draft => {
    draft.mail.edit.account = email;
  });
/** Archive, delete, Inbox/Other and bulk actions (Settings › Labs): saved at once, the mail form's copy follows. */
export const saveMailExperimental = (experimental: boolean) =>
  save({ ...current(), mail: { ...current().mail, experimental } });
export const dropMailAccount = (account: MailAcct) =>
  change(draft => {
    delete draft.mail.tests[account.email];
    draft.mail.edit.accounts = draft.mail.edit.accounts.filter(x => x.email !== account.email);
    if (draft.mail.edit.account === account.email) draft.mail.edit.account = "";
  });
// the mail settings saved, then the passwords of the accounts that went out of the keychain: a refused save removes none
async function storeMail(mail: MailCfg) {
  const gone = droppedPasswords(current().mail?.accounts ?? [], mail.accounts);
  await store({ ...current(), mail });
  if (gone.length) await backend.mailForget(gone);
  loadMail();
}
// add an account that passed its test and save at once, so nothing is left half set up; the add fields empty
async function keep(account: MailAcct, testResult: string) {
  const edit = st().integrations.mail.edit;
  const others = edit.accounts.filter(x => x.email.toLowerCase() !== account.email.toLowerCase());
  await storeMail({ ...edit, accounts: [...others, account], on: true });
  change(draft => {
    draft.mail.tests[account.email] = { text: testResult, ok: true };
    draft.mail.draft = { ...NO_MAIL_DRAFT };
  });
  mailSaid({ text: t("mail.connected", { email: account.email, n: (testResult.match(/\d+/) || ["?"])[0] }), ok: true });
}
// "connect" and "advanced" both end here: busy while the step runs, the error shown when it fails. Resolves to
// whether the account was added.
async function runStep(step: "connect" | "advanced", work: () => Promise<void>) {
  change(draft => {
    draft.mail.busy = step;
  });
  mailSaid(null);
  let added = true;
  try {
    await work();
  } catch (error) {
    mailSaid(fail(error));
    added = false;
  }
  change(draft => {
    draft.mail.busy = "";
  });
  return added;
}
/** Reconnect a saved account: the add fields start from its address and server, the password is typed again. A
 *  connect that works replaces the account, `keep` matches on the address. */
export const reconnectMail = (account: MailAcct) =>
  change(draft => {
    draft.mail.draft = {
      ...NO_MAIL_DRAFT,
      email: account.email,
      host: account.host ?? "",
      port: String(account.port ?? 993),
    };
    draft.mail.message = null;
  });
/** A new add step starts without the last try's message. */
export const clearMailMessage = () => mailSaid(null);
/** Connect with the typed address and app password (Gmail), or a password and server (`imap`): the backend stores the
 *  password in the keychain and tests the login. The password field empties after every attempt; an address refused
 *  before trying keeps both. Resolves to whether the account was added. */
export async function connectMail(imap: boolean) {
  const typed = st().integrations.mail.draft;
  if (!EMAIL.test(typed.email.trim())) {
    mailSaid({ text: t("mail.invalid"), ok: false });
    return false;
  }
  const added = await runStep("connect", async () => {
    const server = imap ? { host: typed.host.trim(), port: Number(typed.port) || 993 } : undefined;
    const connected = await backend.mailConnect(typed.email, typed.password, server);
    await keep(connected.account, connected.result);
  });
  setMailDraft("password", "");
  return added;
}
/** Add the typed account whose password already sits in the keychain. Resolves to whether it was added. */
export async function addMailAccount() {
  const typed = st().integrations.mail.draft;
  const host = typed.host.trim();
  const account: MailAcct = {
    email: typed.email.trim(),
    keychain_service: typed.keychain_service.trim(),
    keychain_account: typed.keychain_account.trim(),
    ...(host ? { host, port: Number(typed.port) || 993 } : {}),
  };
  if (!EMAIL.test(account.email) || !account.keychain_service || !account.keychain_account) {
    mailSaid({ text: t("mail.invalid"), ok: false });
    return false;
  }
  return runStep("advanced", async () => keep(account, await backend.mailTest(account)));
}
export async function testMail(account: MailAcct) {
  change(draft => {
    draft.mail.tests[account.email] = "busy";
  });
  let result: Message;
  try {
    result = { text: await backend.mailTest(account), ok: true };
  } catch (error) {
    result = fail(error);
  }
  change(draft => {
    draft.mail.tests[account.email] = result;
  });
}
export async function saveMail() {
  try {
    await storeMail(st().integrations.mail.edit);
    mailSaid({ text: t("set.saved"), ok: true });
  } catch (error) {
    mailSaid(fail(error));
  }
}

// ---------- Calendar: per calendar its email in the settings, its secret iCal address in the keychain
const calendarSaid = (message: Message | null) =>
  change(draft => {
    draft.calendar.message = message;
  });
export const clearCalendarMessage = () => calendarSaid(null);
const feeds = () => current().calendar?.feeds ?? [];
const saveCalendarFeeds = async (list: { email: string }[], on: boolean) =>
  await store({ ...current(), calendar: { on, feeds: list } });
/** Add a calendar: the backend tries the address, keeps it in the keychain and counts the meetings; only then the email
 *  goes in the settings. Resolves to whether it was added. */
export async function connectCalendar(typed: string, url: string) {
  const email = typed.toLowerCase(); // the backend keeps the keychain entry under the email in lower case
  change(draft => {
    draft.calendar.busy = true;
  });
  calendarSaid(null);
  let added = true;
  try {
    const count = await backend.calendarConnect(email, url);
    const others = feeds().filter(feed => feed.email.toLowerCase() !== email);
    await saveCalendarFeeds([...others, { email }], true);
    calendarSaid({ text: tn("cal.connected", count, { email }), ok: true });
  } catch (error) {
    calendarSaid(fail(error));
    added = false;
  }
  change(draft => {
    draft.calendar.busy = false;
  });
  return added;
}
export async function dropCalendar(email: string) {
  try {
    await backend.calendarConnect(email, ""); // an empty address removes it from the keychain
    // a calendar that goes never switches a disconnected Calendar on again
    await saveCalendarFeeds(
      feeds().filter(feed => feed.email !== email),
      !!current().calendar?.on,
    );
    calendarSaid(null);
  } catch (error) {
    calendarSaid(fail(error));
  }
}
