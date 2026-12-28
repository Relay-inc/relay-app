import type { Automation } from "../automations/types";
import type { BoardRef } from "../board/types";
import type { BuddyRef } from "../buddy/rules";
import type { NotionRef } from "../notion/rules";
import type { CloudRef } from "../cloudbuild/rules";
import type { VoiceCfg } from "./voice";
import type { VaultMap } from "../workspace/types";
import type { Pipeline } from "../pipeline/types";
import type { Plugin } from "../plugins/types";

// The app's settings as the backend keeps them (settings.json): the main window reads them, the settings window edits them.
/** One integration's settings.integrations.<id>: whether it is on, and its provider's own fields (strings, a checkbox). */
export type IntegrationConfig = { on?: boolean; [field: string]: string | boolean | undefined };
export type MailAcct = {
  email: string;
  keychain_service: string;
  keychain_account: string;
  host?: string;
  port?: number;
}; // no host: Gmail
/** `experimental`: archive, delete, the Inbox/Other split and bulk actions (Settings › Labs). */
export type MailCfg = { on: boolean; account: string; accounts: MailAcct[]; experimental?: boolean };
/** Google calendars read through their secret iCal address; the address itself sits in the keychain, never here. */
export type CalendarCfg = { on: boolean; feeds: { email: string }[] };
/** An agent provider's settings: switched on, the program, and its own options (Codex' sandbox, …). */
export type AgentCfg = { on: boolean; bin: string; [opt: string]: unknown };
/** The colour scheme: macOS's, or always light or dark. */
export type Theme = "system" | "light" | "dark";
/** The accent: Relay blue, or graphite (the text colour). */
export type Accent = "relay" | "graphite";
/** The terminal "Open in Terminal" uses: the first one installed (iTerm, WezTerm, Terminal), or a fixed one. */
export type TerminalApp = "auto" | "iterm" | "wezterm" | "terminal";
/** The views on top of the sidebar: rows with names or a row of icons, the order they were dragged in, the ones switched off. */
/** `more`: the "…" that lists the switched-off views, shown unless it is false. */
export type SidebarCfg = {
  layout?: "list" | "icons";
  order?: string[];
  hidden?: string[];
  more?: boolean;
};
/** Another computer in the LAN running relay-server. */
export type Machine = {
  id: string;
  name: string;
  host: string; // the first of `hosts`, kept for older builds
  hosts?: string[]; // every address in the order they are tried; older settings have only `host` (machineHosts)
  port: number;
  fp: string;
  // exclude: vault folders that stay on this Mac, out of the machine's mirror; every: minutes between rounds (0 = all the time)
  mirror?: { exclude: string[]; every?: number };
  sharedOnly?: boolean; // paired for shared vaults only: no mirror and no conversations there
  auto?: boolean; // shared vaults only, added because this Mac is admin of a vault there: goes again with that role
};
/** A machine in the composer's pick (`machines_list`): `default` when the project runs there without a pick, `runs` the
 *  agents ready there. */
export type MachineChoice = { id: string; name: string; online: boolean; default: boolean; runs: string[] };
/** What `mirror_status` says about the last sync round of a machine; `at` is unix seconds. */
export type MirrorStatus = {
  at: number;
  pushed: number;
  pulled: number;
  conflicts: string[];
  skipped: string[];
  errors: string[];
  /** deletes of the last round that wait for the user, "<root>/<path>" */
  held: string[];
  locked: boolean;
  in_ram: boolean;
};
/** Where a running mirror round is (`mirror_progress`): root `step` of 4, `done` of `total` files, total 0 while comparing. */
export type MirrorProgress = {
  root: "context" | "plugins" | "vault" | "memory";
  step: number;
  done: number;
  total: number;
};
/** What `machine_status` says about a machine. */
export type MachineStatus = {
  ok: boolean;
  host?: string;
  via?: string; // the address that answered, one of the machine's hosts
  version?: string;
  os?: string;
  error?: string;
  outdated?: "server" | "app"; // it answers but speaks another protocol: the side to update
  update?: boolean; // it takes an update from Relay (machine_update), not Relay on a Mac
  appUpdate?: boolean; // it is Relay on a Mac, which updates itself when asked (machine_update)
  repos?: boolean; // it clones repos and connects to GitHub, false for a relay-server from before that
  claude?: string; // Claude Code's version there, "" or missing when it does not run (or a server from before)
  agents?: Record<string, ServerAgent>; // the others there by id; missing for a server from before
};
/** GitHub on a machine (`machine_github`). `state`: off, pending (a code waits to be typed), on, locked (a token, but
 *  the mirror's key is not there yet), expired, denied or error (with `error`). `since`: YYYY-MM-DD. `name` and `email`:
 *  what the machine's commits say. */
