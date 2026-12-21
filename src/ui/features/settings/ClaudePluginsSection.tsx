import { useEffect, useState } from "react";
import {
  can,
  editable,
  installedOp,
  matchPlugins,
  type InstalledPlugin,
  type PluginOp,
  type PluginScope,
} from "../../../domain/agents/plugins";
import { loadPlugins, runPlugin, usePluginsStore } from "../../../application/settings/claude-plugins";
import { mcpAction, pluginServers, type McpServer } from "../../../domain/agents/mcp";
import { loadMcp, runMcp, useMcpStore } from "../../../application/settings/mcp";
import { Select } from "../../components/Select";
import { useT } from "../../hooks/useT";
import { buttonClass, EMPTY_LIST, ERROR_MESSAGE, FIELD_BASE, PILL, SELECT, STATUS_TEXT } from "./blocks";
import { Section } from "./Section";
import { StatusLine } from "./StatusLine";
import { Switch } from "./Switch";

const ROW = "grid gap-1 px-3.5 py-3 [&+&]:border-t [&+&]:border-s-border";
const LINE = "flex min-w-0 items-center gap-3";
const SHOWN = 30;
const LEVEL = { connected: "ok", failed: "bad", "needs-auth": "warn", pending: "off", disabled: "off" } as const;

const spinner = (text: string) => (
  <span className={`${STATUS_TEXT} px-3.5 py-3`}>
    <span className="spinner"></span>
    {text}
  </span>
);

/** An agent's plugins, the Plugins tab: the installed ones (on or off, update, uninstall), the ones the marketplaces
 *  offer (filter, install) and the marketplaces themselves; what the agent cannot do (`lists.can`) is not shown. The
 *  agents' own `/plugin` panels need a terminal, this runs `claude plugin` or `codex plugin` for it. A Claude plugin that
 *  asks for options or a command to be confirmed is installed in the terminal. Plugin MCP servers: Claude Code's. */
