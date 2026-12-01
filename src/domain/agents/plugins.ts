/** Claude Code's plugins as Settings › Agents › Claude Code › Plugins shows them (`agent_plugins`, the `claude plugin` CLI). */
export type InstalledPlugin = {
  /** `name@marketplace` */
  id: string;
  name: string;
  marketplace: string;
  version: string | null;
  /** user, project and local are the person's to change; managed and synced ones only show */
  scope: string;
  enabled: boolean;
  description: string | null;
};
export type AvailablePlugin = {
  id: string;
  name: string;
  marketplace: string;
  description: string | null;
  installs: number | null;
};
export type Marketplace = { name: string; from: string | null };
export type PluginLists = { installed: InstalledPlugin[]; available: AvailablePlugin[]; marketplaces: Marketplace[] };

export type PluginScope = "user" | "project" | "local";
export type PluginOp =
  | { op: "list" }
  | { op: "install" | "uninstall" | "enable" | "disable" | "update"; plugin: string; scope?: PluginScope }
  | { op: "marketplace_add"; source: string }
  | { op: "marketplace_remove"; name: string }
  | { op: "marketplace_update"; name?: string };

/** Whether Relay may change an installed plugin: the CLI only edits the user's, the project's and the local scope. */
export const editable = (plugin: InstalledPlugin): boolean => ["user", "project", "local"].includes(plugin.scope);

/** The request for a row's action on an installed plugin, in the scope it was installed in. */
export const installedOp = (
  action: "enable" | "disable" | "update" | "uninstall",
  plugin: InstalledPlugin,
): PluginOp => ({
  op: action,
  plugin: plugin.id,
  scope: plugin.scope as PluginScope,
});

/** The available plugins for what is typed: every word must be in the name, marketplace or description; names that
 *  start with the text first, then the most installed. */
export function matchPlugins(list: AvailablePlugin[], typed: string, max = 30): AvailablePlugin[] {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  const hay = (p: AvailablePlugin) => `${p.name} ${p.marketplace} ${p.description ?? ""}`.toLowerCase();
  const first = words[0] ?? "";
  return list
    .filter(p => words.every(w => hay(p).includes(w)))
    .sort(
      (a, b) =>
        Number(b.name.toLowerCase().startsWith(first)) - Number(a.name.toLowerCase().startsWith(first)) ||
        (b.installs ?? 0) - (a.installs ?? 0) ||
        a.name.localeCompare(b.name),
    )
    .slice(0, max);
}

/** `/plugin`, `/plugins` or `/marketplace` alone: Claude Code's own panel is terminal-only, Relay opens its Plugins page. */
export const isPluginsCommand = (text: string): boolean => /^\/(plugins?|marketplace)$/.test(text.trim());

/** What `open_settings_window` is asked for to open Agents › Claude Code › Plugins (the backend takes lowercase and "-"). */
export const PLUGINS_PAGE = "agents-claude-plugins";