export type MachineGithub = { state: string; login: string; since: string; name: string; email: string; error: string };
/** Connecting a machine to GitHub: type `user_code` at `verification_uri` before `expires_in` s, asked every `interval` s. */
export type DeviceCode = { user_code: string; verification_uri: string; expires_in: number; interval: number };
/** A repo on a machine: its folder `name`, `repo` the owner/repo of its origin, the branch checked out, whether it has
 *  work not committed and how many commits are not pushed. */
export type MachineRepo = {
  name: string;
  path: string;
  repo: string;
  branch: string;
  dirty: boolean;
  unpushed: number;
};
/** What `server_setup` gives for setting up a machine: this Relay's version and the relay-server image. */
export type ServerSetup = { version: string; image: string; dev?: boolean }; // dev: a development build, version "latest"
/** This Mac as a work machine (`host_status`): Relay's own relay-server under a LaunchAgent. */
/** A pairing made for a phone of this Mac on a machine: the line (it carries the mirror's key) and the same as a QR (SVG). */
export type PhonePairing = { line: string; qr: string; ntfy: string }; // ntfy: the topic for the phone's notifications
export type HostStatus = {
  supported: boolean; // false in a development build: launchd can only run the Relay installed in Applications
  on: boolean; // the LaunchAgent is installed
  running: boolean; // and its server is running
  ram: boolean; // the mirror's working copy is on a RAM disk
  fingerprint: string;
  clients: string[]; // names of the paired devices
};
/** What a member may do in a shared vault: an admin also invites and removes members, a reader (team workspaces only)
 *  only reads. */
export type SharedRole = "admin" | "member" | "reader";
/** A shared vault on a relay-server (src-tauri/src/shared_vaults.rs): the server it lives on (pinned by `fp`), its
 *  folder on this Mac and this Mac's role there. Only the backend writes the list. */
export type SharedVault = {
  id: string;
  name: string;
  host: string;
  port: number;
  fp: string;
  folder: string;
  role: SharedRole;
  team?: boolean; // on a team server, which keeps its key and reads along (docs/workspaces.md, Teams)
  nohistory?: boolean; // a team workspace made without history
};
/** The last sync round of a shared vault (`shared_vaults_status`): `at` in epoch seconds, the counts since the app
 *  started, the conflict copies made, the deletes held for the user, and `bad` files that do not open with the key. */
