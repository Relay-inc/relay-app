import { t, type Key } from "../../shared/i18n";
import { mentionsOn, type Settings } from "../../domain/settings/types";
import { pluginsPageAgent } from "../../domain/agents/plugins";
import * as backend from "../../infrastructure/backend";
import { storage } from "../../infrastructure/storage";
import { followMail } from "../../domain/settings/mail";
import { applyTheme, closeWindow, setTitle } from "../../infrastructure/window";
import { initLanguage } from "./settings";
import { watchUpdates } from "./updates-page";
import { watchVaultSync } from "./vault-sync";
import { hostServers, openRoute } from "./servers";
import { useSettingsStore, type SettingsTab } from "./store";

// The settings window, laid out like bb's: the pages in a sidebar on the left, the window title follows the page.
// General holds how Relay looks (appearance, language, terminal, the sidebar), Vault the vault folder with its
// mapping and git backup, Projects the projects the user customised, Agents the coding-agent CLIs (and where
// conversations run), Integrations the external services, Plugins the MCP servers that bring views, Voice dictation,
// Shortcuts the keys, Mentions the Slack workspace that can ask Relay (mentions-page.ts), Automation what Relay does on its own, Privacy & access what macOS lets Relay do and what agents
// may do with the user's tools, Labs the features still being tried, Updates Relay itself and the agent CLIs; each
// page's use cases are in <page>-page.ts and integrations.ts. Every save emits "settings-changed" from the backend, both windows follow it.
const PAGES = {
  general: ["set.tab.general", "gear"],
  vault: ["set.tab.vault", "vault"],
  shortcuts: ["set.tab.shortcuts", "keyboard"],
  voice: ["set.tab.voice", "mic"],
  projects: ["set.tab.projects", "folder"],
  agents: ["set.tab.agents", "agent"],
  integrations: ["set.tab.integrations", "plug"],
  plugins: ["set.tab.plugins", "puzzle"],
  mentions: ["set.tab.mentions", "talk"],
  automation: ["set.tab.automation", "flash"],
  access: ["set.tab.access", "shield"],
  updates: ["set.tab.updates", "refresh"],
  labs: ["set.tab.labs", "flask"],
  servers: ["set.tab.servers", "building"],
} as const satisfies Record<SettingsTab, readonly [Key, string]>;
/** The nav's groups: the app, what Relay works with, what runs on its own and what it may touch, housekeeping. */
const GROUPS: SettingsTab[][] = [
  ["general", "vault", "shortcuts", "voice"],
  ["projects", "agents", "integrations", "plugins"],
  ["mentions", "automation", "access"],
  ["updates", "labs"],
  ["servers"],
];
const row = (id: SettingsTab) => [id, PAGES[id][0], PAGES[id][1]] as const;
export const TAB_GROUPS = GROUPS.map(group => group.map(row));
export const TABS = TAB_GROUPS.flat();
/** Pages of a feature still in beta: the nav tags them Beta, and each shows only while its Labs switch is on. */
const BETA: Partial<Record<SettingsTab, (s: Settings) => boolean>> = { mentions: mentionsOn };
export const isBeta = (id: SettingsTab) => id in BETA;
/** Whether a page is in the nav: always, unless it is a beta page with its Labs switch off. */
export const tabShown = (id: SettingsTab, s: Settings) => BETA[id]?.(s) ?? true;

/** Pages that became Organisations and servers, and the route that opens there for them (servers.ts `openRoute`). */
const MOVED: Record<string, string> = { workspaces: "join", machines: "mac", organisation: "" };
/** A page asked for from outside (src-tauri/src/lib.rs open_settings): a page's id, an old one, or `servers:<route>`.
 *  The page, and the route on Organisations and servers when it is that page. */
function routeOf(to: string): [SettingsTab | undefined, string | undefined] {
  if (to.startsWith("servers:")) return ["servers", to.slice(8)];
  if (to in MOVED) return ["servers", MOVED[to]];
  return [TABS.find(x => x[0] === to)?.[0], undefined];
}

const st = () => useSettingsStore.getState();
const set = useSettingsStore.setState;

