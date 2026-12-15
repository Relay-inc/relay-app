import { useEffect, useRef, useState } from "react";
import { accountsOf, type ConversationPin, type RunsOn } from "../../../domain/settings/accounts";
import {
  accountRoom,
  conversationAccount,
  conversationPin,
  setConversationPin,
} from "../../../application/settings/agents-page";
import { useSettingsStore } from "../../../application/settings/store";
import { useDismiss } from "../../hooks/useDismiss";
import { useT } from "../../hooks/useT";
import { Icon } from "../../components/Icon";
import type { Limits } from "../../../domain/agents/types";

type Row = { id: string; name: string; sub?: string; online?: boolean; disabled?: boolean };
// the pick that leaves a choice to Settings › Agents; account folders are absolute paths or "", never this
const DEFAULT = "default";

/** The composer's "…": the conversation's own account and what happens at its limit, over Settings › Agents (the
 *  backend's pins.json). A pin shows as a chip next to it, so a conversation that differs is never hidden. On a work
 *  machine the accounts are that machine's logins, as the backend last read them. */
/** What is left of a login's plan, as the account list in Settings shows it: the worst of its windows. */
const leftOf = (limits: Limits | null | undefined, t: ReturnType<typeof useT>["t"]) =>
  limits?.ok && limits.windows.length
    ? t("ag.accountLeft", { pct: Math.max(0, Math.round(100 - Math.max(...limits.windows.map(w => w.pct)))) })
    : undefined;

/** Fast mode of the conversation, for an agent that has it: `why` is the CLI's reason it is off while asked for. */
type Fast = { on: boolean; why?: string; busy: boolean; toggle: () => void };
/** Where the conversation runs: This Mac ("") or a machine. `help` says why it can't move, or that a pick moves it. */
type Where = { rows: Row[]; value: string; help?: string; disabled: boolean; pick: (id: string) => void };

