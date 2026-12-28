import type { Lang } from "../../shared/i18n";
import {
  EMPTY_SETTINGS,
  type ActionEntry,
  type ActionMeta,
  NO_MAIL_DRAFT,
  type BoardForm,
  type MailCfg,
  type MailNew,
  type DeviceCode,
  type MachineGithub,
  type MachineRepo,
  type MachineStatus,
  type MirrorProgress,
  type MirrorStatus,
  type ServerSetup,
  type HostStatus,
  type PhonePairing,
  type Message,
  type Settings,
  type SharedInfo,
  type SharedInvite,
  type SharedStatus,
  type TeamMe,
  type TeamOverview,
  type TeamServerInfo,
  type ServerLoginStatus,
  type TeamSlackBot,
  type VaultSync,
} from "../../domain/settings/types";
import { SETUP_FOLDERS, type SetupPlatform } from "../../domain/settings/machines";
import type { ORG_TABS, OrgDraft } from "../../domain/settings/servers";
import type { AgentsStatus, Skill } from "../../domain/agents/types";
import type { AgentUpdate, UpdateProgress, UpdatesStatus } from "../../domain/settings/updates";
import type { PluginTest } from "../../domain/plugins/types";
import type { PipelineRepo } from "../../domain/pipeline/types";
import type { ExtraVault, ProjectIcon, Project, VaultStatus } from "../../domain/workspace/types";
import { makeStore } from "../make-store";

/** What a server added on Organisations and servers is for: a machine of your own, an organisation's server, or one
 *  someone else runs (Join). */
export type AddKind = "" | "own" | "org" | "join";
/** An organisation's tabs on Organisations and servers; a member sees Overview and Workspaces. */
export type OrgTab = (typeof ORG_TABS)[number];

export type SettingsTab =
  | "servers"
  | "general"
  | "vault"
  | "shortcuts"
  | "voice"
  | "projects"
  | "agents"
  | "integrations"
  | "plugins"
  | "mentions"
  | "automation"
  | "access"
  | "labs"
  | "updates";

/** The settings as the backend keeps them and the UI language (both windows), plus what the settings window shows.
 *  Every save result is a `Message | null` (null: nothing to say). */
