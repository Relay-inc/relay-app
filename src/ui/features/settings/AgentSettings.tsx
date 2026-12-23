import { useEffect } from "react";
import { agent as agentOf } from "../../../shared/plugins";
import type { AgentCfg } from "../../../domain/settings/types";
import type { AgentStatus } from "../../../domain/agents/types";
import { AGENT_CHANGELOG, agentBehind } from "../../../domain/settings/updates";
import { saveAgent, saveAgentBin, setDefaultAgent } from "../../../application/settings/agents-page";
import { loadMcp, useMcpStore } from "../../../application/settings/mcp";
import { useSettingsStore } from "../../../application/settings/store";
import { updateAgent } from "../../../application/settings/updates-page";
import { go, openLink } from "../../../application/settings/window";
import { Html } from "../../components/Html";
import { Icon } from "../../components/Icon";
import { Select } from "../../components/Select";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, FIELD_BASE, PILL, SELECT, withoutColon } from "./blocks";
import { AgentAccounts } from "./AgentAccounts";
import { AgentGlyph, AgentStatusLine } from "./AgentBits";
import { ChangeInput } from "./ChangeInput";
import { ClaudePluginsSection } from "./ClaudePluginsSection";
import { Field } from "./Field";
import { Section } from "./Section";
import { SkillsSection } from "./SkillsSection";
import { Switch } from "./Switch";
import { UpdateButton } from "./UpdateButton";

export type AgentTab = "general" | "skills" | "plugins";

// the options' choices are sentences: as wide as the program field, so they read whole
const WIDE_SELECT = SELECT.replace(" w-50 ", " w-96 ");
const CAPS = ["images", "permissions", "questions", "subagents", "terminal", "limits", "effort"] as const;

/** One agent's settings, the right side of Settings › Agents: its header (name, status, the switch, Make default) and
 *  the tabs General (version, program, options, accounts, what it can do), Skills (Claude) and Plugins (`caps.plugins`), on and installed. An agent that is off has General only, with a card to switch it on. */
export function AgentSettings({
  status,
  config,
  isDefault,
  tab: picked,
  onTab,
}: {
  status: AgentStatus;
  config: AgentCfg;
  isDefault: boolean;
  tab: AgentTab;
  onTab: (tab: AgentTab) => void;
}) {
  const { t } = useT();
  const id = status.id;
  const on = config.on;
  const tabs: AgentTab[] = [
    "general",
    ...(on && status.caps.skills && status.detect.installed ? (["skills"] as const) : []),
    ...(on && status.caps.plugins && status.detect.installed ? (["plugins"] as const) : []),
  ];
  // a tab this agent does not have (picked on another one) shows General
  const tab = tabs.includes(picked) ? picked : "general";
  const label = { general: t("ag.general"), skills: t("ag.skills"), plugins: t("cplug.tab") };
  return (
    <div className="mx-auto grid max-w-240 grid-cols-1 gap-7 [&>*]:min-w-0">
      <header className="grid gap-4">
        <div className="flex items-center gap-3.5">
          <span className="grid size-11 flex-none place-items-center rounded-xl border border-s-border">
            <AgentGlyph id={id} className="glyph size-6 stroke-1" />
          </span>
          <div className="min-w-0 flex-1">
            <h1 className="truncate text-xl font-semibold text-s-fg">{status.name}</h1>
            <div className="mt-0.5 flex">
              <AgentStatusLine detect={status.detect} />
            </div>
          </div>
          {on && !isDefault && (
            <button className={buttonClass()} onClick={() => setDefaultAgent(id)}>
              {t("ag.makeDefault")}
            </button>
          )}
          <Switch id={`agon-${id}`} on={on} label={status.name} onToggle={next => saveAgent(id, { on: next })} />
        </div>
        <nav role="tablist" aria-label={status.name} className="flex gap-6 border-b border-s-seam">
          {tabs.map(name => (
            <button
              key={name}
              role="tab"
              aria-selected={tab === name}
              className={`-mb-px inline-flex h-11 items-center gap-1.5 border-b-2 px-0.5 text-[13px] font-medium focus-visible:outline-none focus-visible:ring-2 ring-s-ring ${tab === name ? "border-s-primary text-s-fg" : "border-transparent text-s-muted hover:text-s-fg"}`}
              onClick={() => onTab(name)}
            >
              {label[name]}
            </button>
          ))}
        </nav>
      </header>
      {tab === "skills" ? (
        <SkillsSection agent={id} name={status.name} />
      ) : tab === "plugins" ? (
        <ClaudePluginsSection key={id} provider={id} name={status.name} />
      ) : (
        <General status={status} config={config} />
      )}
    </div>
  );
}

/** The General tab: help, program, options and accounts as rows of a card, what it can do below; or the card that
 *  switches an agent on. */
