import { t } from "../../shared/i18n";
import type { OrgConvertCheck, SharedRole, TeamOverview, TeamSlackBot, TeamSso } from "../../domain/settings/types";
import { refusedLogin } from "../../domain/settings/servers";
import * as backend from "../../infrastructure/backend";
import { reload, run } from "./shared-vaults";
import { agentUpdateText } from "./machines-page";
import { loadServerLogins } from "./server-login";
import { useSettingsStore, type SettingsState } from "./store";

// Team servers, on Organisations and servers (servers.ts), (src-tauri/src/team.rs, docs/workspaces.md, Teams): log in,
// an account's workspaces with Sync here…, members and invites by email, and for an organisation admin the accounts,
// workspaces and sign-in of the server. Busy and messages go under "team:<fp>" (shared-vaults.ts `run`).
type Team = SettingsState["team"];
const change = (recipe: (draft: Team) => void) => useSettingsStore.setState(draft => recipe(draft.team));
const key = (fp: string) => `team:${fp}`;

export const editTeamLink = (link: string) => change(draft => void (draft.link = link));

/** Log in with the typed link: an invite in it, or the server's provider in the browser. The server's fingerprint
 *  when it worked, else "" (the error shows under "team"). */
export async function loginTeam() {
  const link = useSettingsStore.getState().team.link.trim();
  const ok = await run("team", async () => {
    // a server that lets no new device in says so in the handshake only: why, in words, instead of the TLS alert
    await backend.teamLogin(link).catch((error: unknown) => {
      const why = refusedLogin(String(error), link);
      throw why ? t(why) : error;
    });
    await reload();
  });
  if (ok) change(draft => void (draft.link = ""));
  for (const t of useSettingsStore.getState().settings.teams ?? []) void loadTeam(t.fp);
  // the link names the server's fingerprint
  return ok ? (useSettingsStore.getState().settings.teams?.find(x => link.includes(`fp=${x.fp}`))?.fp ?? "") : "";
}
export const cancelSignIn = () => void backend.ssoCancel();

/** Team server `fp`'s account and workspaces read again (and for an organisation admin the overview). */
export async function loadTeam(fp: string) {
  await run(key(fp), async () => {
    const me = await backend.teamMe(fp);
    change(draft => void (draft.me[fp] = me));
    // the organisation's name as the server says it now: every Mac shows the same one (an older server sends none)
    if (me.name !== undefined) keepName(fp, me.name);
    if (me.admin) await loadOverview(fp);
    if (me.admin) void loadServerInfo(fp);
  });
  void loadSlackBot(fp);
}

// ---------- the organisation's server, for its admins: its version, and an update to this Relay's

/** Team server `fp`'s relay-server version (an organisation admin may ask); null when it could not be read. */
export async function loadServerInfo(fp: string) {
  const info = await backend.teamServerInfo(fp).catch(() => null);
  change(draft => void (draft.server[fp] = info));
  if (info?.claudeUpdate) loadServerLogins({ team: fp }, info);
}
/** Team server `fp` updated to this Relay's version, sent from here as a machine is (signed, an admin only). Busy and
 *  the outcome under "update:<fp>". */
export async function updateTeamServer(fp: string) {
  // the message is set before `run` ends the busy: the button reads both to say it worked
  await run(`update:${fp}`, async () => {
    const { version } = await backend.teamServerUpdate(fp);
    useSettingsStore.setState(
      draft => void (draft.shared.messages[`update:${fp}`] = { text: t("mc.updated", { version }), ok: true }),
    );
  });
  await loadServerInfo(fp);
}

/** An agent on team server `fp` updated there, or installed (an organisation admin only). Busy and the outcome under
 *  "<agent>:<fp>". */
export async function updateTeamServerAgent(fp: string, agent: string) {
  await run(`${agent}:${fp}`, async () => {
    const text = agentUpdateText(agent, await backend.teamServerAgentUpdate(fp, agent));
    useSettingsStore.setState(draft => void (draft.shared.messages[`${agent}:${fp}`] = { text, ok: true }));
  });
  await loadServerInfo(fp);
}

