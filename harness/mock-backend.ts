// The Tauri backend, mocked at the IPC boundary: every command the frontend invokes, the event plugin, the window.
// Loaded as the first script of index.html and settings.html (harness/vite.config.ts), before the app's entry.
// Nothing here knows the app's internals: it answers commands with the shapes src-tauri/src/*.rs returns and emits the
// events the backend emits. Query: ?fixture=default|dark|graphite|icons|onboarding|calendar|accounts|mailexp|machines|phone|mirror|nomirror|addresses|orch|plugins|plugins-dark|shared|shared-invite|shared-member|shared-member-dark|shared-keeper|shared-live|shared-live-dark, ?sel=<selection key> (what the window
// opens on), ?link=<relay:// url> (the deep link the app was launched with), ?window=<label> (main-2: a window Cmd-N opened),
// ?platform=windows (the app as it runs on Windows).
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { NOW, pngBase64 } from "./fixtures/util";
import * as embeds from "./fixtures/embeds";
import * as vault from "./fixtures/vault";
import * as conv from "./fixtures/conversations";
import * as integ from "./fixtures/integrations";
import * as orch from "./fixtures/orchestrator";
import * as graph from "./fixtures/graph";
import * as git from "./fixtures/git";
import * as files from "./fixtures/files";
import * as kb from "./fixtures/kb";
import * as inbox from "./fixtures/inbox";
import * as coll from "./fixtures/collections";
import * as views from "./fixtures/views";
import * as autos from "./fixtures/automations";
import { phoneWork } from "./fixtures/phone-work";
import * as Y from "yjs";
import { SHIPPED } from "../src/domain/types/registry";
import { vaultChoices } from "../src/domain/conversations/rules";
// the example plugin's real view: the harness serves it from a blob, where the app has the relay-plugin:// scheme
import diceView from "../packages/plugin-example/view.html?raw";

type Args = Record<string, any>;
type Call = { cmd: string; args: Args; at: number };

const query = new URLSearchParams(location.search);
const fixture = query.get("fixture") || "default";
// ?long=1: the titles of PRs, builds and Aikido issues run long, as a real project's do (the layout views)
const longNames = query.get("long") === "1";
const longer = (v: unknown): unknown =>
  Array.isArray(v)
    ? v.map(longer)
    : v && typeof v === "object"
      ? Object.fromEntries(
          Object.entries(v).map(([k, x]) => [
            k,
            typeof x === "string" && (k === "name" || k === "title") && x.length > 8
              ? `${x}, with a title that goes on and on and on, long enough to wrap`
              : longer(x),
          ]),
        )
      : v;
// ?platform=windows: the app as WebView2 on Windows runs it, whose user agent names Windows (src/shared/platform.ts):
// Ctrl keys and their labels, no menu bar, an opaque sidebar
if (query.get("platform") === "windows")
  Object.defineProperty(navigator, "userAgent", {
    value: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0 Edg/142.0",
    configurable: true,
  });
const onboarding = fixture === "onboarding";
const pipeWorkers = fixture.startsWith("pipeline-strip")
  ? fixture.includes("paused")
    ? orch.pipeStripPausedWorkers
    : orch.pipeStripWorkers
  : orch.pipeOrchWorkers;
const isSettingsWindow = location.pathname.endsWith("settings.html");
// ?tab=: the page the backend opens the settings window on (lib.rs open_settings), e.g. servers:join
if (isSettingsWindow && new URLSearchParams(location.search).get("tab"))
  (window as { __relayTab?: string }).__relayTab = new URLSearchParams(location.search).get("tab")!;

// ---------- the persisted state a returning user has: the conversation list, the open view, the board picked
// (localStorage is the app's own store; it is reset on every load so each run starts the same)
function seedStorage() {
  const prefsTab = localStorage.getItem("prefsTab");
  // &keep=1 on the phone: a second start, with what the first one kept
  const kept = (query.get("keep") === "1" ? ["phone-list", "phone-held", "typed"] : []).map(
    key => [key, localStorage.getItem(key)] as const,
  );
  localStorage.clear();
  if (isSettingsWindow && prefsTab) localStorage.setItem("prefsTab", prefsTab);
  for (const [key, value] of kept) if (value) localStorage.setItem(key, value);
  if (onboarding) return;
  const chats: Record<string, object> = Object.fromEntries(conv.conversations.map(c => [c.key, { ...c }]));
  // pipeline-orch: the pipeline's conversation, and its workers' conversations as a run of the app made them (the
  // sidebar lists none of them as rows)
  if (fixture.startsWith("pipeline-orch") || fixture.startsWith("pipeline-strip")) {
    chats[orch.PIPE] = {
      key: orch.PIPE,
      project: "Northwind Portal",
      title: "Pipeline",
      at: Date.now(),
      provider: "claude",
    };
    for (const w of fixture.startsWith("pipeline-strip") ? pipeWorkers : orch.pipeOrchWorkers)
      chats[w.key] = { key: w.key, project: w.project, title: w.title, at: w.at, provider: "claude", orch: true };
  }
  localStorage.setItem("chats", JSON.stringify(chats));
  localStorage.setItem("sel", JSON.stringify(query.get("sel") || "__wait"));
  localStorage.setItem("pvProject", "p1");
  localStorage.setItem("pvBoard", "f1");
  if (fixture === "linear") {
    localStorage.setItem("linearProject", integ.LINEAR_TEAM);
    localStorage.setItem("linearBoard", `cycle_${integ.LINEAR_TEAM}`);
  }
  if (fixture === "ghprojects") {
    localStorage.setItem("github-projectsProject", "beacon");
    localStorage.setItem("github-projectsBoard", integ.GH_PROJECT);
  }
}
seedStorage();

// the main window is transparent over the macOS sidebar material (tauri.conf.json windowEffects); a browser has no
// material behind the page, so the page root gets the sidebar token as its stand-in
const material = document.createElement("style");
material.textContent = "html { background: var(--sidebar); }";
document.head.append(material);

// ---------- mutable backend state
let settings = vault.settings(fixture);
// orch-plain: the orchestrator with the workers' crabs switched off (Settings › General)
if (fixture === "orch-plain") settings = { ...settings, workerCrabs: false };
// automations(-dark): five automations in three projects, kept in the settings as the app keeps them
const autoFixture = fixture.startsWith("automations");
if (autoFixture) {
  const map: Record<string, object[]> = {};
  for (const { project, next: _n, runs: _r, ...a } of autos.automations) map[project] = [...(map[project] ?? []), a];
  settings = {
    ...settings,
    ...(fixture.endsWith("-dark") ? { theme: "dark" } : {}),
    automations: map,
  } as typeof settings;
}
// the runs and next times per automation id; a new one starts with none
const autoRuns: Record<string, { next: number | null; runs: object[] }> = Object.fromEntries(
  (autoFixture ? autos.automations : []).map(a => [a.id, { next: a.next, runs: [...a.runs] }]),
);
// live-text: dictation on Nemotron Unified ASR, which streams, with live text on (Settings › Voice)
if (fixture === "live-text")
  settings = { ...settings, voice: { ...(settings.voice ?? {}), model: "nemotron-unified", liveText: true } };
// voice-models (-dark): Settings › Voice on a Mac in Dutch: Parakeet V3 for dictation, Cohere Transcribe 2 for meetings,
// Whisper downloaded too, Qwen3-ASR 0.6B coming down, the speaker model here, pasting in any app on
// voice-final: the same Mac, meetings live on Parakeet V3 (the dictation model) and their final transcript on Cohere
// Transcribe 2
const voiceLib = fixture === "voice-models" || fixture === "voice-models-dark" || fixture === "voice-final";
if (voiceLib) {
  const meetings =
    fixture === "voice-final" ? { meetingModel: "", finalModel: "cohere-2" } : { meetingModel: "cohere-2" };
  settings = { ...settings, voice: { ...(settings.voice ?? {}), model: "parakeet-v3", ...meetings, pasteOn: true } };
  Object.defineProperty(navigator, "language", { get: () => "nl-BE" });
}
// Files is experimental and off in the app until switched on; the harness shows it on, except for `files-off`
settings = { ...settings, experimental: { files: fixture !== "files-off", mentions: true, automations: true } };
// shared-invite: the same, opened by an invite link (shared_vault_pending_invite); shared-member: a Mac that joined
// the vault with a link, its server not one of its machines; shared-keeper: that member, made admin on the server,
// which Members (shared_vault_info) finds: the backend then keeps the server under Machines
// shared-member-dark: shared-member in the dark theme (the vault check's member view, issue 425)
const member = fixture === "shared-member" || fixture === "shared-member-dark" || fixture === "shared-keeper";
// shared-convert: that keeper from the start, admin of the server's one workspace: its server's page offers Make it an
// organisation (team_convert_check, team_convert)
let serverVersion = "0.0.3";
let macVersion = "0.0.3";
// Claude Code on the machines and the organisation's server: one Update Claude Code moves it to the next version
let claudeVersion = "2.1.3";
// the Claude login there: signed out until the code from the sign-in page comes back
let claudeEmail = "";
// Codex on the server: not there until Install, its sandbox off as in a container; the code of its sign-in is entered at the third ask
const codexThere = { version: "", sandbox: true };
let codexAsks = -1;
let codexIn = false;
const convert = fixture === "shared-convert";
// shared-rekey: someone left the vault, and the key change waits for a member whose Relay has no public key yet
// shared-live (-dark): "shared", and a page of the side vault is a shared document two mock peers edit (ticket 9)
const live = fixture === "shared-live" || fixture === "shared-live-dark";
const shared =
  fixture === "shared" ||
  fixture === "kb-shared" ||
  fixture === "shared-invite" ||
  fixture === "shared-rekey" ||
  fixture === "shared-unlisted" ||
  fixture === "shared-windows" ||
  convert ||
  member ||
  live;
// team: a team server, this account an organisation admin there, Handbook synced here (fixtures/vault.ts team)
// team-member: the same server, this account a member there and not an organisation admin (no team_overview)
// team-unnamed: the team fixture on a server whose organisation has no name yet (the host shows)
const teamFixture =
  fixture === "team" || fixture === "team-member" || fixture === "team-unnamed" || fixture === "team-slack";
const teamMember = fixture === "team-member";
const orgName = fixture === "team-unnamed" ? "" : vault.ORG_NAME;
if (teamFixture)
  settings = {
    ...settings,
    teams: [{ ...structuredClone(vault.team), admin: !teamMember, name: orgName }],
    sharedVaults: structuredClone(vault.teamVaults),
  };
let teamMe = { ...structuredClone(vault.teamMe), admin: !teamMember, name: orgName };
let teamAccounts = structuredClone(vault.teamAccounts);
let teamOverview = structuredClone(vault.teamOverview);
let teamInviteSeq = 20;
teamOverview.invites[0].expires = Math.floor(Date.now() / 1000) + 6 * 86400;
if (shared)
  settings = {
    ...settings,
    extraVaults: [vault.TEAM_VAULT],
    machines: convert ? [structuredClone(vault.keeperMachine)] : member ? [] : structuredClone(vault.hubMachines),
    sharedVaults: convert
      ? vault.memberVaults.map(v => ({ ...v, role: "admin" }))
      : structuredClone(member ? vault.memberVaults : vault.sharedVaults),
  };
// buddy: Buddy switched on, the first project linked to a Buddy project (fixtures/integrations buddy); builds: both
// Buddy and Cloud Build, for the project panel's Builds tab (builds-running: none failed, one runs)
const buddyOn = fixture === "buddy" || fixture === "builds" || fixture === "builds-running";
const cloudMulti = fixture === "cloudbuild-multi";
const cloudOn = fixture === "cloudbuild" || cloudMulti || fixture === "builds" || fixture === "builds-running";
if (buddyOn)
  settings = {
    ...settings,
    integrations: { ...settings.integrations, buddy: { on: true, host: "api.eu.buddy.works" } },
    buddy: { [vault.projectNames[0]]: { workspace: "acme", project: "web-shop" } },
  };
// cloudbuild: Cloud Build switched on, the first project linked to a GCP project (fixtures/integrations cloudbuild)
if (cloudOn)
  settings = {
    ...settings,
    integrations: { ...settings.integrations, cloudbuild: { on: true } },
    // cloudbuild-multi: two GCP projects linked (production in a region), as a list; the others the old single ref
    cloudbuild: {
      [vault.projectNames[0]]: cloudMulti
        ? [
            { project: "northwind-web", location: "global" },
            { project: "northwind-api", location: "europe-west1" },
          ]
        : { project: "northwind-web", location: "global" },
    },
  };
// notion: Notion switched on with a token, the first project linked to its Notion page (fixtures/integrations notion);
// calendar-notion: the same with the calendar fixture, for publishing a wrap-up
const notionOn = fixture === "notion" || fixture === "calendar-notion" || fixture === "notion-meetings";
if (notionOn)
  settings = {
    ...settings,
    integrations: { ...settings.integrations, notion: { on: true, workspaces: integ.NOTION_WORKSPACES } },
    notion: {
      [vault.projectNames[0]]: {
        id: "0b1d2e3f4a5b6c7d8e9f001122334450",
        kind: "page",
        title: "Northwind Portal",
        workspace: integ.NOTION_WORKSPACES[0].id,
      },
    },
  }; // notion-meetings: every meeting goes to the Meetings database, attendees left empty by hand
if (fixture === "notion-meetings")
  settings.integrations.notion = {
    ...settings.integrations.notion,
    meetings: { ...integ.NOTION_MEETINGS, fields: { attendees: null } },
  };

// aikido(-dark, -fail): Aikido switched on (-fail: orchard-web's issue groups answer with an error); Orchard Health's GitHub repos are two of its code repos (fixtures/integrations aikido)
const aikidoFixture = fixture.startsWith("aikido");
if (aikidoFixture)
  settings = {
    ...settings,
    integrations: { ...settings.integrations, aikido: { on: true, region: "eu" } },
  };
// slack(-dark): a Slack workspace connected over Socket Mode (Settings › Mentions, #710): one channel mapped to the
// first project, a trusted person, a mention received. slack-team: the team server's shared bot instead (#732)
const slackOn = fixture.startsWith("slack");
const slackTeam = fixture === "slack-team";
const SLACK_CHANNELS = [
  { id: "C01NWPORTAL", name: "northwind-portal" },
  { id: "C02ORCHARD", name: "orchard-dev" },
  { id: "C03RANDOM", name: "random" },
];
if (slackOn)
  settings = {
    ...settings,
    ...(fixture === "slack-dark" ? { theme: "dark" as const } : {}),
    slack: {
      team: { id: "T0NORTHWIND", name: "Northwind" },
      bot: "U0RELAYBOT",
      me: { id: "U0SAM", name: "Sam Peeters" },
    },
    slackChannels: { C01NWPORTAL: { name: "northwind-portal", project: vault.projectNames[0] } },
    slackTrusted: [{ id: "U0JAN", name: "Jan Claes" }],
    // GitHub and Linear mentions, polled (#713): GitHub on with one trusted login, Linear off
    githubMentions: { on: true, trusted: ["jan-claes"] },
    linearMentions: { on: false, trusted: [] },
    ...(slackTeam
      ? { teams: [{ ...structuredClone(vault.team), name: vault.ORG_NAME }], slackHub: vault.TEAM_FP }
      : {}),
  };
// the team server's shared Slack bot (relay-server slack.rs bot_op): set in team-slack and slack-team, else none yet
let teamSlackBot: Record<string, unknown> =
  fixture === "team-slack" || fixture === "slack-team"
    ? { set: true, team: "Bluebird Studio", botUser: "U0RELAY", state: "connected", reason: null }
    : { set: false };
let slackStatus: Record<string, unknown> = slackOn
  ? { state: "connected", machine: "Studio Mac", last: { kind: "app_mention", channel: "C01NWPORTAL", at: NOW } }
  : { state: "off", machine: "Studio Mac" };
// the Pages tab with its folders shown in every workspace, as the views from before issue 420 expect; ?typed=1 opens
// on the tree by type, the app's default (a fresh vault)
if (!query.get("typed") && !onboarding)
  localStorage.setItem(
    "pagesFiles",
    JSON.stringify(Object.fromEntries(vaultChoices(settings).map(choice => [choice.folder, true]))),
  );
let vaultOk = !onboarding;
let pending = [...conv.pending];
const gitRepos = structuredClone(fixture === "git-long" ? git.longRepos : git.repos);
let pins: Record<string, { account?: string; auto?: boolean }> = {};
// how each conversation answers its own questions (conversation_answers)
const answerModes: Record<string, string> = {};
let reminders = [...vault.reminders];
let added = 0;
let actionConfig = integ.actionConfig();
const mcpOf: Record<string, ReturnType<typeof integ.mcpServers>> = {
  claude: integ.mcpServers(),
  codex: integ.codexMcpServers(),
};
const agentPluginLists: Record<string, any> = { claude: integ.claudePlugins(), codex: integ.codexPlugins() };
// the vault's git backup, with a round three minutes ago
let vaultSync = {
  remote: "git@github.com:you/vault.git",
  on: true,
  minutes: 15,
  last: { at: Math.floor(Date.now() / 1000) - 180, ok: true, error: "", commit: "4e1f2a9" } as {
    at: number;
    ok: boolean;
    error: string;
    commit: string | null;
  } | null,
};
const movedMails = new Set<string>(); // "account:id" archived or deleted, gone from mail_list
const moved: Record<string, { name: string; vault: string }> = {}; // migrate_project: project -> its new key and vault
const phoneShared = new Set<string>(); // conversation keys shared with the phone (/share-phone)
// the phone (fixture "phone"): the conversations it follows, and whether it listed the machine's yet
const phoneFollowed = new Set<string>();
// the conversations closed from the phone's list: the machine lists them no more
const phoneClosed = new Set<string>();
let phoneListed = false;
// ?phone=empty: the machine has no conversations; ?phone=mac: the machine is Relay on a Mac; ?phone=codex: Codex starts there too, and the conversation with the permission card runs on it; ?phone=asleep: opening the one shared from the Mac says the Mac does
// not answer; window.__phone.offline(true): the machine stops answering (the list keeps what it saw)
const phoneState = query.get("phone") || "";
let phoneOffline = phoneState === "offline";
let phoneHosts = ["192.168.1.20", "100.84.12.7"];
let phonePushEndpoint: string | null = null; // the UnifiedPush endpoint ntfy gave, once registered
// what another app shared to the phone (Android's share sheet), until share_pending hands it over:
// window.__phone.share({subject, text, files: [{name, mime, size, path}]})
let phoneShare: unknown = null;
const phoneUploads: { path: string; name: string }[] = []; // the files share_upload was given
// the Mac's pipelines (?phone=nowork: it published none) and the commands the phone signed for them
const phoneCommands: Record<string, unknown>[] = [];
(window as unknown as { __phone: unknown }).__phone = {
  offline: (v: boolean) => (phoneOffline = v),
  share: (share: unknown) => (phoneShare = share),
  uploaded: () => phoneUploads,
  commands: () => phoneCommands,
  todayOffline: (v: boolean) => (phoneTodayOffline = v),
};
// the Mac's Today on the machine (relay-server today_get): meetings around now, reminders; a command is queued, then
// answered a moment later as the Mac would. window.__phone.todayOffline(true): the Mac published long ago
let phoneTodayOffline = false;
const phoneTodayQueue: { id: string; kind: string; steps?: unknown[]; mail?: boolean }[] = [];
const phoneTodayResults: { id: string; ok: boolean; text: string; actions?: unknown[] }[] = [];
const phoneDay = (back: number) => new Date(Date.now() + back * 864e5).toLocaleDateString("sv-SE");
const phoneToday = () => {
  const at = (minutes: number) => new Date(Date.now() + minutes * 60000).toISOString();
  const m = (id: string, title: string, from: number, to: number, extra: object = {}) => ({
    id,
    title,
    start: at(from),
    end: at(to),
    join: "",
    people: 4,
    stage: to <= 0 ? "ended" : "upcoming",
    briefing: [],
    note: false,
    wrap: null,
    ...extra,
  });
  return {
    today: phoneDay(0),
    days: [
      {
        date: phoneDay(-1),
        meetings: [m("y1", "Retro with the platform team", -1500, -1440, { note: true, stage: "ended" })],
      },
      {
        date: phoneDay(0),
        meetings: [
          m("e1", "Weekly sync with the design team", -180, -120, {
            stage: "ended",
            note: true,
            wrap: {
              summary:
                "The onboarding flow ships behind a flag on Thursday.\n\n- Copy for step 3 is final\n- Analytics events need a review before launch",
              steps: [
                "Send the analytics event list to Anna",
                "Ask legal about the consent text",
                "Book the launch review",
              ],
              followed: false,
            },
          }),
          m("n1", "Northwind Portal: migration window", 40, 100, {
            briefing: [
              "Confirm the Saturday night window with Pieter",
              "Open question: who restores the media files?",
              "Last time: the staging sync ran 3 h, target is 90 min",
            ],
          }),
          m("l1", "1:1 with Sam", 240, 270, { people: 2 }),
        ],
      },
      { date: phoneDay(1), meetings: [m("t1", "Quarterly planning", 24 * 60 + 60, 24 * 60 + 150, { people: 9 })] },
      { date: phoneDay(2), meetings: [] },
      { date: phoneDay(3), meetings: [] },
    ],
    reminders: [
      { id: "r1", text: "Send the invoice for November", date: phoneDay(-2), overdue: true },
      { id: "r2", text: "Call the accountant about the VAT return", date: phoneDay(0), overdue: false },
    ],
    activity: 95,
  };
};
const phoneNoAnswer = () =>
  Promise.reject("error sending request for url (https://server:7443/info): operation timed out");