function General({ status, config }: { status: AgentStatus; config: AgentCfg }) {
  const { t, at, ath } = useT();
  const id = status.id;
  const agent = agentOf(id);
  if (!config.on)
    return (
      <section className="flex flex-wrap items-center gap-4 rounded-xl border border-s-border bg-s-hover p-4">
        <span className="grid size-9 flex-none place-items-center rounded-lg border border-s-border bg-raised text-s-muted">
          <Icon name="agent" className="size-4.5 fill-none stroke-current stroke-[1.5]" />
        </span>
        <div className="min-w-60 flex-1">
          <h2 className="text-[13px] font-semibold">{t("ag.offTitle", { agent: status.name })}</h2>
          <p className="mt-0.5 text-xs text-s-muted">{t("ag.offHelp")}</p>
        </div>
        <button className={buttonClass("primary")} onClick={() => saveAgent(id, { on: true })}>
          {t("ag.switchOn")}
        </button>
      </section>
    );
  const note = status.detect.note;
  const help = agent && <Html html={ath(agent, "set.help")} />;
  return (
    <>
      <Section rows>
        <VersionRow id={id} />
        <Field
          label={withoutColon(t("ag.bin"))}
          id={`agbin-${id}`}
          hint={
            <>
              {help}
              {note && (
                <span className="block truncate font-mono" title={note}>
                  {note}
                </span>
              )}
            </>
          }
        >
          <ChangeInput
            className={`${FIELD_BASE} h-8 w-96 text-sm`}
            id={`agbin-${id}`}
            value={config.bin}
            placeholder={t("ag.binPh", { bin: status.defaultBin })}
            spellCheck={false}
            onCommit={value => saveAgentBin(id, value.trim())}
          />
        </Field>
        {(agent?.options ?? []).map(option => {
          const optionId = `agopt-${id}-${option.id}`;
          return (
            <Field key={option.id} label={at(agent!, option.label)} id={optionId}>
              <Select
                className={WIDE_SELECT}
                id={optionId}
                options={option.choices.map(choice => ({ id: choice.id, name: at(agent!, choice.label) }))}
                value={String(config[option.id] ?? option.choices[0].id)}
                onChange={value => saveAgent(id, { [option.id]: value })}
              />
            </Field>
          );
        })}
      </Section>
      {status.caps.accounts && <AgentAccounts id={id} config={config} switches={status.caps.switches} />}
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="mr-0.5 text-xs text-s-muted">{t("ag.supports")}</span>
        {CAPS.filter(name => status.caps[name]).map(name => (
          <span key={name} className={PILL}>
            {t(`ag.cap.${name}`)}
          </span>
        ))}
        {status.caps.mcp && <McpLink />}
      </div>
    </>
  );
}

/** The agent's version against the latest one, its changelog and, when it is behind and Relay knows how it was
 *  installed, Update: the same update Settings › Updates runs. Nothing before the check answers or for an agent
 *  that is not installed. */
function VersionRow({ id }: { id: string }) {
  const { t } = useT();
  const update = useSettingsStore(s => s.updatesPage.agents?.find(a => a.id === id));
  const updating = useSettingsStore(s => s.updatesPage.updating);
  const message = useSettingsStore(s => s.updatesPage.agentMessages[id]);
  if (!update || update.installed === null) return null;
  const behind = agentBehind(update);
  const version = update.installed || t("upd.noVersion");
  const line = behind
    ? t("upd.agentBehind", { installed: version, latest: update.latest! })
    : update.latest
      ? t("upd.agentLatest", { version })
      : version;
  return (
    <Field
      label={t("ag.version")}
      hint={
        <>
          {line}
          {message && !message.ok && (
            <span className={`block whitespace-pre-wrap ${ERROR_MESSAGE}`}>{message.text}</span>
          )}
          {behind && !update.command && <span className="block">{t("upd.agentManual")}</span>}
        </>
      }
    >
      {AGENT_CHANGELOG[id] && (
        <button className={buttonClass("ghost")} onClick={() => openLink(AGENT_CHANGELOG[id])}>
          {t("upd.changelog")}
        </button>
      )}
      {update.command && (
        <UpdateButton
          className={buttonClass("primary")}
          label={t("upd.update")}
          busyLabel={t("upd.updating")}
          busy={updating === id}
          ok={message?.ok}
          show={behind}
          disabled={!!updating}
          title={update.command}
          onClick={() => updateAgent(id)}
        />
      )}
    </Field>
  );
}

/** "MCP servers: N, in Plugins": the servers Claude Code has live on the Plugins page now. */
function McpLink() {
  const { t } = useT();
  const servers = useMcpStore(s => s.claude.servers);
  useEffect(() => {
    if (!servers) void loadMcp(true);
  }, [servers]);
  if (!servers) return null;
  return (
    <button
      className="ml-auto text-xs text-accent-text hover:underline focus-visible:ring-2 ring-s-ring focus-visible:outline-none"
      onClick={() => go("plugins")}
    >
      {t("ag.mcpLink", { n: servers.length })}
    </button>
  );
}