export function ConversationMenu({
  chatKey,
  onMachine,
  accounts: hasAccounts = true,
  fast,
  where,
}: {
  chatKey: string;
  onMachine: boolean;
  accounts?: boolean;
  fast?: Fast;
  where?: Where;
}) {
  const { t } = useT();
  const config = useSettingsStore(s => s.settings.agents?.providers?.claude);
  const { accounts, auto } = accountsOf(config ?? {});
  // the pin and a refused save, of the conversation they were read for: switching shows none until its own reads
  const [loaded, setLoaded] = useState<{ key: string; pin: ConversationPin; error: string }>({
    key: "",
    pin: {},
    error: "",
  });
  const { pin, error } = loaded.key === chatKey ? loaded : { pin: {} as ConversationPin, error: "" };
  const [room, setRoom] = useState<Record<string, number>>({});
  // the account its next message runs on, read when the menu opens and after a pick; of the conversation it was read for
  const [runs, setRuns] = useState<{ key: string; on: RunsOn } | null>(null);
  const readRuns = () =>
    conversationAccount(chatKey).then(
      on => setRuns({ key: chatKey, on }),
      () => {},
    );
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  useDismiss(root, open, () => setOpen(false));
  useEffect(() => {
    if (!hasAccounts) return;
    let current = true;
    conversationPin(chatKey).then(
      p => current && setLoaded({ key: chatKey, pin: p, error: "" }),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [chatKey, hasAccounts]);
  // no network: the backend answers from what it last read, so the chip can name a machine's login before the menu opens
  useEffect(() => {
    if (!hasAccounts) return;
    if (open) void accountRoom("claude").then(setRoom);
    conversationAccount(chatKey).then(
      on => setRuns({ key: chatKey, on }),
      () => {},
    );
  }, [open, chatKey, hasAccounts]);

  const save = (next: ConversationPin) =>
    setConversationPin(chatKey, next).then(
      () => {
        setLoaded({ key: chatKey, pin: next, error: "" });
        void readRuns();
      },
      e => setLoaded({ key: chatKey, pin, error: String(e) }),
    );
  const named = (dir: string) =>
    dir === "" ? t("ag.accountOwn") : (accounts.find(a => a.dir === dir)?.name ?? dir.split("/").pop()!);
  const accountRows: Row[] = [
    { id: DEFAULT, name: t("cm.default"), sub: t("cm.defaultHelp") },
    ...["", ...accounts.map(a => a.dir)].map(dir => ({
      id: dir,
      name: named(dir),
      sub: dir in room ? t("ag.accountLeft", { pct: room[dir] }) : undefined,
    })),
  ];
  const on = runs?.key === chatKey ? runs.on : null;
  const logins = on?.logins;
  // a machine's login has no name here: its address, else its folder there
  const loginName = (account: string) => {
    const dir = account.slice(account.indexOf(":") + 1);
    return logins?.find(l => l.account === account)?.email ?? (dir ? dir.split("/").pop()! : t("cm.runsOwn"));
  };
  const loginRows: Row[] = [
    { id: DEFAULT, name: t("cm.default"), sub: t("cm.defaultHelp") },
    ...(logins ?? []).map(l => ({ id: l.account, name: loginName(l.account), sub: leftOf(l.limits, t) })),
  ];
  const ruleRows: Row[] = [
    { id: DEFAULT, name: t("cm.ruleDefault"), sub: t(auto ? "cm.nowSwitch" : "cm.nowStay") },
    { id: "switch", name: t("cm.ruleSwitch"), sub: t("cm.ruleSwitchHelp") },
    { id: "stay", name: t("cm.ruleStay"), sub: t("cm.ruleStayHelp") },
  ];
  const onName = !on ? "" : on.machine === undefined ? named(on.account) : loginName(on.account);
  const onSub = !on ? "" : on.machine === undefined ? (on.email ?? "") : on.machine;
  const accountPick = pin.account ?? DEFAULT;
  const rulePick = pin.auto === undefined ? DEFAULT : pin.auto ? "switch" : "stay";
  const chip = [
    where?.value ? (where.rows.find(r => r.id === where.value)?.name ?? where.value) : "",
    fast?.on ? t("composer.fast") + (fast.why ? " ⚠" : "") : "",
    pin.account === undefined
      ? ""
      : pin.account.startsWith("@")
        ? loginName(pin.account)
        : onMachine
          ? ""
          : named(pin.account),
    pin.auto === undefined ? "" : t(pin.auto ? "cm.chipSwitch" : "cm.chipStay"),
  ]
    .filter(Boolean)
    .join(" · ");

  const group = (label: string, rows: Row[], value: string, pick: (id: string) => void, help?: string) => (
    <div role="group" aria-label={label} className="grid">
      <div className="px-2.5 pt-2 pb-1 text-[11px] font-semibold uppercase tracking-wide text-secondary">{label}</div>
      {help ? <div className="px-2.5 pb-1 text-xs text-secondary">{help}</div> : null}
      {rows.map(row => (
        <button
          key={row.id}
          role="menuitemradio"
          aria-checked={row.id === value}
          disabled={row.disabled}
          className="flex items-start gap-2.5 px-2.5 py-1.5 rounded-md border-0 bg-transparent text-left text-sm text-label enabled:hover:bg-fill focus:bg-fill outline-none aria-checked:bg-accent-soft disabled:opacity-50"
          onClick={() => row.id !== value && pick(row.id)}
        >
          <span
            className={`mt-0.75 grid place-items-center size-3.5 flex-none rounded-full border-[1.5px] ${row.id === value ? "border-accent" : "border-separator-strong"}`}
          >
            {row.id === value ? <span className="size-1.5 rounded-full bg-accent" /> : null}
          </span>
          <span className="grid min-w-0">
            <span className="flex items-center gap-1.5 truncate font-medium">
              {row.online === undefined ? null : (
                <span
                  className={`size-1.5 rounded-full flex-none ${row.online ? "bg-ok" : "bg-late"}`}
                  title={t(row.online ? "composer.available" : "composer.unavailable")}
                />
              )}
              {row.name}
            </span>
            {row.sub ? <span className="text-xs text-secondary">{row.sub}</span> : null}
          </span>
        </button>
      ))}
    </div>
  );

  return (
    <span ref={root} className="relative inline-flex items-center gap-1 mr-1">
      {chip ? (
        <button
          className="px-2 py-0.5 rounded-md border-0 bg-accent-soft text-accent text-xs whitespace-nowrap"
          title={fast?.on && fast.why ? t("composer.fastOff", { reason: fast.why }) : t("cm.chipHelp")}
          onClick={() => setOpen(true)}
        >
          {chip}
        </button>
      ) : null}
      <button
        className={`grid place-items-center size-7 rounded-[7px] border-0 hover:bg-fill-2 hover:text-label ${open ? "bg-fill-2 text-label" : "bg-transparent text-secondary"}`}
        title={t("cm.title")}
        aria-label={t("cm.title")}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <Icon name="more" className="glyph size-4" />
      </button>
      {open ? (
        <div
          role="menu"
          aria-label={t("cm.title")}
          className="absolute bottom-full right-0 mb-1.5 z-20 w-80 grid gap-0.5 p-1.5 bg-bg border border-separator rounded-xl shadow-lg"
          onKeyDown={e => e.key === "Escape" && setOpen(false)}
        >
          {where ? (
            <>
              {group(
                t("composer.runOn"),
                where.rows.map(r => ({ ...r, disabled: where.disabled || r.disabled })),
                where.value,
                where.pick,
                where.help,
              )}
              {fast || hasAccounts ? <div className="h-px mx-1.5 my-1 bg-separator" /> : null}
            </>
          ) : null}
          {fast ? (
            <>
              <button
                role="menuitemcheckbox"
                aria-checked={fast.on}
                disabled={fast.busy}
                className="flex items-start gap-2.5 px-2.5 py-1.5 rounded-md border-0 bg-transparent text-left text-sm text-label hover:bg-fill focus:bg-fill outline-none disabled:opacity-50"
                onClick={fast.toggle}
              >
                <span
                  className={`mt-0.75 grid place-items-center size-3.5 flex-none rounded-[4px] border-[1.5px] ${fast.on ? "border-accent bg-accent" : "border-separator-strong"}`}
                >
                  {fast.on ? <Icon name="check" className="glyph size-2.5 text-on-accent" /> : null}
                </span>
                <span className="grid min-w-0">
                  <span className="truncate font-medium">{t("composer.fast")}</span>
                  <span className={`text-xs ${fast.on && fast.why ? "text-late" : "text-secondary"}`}>
                    {fast.on && fast.why ? t("composer.fastOff", { reason: fast.why }) : t("composer.fastHelp")}
                  </span>
                </span>
              </button>
              {hasAccounts ? <div className="h-px mx-1.5 my-1 bg-separator" /> : null}
            </>
          ) : null}
          {!hasAccounts ? null : on ? (
            <>
              <div className="grid px-2.5 py-1.5">
                <span className="text-[11px] font-semibold uppercase tracking-wide text-secondary">
                  {t("cm.runsOn")}
                </span>
                <span className="truncate text-sm font-medium text-label">{onName}</span>
                {onSub ? <span className="truncate text-xs text-secondary">{onSub}</span> : null}
              </div>
              <div className="h-px mx-1.5 my-1 bg-separator" />
            </>
          ) : null}
          {/* this Mac's accounts, or the machine's logins once the backend has read them; a new conversation on a
              machine has neither until its first message */}
          {!hasAccounts ? null : (
            <>
              {onMachine && !logins
                ? null
                : group(t("cm.account"), logins ? loginRows : accountRows, accountPick, id =>
                    save({ ...pin, account: id === DEFAULT ? undefined : id }),
                  )}
              {onMachine && !logins ? null : <div className="h-px mx-1.5 my-1 bg-separator" />}
              {group(t("cm.limit"), ruleRows, rulePick, id =>
                save({ ...pin, auto: id === DEFAULT ? undefined : id === "switch" }),
              )}
              {error ? <div className="px-2.5 py-1.5 text-xs text-late">{error}</div> : null}
              <div className="h-px mx-1.5 my-1 bg-separator" />
              <div className="px-2.5 py-1.5 text-xs text-secondary">{t("cm.defaults")}</div>
            </>
          )}
        </div>
      ) : null}
    </span>
  );
}