const phoneListedKeys = [conv.PERMISSION_KEY, conv.LONG_KEY, conv.QUESTION_KEY, conv.SWITCH_KEY, conv.SENT_FILES_KEY];
// the shared vaults on a relay-server (fixture "shared"): the last rounds, and the one vault's members and open invites
let sharedStatus: Record<string, any> = shared ? vault.sharedStatus(Math.floor(Date.now() / 1000)) : {};
// this Mac is an admin of the first shared vault's member list: Settings › Machines offers the documents switch
for (const s of Object.values(sharedStatus).slice(0, 1)) {
  s.admin = true;
  s.admins = vault.sharedMembers.filter(m => m.role === "admin").map(m => m.fp);
  // shared-unlisted: Design laptop's Relay published its keys after the list was made, so the list lacks it
  s.listed = vault.sharedMembers
    .map(m => m.fp)
    .filter(fp => fixture !== "shared-unlisted" || fp !== vault.sharedMembers[2].fp);
}
// shared-windows: a round on Windows left out two files Windows cannot name and a pair that differs in case only
if (fixture === "shared-windows")
  for (const s of Object.values(sharedStatus))
    Object.assign(s, { names: ["Notes/Q&A: pricing.md", "Notes/aux.md", "Notes/Plan.md", "Notes/plan.md"], held: [] });
if (fixture === "shared-rekey")
  for (const s of Object.values(sharedStatus))
    Object.assign(s, {
      warnings: ["Someone left over an hour ago, and the key has not changed since."],
      rekeying: true,
      changed: [{ fp: vault.sharedMembers[1].fp, name: "Studio Mac" }],
      held: [],
      conflicts: [],
    });
let sharedMembers = structuredClone(vault.sharedMembers);
let sharedInvites = [{ id: "4d2e8a1b6c3f9e70", role: "member", expires: Math.floor(Date.now() / 1000) + 20 * 3600 }];
// a join link the app was launched with (?link=relay://join?…) is kept as lib.rs on_open_url keeps it
const launchJoin = query.get("link")?.startsWith("relay://join?") ? query.get("link") : null;
let pendingInvite: string | null =
  launchJoin ?? (fixture === "shared-invite" ? vault.inviteLink("b81c0e5f2a7d3946") : null);
const hex = (n: number, seed: number) =>
  Array.from({ length: n }, (_, i) => ((i * 7 + seed) % 16).toString(16)).join("");
// the orchestrator's workers (fixture "orch"), changed by orch_stop
const orchOn = fixture === "orch" || fixture === "orch-plain" || fixture === "orch-empty" || fixture === "orch-closed";
// orch-empty: the orchestrator before its first task, no workers and an empty conversation
const orchEmpty = fixture === "orch-empty";
// orch-closed: an empty conversation, and workers the backend still reports whose conversations were all closed
const orchClosed = fixture === "orch-closed";
// plugins (fixture "plugins"): the secrets in the keychain, per plugin id; the tools the example server has
const pluginSecrets = new Map<string, Set<string>>(
  (settings.plugins ?? []).map((p: { id: string; secrets: string[] }) => [p.id, new Set(p.secrets)]),
);
// two views, so the plugin view shows its tabs; the harness serves the dice page for both
const diceViews = [
  { uri: "ui://relay-example/dice", name: "Dice" },
  { uri: "ui://relay-example/history", name: "History" },
];
const diceTools = [
  {
    name: "roll",
    description: "Roll a die with the given number of sides.",
    view: "ui://relay-example/dice",
    app: true,
  },
];
// pipeline-orch: the pipeline's conversation (PR pipeline-orch), four of those workers, on the used-up plan so the
// runner starts nothing while the screenshot is taken
// pipeline-strip(-paused): the stage strip and its cards (fixtures/orchestrator.ts), on the same used-up plan
const pipeStrip = fixture.startsWith("pipeline-strip");
const pipeOrch = fixture === "pipeline-orch" || pipeStrip;
let workers = orchOn && !orchEmpty ? structuredClone(orch.workers) : [];
if (pipeOrch) workers = structuredClone(pipeWorkers) as typeof workers;
// a Slack thread's conversation (#711) in the slack fixtures
if (slackOn) workers = [...workers, structuredClone(orch.mention)];

// ---------- the event plugin: listeners by event, emitted synchronously (a real Tauri event is one task per event)
const listeners = new Map<string, Set<number>>();
const internals = () => (window as any).__TAURI_INTERNALS__;
function emit(event: string, payload: unknown) {
  for (const id of [...(listeners.get(event) || [])]) internals().runCallback(id, { event, id, payload });
}
const emitAgent = (project: string, event: unknown, provider = "claude") => emit("agent", { project, provider, event });
// the background tasks `tasksLive` shows: a build, a watcher and a subagent (its task id is the agent id, as in Claude
// Code: the agents list shows it and can stop it, the tasks list leaves it out)
// what the phone's mock speech recognizer "hears", a word per poll
const SPEECH_DEFAULT = "check why the export skips archived orders and fix it".split(" ");
let SPEECH = SPEECH_DEFAULT;
let hearNext: string[] | null = null; // `__harness.hear`: what the next start hears, once
let lastSend: { project: string; text: string; model: string; provider: string } | null = null; // the last `send`, for voice mode's Desk
let speakingUntil = 0; // voice mode's answer read out: the mock "speaks" 3 s
let speechWords = 0;
let speechOn = false;
// recording a meeting on the phone (record.rs): the recorder runs from record_start; `?phone=waiting` leaves a finished one
// on the phone that the Mac's vault did not take
let recorder: { id: string; started: number } | null = null;
let recorderMeta: unknown = null;

const BG_TASKS = [
  { id: "bk3f9a1c2", kind: "local_bash", description: "Build the Northwind Portal bundle" },
  { id: "bq7d20e5b", kind: "local_bash", description: "Watch the portal redirect tests" },
  { id: "a1b2c3d4e5", kind: "local_agent", agent: "code-explorer", description: "Check the other sync jobs" },
];

// ---------- the embedded terminals: output goes to the Channel the frontend passed, as the backend does (raw bytes)
const PROMPT = "alex@mac ~/vault % ";
const ptys = new Map<number, { channel: number; index: number }>();
let ptyId = 0;
function ptyOut(id: number, text: string) {
  const pty = ptys.get(id);
  if (!pty) return;
  const bytes = new TextEncoder().encode(text);
  internals().runCallback(pty.channel, { index: pty.index++, message: bytes.buffer });
}
// ---------- voice (src-tauri/src/dictation.rs, meeting.rs, anywhere.rs): no microphone in a browser. A recording keeps
// the channel it was given, so `__harness.recordingTick` / `dictationLevel` can play its levels
const channelId = (c: unknown) =>
  typeof c === "object" && c ? (c as { id: number }).id : Number(String(c).split(":")[1]);
const sendTo = (channel: number | null, index: number, message: unknown) =>
  channel !== null && internals().runCallback(channel, { index, message });
let meetingTicks: { channel: number; index: number } | null = null;
// the progress of the recording being written out (a retry of a kept one), for `saveProgress`
let saveProgress: { channel: number; index: number } | null = null;
let keptDiscarded = false; // the kept recording thrown away (meeting_kept_discard)
let dictationLevels: { channel: number; index: number } | null = null;
let dictationTexts: { channel: number; index: number } | null = null; // the composer's live text, when it asked
const voiceModel = (id: string, mb: number, langs: string[], more: { auto?: boolean; stream?: boolean } = {}) => ({
  id,
  mb,
  langs,
  auto: more.auto ?? true,
  stream: more.stream ?? false,
  installed:
    id === "parakeet-v3" ||
    (fixture === "live-text" && id === "nemotron-unified") ||
    (voiceLib && ["cohere-2", "whisper-turbo"].includes(id)),
  downloading: voiceLib && id === "qwen3-asr-0.6b",
  progress: voiceLib && id === "qwen3-asr-0.6b" ? 0.42 : null,
});
// the languages as MODELS in src-tauri/src/dictation.rs has them
const EU = [
  "bg",
  "hr",
  "cs",
  "da",
  "nl",
  "en",
  "et",
  "fi",
  "fr",
  "de",
  "el",
  "hu",
  "it",
  "lv",
  "lt",
  "mt",
  "pl",
  "pt",
  "ro",
  "sk",
  "sl",
  "es",
  "sv",
  "ru",
  "uk",
];
const COHERE = ["en", "fr", "de", "it", "es", "pt", "el", "nl", "pl", "zh", "ja", "ko", "vi", "ar"];
const QWEN = [
  "zh",
  "en",
  "yue",
  "ar",
  "de",
  "fr",
  "es",
  "pt",
  "id",
  "it",
  "ko",
  "ru",
  "th",
  "vi",
  "ja",
  "tr",
  "hi",
  "ms",
  "nl",
  "sv",
  "da",
  "fi",
  "pl",
  "cs",
  "fil",
  "fa",
  "el",
  "ro",
  "hu",
  "mk",
];
const WHISPER = [
  "bg",
  "hr",
  "cs",
  "da",
  "nl",
  "en",
  "et",
  "fi",
  "fr",
  "de",
  "el",
  "hu",
  "it",
  "lv",
  "lt",
  "mt",
  "pl",
  "pt",
  "ro",
  "sk",
  "sl",
  "es",
  "sv",
  "ru",
  "uk",
  "zh",
  "ja",
  "ko",
  "vi",
  "ar",
];
const voiceModels = [
  voiceModel("parakeet-v3", 740, EU),
  voiceModel("nemotron-unified", 740, EU, { stream: true }),
  voiceModel("parakeet-v2", 730, ["en"]),
  voiceModel("canary-1b-v2", 1144, EU, { auto: false }),
  voiceModel("cohere-2", 2352, COHERE),
  voiceModel("cohere", 2411, COHERE, { auto: false }),
  voiceModel("qwen3-asr-0.6b", 850, QWEN),
  voiceModel("qwen3-asr-1.7b", 2185, QWEN),
  voiceModel("whisper-turbo", 886, WHISPER),
  voiceModel("granite-speech-5", 506, ["en"]),
  voiceModel("moonshine-base", 77, ["en"]),
];
// the speaker model (Meetings › Tell speakers apart): here with voice-models, else it comes with the meeting model
const voiceDiarizer = {
  ...voiceModel("nemotron-3-diar", 109, []),
  installed: voiceLib || fixture === "live-text",
};
// fixture kb-changes-inbox: the Inbox's notes (fixtures/inbox.ts)
const inboxOn = fixture.includes("inbox");
const NOW_S = Math.floor(NOW / 1000);
// the machine's GitHub and repos (fixture "github"), changed by Disconnect, Connect and Push
let github = structuredClone(vault.machineGit.github);
const machineRepos = structuredClone(vault.machineGit.repos);

// ---------- commands
const thumb = `data:image/png;base64,${pngBase64(100, 100, "#dfe7f7", "#2f6fdb")}`;
const calls: Call[] = [];
const unmocked = new Set<string>();
let hostOn = false;
const sidKeys = () =>
  Object.fromEntries(conv.conversations.map(c => [c.key, { provider: c.provider, sid: conv.sidOf(c.key) }]));
const terminalAgents = () => [
  ...vault.terminalSessions.map((s, i) => ({
    id: `term-${i + 1}`,
    sessionId: s.sessionId,
    provider: "claude",
    kind: "interactive",
    status: i === 0 ? "busy" : "idle",
    name: s.name,
    startedAt: s.last_at,
  })),
  vault.backgroundBlocked,
];