export type SettingsState = {
  settings: Settings;
  lang: Lang;
  locale: string; // the macOS locale in the UI language, for dates and sorting
  // ---------- the settings window
  loaded: boolean; // settings and vault status read
  vaultStatus: VaultStatus | null;
  extraVaults: ExtraVault[]; // the extra vaults as the main window's last snapshot read them
  tab: SettingsTab;
  message: Message | null; // the last save's result on General and Projects
  agentsPage: {
    detected: AgentsStatus | null;
    message: Message | null;
    skills: Skill[] | null;
    /** An agent and tab to show once the page is up (`/plugin` in a conversation); a new object each time */
    ask: { agent: string; tab: "plugins" } | null;
  };
  updatesPage: {
    status: UpdatesStatus | null; // null until read
    checking: boolean;
    progress: UpdateProgress | null; // the download, null when not installing
    message: Message | null; // why installing failed
    agents: AgentUpdate[] | null; // null until checked
    updating: string; // the agent being updated, "" for none
    agentMessages: Record<string, Message | null>; // per agent: why its update failed, or that it worked
  };
  projectsPage: {
    icons: Record<string, ProjectIcon> | null; // null until the page first shows
    loading: boolean; // the first load started
    names: string[]; // every project, sorted
    projects: Pick<Project, "name" | "label" | "context" | "summary">[];
    repos: Record<string, string[]>;
    checkouts: Record<string, PipelineRepo[]>; // per project the checkouts of its repos on this Mac
    message: Message | null;
    finding: boolean;
  };
  machinesPage: {
    checked: boolean; // every machine checked, once when the page first shows
    status: Record<string, MachineStatus | "checking">;
    pairing: boolean;
    pairError: string;
    messages: Record<string, Message | null>; // per machine: why the last forget or update failed, or that it updated
    updating: string; // the machine being updated from here, "" for none
    updateBusy: Record<string, number>; // per machine (a Mac): the conversations an update would stop, until answered
    updatingAgent: string; // the agent on a machine being updated from here ("<machine>:<agent>"), "" for none
    mirror: Record<string, MirrorStatus | null>; // the last mirror round per machine, polled while the page shows
    mirrorMessages: Record<string, Message | null>; // per machine: why the last mirror change failed
    mirrorProgress: Record<string, MirrorProgress | null>; // per machine: the running round, null between rounds
    setup: ServerSetup | null; // this Relay's version and the image, for the setup commands
    setupPlatform: SetupPlatform; // the kind of machine the setup commands are for
    setupMacWay: "app" | "docker"; // how a Mac becomes a machine: Relay itself, or Docker
    host: HostStatus | null; // this Mac as a machine, null until read
    hostLine: string; // the pairing line made for another Mac
    hostError: string;
    phone: Record<string, (PhonePairing & { at: number }) | null>; // per machine: the pairing made for a phone, and when, until closed
    setupFolder: string; // where the machine keeps relay-server's folders, as typed in the setup section
    // GitHub and the repos on each machine, read with the page's slow poll and after each action
    github: Record<string, MachineGithub | null>;
    device: Record<string, DeviceCode | null>; // per machine: the code to type on GitHub while connecting
    githubMessages: Record<string, Message | null>; // per machine: why connecting or disconnecting failed
    repos: Record<string, MachineRepo[] | null>;
    repoBusy: Record<string, string>; // per machine: the repo folder a Push or To Mac runs on, "" none
    repoMessages: Record<string, Message | null>; // per "<machine>/<repo folder>": what the last action said
  };
  // agent access per extension, from the vault's .relay/config.json: every action, the entry per extension, and why the
  // last load (`""`) or save (by extension) failed, and the tool unfolded on Privacy & access ("" none)
  actions: {
    list: ActionMeta[];
    unavailable: boolean;
    entries: Record<string, ActionEntry>;
    errors: Record<string, string>;
    open: string;
  };
  // the vault's git backup as saved (null until read) and why the last save failed
  vaultSync: { saved: VaultSync | null; message: Message | null };
  // the shared vaults on General (application/settings/shared-vaults.ts)
  shared: {
    status: Record<string, SharedStatus>; // the last round per vault
    info: Record<string, SharedInfo | null>; // per vault whose members are open: what the server said, null while asked
    links: Record<string, { link: string; invite: SharedInvite }>; // per vault: the invite link just made
    // per vault whose recovery key shows: the key, from the create or shared_vault_recovery (any time again)
    keys: Record<string, string>;
    messages: Record<string, Message | null>; // per vault, "form" for the new and join forms
    busy: Record<string, boolean>; // what runs: a vault's id (one action per row at a time), or "form"
    open: string; // the workspace whose page shows on Settings › Workspaces, "" for the list
    // the one form, a new vault on `machine` (a team server: "team:<fp>") or joining one (machine ""): where it and
    // the "form" message show. `noHistory`: a new team workspace without history
    form: {
      mode: "" | "new" | "join";
      machine: string;
      name: string;
      folder: string;
      link: string;
      noHistory: boolean;
    };
  };
  // the team servers (application/settings/teams.ts): per server (fp) its account and workspaces, what its organisation
  // admins see, the link to log in with as typed, the links New link made, per invite id (the server never gives an
  // open invite's link again), and what the server of a pasted link said before logging in (its name, the first domain
  // of its sign-in)
  team: {
    me: Record<string, TeamMe | null>;
    overview: Record<string, TeamOverview | null>;
    slackBot: Record<string, TeamSlackBot | null>; // per team server, its shared Slack bot (null: an older server)
    server: Record<string, TeamServerInfo | null>; // per team server, its version for an organisation admin (null: unknown)
    slackManifest: Record<string, string>; // per team server, the bot's manifest, read for an organisation admin
    link: string;
    links: Record<string, string>;
    peek: { link: string; name: string; domain: string } | null;
  };
  // per server and agent (serverLoginKey), the login there and a sign-in under way from here: the link, the code to enter
  // on its page ("" when the page gives one), busy, what went wrong
  serverLogin: Record<
    string,
    { status: ServerLoginStatus | null; url: string; code: string; busy: boolean; message: Message | null }
  >;
  // Organisations and servers, the page in the main window (application/settings/servers.ts): the item picked in its
  // list ("mac", "machine:<id>", "org:<fp>", "setup", "add"), the organisation's tab, the workspace open on its
  // Workspaces tab that is not synced here ("" none), whether Invite people shows, on Add a server what it is for
  // ("" not chosen yet) and its step, and the organisation server being set up (kept on this Mac, null none)
  serversPage: {
    item: string;
    tab: OrgTab;
    workspace: string;
    inviting: boolean;
    add: AddKind;
    step: number;
    draft: OrgDraft | null;
  };
  pluginsPage: {
    loaded: boolean; // the secrets are known
    secrets: Record<string, Record<string, boolean>>; // per plugin: which of its secrets sit in the keychain
    imports: string[]; // Claude Code's MCP servers that can become plugins
    messages: Record<string, Message | null>; // per plugin: what the last save or test said ("" is the list's)
    tests: Record<string, { busy: boolean; result: PluginTest | null }>; // per plugin: the last test of this session
  };
  integrations: {
    loaded: boolean; // the tokens are known
    listMessage: Message | null;
    // the token sits in the macOS keychain, the backend only says whether there is one
    tokens: Record<string, boolean>;
    messages: Record<string, Message>;
    // can it take its credentials from Claude Code, and does Claude Code have them (asked once)
    mcp: Record<string, { supported: boolean; found: boolean }>;
    mcpAsked: boolean;
    // what is typed, read on Save: kept here because a row's fields unmount when it folds shut
    form: BoardForm;
    github: { login: string; error: string; message: Message | null; owners: string | null };
    // gcloud's login, the account or why there is none
    cloudbuild: { account: string; error: string };
    mail: {
      edit: MailCfg;
      draft: MailNew;
      busy: "" | "connect" | "advanced";
      message: Message | null;
      tests: Record<string, Message | "busy">;
    };
    // Calendar: the feeds are saved as soon as one connects, the address itself only goes to the keychain
    calendar: { busy: boolean; message: Message | null };
  };
};