// ---------- a server of this Mac's made an organisation in place (relay-server team.rs `convert`)

/** What making server `fp` an organisation takes; null when it could not be asked (the message under "convert:<fp>"). */
export async function checkConvert(fp: string) {
  let out: OrgConvertCheck | null = null;
  await run(`convert:${fp}`, async () => void (out = await backend.teamConvertCheck(fp)));
  return out as OrgConvertCheck | null;
}
/** Server `fp` made an organisation named `name`, this Mac's account `email` its admin, `devices` the other devices'
 *  addresses ("" for one that goes). Whether it worked; then it is a team server in the settings. */
export async function convertToOrg(fp: string, name: string, email: string, devices: Record<string, string>) {
  const ok = await run(`convert:${fp}`, async () => {
    await backend.teamConvert(fp, name.trim(), email.trim(), devices);
    await reload();
  });
  if (ok) await loadTeam(fp.toLowerCase());
  return ok;
}

// ---------- the team's shared Slack bot (relay-server slack.rs bot_op): its state for anyone, its setup for an admin

/** Whether team server `fp` has a Slack bot, and its state; null for a server too old to say (it then offers none). */
export async function loadSlackBot(fp: string) {
  const bot = await backend.teamCall<TeamSlackBot>(fp, { op: "slack_bot" }).catch(() => null);
  change(draft => void (draft.slackBot[fp] = bot));
  return bot;
}
/** The bot's state read again while it is not connected yet (its tab polls): a failed read keeps what shows. */
export async function pollSlackBot(fp: string) {
  const bot = await backend.teamCall<TeamSlackBot>(fp, { op: "slack_bot" }).catch(() => undefined);
  if (bot) change(draft => void (draft.slackBot[fp] = bot));
}
/** The manifest to create the team's Slack app from, named after the organisation (an organisation admin). */
export const loadSlackManifest = (fp: string) =>
  run(key(fp), async () => {
    const out = await backend.teamCall<{ manifest: unknown }>(fp, { op: "slack_bot_manifest" });
    change(draft => void (draft.slackManifest[fp] = JSON.stringify(out.manifest, null, 2)));
  });
/** The bot's two tokens to the team server: it checks them with Slack, keeps them and connects within seconds. */
export const setSlackBot = (fp: string, app: string, bot: string) =>
  run(key(fp), async () => {
    const state = await backend.teamCall<TeamSlackBot>(fp, { op: "slack_bot_set", app: app.trim(), bot: bot.trim() });
    change(draft => void (draft.slackBot[fp] = state));
  });
/** The bot removed from the team server: it disconnects, and Team bot is no longer offered in Settings › Mentions. */
export const unsetSlackBot = (fp: string) =>
  run(key(fp), async () => {
    const state = await backend.teamCall<TeamSlackBot>(fp, { op: "slack_bot_unset" });
    change(draft => void (draft.slackBot[fp] = state));
  });
async function loadOverview(fp: string) {
  const overview = await backend.teamCall<TeamOverview>(fp, { op: "team_overview" });
  change(draft => void (draft.overview[fp] = overview));
}

/** The name of team server `fp` in this window's copy of the settings, as the backend keeps it there too. */
const keepName = (fp: string, name: string) =>
  useSettingsStore.setState(draft => {
    const team = draft.settings.teams?.find(x => x.fp === fp);
    if (team) team.name = name;
  });

/** An organisation admin names the organisation, or renames it ("" takes the name away: the host shows). */
export const setTeamName = (fp: string, name: string) =>
  run(key(fp), async () => {
    const out = await backend.teamCall<{ name: string }>(fp, { op: "team_name", name: name.trim() });
    keepName(fp, out.name);
  });

/** Check this server: what the server of a pasted team link says before logging in, the name it gives itself and the
 *  first domain of its sign-in, for Join and the connect step. Only on that click, never for a link as it is pasted or
 *  arrives (the backend asks with a throwaway certificate). A server out of reach or closed says nothing. */
export async function peekTeam(link: string) {
  change(draft => void (draft.peek = { link, name: "", domain: "" }));
  const info = await backend.teamPeek(link).catch(() => null);
  change(draft => {
    if (draft.peek?.link !== link || !info) return;
    draft.peek = { link, name: info.name ?? "", domain: info.sso?.domains[0] ?? "" };
  });
}