export type SharedStatus = {
  at: number;
  pushed: number;
  pulled: number;
  conflicts: string[];
  errors: string[];
  held: string[];
  // files the last round left out for their name: one Windows cannot hold (on Windows), or a clash in case only
  names?: string[];
  bad: number;
  live?: boolean; // the live channel is connected; false or missing: rounds every 10 s only
  // what the member list says is wrong: a list the server cannot be trusted on, another member who saw a newer one, a
  // removal that waits too long for its key change
  warnings?: string[];
  rekeying?: boolean; // someone left and the key has not changed yet
  changed?: { fp: string; name: string }[]; // members whose Relay publishes other keys than the member list has
  docs?: boolean; // an admin turned on making the workspace's notes documents (the member list says so)
  admin?: boolean; // this Mac is an admin of the member list: it may turn that on or off, and make members admins
  admins?: string[] | null; // the member list's admins (fingerprints); null while the workspace has no list
  listed?: string[] | null; // every member on the member list (fingerprints); null while the workspace has no list
  reader?: boolean; // this Mac only reads the workspace: its rounds only pull
  unsent?: number; // a reader's changes in the folder that its rounds leave out
};
/** An open invite of a shared vault: single use, `expires` in epoch seconds. */
export type SharedInvite = { id: string; role: SharedRole; expires: number };
/** A shared vault's members and open invites (`shared_vault_info`), and `me`: this Mac's fingerprint. */
export type SharedInfo = {
  vault: {
    id: string;
    name: string;
    role: SharedRole;
    members: { name: string; fp: string; role: SharedRole; added: number }[];
    invites: SharedInvite[];
    team?: boolean;
    nohistory?: boolean;
    accounts?: { email: string; role: SharedRole }[]; // a team workspace's members by email
  };
  me: string;
};
/** A team server this Mac is logged in to (src-tauri/src/team.rs): `email` its account there, `admin` an organisation
 *  admin, `name` the organisation's name as the server last said it ("" or missing: none, or a server from before
 *  names). Only the backend writes the list. */
export type TeamServer = { host: string; port: number; fp: string; email: string; admin: boolean; name?: string };
/** A team server's shared Slack bot (`slack_bot`): whether it is set, its Slack workspace and bot user, and the
 *  connection state its hub last wrote. Never the tokens. */
/** An organisation's server as its admin's Relay sees it: its relay-server version, and whether it takes an update
 *  from here (a Linux server, not Relay on a Mac); Claude Code's version there, and whether it updates it from here. */
export type TeamServerInfo = {
  version: string;
  update: boolean;
  claude?: string;
  claudeUpdate?: boolean;
  agents?: Record<string, ServerAgent>;
};
/** An agent besides Claude Code on a server: its version ("" not installed), and whether its sandbox works there. */
export type ServerAgent = { version: string; sandbox: boolean };
/** The server's own login of an agent (`server_login`): signed in or not, as whom, whether a sign-in waits there, and
 *  what one said that ended without a login. */
export type ServerLoginStatus = { loggedIn: boolean; email?: string | null; pending?: boolean; error?: string | null };
/** A server Relay talks to: a machine of your own (its id) or an organisation's server (its fingerprint). */
export type ServerTarget = { machine: string } | { team: string };
/** What an agent's own update did on a server: its version before ("" it was installed) and after, and its last lines. */
export type ServerAgentUpdate = { before: string; after: string; output: string };
export type TeamSlackBot = {
  set: boolean;
  team?: string;
  botUser?: string;
  state?: "connecting" | "connected" | "error" | "starting";
  reason?: string | null;
};
/** The sign-in a team server takes besides invite links: Google (with its email domains) or one Entra tenant. */
export type TeamSso = { issuer: string; client: string; domains: string[] };
/** What making a server of this Mac's an organisation takes (`team_convert_check`): its workspaces with their members
 *  (`here`: this Mac syncs it, so it has its keys), the devices paired there (`paired`: by a pairing, not a workspace's
 *  invite; `phone`: linked to one, it goes) and `me`, this Mac's device. */