/** The window's start: the settings, the vault status, the language, theme and accent, the page it was on. */
export async function initSettingsWindow() {
  // what the main window or the backend itself saves while this window is open (an automation, a sign-in); listening
  // before the settings are read, so nothing falls in between
  await backend.onSettingsChanged(next => {
    if (!saving) follow(next); // else `store` reads them again at its end
  });
  const vaultStatus = await backend.vaultStatus();
  const extraVaults = await backend.extraVaultsStatus();
  await initLanguage();
  const saved = await backend.getSettings();
  applyTheme(saved.theme, saved.accent, saved.motion !== false);
  // Relay › Check for Updates opens the window on Updates (src-tauri/src/lib.rs open_settings), else the last page
  const asked = (window as { __relayTab?: string | null }).__relayTab;
  const [first, firstRoute] = asked ? routeOf(asked) : [undefined, undefined];
  const stored = first ?? asked ?? storage.getRaw("prefsTab");
  set(draft => {
    draft.settings = saved;
    draft.vaultStatus = vaultStatus;
    draft.extraVaults = extraVaults;
    const plugins = stored ? pluginsPageAgent(stored) : null;
    draft.tab = TABS.find(x => x[0] === stored)?.[0] ?? (plugins ? "agents" : "general");
    if (plugins) draft.agentsPage.ask = { agent: plugins, tab: "plugins" };
    draft.integrations.mail.edit = { ...saved.mail, accounts: saved.mail?.accounts ?? [] };
    draft.loaded = true;
  });
  void watchUpdates();
  void watchVaultSync();
  showTitle();
  // Organisations and servers is a page here: the main window's ways in send a route to it
  hostServers(() => go("servers"));
  if (firstRoute !== undefined) openRoute(firstRoute);
  void backend.onSettingsGo(to => {
    const plugins = pluginsPageAgent(to);
    if (plugins) return openPlugins(plugins);
    const [tab, route] = routeOf(to);
    if (route !== undefined) openRoute(route);
    else if (tab) go(tab);
  });
}
/** An agent's Plugins tab on Agents, what `/plugin` in a conversation opens. */
function openPlugins(agent: string) {
  go("agents");
  set(draft => void (draft.agentsPage.ask = { agent, tab: "plugins" }));
}
/** The window title follows the page (call after the page or the language changed). */
export const showTitle = () => setTitle(t(TABS.find(x => x[0] === st().tab)![1]));
export function go(to: SettingsTab) {
  storage.setRaw("prefsTab", to);
  set(draft => {
    draft.tab = to;
    draft.message = null;
    draft.agentsPage.ask = null;
  });
  showTitle();
}
/** Escape and Cmd-W close the window. */
export const close = closeWindow;
/** A web link (Google's app password page) opens in the browser, the settings window never navigates. */
export const openLink = (url: string) => backend.openUrl(url);

/** The settings saved, with the vault status read again (General and Projects); `done` is the message to show when
 *  it worked, none when empty. A failure shows under the page (SettingsApp). */
export async function save(next: Settings, done = "") {
  try {
    await store(next);
    set(draft => {
      draft.message = done ? { text: done, ok: true } : null;
    });
  } catch (e) {
    return set(draft => {
      draft.message = { text: String(e), ok: false };
    });
  }
  try {
    const [vaultStatus, extraVaults] = await Promise.all([backend.vaultStatus(), backend.extraVaultsStatus()]);
    set(draft => {
      draft.vaultStatus = vaultStatus;
      draft.extraVaults = extraVaults;
    });
  } catch (e) {
    console.error(e); // the save itself worked: the page keeps the status it had
  }
}
/** The settings as they are now, with the look they ask for (a look tried by a save that was refused goes back). */
function follow(now: Settings) {
  commit(now);
  void applyTheme(now.theme, now.accent, now.motion !== false);
}
let saving = 0; // the saves under way
/** Every save of this window: shown at once, so a change right after it is made from this one, and read again when the
 *  last one under way ends. Throws why it was refused. */
export async function store(next: Settings) {
  const base = st().settings;
  saving++;
  commit(next);
  try {
    await backend.setSettings(next, base);
  } finally {
    saving--;
    const saved = saving ? null : await backend.getSettings();
    if (saved && !saving) follow(saved);
  }
}
/** The settings as saved, here or elsewhere: the window keeps what the backend answered, the mail form what was edited. */
export const commit = (saved: Settings) =>
  set(draft => {
    draft.integrations.mail.edit = followMail(draft.integrations.mail.edit, draft.settings.mail, saved.mail);
    draft.settings = saved;
  });