/** Sync team workspace `id` into a folder picked now (an empty one). */
export async function syncTeamWorkspace(fp: string, id: string) {
  const folder = await backend.pickFolder();
  if (!folder) return;
  await run(key(fp), async () => {
    await backend.teamOpen(fp, id, folder);
    await reload();
  });
  await loadTeam(fp);
}

/** An invite link for `email`'s next device; with `vault` and `role` also a member there, with `admin` an organisation
 *  admin. The link comes back to show, null when it failed. */
export async function inviteTeam(fp: string, email: string, vault = "", role: SharedRole = "member", admin = false) {
  let link = "";
  const ok = await run(vault || key(fp), async () => {
    link = (await backend.teamCall<{ link?: string }>(fp, { op: "team_invite", email, vault, role, admin })).link ?? "";
    if (useSettingsStore.getState().team.overview[fp]) await loadOverview(fp);
  });
  // "" when the account was there: added to the workspace, it logs in on its own devices
  return ok ? link : null;
}
/** `email`'s role in workspace `vault` ("" takes it out). */
export const setTeamMember = (fp: string, vault: string, email: string, role: SharedRole | "") =>
  run(vault, () => backend.teamCall(fp, { op: "team_member", vault, email, role }));
/** An organisation admin turns an account off or on, or makes it an organisation admin or not. */
export const setTeamAccount = (fp: string, email: string, patch: { admin?: boolean; off?: boolean }) =>
  run(key(fp), async () => {
    await backend.teamCall(fp, { op: "team_account", email, ...patch });
    await loadOverview(fp);
  });
/** New link for an open invite: a new invite for the same address, then the old one withdrawn. The organisation role
 *  and the workspace roles are the account's, not the invite's, so they carry over. The new link shows on its row. */
export const renewTeamInvite = (fp: string, invite: { id: string; email: string }) =>
  run(key(fp), async () => {
    const made = await backend.teamCall<{ invite?: string; link?: string }>(fp, {
      op: "team_invite",
      email: invite.email,
    });
    if (made.invite && made.link) change(draft => void (draft.links[made.invite!] = made.link!));
    await backend.teamCall(fp, { op: "team_invite_revoke", invite: invite.id });
    await loadOverview(fp);
  });
/** A link for one more device of an account that is there (an organisation admin's Add a device on People): the
 *  server's invite for that address, which logs a device in to the same account and makes none. The link also shows on
 *  the open invite's row, like New link's. Returns it with its end (unix seconds) for the sheet, null when it failed. */
export async function newDeviceLink(fp: string, email: string) {
  let made: { invite?: string; link?: string; expires?: number } = {};
  const ok = await run(key(fp), async () => {
    made = await backend.teamCall<{ invite?: string; link?: string; expires?: number }>(fp, {
      op: "team_invite",
      email,
    });
    if (made.invite && made.link) change(draft => void (draft.links[made.invite!] = made.link!));
    await loadOverview(fp);
  });
  return ok && made.link ? { link: made.link, expires: made.expires ?? 0 } : null;
}
export const withdrawTeamInvite = (fp: string, invite: string) =>
  run(key(fp), async () => {
    await backend.teamCall(fp, { op: "team_invite_revoke", invite });
    await loadOverview(fp);
  });
/** The server's sign-in besides invite links: Google or one Entra tenant, or none. */
export const setTeamSso = (fp: string, sso: TeamSso | null) =>
  run(key(fp), async () => {
    await backend.teamCall(fp, { op: "team_sso", sso });
    await loadOverview(fp);
  });
/** The link that names the server, for who logs in with the provider. */
export const teamLink = (fp: string) => backend.teamLink(fp);

/** Log out: the server ends this Mac's session, its workspaces stop syncing here. */
export async function logoutTeam(fp: string) {
  await run(key(fp), async () => {
    await backend.teamLogout(fp);
    change(draft => {
      delete draft.me[fp];
      delete draft.overview[fp];
    });
    await reload();
  });
}