export type OrgConvertCheck = {
  workspaces: { id: string; name: string; here: boolean; members: { fp: string; name: string; role: string }[] }[];
  devices: { fp: string; name: string; paired: boolean; phone: boolean }[];
  me: string;
};
/** This Mac's account on a team server (`team_me`) and its workspaces there, `here` the folder one syncs into. */
export type TeamMe = {
  email: string;
  admin: boolean;
  name?: string; // the organisation's, "" or missing none
  workspaces: { id: string; name: string; role: SharedRole; nohistory: boolean; here: string | null }[];
};
/** A team server as its organisation admins see it (`team_overview`). */
export type TeamOverview = {
  accounts: { email: string; admin: boolean; off: boolean; devices: number }[];
  workspaces: { id: string; name: string; nohistory: boolean; members: Record<string, SharedRole> }[];
  invites: { id: string; email: string; expires: number }[];
  sso: TeamSso | null;
};
/** Google's issuer, and an Entra tenant's (`ENTRA` + tenant id + `/v2.0`). */
export const GOOGLE_ISSUER = "https://accounts.google.com";
export const ENTRA = "https://login.microsoftonline.com/";
export type Settings = {
  vault: string;
  vaults?: Record<string, VaultMap>; // the mapping per vault folder
  extraVaults?: string[]; // other vault folders whose projects show next to the main vault's
  sharedVaults?: SharedVault[]; // the vaults shared on a relay-server, kept by the backend (set_settings ignores them)
  teams?: TeamServer[]; // the team servers this Mac is logged in to, kept by the backend
  projects: Record<string, { icon?: string; img?: string; label?: string }>;
  overrides: Record<string, string | null>; // a terminal session's project, by session id
  integrations: Record<string, IntegrationConfig>;
  boards: Record<string, BoardRef>; // the board linked to a vault project
  pipelines?: Record<string, Pipeline>; // the board pipeline of a vault project (domain/pipeline)
  pipelinesPaused?: boolean; // every board pipeline paused at once, whatever its own pause (Pipeline.paused)
  automations?: Record<string, Automation[]>; // a vault project's automations (domain/automations), run by the backend's scheduler
  buddy?: Record<string, BuddyRef>; // the Buddy project linked to a vault project (domain/buddy)
  notion?: Record<string, NotionRef>; // the Notion page or database linked to a vault project (domain/notion)
  cloudbuild?: Record<string, CloudRef[] | CloudRef>; // the GCP projects linked to a vault project, read with refsOf (domain/cloudbuild)
  github: { on: boolean; owners: string };
  mail: MailCfg;
  calendar: CalendarCfg;
  language?: string;
  theme?: Theme;
  accent?: Accent;
  terminal?: TerminalApp;
  keepAwake?: boolean; // hold off idle sleep while a turn runs, on unless false
  autoKeepChanges?: boolean; // Changes feed: what Claude runs write to the vault comes in kept, off unless true
  voice?: VoiceCfg; // Settings › Voice (domain/settings/voice.ts)
  shortcuts?: Record<string, string[]>; // Settings › Shortcuts, what differs from the defaults (domain/settings/shortcuts.ts)
  autoRetry?: boolean; // send a turn refused for a limit again once it resets, off unless true
  timeFromSessions?: boolean; // Today proposes the day's Productive time from the conversations, on unless false
  gitDrawer?: boolean; // the Git drawer in a project conversation's title bar, off unless true
  motion?: boolean; // one short animation when something finishes (ui/styles/delight.css), on unless false
  workerCrabs?: boolean; // the orchestrator's workers as pixel crabs in their list (ui/features/orchestrator/Crab), on unless false
  captureOnClose?: boolean; // write vault updates when a conversation closes (application/today/capture), on unless false
  favicons?: { on: boolean; last?: string; tried: Record<string, string> };
  // the orchestrator: workers at once, the agent its next conversation starts on, and the work machine its new workers run on ("" this Mac)
  orch?: { max?: number; agent?: string; machine?: string };
  agents: { default: string; providers: Record<string, AgentCfg> };
  plugins?: Plugin[]; // the MCP servers (domain/plugins), their secrets are in the keychain
  sidebar?: SidebarCfg;
  machines?: Machine[];
  experimental?: { files?: boolean; mentions?: boolean; automations?: boolean }; // features to try first, off by default (Settings › Labs)
  machines_default?: string; // where new conversations run without a pick: "" this Mac, or a machine id
  slack?: SlackWorkspace | null; // the connected Slack workspace, kept by the backend (src-tauri/src/slack.rs)
  slackChannels?: Record<string, SlackChannel>; // Slack channel id -> the vault project it belongs to (domain/settings/mentions)
  slackTrusted?: SlackPerson[]; // who may ask Relay in Slack besides `slack.me` (domain/settings/mentions)
  slackHub?: string; // team bot mode: the fp of the team server whose shared Slack bot this Mac uses; "" the own app
  githubMentions?: PolledMentions; // GitHub mentions and review requests, polled (src-tauri/src/mentions.rs)
  linearMentions?: PolledMentions; // Linear mentions and assigned issues, polled (src-tauri/src/mentions.rs)
};
/** A polled source of mentions: on or off, and the usernames besides you whose mentions run (GitHub logins, Linear
 *  usernames). Anyone else's are ignored. */