export const useSettingsStore = makeStore<SettingsState>(() => ({
  settings: EMPTY_SETTINGS,
  lang: "en",
  locale: "en",
  loaded: false,
  vaultStatus: null,
  extraVaults: [],
  tab: "general",
  message: null,
  agentsPage: { detected: null, message: null, skills: null, ask: null },
  updatesPage: {
    status: null,
    checking: false,
    progress: null,
    message: null,
    agents: null,
    updating: "",
    agentMessages: {},
  },
  projectsPage: {
    icons: null,
    loading: false,
    names: [],
    projects: [],
    repos: {},
    checkouts: {},
    message: null,
    finding: false,
  },
  machinesPage: {
    checked: false,
    status: {},
    pairing: false,
    pairError: "",
    messages: {},
    updating: "",
    updateBusy: {},
    updatingAgent: "",
    mirror: {},
    mirrorMessages: {},
    mirrorProgress: {},
    setup: null,
    setupPlatform: "linux",
    setupFolder: SETUP_FOLDERS.linux,
    setupMacWay: "app",
    host: null,
    hostLine: "",
    hostError: "",
    phone: {},
    github: {},
    device: {},
    githubMessages: {},
    repos: {},
    repoBusy: {},
    repoMessages: {},
  },
  actions: { list: [], unavailable: false, entries: {}, errors: {}, open: "" },
  vaultSync: { saved: null, message: null },
  shared: {
    status: {},
    info: {},
    links: {},
    keys: {},
    messages: {},
    busy: {},
    open: "",
    form: { mode: "", machine: "", name: "", folder: "", link: "", noHistory: false },
  },
  team: { me: {}, overview: {}, slackBot: {}, server: {}, slackManifest: {}, link: "", links: {}, peek: null },
  serverLogin: {},
  serversPage: { item: "", tab: "people", workspace: "", inviting: false, add: "", step: 1, draft: null },
  pluginsPage: { loaded: false, secrets: {}, imports: [], messages: {}, tests: {} },
  integrations: {
    loaded: false,
    listMessage: null,
    tokens: {},
    messages: {},
    mcp: {},
    mcpAsked: false,
    form: {},
    github: { login: "", error: "", message: null, owners: null },
    cloudbuild: { account: "", error: "" },
    mail: { edit: EMPTY_SETTINGS.mail, draft: NO_MAIL_DRAFT, busy: "", message: null, tests: {} },
    calendar: { busy: false, message: null },
  },
}));