export function ClaudePluginsSection({ provider, name }: { provider: string; name: string }) {
  const { t } = useT();
  const lists = usePluginsStore(s => s.lists);
  const busy = usePluginsStore(s => s.busy);
  const error = usePluginsStore(s => s.error);
  const mcp = useMcpStore(s => s.claude.plugin);
  const mcpBusy = useMcpStore(s => s.claude.busy);
  const mcpError = useMcpStore(s => s.claude.error);
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<PluginScope>("user");
  const [source, setSource] = useState("");
  // the row that asks "sure?" before it removes something
  const [sure, setSure] = useState("");
  const claude = provider === "claude";
  const run = (row: string, op: PluginOp) => runPlugin(provider, row, op);
  useEffect(() => {
    void loadPlugins(provider);
    if (claude) void loadMcp(true);
  }, [provider, claude]);

  // a plugin's MCP server: its state and the one action that fits, under the plugin's row
  const mcpLine = (plugin: InstalledPlugin, server: McpServer, several: boolean) => {
    const action = mcpAction(server);
    const label = server.name.replace(/^plugin:[^:]*:/, "");
    const text = server.error ?? (mcpError?.name === server.name ? mcpError.text : null);
    return (
      <div key={server.name} className={`${LINE} text-xs`}>
        {(several || label !== plugin.name) && <span className="flex-none font-mono text-s-muted">{label}</span>}
        <StatusLine level={LEVEL[server.status]}>{t(`mcp.state.${server.status}`)}</StatusLine>
        {text && (
          <span className={`truncate ${mcpError?.name === server.name ? "text-s-err" : "text-s-faint"}`} title={text}>
            {text}
          </span>
        )}
        <span className="flex-1"></span>
        {action && (
          <button
            className={buttonClass("plain")}
            disabled={!!mcpBusy}
            onClick={() => void runMcp(action, server.name)}
          >
            {mcpBusy?.name === server.name && action === "signin" ? t("mcp.waiting") : t(`mcp.${action}`)}
          </button>
        )}
      </div>
    );
  };

  const fail = (row: string, install = false) =>
    error?.row === row && (
      <span className={`${ERROR_MESSAGE} break-words whitespace-pre-wrap`}>
        {error.text}
        {install && error.hint && claude && ` ${t("cplug.terminalHint")}`}
      </span>
    );
  const ask = (row: string, remove: () => void) =>
    sure === row ? (
      <>
        <span className="text-xs text-s-muted">{t("cplug.sure")}</span>
        <button
          className={buttonClass("dangerSolid")}
          disabled={!!busy}
          onClick={() => {
            setSure("");
            remove();
          }}
        >
          {t("cplug.remove")}
        </button>
        <button className={buttonClass("ghost")} onClick={() => setSure("")}>
          {t("cplug.cancel")}
        </button>
      </>
    ) : (
      <button className={buttonClass()} disabled={!!busy} onClick={() => setSure(row)}>
        {t("cplug.remove")}
      </button>
    );

  const installedRow = (plugin: InstalledPlugin) => {
    const here = busy === plugin.id;
    const mine = editable(plugin);
    return (
      <div key={`${plugin.id}:${plugin.scope}`} className={ROW}>
        <div className={LINE}>
          <span className="truncate text-[13px] font-medium text-s-fg" title={plugin.id}>
            {plugin.name}
          </span>
          {plugin.version && <span className="flex-none text-xs text-s-faint">{plugin.version}</span>}
          <span className={`${PILL} flex-none`}>{plugin.marketplace}</span>
          {plugin.scope !== "user" && <span className={`${PILL} flex-none`}>{plugin.scope}</span>}
          <span className="flex-1"></span>
          {here && <span className="spinner flex-none"></span>}
          {mine && (
            <>
              {sure !== plugin.id && can(lists, "update") && (
                <button
                  className={buttonClass()}
                  disabled={!!busy}
                  onClick={() => void run(plugin.id, installedOp("update", plugin))}
                >
                  {t("cplug.update")}
                </button>
              )}
              {ask(plugin.id, () => void run(plugin.id, installedOp("uninstall", plugin)))}
              {can(lists, "enable") && (
                <Switch
                  id={`plug-${plugin.id}`}
                  on={plugin.enabled}
                  label={plugin.name}
                  disabled={!!busy}
                  onToggle={on => void run(plugin.id, installedOp(on ? "enable" : "disable", plugin))}
                />
              )}
            </>
          )}
        </div>
        {plugin.description && (
          <span className="truncate text-xs text-s-muted" title={plugin.description}>
            {plugin.description}
          </span>
        )}
        {(() => {
          const own = plugin.enabled && claude ? pluginServers(mcp, plugin.id) : [];
          return own.map(server => mcpLine(plugin, server, own.length > 1));
        })()}
        {fail(plugin.id, true)}
      </div>
    );
  };

  const found = lists ? matchPlugins(lists.available, query, SHOWN + 1) : [];
  const all = lists ? matchPlugins(lists.available, query, Infinity) : [];
  return (
    <>
      <Section
        title={t("cplug.installed")}
        desc={t("cplug.installedHelp", { agent: name })}
        list
        action={
          <button
            className={buttonClass()}
            disabled={!!busy || !lists}
            onClick={() => void loadPlugins(provider, true)}
          >
            {t("ag.skillsReload")}
          </button>
        }
        footer={error?.row === "" ? <span className={ERROR_MESSAGE}>{error.text}</span> : undefined}
      >
        {!lists ? (
          spinner(t("cplug.loading"))
        ) : lists.installed.length ? (
          lists.installed.map(installedRow)
        ) : (
          <span className={`${EMPTY_LIST} px-3.5`}>{t("cplug.none")}</span>
        )}
      </Section>

      <Section
        title={t("cplug.available")}
        desc={t("cplug.availableHelp")}
        list
        action={
          can(lists, "scope") && (
            <Select
              className={SELECT}
              aria-label={t("cplug.scope")}
              value={scope}
              options={[
                { id: "user", name: t("cplug.scope.user") },
                { id: "project", name: t("cplug.scope.project") },
              ]}
              onChange={value => setScope(value as PluginScope)}
            />
          )
        }
        footer={
          all.length > SHOWN ? (
            <span className="text-xs text-s-muted">{t("cplug.more", { n: all.length - SHOWN })}</span>
          ) : undefined
        }
      >
        <div className="px-3.5 py-3">
          <input
            type="search"
            className={`${FIELD_BASE} h-8 w-full text-sm`}
            placeholder={t("cplug.filter")}
            aria-label={t("cplug.filter")}
            spellCheck={false}
            value={query}
            onChange={e => setQuery(e.target.value)}
          />
        </div>
        {!lists ? (
          spinner(t("cplug.loading"))
        ) : found.length ? (
          found.slice(0, SHOWN).map(plugin => (
            <div key={plugin.id} className={`${ROW} border-t border-s-border`}>
              <div className={LINE}>
                <span className="truncate text-[13px] font-medium text-s-fg" title={plugin.id}>
                  {plugin.name}
                </span>
                <span className={`${PILL} flex-none`}>{plugin.marketplace}</span>
                <span className="flex-1"></span>
                {busy === plugin.id && <span className="spinner flex-none"></span>}
                <button
                  className={buttonClass()}
                  disabled={!!busy}
                  onClick={() =>
                    void run(plugin.id, { op: "install", plugin: plugin.id, ...(can(lists, "scope") && { scope }) })
                  }
                >
                  {t("cplug.install")}
                </button>
              </div>
              {plugin.description && (
                <span className="truncate text-xs text-s-muted" title={plugin.description}>
                  {plugin.description}
                </span>
              )}
              {fail(plugin.id, true)}
            </div>
          ))
        ) : (
          <span className={`${EMPTY_LIST} block border-t border-s-border px-3.5`}>{t("cplug.noneAvailable")}</span>
        )}
      </Section>

      <Section
        title={t("cplug.marketplaces")}
        desc={t("cplug.marketplacesHelp")}
        list
        action={
          <button
            className={buttonClass()}
            disabled={!!busy || !lists?.marketplaces.length}
            onClick={() => void run("marketplaces", { op: "marketplace_update" })}
          >
            {busy === "marketplaces" ? t("cplug.updating") : t("cplug.updateAll")}
          </button>
        }
        footer={fail("marketplaces")}
      >
        {lists?.marketplaces.map(market => (
          <div key={market.name} className={ROW}>
            <div className={LINE}>
              <span className="truncate text-[13px] font-medium text-s-fg">{market.name}</span>
              {market.from && (
                <span className="truncate text-xs text-s-muted" title={market.from}>
                  {market.from}
                </span>
              )}
              <span className="flex-1"></span>
              {busy === `m:${market.name}` && <span className="spinner flex-none"></span>}
              {sure !== `m:${market.name}` && (
                <button
                  className={buttonClass()}
                  disabled={!!busy}
                  onClick={() => void run(`m:${market.name}`, { op: "marketplace_update", name: market.name })}
                >
                  {t("cplug.update")}
                </button>
              )}
              {ask(
                `m:${market.name}`,
                () => void run(`m:${market.name}`, { op: "marketplace_remove", name: market.name }),
              )}
            </div>
            {fail(`m:${market.name}`)}
          </div>
        ))}
        <form
          className={`${ROW} ${lists?.marketplaces.length ? "border-t border-s-border" : ""}`}
          onSubmit={e => {
            e.preventDefault();
            if (source.trim())
              void run("add", { op: "marketplace_add", source: source.trim() }).then(ok => ok && setSource(""));
          }}
        >
          <div className={LINE}>
            <input
              className={`${FIELD_BASE} h-8 min-w-0 flex-1 text-sm`}
              placeholder={t("cplug.addPh")}
              aria-label={t("cplug.add")}
              spellCheck={false}
              value={source}
              onChange={e => setSource(e.target.value)}
            />
            {busy === "add" && <span className="spinner flex-none"></span>}
            <button className={buttonClass()} disabled={!!busy || !source.trim()}>
              {t("cplug.add")}
            </button>
          </div>
          {fail("add")}
        </form>
      </Section>
    </>
  );
}