// what the board pipeline did (fixture "pipeline"): its orch_* calls and its writes to Productive, in order
const pipelineCalls: { cmd: string; args: Args }[] = [];
// every pipeline PR as gh would read it, set with __harness.setPr
let prStatus: Record<string, unknown> = { state: "OPEN", reviewDecision: null, reviews: [], comments: [], inline: [] };
function handle(cmd: string, a: Args): unknown {
  // the phone's backend has no UI state file
  if (location.pathname.endsWith("mobile.html") && cmd.startsWith("ui_state_"))
    return Promise.reject(`Command ${cmd} not found`);
  if ((cmd.startsWith("orch_") && cmd !== "orch_workers") || (cmd === "integration_call" && a.method !== "GET"))
    pipelineCalls.push({ cmd, args: structuredClone(a) });
  switch (cmd) {
    // event plugin
    case "plugin:event|listen": {
      (listeners.get(a.event) ?? listeners.set(a.event, new Set()).get(a.event)!).add(a.handler);
      return a.handler;
    }
    case "plugin:event|unlisten":
      listeners.get(a.event)?.delete(a.eventId);
      return null;
    case "plugin:event|emit":
    case "plugin:event|emit_to":
      emit(a.event, a.payload);
      return null;
    // window, opener
    case "plugin:window|is_focused":
      return true; // no notification banners
    case "plugin:window|theme":
      return settings.theme === "dark" ? "dark" : "light";
    case "plugin:window|set_theme":
    case "webview_theme":
    case "plugin:window|set_title":
    case "plugin:opener|open_url":
      return null;
    // Android's back button (onBackButtonPress, the phone): __harness.pressBack() presses it
    case "plugin:app|register_listener":
      backButton = a.handler as typeof backButton;
      return null;
    case "plugin:app|remove_listener":
      backButton = null;
      return null;
    // the deep-link plugin: the link the app was started with (later ones come as the deep-link://new-url event)
    case "plugin:deep-link|get_current":
      return query.get("link") ? [query.get("link")] : null;

    // Relay's updates and the agent CLIs (Settings › Updates): 0.0.21 installed, 0.0.23 out, 0.0.22 skipped
    case "updates_status":
    case "updates_check":
      return {
        version: "0.0.21",
        checked: Date.parse("2026-10-12T09:41:00Z"),
        latest: "0.0.23",
        error: null,
        releases: [
          {
            version: "0.0.23",
            date: "2026-10-12T08:00:00Z",
            notes:
              "### Added\n\n- **Updates in Settings**: Settings › Updates shows the releases since your version and installs the newest, and updates the coding agents (#190)\n\n### Fixed\n\n- **Cmd-K**: a search for a ticket number finds it on every board",
          },
          {
            version: "0.0.22",
            date: "2026-10-10T08:00:00Z",
            notes: "### Changed\n\n- **Permission cards** wait for `Always allow` answers per tool",
          },
          { version: "0.0.21", date: "2026-10-08T08:00:00Z", notes: "### Added\n\n- an older release, not shown" },
        ],
      };
    case "updates_install":
      [0.2, 0.55, 1].forEach((f, i) =>
        setTimeout(() => emit("update-progress", { done: f * 24e6, total: 24e6 }), 300 * (i + 1)),
      );
      return new Promise(() => {}); // the app restarts
    case "agent_updates":
      return [
        {
          id: "claude",
          name: "Claude Code",
          on: true,
          installed: "2.1.289",
          latest: "2.1.296",
          command:
            "/Users/me/.npm-global/bin/npm install -g --prefix /Users/me/.npm-global @anthropic-ai/claude-code@latest",
        },
        {
          id: "codex",
          name: "Codex",
          on: true,
          installed: "0.162.1",
          latest: "0.162.1",
          command: "/opt/homebrew/bin/brew upgrade codex",
        },
        {
          id: "opencode",
          name: "OpenCode",
          on: false,
          installed: "1.1.6",
          latest: "1.19.0",
          command: fixture === "updates-all" ? "/opt/homebrew/bin/brew upgrade opencode" : null,
        },
        { id: "pi", name: "Pi", on: false, installed: null, latest: null, command: null },
        { id: "antigravity", name: "Antigravity", on: false, installed: null, latest: null, command: null },
      ];
    case "agent_update":
      return new Promise(resolve => setTimeout(() => resolve(null), 400));
    // the sign-in card: the login in the browser takes a moment
    case "agent_login":
      return new Promise(resolve => setTimeout(() => resolve(null), 1500));
    // work machines (fixture "machines": one that speaks an older protocol, "phone", "nomirror" and shared: online)
    case "machine_status":
      // shared-keeper: a server older than this Relay, so its row offers the update
      if (fixture === "shared-keeper") return { ok: true, version: "0.0.3", os: "linux", host: "server", update: true };
      // Relay on a Mac, a release behind; -old: from before it could be updated from another device
      if (fixture.startsWith("macmachine"))
        return {
          ok: true,
          version: macVersion,
          os: "macos",
          host: "Mac mini",
          update: false,
          appUpdate: fixture === "macmachine",
        };
      // addresses: the first address answers
      if (fixture === "addresses") {
        const m = settings.machines[0];
        return {
          ok: true,
          version: "0.0.14",
          os: "linux",
          host: "lserver",
          update: true,
          via: (m.hosts ?? [m.host])[0],
        };
      }
      if (fixture === "phone" || fixture === "mirror" || fixture === "every" || fixture === "nomirror" || shared)
        return { ok: true, version: "0.0.14", os: "linux", host: "server", update: true };
      if (fixture === "github")
        return {
          ok: true,
          version: "0.0.25",
          os: "linux",
          host: "server",
          update: true,
          repos: true,
          claude: claudeVersion,
          agents: { codex: { ...codexThere } },
        };
      return {
        ok: false,
        outdated: "server",
        version: "0.1.0",
        error: "relay-server 0.1.0 speaks protocol 1, this Relay 2",
      };
    // two conversations work on that Mac: they stop only when told so
    case "machine_update":
      if (!a.force) return { busy: 2 };
      macVersion = "0.0.4";
      return { version: macVersion };
    // a pairing for a phone: the line and a QR, here a stand-in square pattern
    case "machine_pair_phone":
      return {
        line: `relay://join?server=192.168.1.2:47800&fp=${"0f9534960dd3570a".padEnd(64, "0")}&code=${"c".repeat(32)}&key=${"k".repeat(64)}&link=${"l".repeat(64)}`,
        ntfy: "https://ntfy.sh/relay-0123456789abcdef0123456789abcdef",
        qr: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" shape-rendering="crispEdges"><rect width="21" height="21" fill="#fff"/><path d="M0 0h7v7H0zM14 0h7v7h-7zM0 14h7v7H0zM9 9h3v3H9zM15 15h2v2h-2z" fill="#000"/></svg>`,
      };
    case "server_setup":
      return { version: "0.0.4", image: "ghcr.io/relay-inc/relay-server" };
    // fixture "mirror": an agent there deleted a folder, the round holds the 9 deletes back; Restore and Delete answer
    case "mirror_status":
      return fixture === "mirror"
        ? {
            at: NOW_S - 40,
            pushed: 12,
            pulled: 3,
            conflicts: [],
            skipped: [],
            errors: [],
            held: Array.from(
              { length: 9 },
              (_, i) => `vault/Contexts/Work/Projects/Harbor CRM/Documents/Note ${i + 1}.md`,
            ),
            locked: false,
            in_ram: true,
          }
        : null;
    case "mirror_allow_deletes":
    case "mirror_restore_held":
      return null;
    case "mirror_progress":
      return null;
    // GitHub and the repos on the machine (fixture "github"): Disconnect, then Connect shows the code, typed 5 s later
    case "machine_github":
      return structuredClone(github);
    case "machine_github_connect":
      return structuredClone(vault.machineGit.device);
    case "machine_github_poll":
      github = structuredClone(vault.machineGit.github);
      return structuredClone(github);
    case "machine_github_disconnect":
      github = { ...github, state: "off", login: "", since: "", name: "", email: "" };
      return null;
    case "machine_repos":
      return structuredClone(machineRepos);
    case "machine_repo_push":
    case "machine_repo_ensure": {
      const repo = machineRepos.find(r => r.name === a.name || r.repo === a.repo) ?? null;
      if (repo && cmd === "machine_repo_push") repo.unpushed = 0;
      return structuredClone(repo);
    }
    // back to this Mac from the machine (fixture "github"): harbor-crm has work there, until pushed or moved anyway.
    // To a machine: two background tasks still run, until the user stops them
    case "move_conversation":
      if (fixture === "github" && a.to !== "" && !a.stopTasks)
        return Promise.reject(
          `bg-tasks:${JSON.stringify({ count: 2, tasks: ["Review PR #412", "Fix the flaky sync tests"] })}`,
        );
      if (fixture !== "github" || a.to !== "" || a.choice) return null;
      return Promise.reject(
        `repo-work:${JSON.stringify({ repo: "acme/harbor-crm", name: "harbor-crm", branch: "relay/server", machine: "Server" })}`,
      );
    case "machine_repo_to_mac":
      return new Promise(resolve =>
        setTimeout(() => resolve({ branch: "relay/server", dir: `/Users/demo/Code/${a.name}` }), 600),
      );
    case "host_status": // fixture "github": a development build, This Mac cannot be a machine; else switched off
      return { supported: fixture !== "github", on: hostOn, running: hostOn, ram: false, fingerprint: "", clients: [] };
    case "host_set":
      hostOn = a.on;
      return { supported: true, on: hostOn, running: hostOn, ram: false, fingerprint: "", clients: [] };
    case "host_pair":
      return `relay://join?server=192.168.1.2:47800&fp=${"0f9534960dd3570a".padEnd(64, "0")}&code=${"c".repeat(32)}`;
    case "retry_cancel":
      return null;
    // shared vaults on a relay-server (src-tauri/src/shared_vaults.rs), fixture "shared"
    case "shared_vaults_status":
      return structuredClone(sharedStatus);
    case "shared_vault_pending_invite": {
      const link = pendingInvite;
      // peek: the main window only looks, the settings window takes it
      if (!a.peek) pendingInvite = null;
      return link;
    }
    case "shared_vault_create": {
      if (!(settings.machines ?? []).some((m: { id: string }) => m.id === a.machine))
        return Promise.reject("pick a paired machine for the vault");
      const machine = settings.machines.find((m: { id: string }) => m.id === a.machine);
      const id = hex(16, 3);
      const { host, port, fp } = machine;
      settings.sharedVaults = [
        ...(settings.sharedVaults ?? []),
        { id, name: a.name.trim(), host, port, fp, folder: a.folder, role: "admin" },
      ];
      return { id, recovery: hex(64, 5) };
    }
    // the key this Mac holds, the same one `shared_vault_create` gave
    case "shared_vault_trust": {
      const s = sharedStatus[a.id];
      if (s) {
        s.changed = (s.changed ?? []).filter((c: { fp: string }) => c.fp !== a.fp);
      }
      return null;
    }
    case "shared_vault_recovery":
      if (!(settings.sharedVaults ?? []).some((x: { id: string }) => x.id === a.id))
        return Promise.reject(`no workspace ${a.id}`);
      return hex(64, 5);
    case "shared_vault_join": {
      const id = /vault=([0-9a-f]{16})/.exec(a.link)?.[1];
      if (!id) return Promise.reject("not an invite link");
      const v = { id, name: "Northwind", host: "192.168.1.2", port: 47800, fp: "", folder: a.folder, role: "member" };
      settings.sharedVaults = [...(settings.sharedVaults ?? []).filter((x: { id: string }) => x.id !== id), v];
      return { id, name: v.name };
    }
    case "shared_vault_invite": {
      const invite = {
        id: hex(16, sharedInvites.length + 1),
        role: a.role,
        expires: Math.floor(Date.now() / 1000) + 86400,
      };
      sharedInvites = [...sharedInvites, invite];
      return { link: vault.inviteLink(invite.id), invite };
    }
    case "shared_vault_info": {
      const v = (settings.sharedVaults ?? []).find((x: { id: string }) => x.id === a.id);
      if (!v) return Promise.reject(`no workspace ${a.id}`);
      if (v.team)
        return {
          vault: {
            id: v.id,
            name: v.name,
            role: v.role,
            members: [],
            invites: [],
            team: true,
            accounts: structuredClone(teamAccounts),
          },
          me: vault.SHARED_ME,
        };
      if (fixture === "shared-keeper" && v.role !== "admin") {
        v.role = "admin";
        settings.machines = [...(settings.machines ?? []), structuredClone(vault.keeperMachine)];
      }
      const invites = v.role === "admin" ? structuredClone(sharedInvites) : [];
      return {
        vault: { id: v.id, name: v.name, role: v.role, members: structuredClone(sharedMembers), invites },
        me: vault.SHARED_ME,
      };
    }
    // a server of this Mac's made an organisation (src-tauri/src/team.rs team_convert): its workspace with the three
    // members, their devices and a phone linked to the Studio Mac
    case "team_convert_check":
      return {
        workspaces: [{ id: vault.SHARED_ID, name: "Northwind", here: true, members: structuredClone(sharedMembers) }],
        devices: [
          ...sharedMembers.map(m => ({ fp: m.fp, name: m.name, paired: m.fp === vault.SHARED_ME, phone: false })),
          { fp: "4d1e".padEnd(64, "d"), name: "Studio iPhone", paired: false, phone: true },
        ],
        me: vault.SHARED_ME,
      };
    case "team_convert":
      settings.teams = [
        { host: "192.168.1.2", port: 47800, fp: vault.HUB_FP, email: a.email, admin: true, name: a.name },
      ];
      settings.sharedVaults = (settings.sharedVaults ?? []).map((v: object) => ({ ...v, team: true }));
      settings.machines = [];
      return { email: a.email, admin: true, name: a.name };
    // team servers (src-tauri/src/team.rs)
    case "team_login":
      settings.teams = [structuredClone(vault.team)];
      return { email: vault.team.email, admin: true, name: vault.ORG_NAME };
    // what a team server says before logging in: its organisation's name, no sign-in
    case "team_peek":
      return { team: true, name: vault.ORG_NAME, sso: null };
    case "team_me":
      return structuredClone(teamMe);
    // the organisation's server, one release behind this app (server_setup's 0.0.4), which takes an update from here
    case "team_server_info":
      return {
        version: serverVersion,
        update: true,
        claude: claudeVersion,
        claudeUpdate: true,
        agents: { codex: { ...codexThere } },
      };
    case "server_login":
      if (a.agent === "codex") {
        if (a.step === "start") {
          codexAsks = 0;
          return { url: "https://auth.openai.com/codex/device", code: "HRNS-12345" };
        }
        if (a.step === "cancel") codexAsks = -1;
        if (codexAsks >= 0 && ++codexAsks > 2) {
          codexAsks = -1;
          codexIn = true;
        }
        return { loggedIn: codexIn, email: null, pending: codexAsks >= 0, error: null };
      }
      if (a.step === "start") return { url: "https://claude.ai/oauth/authorize?z-harness" };
      if (a.step === "code") {
        if (a.code !== "good-code") return Promise.reject("Couldn't log in: That code wasn't accepted.");
        claudeEmail = "alex@example.com";
      }
      return { loggedIn: !!claudeEmail, email: claudeEmail || null, pending: false };
    case "machine_agent_update":
    // an agent's own update there downloads a moment, then reports the version before and after
    case "team_server_agent_update": {
      if (a.agent === "codex") {
        const before = codexThere.version;
        Object.assign(codexThere, { version: "0.179.0", sandbox: false });
        return new Promise(resolve =>
          setTimeout(() => resolve({ before, after: "0.179.0", output: "installed successfully" }), 600),
        );
      }
      const before = claudeVersion;
      claudeVersion = "2.1.4";
      return new Promise(resolve =>
        setTimeout(() => resolve({ before, after: claudeVersion, output: "Successfully updated" }), 600),
      );
    }
    case "team_server_update":
      serverVersion = "0.0.4";
      return { version: serverVersion };
    case "team_link":
      return vault.teamLink();
    case "team_open":
    case "team_create": {
      const w = teamMe.workspaces.find(x => x.id === a.id) ?? {
        id: hex(16, teamMe.workspaces.length + 9),
        name: a.name,
        role: "admin",
        nohistory: !!a.nohistory,
        here: null,
      };
      if (!teamMe.workspaces.includes(w)) teamMe.workspaces.push(w);
      w.here = a.folder;
      const { here: _, ...rest } = w;
      settings.sharedVaults = [
        ...(settings.sharedVaults ?? []),
        { ...rest, host: vault.team.host, port: vault.team.port, fp: vault.TEAM_FP, folder: a.folder, team: true },
      ];
      return null;
    }
    case "team_logout":
      settings.teams = [];
      settings.sharedVaults = (settings.sharedVaults ?? []).filter((x: { team?: boolean }) => !x.team);
      return null;
    case "sso_cancel":
      return null;
    case "team_call": {
      const r = a.req;
      if (r.op === "team_overview") {
        if (teamMember) return Promise.reject("only an organisation admin sees the whole server");
        return structuredClone(teamOverview);
      }
      // as relay-server's team.rs: an account made when there is none, the role in `vault`, and a link for one device
      if (r.op === "team_invite") {
        if (!teamAccounts.some(x => x.email === r.email) && r.vault)
          teamAccounts = [...teamAccounts, { email: r.email, role: r.role }];
        const id = hex(16, ++teamInviteSeq);
        if (!teamOverview.accounts.some(x => x.email === r.email))
          teamOverview.accounts.push({ email: r.email, admin: !!r.admin, off: false, devices: 0 });
        const w = teamOverview.workspaces.find(x => x.id === r.vault);
        if (w) w.members = { ...w.members, [r.email]: r.role };
        const expires = Math.floor(Date.now() / 1000) + 7 * 86400;
        teamOverview.invites.push({ id, email: r.email, expires });
        return { invite: id, code: "c".repeat(64), email: r.email, expires, link: vault.teamLink(id) };
      }
      if (r.op === "team_member") {
        teamAccounts = r.role
          ? teamAccounts.map(x => (x.email === r.email ? { ...x, role: r.role } : x))
          : teamAccounts.filter(x => x.email !== r.email);
        const w = teamOverview.workspaces.find(x => x.id === r.vault);
        if (w) {
          const members: Record<string, string> = { ...w.members };
          if (r.role) members[r.email] = r.role;
          else delete members[r.email];
          w.members = members;
        }
        return {};
      }
      if (r.op === "team_account") {
        teamOverview.accounts = teamOverview.accounts.map(x =>
          x.email === r.email
            ? { ...x, ...("admin" in r ? { admin: r.admin } : {}), ...("off" in r ? { off: r.off } : {}) }
            : x,
        );
        return {};
      }
      if (r.op === "team_name") {
        teamMe = { ...teamMe, name: r.name };
        settings.teams = (settings.teams ?? []).map((x: { fp: string }) =>
          x.fp === a.fp ? { ...x, name: r.name } : x,
        );
        return { name: r.name };
      }
      if (r.op === "team_sso") {
        teamOverview = { ...teamOverview, sso: r.sso };
        return {};
      }
      // the shared bot: its state for anyone, the rest for an organisation admin, tokens checked by prefix as the server does
      if (r.op === "slack_bot") return structuredClone(teamSlackBot);
      if (r.op.startsWith("slack_bot_") && teamMember)
        return Promise.reject("only an organisation admin sets the team's Slack bot");
      if (r.op === "slack_bot_manifest")
        return {
          manifest: {
            display_information: { name: vault.ORG_NAME, description: "Relay for the team" },
            settings: { socket_mode_enabled: true, interactivity: { is_enabled: true } },
            oauth_config: { scopes: { bot: ["app_mentions:read", "chat:write", "im:history", "users:read.email"] } },
          },
        };
      if (r.op === "slack_bot_set") {
        if (!String(r.app).startsWith("xapp-") || !String(r.bot).startsWith("xoxb-"))
          return Promise.reject("an app-level token starts with xapp-, a bot token with xoxb-");
        teamSlackBot = { set: true, team: "Bluebird Studio", botUser: "U0RELAY", state: "connecting", reason: null };
        return structuredClone(teamSlackBot);
      }
      if (r.op === "slack_bot_unset") return (teamSlackBot = { set: false });
      if (r.op === "team_invite_revoke") {
        teamOverview = { ...teamOverview, invites: teamOverview.invites.filter(i => i.id !== r.invite) };
        return {};
      }
      return Promise.reject(`unknown ${r.op}`);
    }
    case "shared_vault_invite_revoke":
      sharedInvites = sharedInvites.filter(i => i.id !== a.invite);
      return null;
    case "shared_vault_remove":
      if (a.fp === vault.SHARED_ME) {
        settings.sharedVaults = (settings.sharedVaults ?? []).filter((x: { id: string }) => x.id !== a.id);
        delete sharedStatus[a.id];
      } else sharedMembers = sharedMembers.filter(m => m.fp !== a.fp);
      return null;
    case "shared_vault_held":
      // the next round: the held deletes the user saw (`paths`) went through or came back, newer ones stay held
      if (sharedStatus[a.id]) {
        const held = sharedStatus[a.id].held.filter((path: string) => !a.paths.includes(path));
        sharedStatus = { ...sharedStatus, [a.id]: { ...sharedStatus[a.id], held } };
      }
      setTimeout(() => emit("shared-vaults", structuredClone(sharedStatus)), 300);
      return null;
    case "set_machine_hosts": {
      if (!a.hosts.length || !a.hosts.every((h: string) => /^[A-Za-z0-9.:-]{1,253}$/.test(h)))
        return Promise.reject("Not a valid address for a work machine");
      settings = {
        ...settings,
        machines: settings.machines.map((m: { id: string }) =>
          m.id === a.id ? { ...m, host: a.hosts[0], hosts: a.hosts } : m,
        ),
      };
      return null;
    }
    case "set_machines_default":
      settings = { ...settings, machines_default: a.id };
      return null;
    case "set_machine_mirror":
      settings = {
        ...settings,
        machines: settings.machines.map((m: { id: string }) =>
          m.id === a.id ? { ...m, mirror: { exclude: a.exclude, every: a.every } } : m,
        ),
      };
      return null;
    case "machine_forget":
      settings = { ...settings, machines: settings.machines.filter((m: { id: string }) => m.id !== a.id) };
      return null;
    case "machine_pair": {
      const fp = String(a.line).match(/fp=([0-9a-f]{64})/)?.[1];
      if (!fp) return Promise.reject("That is not a pairing line");
      const machine = {
        id: fp.slice(0, 12),
        name: a.name || "server",
        host: "192.168.1.2",
        port: 47800,
        fp,
        ...(a.sharedOnly ? { sharedOnly: true } : {}),
      };
      settings = { ...settings, machines: [...settings.machines.filter((m: { fp: string }) => m.fp !== fp), machine] };
      return machine;
    }
    case "machines_list":
      if (machineDown)
        return [{ id: "a1b2c3d4e5f6", name: "Server", online: false, default: false, runs: ["claude", "codex"] }];
      if (fixture === "github" || fixture === "accounts-machine" || fixture === "orch" || autoFixture)
        return [{ id: "a1b2c3d4e5f6", name: "Server", online: true, default: false, runs: ["claude", "codex"] }];
      // shared: its Team server, so a new main-vault conversation's Runs on shows next to the Vault pick
      return shared
        ? [{ id: "a1b2c3d4e5f6", name: "Team server", online: true, default: false, runs: ["claude", "codex"] }]
        : [];
    // fixture "github": the Harbor CRM conversation that asks a question runs on Server
    case "chat_machines":
      if (machineDown) return { [conv.LONG_KEY]: { machine: "Server", id: "a1b2c3d4e5f6", cwd: "/home/relay/vault" } };
      // fixture accounts-machine: the conversation the account views open runs on Server, with two logins there
      if (fixture === "accounts-machine")
        return { [conv.SWITCH_KEY]: { machine: "Server", id: "a1b2c3d4e5f6", cwd: "/home/relay/vault" } };
      return fixture === "github"
        ? { [conv.QUESTION_KEY]: { machine: "Server", id: "a1b2c3d4e5f6", cwd: "/home/relay/vault" } }
        : {};

    // settings, language, vault
    case "get_settings":
      return structuredClone(settings);
    case "set_settings":
      // the shared vaults are the backend's own: what the window sends for them is ignored
      settings = {
        ...structuredClone(a.settings),
        sharedVaults: settings.sharedVaults,
        teams: settings.teams,
        slack: settings.slack,
      };
      if (settings.vault) vaultOk = true;
      return structuredClone(settings);
    case "ui_lang":
      return settings.language === "system" || !settings.language ? "en" : settings.language;
    case "ui_locale":
      return "en-GB";
    case "vault_status":
      return vault.vaultStatus(vaultOk);
    case "extra_vaults_status":
      return shared ? vault.teamStatus : [];
    case "detect_vault":
    case "check_vault":
      return { ...vault.vaultStatus(true), vault: a.path, ...(a.map ? { map: a.map } : {}) };
    case "create_default_vault":
      return { ...vault.vaultStatus(true), vault: "/Users/me/Relay" };
    case "pick_folder":
      return harness.pickFolder;
    case "pick_path": // an audio file (the meeting's Upload recording) is the first of `pickFiles`
      return a.extensions ? (harness.pickFiles[0] ?? null) : null;
    // files attached by their path (src-tauri/src/files.rs)
    case "pick_files":
      return [...harness.pickFiles];
    case "pasted_files":
      return [...harness.pastedFiles];
    case "copy_text":
      return null;
    case "read_image": {
      const type = (
        { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp" } as Record<
          string,
          string
        >
      )[String(a.path).split(".").pop()!.toLowerCase()];
      if (!type) return Promise.reject("not a picture");
      return [type, pngBase64(120, 80, "#e8efe3", "#3f8f4f")];
    }
    // files inside a page (src-tauri/src/attach.rs)
    case "embed_info":
      return (a.targets as string[]).map(t => views.baseInfo(t) ?? embeds.info([t])[0]);
    case "attach_dest":
      return "Attachments/2026";
    case "attach_save":
      attached.push({ page: String(a.page), name: String(a.name), bytes: String(a.data).length });
      return { path: `Attachments/2026/${a.name}`, link: a.name };
    case "attach_copy":
      return (a.paths as string[]).map(path => {
        const name = path.split("/").pop()!;
        attached.push({ page: String(a.page), name });
        return name === embeds.DUMP
          ? { tooLarge: true, name, size: 312_000_000 }
          : { path: `Attachments/2026/${name}`, link: name };
      });
    case "file_fetch": // a conversation's file is on this Mac in the harness, unless __harness.fileFetch says why not
      return fileFetchFails ? Promise.reject(fileFetchFails) : a.path;
    case "open_file":
      return String(a.path).includes("missing") ? Promise.reject("not found") : null;
    case "snapshot": {
      const base = vault.snapshot(reminders);
      // with the contexts and projects made from the Pages tab, and the states set there
      const all = [...base.projects, ...madeProjects].map(p => (states[p.name] ? { ...p, state: states[p.name] } : p));
      const snap = {
        ...base,
        projects: all,
        contexts: { [vault.VAULT]: [...new Set([...all.map(p => p.context), ...madeContexts])].sort() },
      };
      if (!shared) return snap;
      // a project moved by migrate_project lives in its new vault under its new key
      const own = snap.projects.map(p =>
        moved[p.name] ? { ...p, ...moved[p.name], label: p.name } : { ...p, vault: vault.VAULT, label: p.name },
      );
      return { ...snap, projects: [...own, ...vault.teamProjects] };
    }
    case "vault_notes":
      return {
        root: vault.VAULT,
        notes: shared
          ? [
              ...pageList(),
              ...vault.teamNotes,
              "/Users/me/Shared/Northwind/Clients/Northwind.md",
              "/Users/me/Shared/Northwind/CLAUDE.md",
              "/Users/me/Shared/Northwind/System/rules/team.md",
            ]
          : pageList(),
      };
    // the Pages tab's file operations, on the main vault's list (a move counts 3 links in 2 notes)
    case "create_note": {
      const folder = pageRel(a.parent);
      const path = `${folder ? `${folder}/` : ""}${String(a.name)}${a.folder ? "" : ".md"}`;
      if (!a.folder) {
        pages = [...pageList(), path];
        written.set(path, { text: "", hash: "h0" }); // an empty file, as the backend makes it
      }
      return path;
    }
    // contexts and projects from the Pages tab: a project's note goes to Contexts/<context>/Projects/<name>/
    case "create_context": {
      const path = `Contexts/${String(a.name)}/${String(a.name)}.md`;
      madeContexts.push(String(a.name));
      pages = [...pageList(), path];
      return path;
    }
    case "create_project": {
      const path = `Contexts/${String(a.context)}/Projects/${String(a.name)}/${String(a.name)}.md`;
      pages = [...pageList(), path];
      madeProjects.push({
        ...vault.snapshot().projects[0],
        name: String(a.name),
        context: String(a.context),
        state: String(a.status),
        summary: "",
        open: null,
        open_items: [],
        stand: null,
        aliases: [],
      });
      return path;
    }
    case "project_kinds":
      return ["Product", "Initiative", "Platform"];
    case "set_project_state":
      states[String(a.name)] = String(a.status);
      return null;
    // the workspace check: a few of each kind, gone once repaired
    case "vault_check":
      // fixture windows: a Windows computer without Git Bash, jq and Python (vaultcheck.rs missing_tools)
      return [
        ...VAULT_FINDINGS,
        ...(fixture === "windows"
          ? ["python", "bash", "jq"].map(t =>
              finding("missing_tool", t === "python" ? "System/scripts/build-index.py" : "System/hooks", t, [], false),
            )
          : []),
      ].filter(f => !repaired.has(f.id));
    case "vault_garden":
      return gardenFindings();
    case "garden_about":
      gardenDone.add(String(a.path));
      aboutSet.push([String(a.path), String(a.project)]);
      {
        // the note's about: set, as lib.rs `garden_about` writes it: the Pages tab's tree by type moves it (issue 420)
        const path = String(a.path);
        const about = `about: "[[${a.project}]]"`;
        const text = textOfNote(path);
        const next = text.startsWith("---\n")
          ? `---\n${about}\n${text.slice(4).replace(/^about:.*\n/m, "")}`
          : `---\n${about}\n---\n${text}`;
        written.set(path, { text: next, hash: `h${Date.now()}` });
      }
      return null;
    case "garden_ask": {
      const paths = (a.paths as string[]).slice(0, 20);
      const stem = (p: string) => p.split("/").pop()!.replace(/\.md$/, "");
      const edits = paths.map(p => [p, mockAction(String(a.action), p, null)[1][0][1]] as [string, string | null]);
      paths.forEach(p => gardenDone.add(p));
      recordChange(
        `action:${a.action}`,
        paths.length > 1 ? `${stem(paths[0])} +${paths.length - 1}` : stem(paths[0] ?? ""),
        `Ran ${a.action} on ${paths.length} notes`,
        edits,
      );
      return null;
    }
    case "tidy_preview":
      return TIDY;
    case "tidy_apply":
      tidied = true;
      return TIDY;
    case "tidy_undo":
      tidied = false;
      repaired.clear();
      return TIDY.moves.length;
    case "vault_repair_preview":
      return (a.ids as string[]).flatMap(id => repairChanges(VAULT_FINDINGS.find(f => f.id === id)!));
    case "vault_repair":
      (a.ids as string[]).forEach(id => repaired.add(id));
      return (a.ids as string[]).length;
    case "project_row":
      return a.row == null ? `| [[${String(a.name)}]] | Active | 2026-10-29 |  |` : null;
    case "free_page_name":
      return pageList().includes(`${pageRel(a.parent) ? `${pageRel(a.parent)}/` : ""}${String(a.name)}.md`)
        ? `${String(a.name)} 1`
        : String(a.name);
    case "duplicate_note": {
      const path = pageRel(a.target).replace(/\.md$/, " copy.md");
      pages = [...pageList(), path];
      return path;
    }
    case "move_path": {
      const [from, to] = [pageRel(a.from), pageRel(a.to)];
      if (!a.dry)
        pages = pageList().map(p => (p === from ? to : p.startsWith(`${from}/`) ? to + p.slice(from.length) : p));
      return { links: 3, notes: 2, path: to };
    }
    case "trash_path": {
      const path = pageRel(a.target);
      trashed.set(
        path,
        pageList().filter(p => p === path || p.startsWith(`${path}/`)),
      );
      pages = pageList().filter(p => !trashed.get(path)!.includes(p));
      return { root: vault.VAULT, trash: `.trash/${path.split("/").pop()}`, path };
    }
    case "restore_path":
      pages = [...pageList(), ...(trashed.get(String(a.path)) ?? [])];
      trashed.delete(String(a.path));
      return null;
    case "note_by_event":
      return eventNotes.get(String(a.event)) ?? null;
    case "note_home":
      return `Calendar/Meetings/${String(a.day).slice(0, 4)}`;
    case "read_note": {
      // a meeting note (`YYYY-MM-DD Title`) exists only when it was made or set with __harness.meetingNote
      const target = String(a.target);
      const made = [...written.keys()].find(k => k === target || k.endsWith(`/${target.replace(/\.md$/, "")}.md`));
      if (made) a.target = made;
      else if (
        /(^|\/)\d{4}-\d\d-\d\d /.test(target) &&
        !target.includes(vault.BRIEFING_NOTE) &&
        !pageList().some(n => n === target || n.endsWith(`/${target.replace(/\.md$/, "")}.md`))
      )
        return Promise.reject(`not found: ${target}`);
      const team = shared && vault.teamNotes.find(n => n.endsWith(`/${String(a.target).replace(/\.md$/, "")}.md`));
      const modified = Date.now() - 2 * 3600_000; // a page reads "Edited 2 h ago"
      lastPage = String(a.target);
      const note = vault.noteText(a.target);
      const read = { ...note, modified, ...written.get(String(a.target)), ...written.get(note.path) };
      const answer = team ? { ...read, path: team, hash: "h0" } : { hash: "h0", ...read };
      return readsAfter ? new Promise(done => setTimeout(() => done(answer), readsAfter)) : answer;
    }
    case "property_values":
      return (
        (
          { status: ["Active", "Blocked", "Quiet", "Paused"], type: ["Document", "Product", "Meeting"] } as Record<
            string,
            string[]
          >
        )[String(a.key)] ?? []
      );
    case "page_history": {
      // three sessions of the page's note: the newest is the note now, each older one a few lines shorter
      const now = String(vault.noteText(a.path).text ?? "");
      const cut = (n: number) => now.split("\n").slice(0, -n).join("\n") + "\n";
      const at = Date.now();
      return {
        kind: "doc",
        versions: [
          { key: "9", author: "Ana Vos", by: ["claude"], at: at - 20 * 60_000, text: now, added: 3, removed: 0 },
          { key: "6", author: "Ben Lauwers", by: [""], at: at - 3 * 3600_000, text: cut(3), added: 4, removed: 1 },
          { key: "2", author: "Ana Vos", by: ["disk"], at: at - 2 * 86_400_000, text: cut(7), added: 12, removed: 0 },
        ],
      };
    }
    case "page_comments": {
      // a note of this Mac's own: one open thread with a reply, one resolved; what the page adds comes after them
      const path = commentKey(a.path);
      if (!comments.has(path)) {
        const at = Date.now();
        comments.set(path, [
          {
            id: "c1",
            by: "Ana Vos",
            mine: false,
            k: "comment",
            t: "Is this still the first thing to do?",
            q: "First open loop",
            a: { o: 0 },
            m: teamComments ? [ME] : undefined,
            at: at - 3 * 3600_000,
          },
          {
            id: "r1",
            by: "Ben Lauwers",
            mine: false,
            k: "reply",
            on: "c1",
            t: "Yes, before the demo.",
            at: at - 2 * 3600_000,
          },
          {
            id: "c2",
            by: "Ana Vos",
            mine: false,
            k: "comment",
            t: "Which repo is the old one?",
            q: "The previous repo is archived",
            a: { o: 0 },
            at: at - 26 * 3600_000,
          },
          { id: "x2", by: "Ben Lauwers", mine: false, k: "resolve", on: "c2", at: at - 25 * 3600_000 },
        ]);
      }
      const threads = threadsOf(comments.get(path)!);
      return teamComments ? { kind: "doc", doc: "d1", members: MEMBERS, threads } : { kind: "file", threads };
    }
    case "workspace_inbox":
      return [...comments].flatMap(([page, all]) =>
        threadsOf(all)
          .filter(t => !t.resolved && t.mentionsMe)
          .map(thread => ({ page, thread })),
      );
    case "page_comment": {
      const list = comments.get(commentKey(a.path)) ?? [];
      const id = `n${list.length + 1}`;
      list.push({
        id,
        by: "You",
        mine: true,
        k: String(a.kind),
        on: String(a.on),
        t: String(a.text),
        q: String(a.quote),
        a: a.anchor,
        m: (a.mentions as string[] | undefined) ?? [],
        at: Date.now(),
      });
      comments.set(commentKey(a.path), list);
      return id;
    }
    case "page_restore": {
      const hash = `h${++writes}`;
      written.set(String(a.path), { text: String(a.text), hash });
      return null;
    }
    case "write_note": {
      // a file changed on disk since the page read it (its hash, or __harness.changeOnDisk): refused unless forced
      const held = written.get(String(a.target))?.hash;
      if (!a.force && (diskChanged || (held && held !== a.expect))) return Promise.reject("changed");
      if (writeFails) return Promise.reject(writeFails);
      diskChanged = false;
      const hash = `h${++writes}`;
      written.set(String(a.target), { text: String(a.text), hash });
      lastSaved = String(a.target);
      return { hash };
    }
    case "shared_vault_admin": {
      // an admin's Make admin / Make member: the member list, and the server's role that follows it
      const s = sharedStatus[a.id];
      if (s?.admins) s.admins = a.on ? [...s.admins, a.fp] : s.admins.filter((fp: string) => fp !== a.fp);
      sharedMembers = sharedMembers.map(m => (m.fp === a.fp ? { ...m, role: a.on ? "admin" : "member" } : m));
      return null;
    }
    case "shared_vault_add": {
      // an admin's Add to list: the member is on the member list now, as member
      const s = sharedStatus[a.id];
      if (s?.listed) s.listed = [...s.listed.filter((fp: string) => fp !== a.fp), a.fp];
      return null;
    }
    case "shared_vault_docs": {
      // an admin's switch: the member list now says the notes are documents (or not)
      const s = sharedStatus[a.id];
      if (s) s.docs = !!a.on;
      return null;
    }
    case "shared_doc_open": {
      // shared-live: an absolute page (another workspace's note) is a document, seeded once from the note's text
      if (!live || !String(a.path).startsWith("/")) return null;
      if (!liveDoc.getText("md").length) liveDoc.getText("md").insert(0, vault.noteText(String(a.path)).text);
      return { vault: "v1", doc: "d1", state: b64(Y.encodeStateAsUpdate(liveDoc)), me: "me", name: "Alex" };
    }
    case "shared_doc_edit":
      Y.applyUpdate(liveDoc, unb64(String(a.update)), "editor");
      return null;
    case "shared_awareness":
      liveCursors.push(String(a.body));
      return null;
    case "shared_doc_absorb":
      // a shared workspace's document taking a file change: nothing to show in the harness
      return null;
    case "project_icons":
      return vault.projectIcons();
    case "project_repos":
      return aikidoFixture
        ? { ...vault.projectRepos, "Orchard Health": ["acme/orchard-web", "acme/orchard-api"] }
        : vault.projectRepos;
    case "capture_proposals":
      // fixture capture: a closed conversation leaves two changes for the vault (Today's capture item)
      return fixture === "capture"
        ? [
            {
              title: "Launch date decided",
              file: "Contexts/Agency/Portfolio/Portal/Portal.md",
              change: "Add to **Status**: launch on 1 November (decided today), the launch mail is Jan's.",
            },
            {
              title: "Follow-up with Jan",
              file: "Resources/Meta/Claude/reminders.md",
              change: "- 2026-10-28: check that Jan has the launch mail ready",
            },
          ]
        : [];
    case "favicons":
    case "find_icon_sites":
    case "integration_import":
      return {};
    case "design_show":
    case "design_bounds":
    case "design_hide":
    case "set_project_icon":
    case "move_chat_workspace":
    // a project moved or copied to another workspace: what goes, a team workspace's warning, and Northwind Portal into
    // the side vault, which has a project of that name
    case "migrate_project": {
      const name = String(a.project).split("\u001f")[0];
      const team = vault.sharedVaults.some(v => v.folder === a.to);
      const contexts = team ? ["Team", "Work"] : ["Agency", "Team"];
      const context = String(a.context) || (contexts.includes("Agency") ? "Agency" : contexts[0]);
      const base = `Contexts/${context}/${team ? "Projects" : "Portfolio"}/${name}`;
      const files = [`${base}/Documents/Kick-off.md`, `${base}/Documents/Scope.md`, `${base}/${name}.md`];
      const clash = a.to === vault.TEAM_VAULT && name === "Northwind Portal";
      const key = `${name}\u001f5f2c8e91a7d04b36`;
      // on a move each started conversation goes along, except one that read mail into a team workspace
      const chats =
        a.mode === "move"
          ? (a.chats ?? []).map((c: any) => ({
              key: c.key,
              title: c.title,
              moves: !(team && c.mail),
              why: team && c.mail ? "mail" : "",
            }))
          : [];
      if (!a.dry && a.mode === "move") moved[name] = { name: key, vault: String(a.to) };
      return {
        chats,
        files,
        scratch: 1,
        skipped: team ? [`Contexts/Agency/Portfolio/${name}/.claude/settings.json`] : [],
        conflicts: clash ? [name, `${base}/${name}.md`] : [],
        row: true,
        card: team,
        icon: true,
        repos: 1,
        contexts,
        context,
        team,
        key,
      };
    }
    case "set_project_repos":
    case "ignore_repo":
      return null;
    case "reminder":
      reminders = vault.remindersAfter(reminders, a.action, a, 0);
      return reminders.find(r => r.id === a.id)?.date ?? "";
    case "reminder_add":
      reminders = vault.remindersAfter(reminders, "add", a, ++added);
      return reminders.at(-1)!.id;

    // agents and conversations
    case "agents_status":
      if (fixture === "antigravity") return integ.agentsStatusAntigravity;
      return fixture === "models" ? integ.agentsStatusManyModels : integ.agentsStatus;
    case "agent_commands":
      return integ.agentCommands(a.provider);
    // a conversation's own account and limit rule (the composer's "…"), in memory
    // the account the next message runs on: the pin, else Work (auto-switch moved there, fixture accounts); on Server
    // (fixture accounts-machine) its own login unless another of its two is pinned
    case "conversation_account": {
      if (fixture === "accounts-machine" && a.key === conv.SWITCH_KEY) {
        const logins = [
          {
            account: "@a1b2c3d4e5f6:",
            email: "server@acme.dev",
            limits: integ.usageLimitsAccounts[0].accounts![0].limits,
          },
          {
            account: "@a1b2c3d4e5f6:/home/relay/.claude/accounts/team",
            email: "team@acme.dev",
            limits: integ.usageLimitsAccounts[0].accounts![1].limits,
          },
        ];
        const account = pins[a.key]?.account ?? logins[0].account;
        return { account, email: logins.find(l => l.account === account)?.email, machine: "Server", logins };
      }
      const account = pins[a.key]?.account ?? "/Users/demo/.claude-work";
      return { account, email: account ? "work@acme.dev" : "demo@acme.dev" };
    }
    case "conversation_pin":
      return structuredClone(pins[a.key] ?? {});
    case "set_conversation_pin":
      pins[a.key] = structuredClone(a.pin);
      return null;
    case "conversation_answers":
      return { mode: answerModes[a.key] ?? "", live: phoneHosted };
    case "set_conversation_answers":
      answerModes[a.key] = a.mode;
      return null;
    case "agent_mcp": {
      // a sign-in or a new try connects, a switch flips; a server still starting is up the next time (per agent)
      let mcp = mcpOf[a.provider] ?? [];
      if (a.op.op !== "status")
        mcp = mcpOf[a.provider] = mcp.map(m => (m.status === "pending" ? { ...m, status: "connected" } : m));
      const row = mcp.find(m => m.name === a.op.server);
      if (row && a.op.op === "toggle") row.status = a.op.on ? "connected" : "disabled";
      else if (row && a.op.op !== "status" && !row.connector) Object.assign(row, { status: "connected", error: null });
      return structuredClone(mcp);
    }
    case "agent_plugins": {
      // each action changes the lists in memory and answers with them; a made-up plugin or a source with "bad" is refused
      const op = a.op;
      const c = agentPluginLists[a.provider];
      if (!c) throw "no plugins here";
      const row = c.installed.find(p => p.id === op.plugin);
      if (op.op === "install") {
        const found = c.available.find(p => p.id === op.plugin);
        if (!found) throw `Plugin "${op.plugin}" not found in any marketplace.`;
        if (found.name === "tracker-sync")
          throw `Plugin "tracker-sync" needs options set before it installs (claude plugin configure).`;
        c.available = c.available.filter(p => p !== found);
        c.installed.push({ ...found, version: "1.0.0", scope: op.scope ?? "user", enabled: true });
      } else if (op.op === "uninstall" && row) {
        c.installed = c.installed.filter(p => p !== row);
        c.available.push({
          id: row.id,
          name: row.name,
          marketplace: row.marketplace,
          description: row.description,
          installs: null,
        });
      } else if (row && (op.op === "enable" || op.op === "disable")) row.enabled = op.op === "enable";
      else if (op.op === "marketplace_add") {
        if (String(op.source).includes("bad"))
          throw "Failed to add marketplace: could not read a marketplace.json at that source";
        c.marketplaces.push({ name: String(op.source).split("/").pop(), from: op.source });
      } else if (op.op === "marketplace_remove") c.marketplaces = c.marketplaces.filter(m => m.name !== op.name);
      return structuredClone(c);
    }
    case "agent_skills":
      return integ.agentSkills(a.provider);
    case "agent_reload":
      return true;
    case "action_config":
      return { actions: integ.actions, config: structuredClone(actionConfig) };
    case "set_action_config":
      if (Object.keys(a.entry).length) actionConfig[a.ext] = a.entry;
      else delete actionConfig[a.ext];
      return structuredClone(actionConfig);
    case "chats":
      // the backend has a session for the coordinator and its workers too
      return [...conv.conversations.map(c => c.key), ...(orchOn ? [orch.ORCH, ...workers.map(w => w.key)] : [])];
    case "chat_providers":
      return Object.fromEntries(conv.conversations.map(c => [c.key, c.provider]));
    case "app_sids":
      return conv.conversations.map(c => conv.sidOf(c.key));
    case "app_sessions":
      return sidKeys();
    case "activity": {
      // the user's own messages that day in the first four sessions: 9:00, 11:00 and 14:00, a little shifted per session
      const day = Date.parse(`${a.date}T00:00:00+02:00`);
      return Object.fromEntries(
        (a.sessions as string[])
          .slice(0, 4)
          .map((sid, i) => [sid, [9, 9.2, 11, 11.1, 14].map(h => day + (h + i * 0.05) * 3600_000)]),
      );
    }
    case "agents":
      return terminalAgents();
    case "running":
      return {}; // conversation key -> turns running, for the processes the app started
    // the Mac's pipelines as the server keeps them, and a command through the Mac (the Mac "does not answer" in ?phone=asleep)
    case "work_get":
      if (phoneOffline) return phoneNoAnswer();
      if (phoneState === "nowork" || phoneState === "empty") return { rev: 0, work: null };
      return a.rev === 1 ? { rev: 1 } : { rev: 1, work: phoneWork };
    case "work_cmd":
      if (phoneState === "asleep") return Promise.reject("the Mac does not answer: is Relay open on it?");
      phoneCommands.push(a.cmd);
      return { text: "Done." };
    // the phone (mobile.html): the paired machine, the laptop's conversations there, following one
    case "info":
      if (phoneState === "slow") return new Promise(() => {}); // the machine has not answered yet
      if (phoneOffline) return phoneNoAnswer();
      return {
        host: "server",
        version: "0.0.15",
        mirror_open: true,
        agents: {
          codex: {
            starts: phoneState === "codex",
            models: ["GPT-6 Sol", "GPT-6 Luna"].map(label => ({ id: label.toLowerCase().replace(" ", "-"), label })),
            efforts: ["Low", "Medium", "High"].map(label => ({ id: label.toLowerCase(), label })),
          },
        },
      };
    // the phone's server logins with their limits: one fine, one near its limit, one not signed in
    case "server_usage": {
      if (phoneOffline) return phoneNoAnswer();
      const at = (minutes: number) => new Date(Date.now() + minutes * 60000).toISOString();
      const windows = (session: number, weekly: number) => [
        { id: "session", label: "limit.session", name: null, pct: session, resets: at(95) },
        { id: "weekly", label: "limit.weekly", name: null, pct: weekly, resets: at(3 * 24 * 60) },
      ];
      return [
        { dir: "", email: "work@example.com", limits: { ok: true, plan: "max", windows: windows(23, 41) } },
        {
          dir: "/home/relay/.claude/accounts/spare",
          email: "spare@example.com",
          limits: { ok: true, plan: "pro", windows: windows(88, 96) },
        },
        { dir: "/home/relay/.claude/accounts/old", email: null, limits: { ok: false, reason: "no-login" } },
      ];
    }
    case "server_version":
      if (phoneOffline) return phoneNoAnswer();
      return { version: "0.0.15", target: "0.0.16", update: true };
    // ?phone=mac: the machine is a Mac where two conversations work
    case "server_update":
      return phoneState === "mac" && !a.force ? { busy: 2 } : { version: "0.0.16" };
    // where the phone's machine is: two addresses, the Tailscale one in use; a topic for its notifications
    case "machine":
      return {
        hosts: phoneHosts,
        port: 47800,
        via: "100.84.12.7",
        ntfy: "https://ntfy.sh/relay-0123456789abcdef0123456789abcdef",
      };
    // UnifiedPush: ntfy is installed and registering works; the endpoint is there once registered
    case "push_register":
      phonePushEndpoint = "https://ntfy.example/upabc123";
      return { distributor: true, endpoint: null };
    case "push_endpoint":
      return phonePushEndpoint;
    case "push_send":
      return null;
    // voice in the phone's composer (speech.rs): the words come in one by one while it listens, stop ends it
    case "speech_start":
      SPEECH = hearNext ?? SPEECH_DEFAULT;
      hearNext = null;
      speechWords = 0;
      speechOn = true;
      return null;
    case "speech_stop":
    case "speech_cancel":
      speechOn = false;
      return null;
    // voice mode reads answers out loud (speech.rs): the mock is silent and done at once
    case "speech_speak":
      speakingUntil = Date.now() + 3000;
      return null;
    case "speech_hush":
      speakingUntil = 0;
      return null;
    case "speech_buttons":
      return null;
    case "speech_state": {
      if (speechOn) speechWords = Math.min(speechWords + 1, SPEECH.length);
      return {
        text: SPEECH.slice(0, speechWords).join(" "),
        listening: speechOn,
        error: "",
        speaking: Date.now() < speakingUntil,
        presses: [],
      };
    }
    case "record_start":
      recorder = { id: "20261206143201", started: Date.now() - 754_000 };
      return recorder;
    case "record_stop":
      recorder = null;
      return null;
    case "record_state":
      return {
        recording: !!recorder,
        id: recorder?.id ?? "",
        started: recorder?.started ?? 0,
        level: recorder ? 0.45 + 0.2 * Math.sin(Date.now() / 300) : 0,
        meta: recorderMeta,
        pending: phoneState === "waiting" && !recorder ? 1 : 0,
      };
    case "record_meta":
      recorderMeta = a.meta;
      return null;
    case "record_sync":
      if (phoneState === "waiting") throw "mirror locked";
      return {};
    // a recording from the phone on the Mac (phone_recording.rs): none is waiting in the vault
    case "phone_recordings":
      return [];
    case "phone_recording_join":
      return `/Users/me/Library/Application Support/be.relay/phone-recordings/${a.id}.aac`;
    case "phone_recording_done":
      return null;
    // share to Relay (share.rs): the last share once, a file put in the server's vault, done with it
    case "share_pending": {
      const share = phoneShare;
      phoneShare = null;
      return share;
    }
    case "share_targets":
      return null;
    case "share_upload":
      phoneUploads.push({ path: a.path, name: a.name });
      return `/srv/relay/work/ns/vault/Attachments/Shared/1700000000000-${a.name}`;
    case "capture_upload":
      phoneUploads.push({ path: "", name: a.name });
      return `/srv/relay/work/ns/vault/Attachments/Shared/1700000000000-${a.name}`;
    case "share_finish":
      return null;
    // the home-screen widgets (widget.rs): the numbers handed over; there is no widget in a browser
    case "widget_set":
    case "widget_meeting":
      return null;
    case "back_ours":
      backOurs = a.ours as boolean;
      return null;
    case "lock_mode":
      return phoneLock;
    case "lock_set":
      phoneLock = a.mode as string;
      return null;
    // the phone's prompt for the user: answered by __harness.finger (a code: it failed), else at once
    case "plugin:biometric|authenticate":
      return new Promise((done, fail) => (fingers ? fingers.push({ done: () => done(null), fail }) : done(null)));
    case "today": {
      return {
        snapshot: phoneToday(),
        age: phoneTodayOffline ? 540 : 2,
        results: structuredClone(phoneTodayResults),
        queued: phoneTodayQueue.map(c => c.id),
      };
    }
    case "today_command": {
      const cmd = a.cmd as { id: string; kind: string; steps?: { index: number }[]; mail?: boolean };
      phoneTodayQueue.push(cmd);
      setTimeout(() => {
        phoneTodayQueue.splice(0);
        phoneTodayResults.push({
          id: cmd.id,
          ok: true,
          text: "",
          actions: [
            ...(cmd.steps ?? []).map(s => ({ key: `step:${s.index}`, ok: true, text: "Reminder · Tue 8 Dec" })),
            ...(cmd.mail ? [{ key: "mail", ok: true, text: "draft saved" }] : []),
          ],
        });
      }, 1500);
      return null;
    }
    case "set_hosts":
      phoneHosts = a.hosts as string[];
      return null;
    // what a relay-server lists: the brokers that run, `shared` for one on the laptop's Mac, `busy` for a turn that
    // runs. The server also tracks the cards of every conversation, which the phone reads with this list
    case "conversations": {
      phoneListed = true;
      if (phoneState === "empty") return [];
      return phoneListedKeys
        .filter(key => !phoneClosed.has(key))
        .map(key => ({
          key,
          title: conv.conversations.find(c => c.key === key)?.title ?? null,
          provider: phoneState === "codex" && key === conv.PERMISSION_KEY ? "codex" : "claude",
          model: "sonnet",
          effort: "",
          // the long conversation runs on the server's second login (it moved there at a limit)
          account: key === conv.LONG_KEY ? "/home/relay/.claude/accounts/spare" : "",
          sid: conv.sidOf(key),
          shared: key === conv.SWITCH_KEY,
          busy: key === conv.LONG_KEY,
        }));
    }
    // closing from the phone's list: stopped there (a Mac-shared one closes on the Mac), gone from the list
    case "close":
      phoneClosed.add(a.project);
      phoneFollowed.delete(a.project);
      return null;
    case "open":
      if (phoneState === "asleep" && a.project === conv.SWITCH_KEY)
        return Promise.reject("the Mac does not answer: is Relay open on it?");
      if (phoneOpenMode === "slow") return new Promise(() => {});
      if (phoneOpenMode) return Promise.reject(phoneOpenMode);
      phoneFollowed.add(a.project);
      return null;
    // the Git drawer: Beacon Billing's two checkouts, staged, discarded and committed in memory
    case "git_repos":
      if (fixture === "ticket-branch" && a.project === "Northwind Portal") return [git.northwind];
      return a.project === "Beacon Billing" ? structuredClone(gitRepos) : [];
    case "git_log":
      return git.log(a.repo, a.all);
    case "git_show":
      return git.show(a.hash);
    case "git_pull":
      return null;
    // the Files drawer
    case "file_roots":
      return files.roots(a.project);
    case "list_dir":
      return files.list(a.path);
    case "read_file_text":
      return files.read(a.path);
    case "git_stage":
    case "git_discard":
    case "git_push":
    case "git_commit": {
      const repo = gitRepos.find(r => r.repo === a.repo);
      if (!repo) return Promise.reject(`${a.repo} is not a repo of ${a.project}`);
      if (cmd === "git_stage")
        for (const f of repo.files.filter(f => a.paths.includes(f.path)))
          Object.assign(f, { staged: a.on, partial: false, untracked: false, status: f.untracked ? "A" : f.status });
      if (cmd === "git_discard") repo.files = repo.files.filter(f => f.path !== a.path);
      if (cmd === "git_commit") {
        if (!repo.files.some(f => f.staged)) return Promise.reject("no changes added to commit");
        repo.files = repo.files.filter(f => !f.staged);
        repo.ahead++;
      }
      if (cmd === "git_push") {
        if (repo.name === "beacon-api") return Promise.reject(git.pushRejected);
        repo.ahead = 0;
      }
      return null;
    }
    case "trash_conversation":
      // a deleted conversation's transcript goes to the Trash: one file
      return 1;
    case "share_worktrees":
      return [];
    case "drop_worktrees":
      // the switch-to conversation made one git worktree, removed when it closes
      return a.project === conv.SWITCH_KEY ? { removed: 1, kept: 0 } : { removed: 0, kept: 0 };
    case "history":
      if (phoneHistoryFails === "slow")
        return new Promise(resolve => setTimeout(() => resolve(conv.history(a.project)), 1500));
      if (phoneHistoryFails) return Promise.reject(phoneHistoryFails);
      // fixture history-slow: a transcript that never arrives, the conversation shows it loads (#780)
      if (fixture.includes("history-slow")) return new Promise(() => {});
      // fixture history-late: it arrives after 0.7 s, so the skeleton hands over to it
      if (fixture.includes("history-late"))
        return new Promise(resolve => setTimeout(() => resolve(conv.history(a.project)), 700));
      if ((orchEmpty || orchClosed) && a.project === orch.ORCH) return [];
      return (
        (orchOn && orch.history(a.project)) ||
        (slackOn && orch.mentionHistory(a.project)) ||
        (pipeStrip
          ? orch.pipeStripHistory(a.project, fixture.includes("strip-paused"))
          : pipeOrch && orch.pipeHistory(a.project)) ||
        conv.history(a.project)
      );
    // the orchestrator: its workers, and Stop, which reports the new state as an `orch` event
    case "orch_workers":
      harness.workersRead = true;
      return structuredClone(workers);
    case "orch_stop": {
      const worker = workers.find(w => w.key === a.key);
      if (!worker || worker.state !== "running") return false;
      Object.assign(worker, { state: "stopped", ended: Date.now() });
      setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return true;
    }
    // the board pipeline: a worker on a ticket, a follow-up, its PR (open, nothing new), what it did on the board
    case "orch_dispatch_ticket": {
      const n = workers.length;
      const trees = (a.repos as { path: string; checks: string }[]).map(r => ({
        repo: r.path,
        worktree: `${r.path}-relay-t${n}`,
        start: "a1b2c3d",
        base: a.base || "main",
        checks: r.checks,
        pr: null,
        pr_error: null,
      }));
      const worker = {
        key: `c:orch-w-t${n}`,
        project: a.project,
        title: a.title,
        task: a.task,
        repo: trees[0]?.repo ?? null,
        worktree: trees[0]?.worktree ?? null,
        branch: `relay/ticket-t${n}`,
        trees,
        state: "running",
        at: Date.now(),
        ended: null,
        report: null,
        ticket: a.ticket,
        base_branch: a.base || "main",
        pr: null,
        pr_error: null,
        board: null,
      } as (typeof workers)[number];
      workers.push(worker);
      setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return structuredClone(worker);
    }
    case "orch_message": {
      const worker = workers.find(w => w.key === a.key);
      if (worker) Object.assign(worker, { state: "running", ended: null });
      if (worker) setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return null;
    }
    // a question answered (kept on the worker), a silent worker asked for its report, one started again
    // automations (automations.rs): the settings' list with each one's next run and runs; Run now adds a running run
    case "automations":
      return Object.entries(
        (settings as { automations?: Record<string, { id: string; on: boolean }[]> }).automations ?? {},
      ).flatMap(([project, list]) =>
        list.map(a => ({
          ...a,
          project,
          next: a.on ? (autoRuns[a.id] ? autoRuns[a.id].next : NOW + 86_400_000) : null,
          runs: autoRuns[a.id]?.runs ?? [],
        })),
      );
    case "automation_run":
      (autoRuns[a.id] ??= { next: null, runs: [] }).runs.unshift({
        at: Date.now(),
        result: "running",
        summary: "",
        worker: null,
        ended: null,
      });
      setTimeout(() => emit("automations", { id: a.id }), 0);
      return null;
    case "automation_next":
      if (a.trigger.kind === "cron" && !a.trigger.cron?.trim())
        throw "a cron line has five fields: minute hour day month weekday";
      return [1, 2, 3].map(n => NOW + n * 86_400_000);
    case "orch_answer": {
      const worker = workers.find(w => w.key === a.key);
      if (worker) worker.answer = a.answer;
      if (worker) setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return worker ? structuredClone(worker) : null;
    }
    case "orch_ask_report": {
      const worker = workers.find(w => w.key === a.key);
      if (worker) Object.assign(worker, { state: "running", ended: null });
      if (worker) setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return null;
    }
    case "orch_restart": {
      const old = workers.find(w => w.key === a.key)!;
      const worker = {
        ...structuredClone(old),
        key: `${old.key}r`,
        state: "running",
        at: Date.now(),
        ended: null,
        report: null,
      };
      workers.push(worker);
      setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return structuredClone(worker);
    }
    // one status per PR of the worker, as gh reads each
    case "orch_pr": {
      const w = workers.find(x => x.key === a.key);
      const urls = w?.trees?.length ? w.trees.flatMap(t => (t.pr ? [t.pr] : [])) : w?.pr ? [w.pr] : [];
      return urls.map(url => ({
        ...structuredClone(prStatus),
        ...(pipeStrip ? orch.pipeStripPrs(fixture.includes("strip-paused"))[url] : {}),
        url,
      }));
    }
    // the checkouts of a project's repos on this Mac (lib.rs pipeline_repos): Northwind Portal's two, and the ones picked
    // by hand in place of the one found for their repo
    case "pipeline_repos": {
      const found: Record<string, string> =
        a.project === "Northwind Portal"
          ? {
              "acme/northwind-api": "/Users/demo/code/northwind-api",
              "acme/northwind-infra": "/Users/demo/Documents/Clients/Northwind Holdings/northwind-infrastructure",
              "acme/northwind-portal": "/Users/demo/code/northwind",
            }
          : aikidoFixture && a.project === "Orchard Health"
            ? { "acme/orchard-web": "/Users/demo/code/orchard-web", "acme/orchard-api": "/Users/demo/code/orchard-api" }
            : {};
      for (const path of a.extra ?? [])
        found[path === "/Users/demo/code/northwind" ? "acme/northwind-portal" : `acme/${path.split("/").pop()}`] = path;
      return Object.entries(found)
        .sort()
        .map(([slug, path]) => ({ slug, path }));
    }
    case "orch_board": {
      const worker = workers.find(w => w.key === a.key);
      if (worker) worker.board = a.mark;
      if (worker) setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return worker ? structuredClone(worker) : null;
    }
    // a ticket a person took to review (orch.rs adopt): "Label the crates" has the PR the person opened on its branch
    case "orch_adopt": {
      const worker = workers.find(w => w.key === a.key && w.key === "c:orch-w-p5");
      if (!worker) return null;
      Object.assign(worker, {
        state: "done",
        ended: Date.now(),
        board: `done:${Date.now()}`,
        pr: "https://github.com/acme/northwind/pull/92",
        pr_error: null,
      });
      setTimeout(() => emit("orch", { type: "worker", worker: structuredClone(worker) }), 0);
      return structuredClone(worker);
    }
    // the answer to a pipeline conversation's tool call or an agent's `relay` command (windows.rs ask)
    case "window_answer":
      return null;
    // a push tried once more (orch.rs republish): it fails again here
    case "orch_republish":
      return Promise.reject("git push of the branch failed");
    // the runner's digest into a pipeline's conversation (orch.rs pipe_say) and its reset: kept in pipelineCalls, not
    // delivered, so a screenshot shows the fixture's conversation as it is
    case "orch_pipe_say":
    case "orch_reset":
    case "orch_pipe_reset":
      return null;
    case "history_sid": {
      const items = conv.terminalHistory(a.sid);
      return (a.from ?? 0) === 0 ? { items, next: items.length ? 4096 : 0 } : { items: [], next: a.from };
    }
    case "subagents":
      return Object.fromEntries(
        (a.keys as string[])
          .filter(k => k in conv.subagents)
          .map(k => [k, conv.subagents[k as keyof typeof conv.subagents]]),
      );
    case "agent_history": {
      const items = conv.agentHistory(a.id);
      return (a.from ?? 0) === 0 ? { items, next: items.length ? 4096 : 0 } : { items: [], next: a.from };
    }
    case "pending":
      if (phoneState === "codex")
        pending = pending.map(x => (x.project === conv.PERMISSION_KEY ? { ...x, provider: "codex" } : x));
      // the phone, as the real one: the cards of the conversations it follows, and (once it listed) the server's for
      // every other conversation it lists; not the ones of conversations the machine does not run
      if (fixture === "phone" && phoneState === "empty") return [];
      if (fixture === "phone")
        return pending
          .filter(x => !phoneClosed.has(x.project))
          .filter(x => phoneFollowed.has(x.project) || (phoneListed && phoneListedKeys.includes(x.project)))
          .map(x => ({ ...x, at: Math.floor(x.at / 1000) })); // the server's cards carry seconds
      return pending;
    case "answer":
      if (phoneFails.answer) return Promise.reject(phoneFails.answer);
      pending = pending.filter(x => x.id !== a.id);
      return null;
    case "send":
      if (phoneFails.send) return new Promise((_, fail) => setTimeout(() => fail(phoneFails.send), 50));
      // a picked vault is one of the vaults here, as the backend checks (policy::picked_vault)
      if (
        a.vault &&
        ![
          settings.vault,
          ...(settings.extraVaults ?? []),
          ...(settings.sharedVaults ?? []).map((v: { folder: string }) => v.folder),
        ].includes(a.vault)
      )
        return Promise.reject(`${a.vault} is not one of the vaults here`);
      phoneFollowed.add(a.project); // the phone follows what it writes to
      lastSend = { project: a.project, text: a.text, model: a.model ?? "", provider: a.provider ?? "" };
      // Claude Code and Codex say when they take a message up (caps.picked); `echo: false` keeps it unread
      if (harness.echo && ["claude", "codex"].includes(a.provider ?? "claude"))
        setTimeout(() => emitAgent(a.project, { type: "picked", text: a.text }), 0);
      if (harness.autoReply)
        setTimeout(() => harness.stream({ key: a.project, deltas: 40, tokensPerDelta: 3, ratePerSecond: 60 }), 30);
      return null;
    case "ai_title":
      return String(a.text).split(/\s+/).slice(0, 5).join(" ");
    // the embedded terminals: a shell that prints a prompt and echoes what is typed
    // retries waiting for a usage limit to reset (src-tauri/src/retry.rs): none
    case "retries":
      return [];
    case "vault_sync":
      return structuredClone(vaultSync);
    case "set_vault_sync":
      vaultSync = { ...vaultSync, remote: a.remote, on: a.on && !!a.remote, minutes: a.minutes };
      return structuredClone(vaultSync);
    // the UI state file (src/infrastructure/storage.ts): empty, so the app takes over the fixtures' localStorage
    case "ui_state_get": {
      // ?keep=1: the Pages tab's folds and sorts the app saved before the reload (a restart reads them from the UI state
      // file), on top of what the harness seeded
      if (keepState) {
        const seeded = Object.fromEntries(Object.keys(localStorage).map(key => [key, localStorage.getItem(key) ?? ""]));
        const kept = ["pagesOpen", "pagesSort", "pagesFiles", "railClosed", "recentRemoved"].flatMap(k => {
          const v = sessionStorage.getItem(`mockUi:${k}`);
          return v == null ? [] : [[k, v]];
        });
        return { ...seeded, ...Object.fromEntries(kept) };
      }
      if (!orchClosed) return {};
      // on top of what the harness seeded (the selection), which a non-empty state would otherwise replace
      const seeded = Object.fromEntries(Object.keys(localStorage).map(key => [key, localStorage.getItem(key) ?? ""]));
      const closed = workers.map(w => [
        w.key,
        {
          key: w.key,
          at: w.at,
          project: w.project,
          title: w.title,
          draft: false,
          provider: "claude",
          orch: true,
          closed: w.at + 1,
        },
      ]);
      return {
        ...seeded,
        chats: JSON.stringify({ ...JSON.parse(seeded.chats || "{}"), ...Object.fromEntries(closed) }),
      };
    }
    case "ui_state_init":
      return a.state;
    case "active_window":
      return "main";
    case "new_window":
      return null;
    case "ui_state_log":
      return null;
    case "chat_projects":
      return {};
    case "ui_state_set":
      localStorage.setItem(a.key, a.value);
      if (keepState) sessionStorage.setItem(`mockUi:${a.key}`, a.value);
      return null;
    case "dictation_models":
      return structuredClone(voiceModels);
    case "dictation_diarizer":
      return structuredClone(voiceDiarizer);
    case "dictation_model":
    case "permissions":
      // mic-off: the microphone switched off in Windows' privacy settings (src-tauri/src/permissions.rs)
      return {
        microphone: fixture === "mic-off" ? "missing" : "ok",
        accessibility: "ok",
        fullDisk: "missing",
        systemAudio: null,
        notifications: null,
      };
    case "permissions_open":
      return null;
    case "dictation_access":
    case "dictation_ask_access":
      return true;
    case "dictation_download":
    case "dictation_delete":
    case "dictation_pause_shortcuts":
      return null;
    case "dictation_start":
      dictationLevels = { channel: channelId(a.onLevel), index: 0 };
      dictationTexts = a.live ? { channel: channelId(a.onText), index: 0 } : null;
      return null;
    case "dictation_stop":
      dictationLevels = null;
      return "Dictated in the harness.";
    case "dictation_cancel":
      dictationLevels = null;
      return null;
    case "meeting_record_start":
      if (fixture === "mic-off") return Promise.reject("microphone");
      meetingTicks = { channel: channelId(a.onTick), index: 0 };
      return { system: true, why: null };
    case "meeting_record_stop":
      meetingTicks = null;
      return {
        audio: "Attachments/2026-10-01 0930 Meeting.m4a",
        transcript: "Attachments/2026-10-01 0930 Meeting.md",
        seconds: 60,
      };
    case "meeting_kept":
      return fixture === "kept-recording" && !keptDiscarded ? [{ folder: "20260930-152600", meeting: null }] : [];
    case "meeting_kept_discard":
      keptDiscarded = true;
      return null;
    case "meeting_record_retry": // in the kept-recording fixture it never ends, to look at the saving state
      saveProgress = { channel: channelId(a.onProgress), index: 0 };
      if (fixture === "kept-recording") return new Promise(() => {});
      return { audio: null, transcript: "Attachments/2026-09-30 1526 Meeting.md", seconds: 60 };
    case "meeting_import": // never ends, to look at the saving state
      return new Promise(() => {});
    case "meeting_record_cancel":
      meetingTicks = null;
      return null;
    // the menu bar's recording line (tray.rs): nothing to draw here
    case "tray_recording":
      return null;
    case "pty_spawn": {
      const id = ++ptyId;
      const channel = typeof a.onData === "object" ? a.onData.id : Number(String(a.onData).split(":")[1]);
      ptys.set(id, { channel, index: 0 });
      setTimeout(() => ptyOut(id, a.chat ? `${PROMPT}claude --resume\r\n` : `${PROMPT}`), 20);
      return id;
    }
    case "pty_write":
      ptyOut(a.id, String(a.data).replace(/\r/g, `\r\n${PROMPT}`));
      return null;
    case "pty_resize":
      return null;
    case "pty_kill":
      ptys.delete(a.id);
      return null;
    case "related_notes":
      return [];
    // the Inbox and quick capture (K7): the notes are the written ones under Inbox/, as inbox.rs lists them
    case "inbox_list":
      return [...written.keys()]
        .filter(k => k.startsWith(`${inbox.DIR}/`))
        .sort()
        .reverse()
        .map((path, i) => ({ path, text: written.get(path)!.text, modified: NOW_S - i * 60 }));
    case "inbox_home":
      return inbox.homes[String(a.kind).toLowerCase()] ?? null;
    case "inbox_propose": {
      const items = [...written.keys()]
        .filter(k => k.startsWith(`${inbox.DIR}/`))
        .sort()
        .reverse()
        .map(path => {
          const given = inbox.notes.find(n => n.path === path)?.proposal;
          const stem = path.split("/").pop()!.replace(/\.md$/, "");
          return { path, ...(given ?? { title: stem, type: "", dest: inbox.DIR, links: [] }) };
        })
        .map(({ path, title, type, dest, links }) => ({ path, title, type, dest, links }));
      return { at: inbox.proposedAt, items };
    }
    case "inbox_accept": {
      const filed: { path: string; to: string }[] = [];
      const failed: { path: string; error: string }[] = [];
      const files: Change["files"] = [];
      for (const item of a.items as {
        path: string;
        title: string;
        type: string;
        dest: string;
        links: { k: string; v: string }[];
      }[]) {
        const before = noteNow(item.path);
        if (before === null) {
          failed.push({ path: item.path, error: `not in the Inbox: ${item.path}` });
          continue;
        }
        const to = `${item.dest}/${item.title}.md`;
        const after = inbox.filed(before, item);
        putNote(item.path, null);
        putNote(to, after);
        pages = [...pageList().filter(p => p !== item.path), to];
        files.push(
          { path: item.path, before, after: null, state: "open" },
          { path: to, before: null, after, state: "open" },
        );
        filed.push({ path: item.path, to });
      }
      if (files.length) {
        const kinds = [...new Set(filed.map((_, i) => (a.items as { type: string }[])[i]?.type || "Note"))];
        const count = (k: string) => (a.items as { type: string }[]).filter(x => (x.type || "Note") === k).length;
        const reason = `Filed ${filed.length} ${filed.length === 1 ? "capture" : "captures"}: ${kinds.map(k => `${count(k)} ${k}`).join(", ")}`;
        changes = [
          { id: `${Date.now()}-${changes.length}`, at: Date.now(), source: "inbox", subject: "", reason, files },
          ...changes,
        ];
        emit("changes-changed", null);
      }
      emit("inbox-changed", null);
      return { filed, failed };
    }
    // the capture window's save: a note in the Inbox, named for the minute (inbox.rs `capture`)
    case "quick_capture_save": {
      const path = `${inbox.DIR}/2026-10-01 0930.md`;
      putNote(path, `${String(a.text).trimEnd()}\n`);
      pages = [...pageList(), path];
      emit("inbox-changed", null);
      return path;
    }
    case "quick_capture_hide":
      return null;
    // a background task of a conversation (Claude Code): its output comes back as an agent event, a stop as its end
    case "task_stop":
      emitAgent(a.project as string, { type: "task_ended", id: a.task, status: "killed" });
      emitAgent(a.project as string, { type: "tasks", tasks: BG_TASKS.filter(t => t.id !== a.task) });
      return null;
    case "task_output":
      emitAgent(a.project as string, {
        type: "task_output",
        id: a.task,
        text: "> northwind-portal@1.4.0 build\n> vite build\n\ntransforming...\n42 modules transformed.\ndist/index.html   0.46 kB\ndist/assets/index-3f9a1c.js   143.20 kB",
      });
      return null;
    // Remote Control (session/mod.rs remote_control): the answer comes as agent events, a made-up session link
    case "remote_control":
      setTimeout(() => {
        if (!a.on) return emitAgent(a.project, { type: "remote", on: false });
        emitAgent(a.project, { type: "remote", on: true, url: "https://claude.ai/code/session_northwind" });
        setTimeout(() => emitAgent(a.project, { type: "remote", on: true, state: "connected" }), 300);
      }, 200);
      return null;
    // a side question (/btw): its answer comes a moment later, as the backend's `side_answer` event
    case "side_question":
      setTimeout(
        () =>
          emitAgent(a.project, {
            type: "side_answer",
            id: a.id,
            text: a.history.length
              ? "Tom Willems owns the **Northwind Portal** release checklist."
              : "The release of **Northwind Portal** is planned for Friday. Sofie Claes signs it off.",
            error: false,
          }),
        harness.btwDelay,
      );
      return null;
    case "stop":
      if (phoneFails.stop) return Promise.reject(phoneFails.stop);
    case "bg":
    case "open_terminal":
    // /share-phone: shared conversations in memory; a conversation about a mail is refused, as the backend does
    case "phone_share": {
      if (a.on && a.mail) throw new Error("A conversation about a mail stays on this Mac, also from the phone");
      phoneShared.delete(a.key);
      if (a.on) phoneShared.add(a.key);
      return null;
    }
    case "phone_shared":
      return [...phoneShared];
    // the pipelines for the phone: no phone is paired in the harness
    case "phone_work_wanted":
      return false;
    case "phone_work_put":
    case "github_pr_merge":
      return null;
    case "notify":
    case "open_settings_window":
    case "record_nudge":
      return null;
    case "record_nudge_now":
      return { id: "weekly@1", title: "Weekly sync with the design team about the onboarding flow", time: "10:00" };
    case "usage_limits":
      if (fixture === "antigravity") return integ.usageLimitsAntigravity;
      // the pipeline's hold: Claude's session window at 100%
      if (pipeOrch)
        return integ.usageLimits.map(p =>
          p.provider === "claude" && p.limits.ok
            ? { ...p, limits: { ...p.limits, windows: p.limits.windows.map((w, i) => (i ? w : { ...w, pct: 100 })) } }
            : p,
        );
      return fixture.startsWith("accounts") ? integ.usageLimitsAccounts : integ.usageLimits;
    case "usage_tokens":
      return integ.usageTokens();

    // the Pages graph and Recent
    case "notes_graph":
      return graph.graph();
    case "note_touches":
      return kbOn ? [...graph.touches(), ...kb.touches()] : graph.touches();
    case "note_rail":
      return kbOn && a.folder === vault.VAULT
        ? kb.rail(String(a.path), p => written.get(p)?.text)
        : { backlinks: [], mentions: [], related: [] };
    case "notes_linked":
      return linkedOn ? vault.linkedNotes() : [];
    // the collections (issue 373): every note with its frontmatter values, read from the note's text as related.rs does;
    // the saved views are in sessionStorage with ?keep=1 (a restart), else in memory
    // the type registry (issue 418): the shipped one
    case "note_types":
      return SHIPPED;
    case "notes_collection":
      // the main vault's notes; another workspace's are not indexed here
      if (a.folder && a.folder !== vault.VAULT) return [];
      return [...new Set(pageList())].map(path => collectionRow(path, textOfNote(path)));
    case "views_list":
      return savedViews();
    case "view_save": {
      const list = savedViews().filter(v => v.name !== a.name);
      keptViews([...list, { name: String(a.name), view: a.view }]);
      return null;
    }
    case "view_delete":
      keptViews(savedViews().filter(v => v.name !== a.name));
      return null;

    // the knowledge base (K5, K1): ⌘K's search, templates, today's note and the pinned notes. The favourites are kept in
    // sessionStorage with ?keep=1, so a reload shows them back the way `.relay/config.json` does after a restart.
    case "find_notes":
      return kbOn ? kb.find(a.folder === vault.VAULT, String(a.query)) : { names: [], content: [] };
    // src-tauri/src/chatsearch.rs, which has its own tests: the first message of each conversation with the words
    case "search_chats":
      return a.query ? (a.keys as string[]).flatMap(key => conv.said(key, String(a.query))) : [];
    case "note_icons":
      return Object.fromEntries(
        pageList().flatMap(path => {
          const icon = collectionRow(path, textOfNote(path)).props.icon?.[0];
          return icon ? [[path, icon]] : [];
        }),
      );
    case "note_times":
      return Object.fromEntries(pageList().map((p, i) => [p, NOW_S - i * 3600]));
    case "note_templates":
      return kbOn ? kb.templates : [];
    case "new_from_template": {
      const day = new Date(NOW).toISOString().slice(0, 10);
      const home = a.template === "Meeting" ? `Calendar/Meetings/${day.slice(0, 4)}` : String(a.folder);
      const title = String(a.title || "") || String(a.template);
      const name = a.template === "Meeting" ? `${day} ${a.about ? `${a.about} ` : ""}${title}` : title;
      const path = `${home ? `${home}/` : ""}${name}.md`;
      const links = [a.context && `context: "[[${a.context}]]"`, a.about && `about: "[[${a.about}]]"`].filter(Boolean);
      pages = [...pageList(), path];
      written.set(path, { text: `---\ntype: ${a.template}\n${links.join("\n")}\n---\n# ${name}\n`, hash: "h0" });
      return path;
    }
    case "daily_note": {
      const path = kb.dailyPath(new Date(NOW).toISOString().slice(0, 10));
      if (!pageList().includes(path)) {
        pages = [...pageList(), path];
        written.set(path, { text: "---\ntype: Daily\n---\n", hash: "h0" });
      }
      return path;
    }
    case "changes_list":
      return structuredClone(changes);
    case "change_keep":
      for (const e of changes.filter(e => e.id === a.id))
        for (const f of e.files) if ((!a.path || f.path === a.path) && f.state === "open") f.state = "kept";
      return null;
    case "change_undo": {
      const f = changes.find(e => e.id === a.id)?.files.find(f => f.path === a.path && f.state === "open");
      if (!f) return Promise.reject("already reviewed");
      const current = noteNow(f.path);
      if (current !== f.after) return { merge: true, current, before: f.before, after: f.after };
      putNote(f.path, f.before);
      // a note that is back in the vault, or gone from it, is in the Pages list too
      pages =
        f.before === null
          ? pageList().filter(p => p !== f.path)
          : pageList().includes(f.path)
            ? pageList()
            : [...pageList(), f.path];
      f.state = "undone";
      return { merge: false };
    }
    case "change_resolve": {
      const f = changes.find(e => e.id === a.id)?.files.find(f => f.path === a.path && f.state === "open");
      if (!f) return Promise.reject("already reviewed");
      if (noteNow(f.path) !== a.expect) return Promise.reject("changed");
      putNote(f.path, String(a.text));
      f.state = "undone";
      return null;
    }
    case "page_action": {
      const [reason, edits] = mockAction(String(a.action), String(a.path), (a.selection as string | null) ?? null);
      recordChange(`action:${a.action}`, String(a.path).split("/").pop()!.replace(/\.md$/, ""), reason, edits);
      return null;
    }
    case "change_record": {
      const files = (a.files as { path: string; before: string | null; after: string | null }[]).filter(
        f => f.before !== f.after,
      );
      if (files.length) {
        changes = [
          {
            id: `${Date.now()}-${changes.length}`,
            at: Date.now(),
            source: String(a.source),
            subject: String(a.subject),
            reason: String(a.reason),
            files: files.map(f => ({ ...f, state: "open" })),
          },
          ...changes,
        ];
        emit("changes-changed", null);
      }
      return null;
    }
    case "capture_vault":
      recordChange(
        "capture",
        String(a.title ?? ""),
        kb.capture.reason,
        kb.capture.files.map(f => [f.path, f.after]),
      );
      return null;
    case "favourites":
      return kbOn ? favourites : [];
    case "set_favourites":
      favourites = (a.paths as string[]).slice();
      if (keepState) sessionStorage.setItem("mockFavourites", JSON.stringify(favourites));
      return favourites;

    // GitHub, mail, boards
    case "github_status":
      return "lena";
    case "gcloud_status":
      return "sofie.claes@example.com";
    // the project's Terraform: one ref already linked, one new, one the gcloud login does not see (left out)
    case "cloudbuild_detect":
      return cloudMulti
        ? [
            { project: "northwind-api", location: "europe-west1", sources: ["northwind/infra/cloudbuild.tf"] },
            {
              project: "northwind-api",
              location: "us-central1",
              sources: ["northwind/infra/jobs.tf", "northwind/infra/prod.tfvars"],
            },
            { project: "northwind-stage", location: "global", sources: ["northwind/infra/staging.tfvars"] },
          ]
        : [];
    case "github_prs":
      // review-move: the PR on ticket #312 is ready for review, so its card moves on
      return longNames
        ? longer(integ.prs)
        : fixture === "review-move"
          ? { ...integ.prs, mine: integ.prs.mine.map(pr => (pr.number === 420 ? { ...pr, draft: false } : pr)) }
          : integ.prs;
    case "github_pr":
      return integ.prDetail(a.repo, a.number);
    case "mail_list":
      return integ.mailPage(a.account, a.page ?? 1, movedMails, !!settings.mail?.experimental);
    case "mail_read":
      return integ.mailBody(a.id);
    case "mail_seen":
      return null;
    // Today's mail detail (src-tauri mail_tool): the thread, the reply headers, a draft saved
    case "mail_tool": {
      const m = [...integ.mails, ...integ.studioMails].find(x => x.id === a.args?.id) ?? integ.mails[0];
      const text = integ.mailBody(m.id).text;
      if (a.name === "attachment")
        return { path: `/Users/harness/Downloads/Relay-mail/attachment-${a.args?.index}.pdf` };
      if (a.name === "thread")
        return {
          account: m.account,
          messages: [
            {
              id: "4999",
              from: m.to,
              date: new Date(NOW - 30 * 3600_000).toISOString(),
              subject: m.subject,
              untrusted_mail:
                "Hi, here is the first version of the checklist. Let me know what is missing before Friday.",
            },
            { id: m.id, from: m.from, date: m.date, subject: m.subject, untrusted_mail: text },
          ],
        };
      if (a.name === "read")
        return {
          account: m.account,
          id: m.id,
          from: m.from,
          to: m.to,
          cc: [{ name: "Tom Willems", email: "tom@acme.example" }],
          subject: m.subject,
          date: m.date,
          message_id: `${m.id}@mail.example`,
          untrusted_headers: { "Reply-To": null, References: null },
          untrusted_mail: text,
        };
      return { account: m.account, folder: "[Gmail]/Drafts", saved: true, to: [], cc: [], bcc: [] };
    }
    // one Claude call without tools (src-tauri ai_write): findings, quick replies, an answer on a line, or a draft
    case "ai_write":
      // a meeting's wrap-up (prompts/meetings/wrapup.md): the draft as JSON, or never, or failing (__harness.wrapupMode)
      if (/record of a meeting|verslag van een meeting/.test(a.system)) {
        if (wrapupMode === "slow") return new Promise(() => {});
        if (wrapupMode === "fail") return Promise.reject("claude exited with code 1");
        return JSON.stringify({
          summary_md:
            "Tom en ik overliepen de sprint 23 demo en de planning voor sprint 24. De prijssimulatie schuift naar sprint 24; de hosting migratie gebeurt op zaterdag 15 november. Wie de beveiligingsaudit opneemt, is nog open.\n\n- API-koppeling werkt op staging; de demo liep zonder problemen.\n- Simulator komt in sprint 24, niet 25.\n- Downtime-venster: zaterdag 15 nov, 06:00 – 08:00.\n- Beveiligingsaudit: Tom checkt met Sofie wie het opneemt.\n\n**Lena's way of working**\n- Lena bouwt de rapport-API\n- Progress te checken\n- Voorstel: korte check-in",
          next_steps: [
            { text: "Agenda in het kanaal posten zodat Sofie het weet", route: "reminder", due: "2026-10-01" },
            {
              text: "Met Lena bespreken: begrijpen wat hij bouwt, sneller vragen",
              route: "reminder",
              due: "2026-10-02",
            },
            { text: "pricing-velden simulator uitwerken", route: "ticket" },
          ],
          decisions: ["Pricing-simulator in sprint 24", "Migratie op zaterdag 15 nov, 06:00"],
        });
      }
      // the follow-up mail after a meeting (prompts/meetings/followup.md)
      if (/follow-up mail after a meeting|opvolgmail na een meeting/.test(a.system)) {
        if (followupMode === "slow") return new Promise(() => {});
        if (followupMode === "fail") return Promise.reject("claude exited with code 1");
        return JSON.stringify({
          subject: "Recap Sprint review Northwind Portal – 1 okt",
          body: "Hoi allemaal,\n\nKort verslag van de sprint review. De prijssimulatie gaat mee in sprint 24, en de hosting migratie plannen we op zaterdag 15 november van 06:00 tot 08:00.\n\nVolgende stappen\n- Ik: agenda in het kanaal posten, zodat Sofie het weet (vandaag)\n- Ik: pricing-velden voor de simulator uitwerken (ticket)\n- Sofie: met Sofie afstemmen wie de beveiligingsaudit opneemt\n\nGroetjes",
        });
      }
      if (/git commit message/.test(a.system)) return git.commitMessage;
      // a PR to a ticket: the invoice PR is ticket 300, anything else none
      if (/koppelt een pull request/.test(a.system)) return /Invoice/.test(a.text) ? "300" : "geen";
      if (/experienced code reviewer/.test(a.system)) {
        // a path as the text names it ("acme/web#12/src/a.ts" when the review covers several PRs), the first PR's (the last one's for the third)
        const named = (path: string, last = false) => {
          const all = [...String(a.text).matchAll(new RegExp(`^--- (.*${path.replace(/[.]/g, "\\.")})$`, "gm"))];
          return (last ? all.at(-1) : all[0])?.[1] ?? path;
        };
        // Codex: one line Claude also flags, one of its own
        if (a.provider === "codex")
          return JSON.stringify([
            {
              path: named("src/auth/callback.ts"),
              line: 14,
              side: "RIGHT",
              severity: "bug",
              text: "returnTo is an unchecked redirect target; allow only same-origin paths.",
            },
            {
              path: named("src/auth/callback.ts"),
              line: 17,
              side: "RIGHT",
              severity: "question",
              text: "Should the user id come from the verified token instead of the query?",
            },
          ]);
        return JSON.stringify([
          {
            path: named("src/auth/callback.ts"),
            line: 14,
            side: "RIGHT",
            severity: "bug",
            text: "The return URL is read from the query without checking its host: an open redirect.",
          },
          {
            path: named("src/auth/callback.ts"),
            line: 18,
            side: "RIGHT",
            severity: "risk",
            text: "The session is written before the token is verified.",
          },
          {
            path: named("src/auth/session.ts", true),
            line: 5,
            side: "RIGHT",
            severity: "nit",
            text: "This helper name hides that it also clears the cookie.",
          },
        ]);
      }
      if (/twee of drie/.test(a.system))
        return "Yes, the VAT column is in\nViewers can't see invoices yet\nCan we call Thursday?";
      if (/gemarkeerde regel/.test(a.system))
        return "It stores where to go after the login. Without a host check any URL is accepted.";
      return "Hi Sofie,\n\nThe export has the VAT column since this morning, and viewers can't see invoices: that stays for admins.\n\nKind regards";
    case "github_pr_files":
      return [
        {
          path: "src/auth/callback.ts",
          status: "modified",
          additions: 6,
          deletions: 3,
          patch:
            "@@ -10,12 +10,15 @@ export async function callback(req: Request) {\n   const session = await getSession(req);\n   const params = new URL(req.url).searchParams;\n-  const back = '/';\n+  const back = params.get('returnTo') ?? '/';\n   if (!params.get('code')) return redirect('/login');\n-  await verify(params.get('code'));\n-  session.set('returnTo', back);\n+  session.set('returnTo', back);\n+  session.set('user', params.get('user'));\n+  await verify(params.get('code'));\n   return redirect(back);\n }\n+\n+export const loginUrl = () => '/login';",
        },
        {
          path: "src/auth/session.ts",
          status: "modified",
          additions: 3,
          deletions: 1,
          patch:
            "@@ -1,6 +1,8 @@\n import { cookies } from './cookies';\n \n-export const clear = () => cookies.delete('sid');\n+export const reset = () => {\n+  cookies.delete('sid');\n+};\n export const get = () => cookies.get('sid');",
        },
        { path: "assets/logo.png", status: "modified", additions: 0, deletions: 0, patch: null },
        // a long file with a very long line: the diff scrolls both ways
        {
          path: "src/long.ts",
          status: "added",
          additions: 120,
          deletions: 0,
          patch: `@@ -0,0 +1,120 @@\n${Array.from({ length: 120 }, (_, i) => (i === 3 ? `+export const query = "${"SELECT id, name, created_at FROM very_long_table_name ".repeat(6)}";` : `+export const line${i} = ${i};`)).join("\n")}`,
        },
      ];
    case "github_pr_review":
      return null;
    case "mail_move":
      // the backend refuses with the experimental flag off, and takes 1 to 500 mails at a time
      if (!settings.mail?.experimental)
        throw new Error("Archive and delete are experimental, switch them on in Settings › Mail");
      if (!a.ids?.length || a.ids.length > 500) throw new Error("1 to 500 mails at a time");
      for (const id of a.ids) movedMails.add(`${a.account}:${id}`);
      return null;
    case "mail_forget":
      return null;
    case "mail_test":
      return "Connected: 1,204 mails in INBOX";
    case "mail_connect":
      return {
        account: { email: a.email, keychain_service: "relay-mail", keychain_account: a.email },
        result: "Connected",
      };
    // calendar: the secret address is checked like calendar.rs's url_ok, then "fetched" (3 meetings in the next 7 days)
    case "calendar_connect":
      if (!a.url) return 0;
      if (!a.url.startsWith("https://calendar.google.com/calendar/ical/") || !a.url.endsWith(".ics"))
        return Promise.reject(
          "That is no secret iCal address. In Google Calendar: Settings › your calendar › Integrate calendar › Secret address in iCal format.",
        );
      return 3;
    // the phone's Today (application/today/phone.ts): no phone paired here, so nothing is published
    case "today_sync":
      return null;
    case "calendar_days":
    case "calendar_meetings": {
      const feeds: string[] = settings.calendar?.on
        ? settings.calendar.feeds.map((f: { email: string }) => f.email)
        : [];
      const day = fixture.startsWith("today-")
        ? integ.todayMeetings(fixture.replace(/^today-/, "").replace(/-dark$/, ""))
        : integ.meetings;
      return { meetings: feeds.length ? structuredClone(day) : [], errors: integ.calendarErrors(feeds) };
    }
    // plugins (src-tauri/src/plugins.rs): the one example server, a fixed die so the screenshots stay the same
    case "plugins_list":
      return Object.fromEntries(
        (settings.plugins ?? []).map((p: { id: string; secrets: string[] }) => [
          p.id,
          Object.fromEntries(p.secrets.map(name => [name, !!pluginSecrets.get(p.id)?.has(name)])),
        ]),
      );
    case "plugin_secret": {
      const set = pluginSecrets.get(a.id) ?? new Set<string>();
      if (a.value) set.add(a.name);
      else set.delete(a.name);
      pluginSecrets.set(a.id, set);
      return null;
    }
    case "plugin_forget":
      pluginSecrets.delete(a.id);
      return null;
    case "plugin_test":
      return { server: { name: "relay-example", version: "0.1.0" }, tools: diceTools, views: diceViews };
    case "plugin_view":
      return {
        url: URL.createObjectURL(new Blob([diceView], { type: "text/html" })),
        ...(diceViews.find(v => v.uri === a.uri) ?? diceViews[0]),
        prefersBorder: false,
        csp: { connectDomains: [], resourceDomains: [], frameDomains: [], baseUriDomains: [] },
      };
    case "plugin_call": {
      const plugin = (settings.plugins ?? []).find((p: { id: string }) => p.id === a.id);
      if (!plugin?.allowed.includes(a.tool)) throw `The tool '${a.tool}' is not allowed for this plugin`;
      return {
        content: [{ type: "text", text: `Rolled 4 on a d${a.args?.sides ?? 6}` }],
        structuredContent: { value: 4, sides: a.args?.sides ?? 6 },
      };
    }
    case "plugin_import_list":
      return fixture.startsWith("plugins") ? ["acme-docs", "northwind-db"] : [];
    case "plugin_import":
      return {
        id: a.name,
        name: a.name,
        command: "uvx",
        args: [a.name],
        env: {},
        secrets: [],
        on: true,
        allowed: [],
        views: [],
      };
    case "integration_status":
    case "integration_has_token":
      return (
        a.provider === "productive" ||
        (fixture === "linear" && a.provider === "linear") ||
        (fixture === "ghprojects" && a.provider === "github-projects") ||
        (buddyOn && a.provider === "buddy") ||
        (aikidoFixture && a.provider === "aikido") ||
        (notionOn && a.provider === "notion")
      );
    case "integration_mcp":
      return { supported: a.provider === "productive", found: false };
    case "integration_token":
      return null;
    // Slack over Socket Mode (Settings › Mentions): a connect always works, with the fixture's workspace
    case "slack_manifest":
      return JSON.stringify(
        {
          display_information: { name: "Relay · Sam" },
          features: { bot_user: { display_name: "relay-sam", always_online: true } },
          oauth_config: {
            scopes: { bot: ["app_mentions:read", "chat:write", "im:history", "im:write", "users:read"] },
          },
          settings: { event_subscriptions: { bot_events: ["app_mention", "message.im"] }, socket_mode_enabled: true },
        },
        null,
        2,
      );
    case "slack_status":
      return structuredClone(slackStatus);
    case "slack_connect":
      settings = {
        ...settings,
        slack: {
          team: { id: "T0NORTHWIND", name: "Northwind" },
          bot: "U0RELAYBOT",
          me: { id: String(a.me), name: "Sam Peeters" },
        },
      };
      slackStatus = { state: "connected", machine: "Studio Mac" };
      emit("slack-status", slackStatus);
      return structuredClone(settings);
    // "Post answer to thread" on a Slack thread's conversation: the worker with its ref changed
    case "slack_post": {
      const worker = workers.find(w => w.key === a.key);
      if (!worker?.origin) throw `no worker ${a.key}`;
      worker.origin = { ...worker.origin, ref: { ...(worker.origin.ref as object), post: a.on } };
      return structuredClone(worker);
    }
    case "slack_disconnect":
      settings = { ...settings, slack: null, slackChannels: {}, slackTrusted: [] };
      slackStatus = { state: "off", machine: "Studio Mac" };
      emit("slack-status", slackStatus);
      return structuredClone(settings);
    // the team bot lists only the channels mentions came from, by id unless mapped
    case "slack_channels":
      return settings.slackHub
        ? [SLACK_CHANNELS[0], { id: SLACK_CHANNELS[1].id, name: SLACK_CHANNELS[1].id }]
        : structuredClone(SLACK_CHANNELS);
    case "slack_person":
      return { id: String(a.id), name: "Lotte Wouters" };
    case "notion_add":
      return { id: "0b1d2e3f4a5b6c7d8e9f0011223344cc", name: "Harbor Labs" };
    case "notion_remove":
      return null;
    // a kept OAuth client in the notion fixtures, so Sign in with Notion is on
    case "notion_oauth_client":
      return notionOn;
    case "notion_oauth_start":
      return null;
    case "integration_call":
      if (longNames && !a.inner && ["buddy", "cloudbuild", "aikido"].includes(a.provider))
        return longer(handle(cmd, { ...a, inner: true }));
      if (fixture === "linear" && a.provider === "linear") return integ.linear(a.body);
      if (fixture === "ghprojects" && a.provider === "github-projects") return integ.githubProjects(a.body);
      if (buddyOn && a.provider === "buddy") return integ.buddy(a.path, fixture === "builds-running");
      if (cloudOn && a.provider === "cloudbuild") return integ.cloudbuild(a.path, fixture === "builds-running");
      if (aikidoFixture && a.provider === "aikido") return integ.aikido(a.path, fixture === "aikido-fail");
      if (notionOn && a.provider === "notion") return integ.notion(a.method, a.path, a.body, a.workspace);
      if (a.provider !== "productive") throw new Error(`${a.provider} is not set up in the harness`);
      return integ.productive(a.method, a.path, a.body);
    case "integration_upload":
      return "https://files.example/upload/1";
    case "open_viewer":
      return null;
    case "ticket_pictures":
      return (a.files as [string, string][]).map(([name]) => `/tmp/relay-ticket-pictures/1f2e-${name}`);
    case "integration_thumb":
      return a.url === integ.THUMB_URL ? thumb : Promise.reject("not a picture");
  }
  unmocked.add(cmd);
  console.warn(`[harness] unmocked command ${cmd}`, a);
  return null;
}

// ---------- ready: the first quiet 250 ms after the window's start-up calls (the polls do not count)
const POLLS = new Set([
  "pending",
  "subagents",
  "history_sid",
  "agents",
  "app_sids",
  "app_sessions",
  "running",
  "plugin:window|is_focused",
]);
let markReady: () => void;
const ready = new Promise<void>(resolve => (markReady = resolve));
let quietTimer = 0;
const settle = () => {
  clearTimeout(quietTimer);
  quietTimer = window.setTimeout(() => markReady(), 250);
};

mockWindows(query.get("window") || (isSettingsWindow ? "settings" : "main")); // ?window=main-2: a window Cmd-N opened
mockIPC((cmd, args) => {
  const a = (args ?? {}) as Args;
  calls.push({ cmd, args: a, at: performance.now() });
  if (!POLLS.has(cmd) && !cmd.startsWith("plugin:event|")) settle();
  return handle(cmd, a);
});
// the relay-file scheme of the backend (attach.rs) has no server here: a file's address is the picture or clip it stands for
internals().convertFileSrc = (path: string) => embeds.fileSrc(decodeURIComponent(path));
// a window that makes no call at all is ready too
setTimeout(settle, 0);

// ---------- streaming a turn: the agent events of the real sequence, one task per event like Tauri's
type StreamOpts = { key: string; deltas: number; tokensPerDelta?: number; ratePerSecond?: number; tools?: boolean };
type StreamStats = { perDelta: number[]; total: number; renderedAt: number };
const nextTask = () =>
  new Promise<void>(resolve => {
    const channel = new MessageChannel();
    channel.port1.onmessage = () => resolve();
    channel.port2.postMessage(0);
  });
/** The next frame has been painted: a task right after the next animation frame. */
const nextPaint = () =>
  new Promise<number>(resolve => requestAnimationFrame(() => nextTask().then(() => resolve(performance.now()))));

async function stream({
  key,
  deltas,
  tokensPerDelta = 3,
  ratePerSecond = 0,
  tools = true,
}: StreamOpts): Promise<StreamStats> {
  const words = conv.replyText(deltas * tokensPerDelta);
  const perDelta: number[] = [];
  const start = performance.now();
  if (tools) {
    emitAgent(key, {
      type: "tool_call",
      id: `toolu_stream_${start | 0}`,
      name: "Read",
      input: { file_path: `${vault.VAULT}/Calendar/2026-10-01.md` },
    });
    await nextTask();
    emitAgent(key, { type: "tool_result", id: `toolu_stream_${start | 0}`, error: false });
    await nextTask();
  }
  for (let i = 0; i < deltas; i++) {
    if (ratePerSecond > 0) {
      const due = start + (i * 1000) / ratePerSecond;
      const wait = due - performance.now();
      if (wait > 1) await new Promise(resolve => setTimeout(resolve, wait));
    }
    const text = words.slice(i * tokensPerDelta, (i + 1) * tokensPerDelta).join("");
    const before = performance.now();
    emitAgent(key, { type: "text", text, delta: true });
    await nextTask(); // the handler and the microtasks it queued (a store notify, a render) have run
    perDelta.push(performance.now() - before);
  }
  emitAgent(key, {
    type: "turn_end",
    ok: true,
    error: null,
    usage: { input: 1200, output: deltas * tokensPerDelta, cacheRead: 0, cacheWrite: 0 },
    duration_ms: Math.round(performance.now() - start),
  });
  await nextTask();
  const renderedAt = await nextPaint();
  return { perDelta, total: renderedAt - start, renderedAt };
}

// the main vault's notes after the Pages tab's file operations (null: the fixture's), and what went into the trash
let pages: string[] | null = null;
const madeContexts: string[] = [];
const madeProjects: ReturnType<typeof vault.snapshot>["projects"] = [];
const states: Record<string, string> = {};
const repaired = new Set<string>();
const finding = (kind: string, context: string, path: string, paths: string[] = [], fix = true) => ({
  id: `${kind}:${context}:${path}`,
  kind,
  context,
  path,
  paths,
  fix,
});
// Tidy structure: the flat Calendar/'s notes by type, each with the folder its type goes in
const OUTSIDE: [string, string, string[]][] = [
  [
    "Meeting",
    "Calendar/Meetings/2026",
    [
      "2026-11-04 Northwind sync",
      "2026-10-28 Northwind sync",
      "2026-10-22 Atlas intake",
      "Old/2026-10-22 Atlas intake",
      "2026-10-15 Bluebird kickoff",
    ],
  ],
  ["Thread", "Calendar/Threads/2026", ["Atlas pricing question", "Bluebird brief"]],
  ["Daily", "Calendar/Daily/2026", ["2026-11-04", "2026-11-03", "2026-11-02"]],
];
const TIDY = {
  moves: OUTSIDE.flatMap(([kind, home, names]) =>
    names.map((n, i) => {
      const name = n.split("/").pop()!;
      const renamed = names.findIndex(o => o.split("/").pop() === name) !== i;
      return { kind, from: `Calendar/${n}.md`, to: `${home}/${name}${renamed ? " 2" : ""}.md`, renamed };
    }),
  ),
  stay: 4,
  links: 12,
  notes: 7,
};
let tidied = false;
// the garden: one of each problem, gone when acted on (a project picked, a note fixed, a file trashed)
const MEETINGS_WITHOUT_PROJECT = [
  "Calendar/Meetings/2026/2026-10-30 Call Sofie planning Q1.md",
  "Calendar/Meetings/2026/2026-10-22 Intake Atlas sorting line.md",
  "Calendar/Meetings/2026/2026-10-14 Bluebird check-in.md",
];
const GARDEN_TYPELESS = [
  "Resources/Notes/Pricing ideas.md",
  "Resources/Notes/Warehouse layout.md",
  "Inbox/Call notes.md",
];
const UNUSED = [
  "Attachments/2026/floor-plan-v1.png",
  "Attachments/2026/scan-0042.pdf",
  "Attachments/2026/old-logo.svg",
];
const gardenDone = new Set<string>();
const aboutSet: [string, string][] = []; // garden_about calls, for the checks
const gardenFindings = () => {
  const left = (paths: string[]) => paths.filter(p => !gardenDone.has(p) && !trashed.has(p));
  const f = (kind: string, paths: string[], context = "") =>
    paths.length ? [finding(kind, context, "", paths, false)] : [];
  return [
    ...OUTSIDE.map(([kind, , names]) =>
      finding(
        "outside_home",
        "",
        kind,
        names.map(n => `Calendar/${n}.md`),
        false,
      ),
    ).filter(() => !tidied),
    ...f("no_project", left(MEETINGS_WITHOUT_PROJECT)),
    ...f("broken_link", [
      "Contexts/Agency/Projects/Northwind Portal/Northwind Portal.md\t12\tPricewise API",
      "Resources/Notes/Pricing ideas.md\t3\tOld offer",
    ]),
    ...f("orphan", [
      "Resources/Notes/Warehouse layout.md",
      "Resources/Notes/Old idea.md",
      "Inbox/Scratch.md",
      "Resources/Notes/Parking.md",
    ]),
    ...f("unused_attachment", left(UNUSED), String(4_300_000)),
    ...f("no_type", left(GARDEN_TYPELESS)),
  ];
};
// one of every health kind (issue 425)
const VAULT_FINDINGS = [
  finding("claude_link", "", ".claude"),
  finding("missing_file", "", "AGENTS.md"),
  finding("missing_file", "", "System/rules/core/team.md"),
  finding("context_note", "Studio", "Contexts/Studio/Studio.md"),
  finding("context_heading", "Studio", "Contexts/Personal/State/work-state.md"),
  finding("orphan_rule", "", "System/rules/gone/context.md", ["Contexts/Gone"], false),
  finding("context_rule", "Agency", "System/rules/agency/context.md"),
  finding("card_fields", "Agency", "Contexts/Agency/Projects/Beacon Billing/Beacon Billing.md", ["status", "last"]),
  finding("row_without_note", "Agency", "Old Lead", [], false),
  finding("context_mismatch", "Studio", "Contexts/Studio", [
    "Contexts/Studio/Projects/Side Studio/Documents/Brief.md",
    "Contexts/Studio/People/Ana.md",
  ]),
];
// what Repair would write for a finding (vaultcheck.rs Change)
const repairChanges = (f: (typeof VAULT_FINDINGS)[number]) => {
  const change = (path: string, key = "", old = "", now = "") => ({ path, key, old, new: now });
  if (f.kind === "context_mismatch")
    return f.paths.map(p => change(p, "context", '"[[Agency]]"', `"[[${f.context}]]"`));
  if (f.kind === "card_fields")
    return f.paths.map(k => change(f.path, k, "", k === "status" ? "Active" : "2026-10-29"));
  return [change(f.path, "", "", f.kind === "context_heading" ? f.context : "")];
};
const trashed = new Map<string, string[]>();
// fixture linked: notes outside the projects' folders that point at them (about:, context:, with:)
const linkedOn = fixture.startsWith("linked");
// fixture embeds (K4): the Northwind Portal page holds a picture, a PDF, an audio file and a section of another note
const embedsOn = fixture.startsWith("embeds");
// fixture linked-views (issue 421): the Northwind Portal page holds views inside it (Obsidian bases)
const viewsOn = fixture.startsWith("linked-views");
// fixture kb (K5, K1): notes with content to search, templates, favourites
const kbOn = fixture.startsWith("kb");
const changesOn = fixture.startsWith("kb-changes");
// kb-sketch (-dark): the same notes without a feed, and the one note that has no type: (Fix properties)
// kb-unsorted: the sketch and a dozen more notes without a type, for the Pages tab's Unsorted (issue 420)
const unsortedOn = fixture.startsWith("kb-unsorted");
const unsortedPaths = unsortedOn ? Array.from({ length: 12 }, (_, i) => `Inbox/Loose note ${i + 1}.md`) : [];
const sketchOn = changesOn || fixture.startsWith("kb-sketch") || unsortedOn;
// kb-tables (-dark): one more note, holding the tables the table editing is tried on
const tablesOn = fixture.startsWith("kb-tables");
const keepState = query.get("keep") === "1";
let favourites: string[] = keepState ? JSON.parse(sessionStorage.getItem("mockFavourites") || "[]") : [];
if (!keepState) for (const k of Object.keys(sessionStorage)) if (k.startsWith("mock")) sessionStorage.removeItem(k);
const pageList = () =>
  pages ??
  (kbOn
    ? [
        ...vault.notes,
        ...kb.paths,
        ...(sketchOn ? [kb.untyped.path] : []),
        ...unsortedPaths,
        ...(tablesOn ? [kb.tables.path] : []),
        ...(inboxOn ? inbox.paths : []),
      ]
    : linkedOn
      ? [...vault.notes.filter(n => vault.flat(n)), vault.FLAT_NOTE, ...vault.linkedPaths]
      : embedsOn
        ? [...vault.notes, embeds.FINDINGS_NOTE]
        : vault.notes);
// the saved collection views, kept over a reload with ?keep=1 like the favourites
let viewsMem: { name: string; view: unknown }[] = keepState
  ? JSON.parse(sessionStorage.getItem("mockViews") || "[]")
  : [];
const savedViews = () => viewsMem;
const keptViews = (list: { name: string; view: unknown }[]) => {
  viewsMem = list;
  if (keepState) sessionStorage.setItem("mockViews", JSON.stringify(list));
};
// a note's text: what was written, else the fixture's own (collections.ts), else the generic note
const textOfNote = (path: string): string =>
  written.get(path)?.text ?? coll.texts[path] ?? String(vault.noteText(path).text);
/** The index's row for a note (related.rs `collection`): its type, date, stage and every frontmatter key's values. */
function collectionRow(path: string, text: string) {
  const head = /^---\n([\s\S]*?)\n---/.exec(text)?.[1] ?? "";
  const props: Record<string, string[]> = {};
  const lines = head.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const m = /^([^\s#\-][^:]*):(.*)$/.exec(lines[i]);
    if (!m) continue;
    const raw = [m[2].trim()];
    while (i + 1 < lines.length && /^(\s+|- )/.test(lines[i + 1])) raw.push(lines[++i].trim().replace(/^- /, ""));
    const values = raw
      .flatMap(r =>
        r.includes("[[") ? [...r.matchAll(/\[\[([^\]|#]+)/g)].map(x => x[1].trim()) : [r.replace(/^["']|["']$/g, "")],
      )
      .filter(Boolean);
    if (values.length) props[m[1].trim()] = values;
  }
  const body = text.slice(text.indexOf("\n---", 3) + 4);
  const kind = props.type?.[0] ?? "";
  const stem = path.split("/").pop()!.replace(/\.md$/, "");
  const date = props.date?.[0] ?? (/^\d{4}-\d\d-\d\d/.test(stem) ? stem.slice(0, 10) : "");
  const stage =
    kind.toLowerCase() !== "meeting"
      ? ""
      : /^## Summary\s*$/m.test(body)
        ? "wrapped"
        : /\n## Briefing\n[^\n#]*\S/.test(`\n${body}`)
          ? "briefed"
          : "planned";
  const links = [...text.matchAll(/\[\[([^\]|#\n]+)/g)].map(x => x[1].trim());
  return {
    p: path,
    t: stem,
    k: kind,
    at: Math.floor(NOW_S - 3 * 86400),
    date,
    stage,
    props,
    links,
    tags: props.tags ?? [],
  };
}
const pageRel = (p: unknown) => String(p).replace(vault.VAULT, "").replace(/^\//, "");
// shared-live: the Mac's document of the page, which the editor and the mock peers share, and the cursors sent
const liveDoc = new Y.Doc();
const liveCursors: string[] = [];
const b64 = (u: Uint8Array) => btoa(Array.from(u, b => String.fromCharCode(b)).join(""));
const unb64 = (s: string) => Uint8Array.from(atob(s), c => c.charCodeAt(0));
// the index just after `after` in the document's text (its end when not found)
const liveAt = (after: string) => {
  const text = liveDoc.getText("md").toString();
  const i = text.indexOf(after);
  return i < 0 ? text.length : i + after.length;
};
// the page editor's saves (write_note), and whether a note changed on disk since it was read
type Comment = {
  id: string;
  by: string;
  mine: boolean;
  k: string;
  on?: string;
  t?: string;
  q?: string;
  a?: unknown;
  m?: string[]; // members mentioned (ticket 12)
  at: number;
};
const comments = new Map<string, Comment[]>(); // a page's comment entries (ticket 11), by its path
// ticket 12: pages read as a team workspace's documents (members to mention, an Inbox), set with __harness.teamComments
let teamComments = false;
const ME = "aaaaaaaaaaaaaaaa";
const MEMBERS = [
  { fp: "bbbbbbbbbbbbbbbb", name: "Ben Lauwers" },
  { fp: "cccccccccccccccc", name: "Ana Vos" },
];
/** A page's comments are kept by its path in its workspace (the same note opened from the Inbox in another one). */
const commentKey = (path: unknown) => String(path).replace(/^\/Users\/me\/(Shared\/Northwind|Vault)\//, "");
/** A page's threads from its entries, as comments.rs makes them. */
function threadsOf(all: Comment[]) {
  const gone = new Set(all.filter(e => e.k === "delete" && all.find(t => t.id === e.on)?.by === e.by).map(e => e.on));
  const item = (e: Comment) => ({ id: e.id, by: e.by, mine: e.mine, at: e.at, text: e.t ?? "" });
  return all
    .filter(e => e.k === "comment" && !gone.has(e.id))
    .map(e => {
      const last = all.filter(x => x.on === e.id && (x.k === "resolve" || x.k === "reopen")).pop();
      const replies = all.filter(x => x.k === "reply" && x.on === e.id && !gone.has(x.id));
      return {
        ...item(e),
        quote: e.q,
        anchor: e.a,
        resolved: last?.k === "resolve",
        replies: replies.map(item),
        mentionsMe: [e, ...replies].some(x => x.m?.includes(ME)),
      };
    });
}

const written = new Map<string, { text: string; hash: string }>(
  fixture.startsWith("linked-collections") || viewsOn
    ? Object.entries(viewsOn ? views.texts : coll.texts).map(([path, text]) => [path, { text, hash: "h0" }])
    : embedsOn
      ? Object.entries(embeds.texts).map(([path, text]) => [path, { text, hash: "h0" }])
      : kbOn
        ? [...Object.entries(kb.texts), ...(inboxOn ? Object.entries(inbox.texts) : [])].map(([path, text]) => [
            path,
            { text, hash: "h0" },
          ])
        : [],
);
// the Changes feed (K6, issue 371): the real one is src-tauri/src/changes.rs, which has its own tests. Kept in memory.
type Change = {
  id: string;
  at: number;
  source: string;
  subject: string;
  reason: string;
  files: { path: string; before: string | null; after: string | null; state: string }[];
};
let changes: Change[] = changesOn ? kb.seedChanges(fixture.startsWith("kb-changes-long")) : [];
if (sketchOn) written.set(kb.untyped.path, { text: kb.untyped.text, hash: "h0" });
for (const path of unsortedPaths) written.set(path, { text: "Jotted down, no type yet.\n", hash: "h0" });
if (tablesOn) written.set(kb.tables.path, { text: kb.tables.text, hash: "h0" });
if (changesOn) {
  for (const e of changes)
    for (const f of e.files) if (f.after !== null) written.set(f.path, { text: f.after, hash: "h0" });
}
const noteKey = (path: string) => [...written.keys()].find(k => k === path || k.endsWith(`/${path}`)) ?? path;
const noteNow = (path: string) => written.get(noteKey(path))?.text ?? null;
const putNote = (path: string, text: string | null) => {
  if (text === null) written.delete(noteKey(path));
  else written.set(noteKey(path), { text, hash: `h${++writes}` });
};
/** A job's writes as one entry, as changes.rs records them: the notes that differ from `before`. */
function recordChange(source: string, subject: string, reason: string, edits: [string, string | null][]) {
  const files = edits
    .map(([path, after]) => ({ path, before: noteNow(path), after, state: "open" }))
    .filter(f => f.before !== f.after);
  for (const f of files) putNote(f.path, f.after);
  if (!files.length) return;
  changes = [{ id: `${Date.now()}-${changes.length}`, at: Date.now(), source, subject, reason, files }, ...changes];
  emit("changes-changed", null);
}
/** What Claude does for a page action here, in a line each: enough to show the result in the feed. */
function mockAction(action: string, path: string, selection: string | null): [string, [string, string | null][]] {
  const text = noteNow(path) ?? "";
  if (action === "properties") {
    const has = /^---\n[\s\S]*?\btype:/.test(text);
    const next = has
      ? text
      : /^---\n/.test(text)
        ? text.replace("---\n", "---\ntype: Document\n")
        : `---\ntype: Document\ncontext: "[[Agency]]"\n---\n${text}`;
    return [has ? "Nothing to change" : "Added type: Document and context: Agency", [[path, next]]];
  }
  if (action === "about") {
    const next = /^---\n/.test(text) ? text.replace("---\n", '---\nabout: "[[Northwind Portal]]"\n') : text;
    return ["Set about: Northwind Portal", [[path, next]]];
  }
  if (action === "summarise") {
    const at = text.indexOf("\n", text.indexOf("# ")) + 1;
    const about = selection ? "the selected text" : "the note";
    return [
      `Summarised ${about} in a Summary section`,
      [[path, `${text.slice(0, at)}\n## Summary\nA short summary of ${about}.\n${text.slice(at)}`]],
    ];
  }
  return [`Ran ${action}`, [[path, `${text}\n<!-- ${action} -->\n`]]];
}
// the files added to a page (attach_copy, attach_save), for the checks
const attached: { page: string; name: string; bytes?: number }[] = [];
const eventNotes = new Map<string, string>(); // a calendar event's id -> the note that holds it (`event:`)
let writes = 0;
let diskChanged = false;
let followupMode: "ok" | "slow" | "fail" = "ok"; // the same for the follow-up mail
let backButton: { onmessage: (payload: unknown) => void } | null = null; // who has Android's back button, null the system
let backOurs = false; // whether Android hands the back gesture to the app (back_ours)
let phoneLock = query.get("lock") ?? "off"; // ?lock=app or approve: the phone starts with its lock on
// the prompts for a fingerprint that wait, answered by __harness.finger; null (no ?lock): each is right at once
const fingers: { done: () => void; fail: (why: { code: string; message: string }) => void }[] | null = query.has("lock")
  ? []
  : null;
let phoneOpenMode = ""; // how the phone's open goes (__harness.phoneOpen): "slow" never answers, other text rejects with it
const phoneFails: Record<string, string> = {}; // why a command does not get through (__harness.phoneFails)
let phoneHosted = true; // whether the phone follows its conversations through their host (conversation_answers)
let phoneHistoryFails = ""; // why a transcript does not come, or "slow": after 1.5 s (__harness.phoneHistory)
let fileFetchFails = ""; // why a conversation's file does not come (file_fetch): "offline", "too big", "not found"
let wrapupMode: "ok" | "slow" | "fail" = "ok"; // what a meeting's wrap-up draft does (ai_write)
let machineDown = false; // harness lever: the long conversation's machine is offline
let lastSaved = ""; // the page write_note saved last, which __harness.written gives
let readsAfter = 0; // ms a note's read takes (__harness.slowReads)
let writeFails = ""; // why a page's save fails (__harness.failWrites), "" when it works
let lastPage = ""; // the page read_note last read, which __harness.editOutside changes
// Tauri gives a drop's position in physical pixels; the harness is given the page's own
const physical = (at: { x: number; y: number }) => ({ x: at.x * devicePixelRatio, y: at.y * devicePixelRatio });
const harness = {
  // the app has asked for the orchestrator's workers (orchestrator-closed-empty waits for it)
  workersRead: false,
  ready,
  calls,
  unmocked,
  autoReply: true,
  /** ms until a side question (/btw) is answered */
  btwDelay: 1200,
  echo: true,
  /** What `pick_folder` answers: null is cancelled. */
  pickFolder: null as string | null,
  /** What `pick_files` answers (the + button's dialog): [] is cancelled. */
  pickFiles: [] as string[],
  /** What `pasted_files` answers: the paths of files copied in Finder. */
  pastedFiles: [] as string[],
  fixture,
  now: NOW,
  keys: {
    long: conv.LONG_KEY,
    switchTo: conv.SWITCH_KEY,
    orchard: conv.ORCHARD_KEY,
    permission: conv.PERMISSION_KEY,
    question: conv.QUESTION_KEY,
    action: conv.ACTION_KEY,
    artifact: conv.ARTIFACT_KEY,
    sentFiles: conv.SENT_FILES_KEY,
    orch: orch.ORCH,
    orchWorker: orch.workers[1].key,
    terminal: `t:${vault.terminalSessions[0].sessionId}`,
  },
  titles: {
    long: conv.LONG_TITLE,
    switchTo: conv.SWITCH_TITLE,
    permission: conv.PERMISSION_TITLE,
    question: conv.QUESTION_TITLE,
    action: conv.ACTION_TITLE,
  },
  markers: {
    longEnd: conv.LONG_END,
    switchEnd: conv.endMarker(conv.SWITCH_KEY),
    card: integ.CARD_TITLE,
    plainMail: integ.PLAIN_MAIL.subject,
    htmlMail: integ.HTML_MAIL.subject,
    studioMail: integ.STUDIO_MAIL.subject,
    otherMail: integ.OTHER_MAIL.subject,
    orchReport: orch.REPORT_MARKER,
  },
  emit,
  emitAgent,
  stream,
  nextTask,
  nextPaint,
  /** a meeting recording's quarter-second tick: the time and both levels (0..1) */
  recordingTick: (secs: number, me = 0.3, others = 0.2, extra: Record<string, unknown> = {}) =>
    meetingTicks && sendTo(meetingTicks.channel, meetingTicks.index++, { secs, me, others, ...extra }),
  /** how far the recording being written out is (a retried kept one): meeting.rs `write_out`'s progress */
  saveProgress: (progress: { share: number; done: number; total: number; model: string | null }) =>
    saveProgress && sendTo(saveProgress.channel, saveProgress.index++, progress),
  /** the composer's dictation hearing something */
  dictationLevel: (level: number) => dictationLevels && sendTo(dictationLevels.channel, dictationLevels.index++, level),
  /** the words so far of the composer's dictation, with live text on */
  dictationText: (text: string) => dictationTexts && sendTo(dictationTexts.channel, dictationTexts.index++, text),
  /** a setting changed in the Settings window: saved, and the main window told (settings-changed) */
  changeSettings: (patch: Record<string, unknown>) => {
    settings = { ...settings, ...structuredClone(patch) };
    emit("settings-changed", structuredClone(settings));
  },
  /** a relay:// link while the app runs (Raycast, a browser), as the deep-link plugin delivers it */
  deepLink: (url: string) => {
    // a join link: the backend keeps it and pings (lib.rs on_open_url), the UI never connects from the link alone
    if (url.startsWith("relay://join?")) {
      pendingInvite = url;
      emit("vault-invite", null);
    }
    emit("deep-link://new-url", [url]);
  },
  /** a permission card that turns up in the next `pending` poll */
  addPending: (request: (typeof pending)[number]) => void pending.push(request),
  // what the phone's mock recognizer hears next (voice mode's Desk commands)
  hear: (text: string) => void (hearNext = text.split(" ")),
  /** the last message sent (project, text, model): voice mode's Desk writes to a conversation of its own */
  lastSend: () => structuredClone(lastSend),
  /** files dragged in from Finder: Tauri's drag-enter, then drag-drop with the paths (the webview's onDragDropEvent) */
  dropPaths: async (paths: string[], at = { x: 400, y: 300 }) => {
    const position = physical(at);
    emit("tauri://drag-enter", { paths, position });
    await nextTask();
    emit("tauri://drag-drop", { paths, position });
    await nextTask();
  },
  /** files hovering over the window at `position` (the drop's insertion line shows), not dropped yet */
  dropHover: async (paths: string[], at = { x: 400, y: 300 }) => {
    const position = physical(at);
    emit("tauri://drag-enter", { paths, position });
    await nextTask();
    emit("tauri://drag-over", { position });
    await nextTask();
  },
  /** the files added to a page so far (attach_copy, attach_save) */
  attached: () => structuredClone(attached),
  aboutSet: () => structuredClone(aboutSet),
  /** what a fresh session ran on when the model and effort were left to the CLI (read_agent's `resolved`) */
  resolved: (key: string, model = "opus", effort = "high") =>
    emitAgent(key, { type: "resolved", model, effort, default_model: true, default_effort: true }),
  /** the live events after the long conversation opened: running and failed tools, an error, a draft note */
  // Claude has three tasks in the background while a turn runs, with its live phrase (Claude Code only)
  tasksLive: (key = conv.LONG_KEY) => {
    emitAgent(key, { type: "working" });
    emitAgent(key, { type: "tasks", tasks: BG_TASKS });
    emitAgent(key, { type: "task_progress", id: BG_TASKS[2].id, tool_uses: 4, tokens: 21000, last_tool: "Grep" });
    emitAgent(key, { type: "task_summary", detail: "Checking the redirect rules of the checkout" });
  },
  /** the long conversation runs on Server, which stopped answering */
  machineDown: () => void (machineDown = true),
  /** a turn starts in the long conversation and sends nothing more */
  working: (key = conv.LONG_KEY) => emitAgent(key, { type: "working" }),
  liveTail: (key = conv.LONG_KEY) => conv.liveTail().forEach(event => emitAgent(key, event)),
  /** how a meeting's wrap-up draft goes: written, never finishing (the skeleton), or failing */
  wrapupMode: (mode: "ok" | "slow" | "fail") => void (wrapupMode = mode),
  fileFetch: (why: string) => void (fileFetchFails = why),
  /** answers the phone's prompt for the user: "" is right, a code ("userCancel") is not. False when none waits */
  finger: (code = "") => {
    const prompt = fingers?.shift();
    if (code) prompt?.fail({ code, message: code });
    else prompt?.done();
    return !!prompt;
  },
  /** Android's back button; false when the app does not have it, so the system would close the app */
  pressBack: () => {
    if (backOurs) backButton?.onmessage({ canGoBack: false });
    return backOurs && !!backButton;
  },
  phoneOpen: (mode: string) => void (phoneOpenMode = mode),
  phoneFails: (cmd: "send" | "stop" | "answer", why: string) => void (phoneFails[cmd] = why),
  phoneHosted: (on: boolean) => void (phoneHosted = on),
  phoneHistory: (why: string) => void (phoneHistoryFails = why),
  followupMode: (mode: "ok" | "slow" | "fail") => void (followupMode = mode),
  /** a capture run finished (what capture_vault does): two notes edited, one entry in the Changes feed */
  capture: () =>
    recordChange(
      "capture",
      kb.capture.subject,
      kb.capture.reason,
      kb.capture.files.map(f => [f.path, f.after]),
    ),
  /** a note's text now, as the backend has it (a page's saves and a job's writes) */
  noteText: (path: string) => noteNow(path),
  /** a note's text typed by the user outside the editor flow: what an Undo finds when the note was edited since the run */
  typeInto: (path: string, text: string) => putNote(path, text),
  /** a note in the vault with this text (a project's, with its decisions) */
  setNote: (path: string, text: string) => void written.set(path, { text, hash: `h${++writes}` }),
  /** a meeting note in the vault: its text, found by the event it belongs to */
  meetingNote: (event: string, path: string, text: string) => {
    written.set(path, { text, hash: `h${++writes}` });
    eventNotes.set(event, path);
  },
  /** what the page editor saved last (write_note) */
  written: () => (lastSaved ? written.get(lastSaved)?.text : [...written.values()].pop()?.text) ?? null,
  /** someone changed a note on disk: the next save without force is refused */
  changeOnDisk: () => void (diskChanged = true),
  /** a note's read takes this long from now on (ms) */
  slowReads: (ms: number) => void (readsAfter = ms),
  /** a page's saves fail with this error from now on, "" for not any more */
  failWrites: (why: string) => void (writeFails = why),
  teamComments: () => void (teamComments = true),
  // the page last read changed outside Relay: its text through `edit`, then the file watcher's event (watch.rs)
  editOutside: (find: string, put: string) => {
    const now = written.get(lastPage)?.text ?? vault.noteText(lastPage).text;
    const hash = `h${++writes}`;
    written.set(lastPage, { text: now.replace(find, put), hash });
    emit("note-changed", { path: lastPage, hash, relinked: false });
  },
  /** shared-live: a peer types `put` after `after` in the page's document (as another member's update reaches it) */
  peerType: (after: string, put: string) => {
    const peer = new Y.Doc();
    Y.applyUpdate(peer, Y.encodeStateAsUpdate(liveDoc));
    const before = Y.encodeStateVector(peer);
    peer.getText("md").insert(liveAt(after), put);
    const update = Y.encodeStateAsUpdate(peer, before);
    Y.applyUpdate(liveDoc, update, "peer");
    emit("shared-doc", { vault: "v1", id: "d1", update: b64(update) });
  },
  /** shared-live: a peer's cursor (from: their device) after `after`, selecting `select` characters before it */
  peerCursor: (from: string, name: string, after: string, select = 0) => {
    const text = liveDoc.getText("md");
    const pos = (i: number) => Y.relativePositionToJSON(Y.createRelativePositionFromTypeIndex(text, i));
    const head = liveAt(after);
    const body = JSON.stringify({ name, anchor: pos(head - select), head: pos(head) });
    emit("shared-awareness", { vault: "v1", doc: "d1", from, body });
  },
  /** shared-live: the page's document as the Mac holds it now, and the cursors the editor sent */
  liveText: () => liveDoc.getText("md").toString(),
  liveCursors: () => [...liveCursors],
  /** the board pipeline's calls so far */
  pipelineCalls: () => structuredClone(pipelineCalls),
  /** what gh says about the pipeline's PRs from now on */
  setPr: (status: Record<string, unknown>) =>
    void (prStatus = { state: "OPEN", reviewDecision: null, reviews: [], comments: [], inline: [], ...status }),
  /** a pipeline worker reports: its state, its PR (what orch.rs sets after the push), the `orch` event */
  pipelineReport: (key: string, status: string, pr: string | null, extra: Record<string, unknown> = {}) => {
    const worker = workers.find(w => w.key === key);
    if (!worker) return false;
    Object.assign(worker, {
      state: status,
      ended: Date.now(),
      pr,
      report: { status, summary: "Built it.", questions: null, diff: null, flags: [] },
      ...extra,
    });
    emit("orch", { type: "worker", worker: structuredClone(worker) });
    return true;
  },
  /** the backend's stall watch marks the running worker (fixture "orch"): a card nobody answered */
  orchStuck: () => {
    const worker = workers.find(w => w.state === "running");
    if (!worker) return;
    Object.assign(worker, { stalled: "waits on a permission card for Bash since 09:12" });
    emit("orch", { type: "worker", worker: structuredClone(worker) });
  },
  /** the orchestrator's live events (fixture "orch"): a worker starts, another reports into the coordinator, one task each */
  orchLive: async () => {
    for (const event of orch.live()) {
      if (event.type === "worker") {
        const worker = event.worker as orch.Worker;
        workers = [...workers.filter(w => w.key !== worker.key), worker];
      }
      emit("orch", event);
      await nextTask();
    }
  },
  /** Settings › General › Experimental › Files switched (fixture "files-off"), as the settings window's save emits it */
  setFiles: (files: boolean) => {
    settings = { ...settings, experimental: { ...settings.experimental, files } };
    emit("settings-changed", structuredClone(settings));
  },
};
(window as any).__harness = harness;
export type Harness = typeof harness;