export type PolledMentions = { on: boolean; trusted: string[] };
/** A Slack user by member id, with the name Slack gives them. */
export type SlackPerson = { id: string; name: string };
/** The Slack workspace Relay is connected to: its team, the bot's user id and the person Relay is (`me`). */
export type SlackWorkspace = { team: { id: string; name: string }; bot: string; me: SlackPerson };
/** A Slack channel mapped to a vault project; `name` as Slack had it when mapped. */
export type SlackChannel = { name: string; project: string };

/** The settings before the backend answered. */
export const EMPTY_SETTINGS: Settings = {
  vault: "",
  projects: {},
  overrides: {},
  integrations: {},
  boards: {},
  github: { on: false, owners: "" },
  mail: { on: false, account: "", accounts: [] },
  calendar: { on: false, feeds: [] },
  agents: { default: "claude", providers: {} },
};
export const ghOn = (settings: Settings) => !!settings.github?.on;
export const mailOn = (settings: Settings) => !!settings.mail?.on;
export const mailExperimental = (settings: Settings) => mailOn(settings) && !!settings.mail?.experimental;
/** Files: the Pages tab, a note as a page and what builds on it (Settings › Labs), off until switched
 *  on. Team documents keep syncing in the backend either way. */
export const filesOn = (settings: Settings) => !!settings.experimental?.files;
/** Mentions (beta): Settings › Mentions and the Slack connection behind it (Settings › Labs), off until switched on. */
export const mentionsOn = (settings: Settings) => !!settings.experimental?.mentions;
/** Automations (beta): the Automations view and the scheduler behind it (Settings › Labs), off until switched on. */
export const automationsOn = (settings: Settings) => !!settings.experimental?.automations;
export const calendarOn = (settings: Settings) => !!settings.calendar?.on && !!settings.calendar.feeds?.length;
/** A message under a settings section: what the last action said, and whether it worked. */
export type Message = { text: string; ok: boolean };
/** What the integrations page has typed for a board provider, by id: `tok-<provider>` for the token,
 *  `f-<provider>-<field>` for a field (a string, or a boolean for a checkbox). A field not in it keeps its stored value. */
export type BoardForm = Record<string, string | boolean>;
/** What sits in the mail add fields. */
export type MailNew = {
  email: string;
  keychain_service: string;
  keychain_account: string;
  password: string;
  host: string;
  port: string;
};
export const NO_MAIL_DRAFT: MailNew = {
  email: "",
  keychain_service: "",
  keychain_account: "",
  password: "",
  host: "",
  port: "993",
};
/** How an agent may run an extension's action through `relay`: on its own, after asking, or never. */
export type Policy = "auto" | "ask" | "deny";
/** `always_asks`: a card each time, also when the user lets the extension's actions run. */
export type ActionMeta = {
  ext: string;
  id: string;
  about: string;
  write: boolean;
  default: Policy;
  always_asks?: boolean;
};
/** An extension's entry in the vault's .relay/config.json `actions`: `access` and a policy per action or `*`. */
export type ActionEntry = Record<string, string | boolean>;
/** `unavailable`: some actions are left out of `actions`, as this platform refuses them (Windows, actions.rs). */
export type ActionConfig = {
  unavailable?: boolean;
  actions: ActionMeta[];
  config: Record<string, ActionEntry | string>;
};
/** The vault's git backup (src-tauri/src/vaultsync.rs): the remote, whether it runs and every how many minutes, and the
 *  last round (`at` in epoch seconds, `commit` null when nothing changed), null before the first. */
export type VaultSync = {
  remote: string;
  on: boolean;
  minutes: number;
  last: { at: number; ok: boolean; error: string; commit: string | null } | null;
};
