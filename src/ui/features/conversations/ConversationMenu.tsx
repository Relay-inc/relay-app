import { useEffect, useRef, useState } from "react";
import { accountsOf, type AnswerMode, type ConversationPin, type RunsOn } from "../../../domain/settings/accounts";
import {
  accountRoom,
  conversationAccount,
  conversationAnswers,
  conversationPin,
  setConversationAnswers,
  setConversationPin,
} from "../../../application/settings/agents-page";
import { useSettingsStore } from "../../../application/settings/store";
import { useDismiss } from "../../hooks/useDismiss";
import { useT } from "../../hooks/useT";
import { Icon } from "../../components/Icon";
import type { Limits } from "../../../domain/agents/types";

type Row = { id: string; name: string; sub?: string };
// the pick that leaves a choice to Settings › Agents; account folders are absolute paths or "", never this
const DEFAULT = "default";

/** The composer's "…": the conversation's own account and what happens at its limit, over Settings › Agents (the
 *  backend's pins.json), and how it answers its own questions while nobody is there (kept by its host). A pin shows as a chip next to it, so a conversation that differs is never hidden. On a work
 *  machine the accounts are that machine's logins, as the backend last read them. */
/** What is left of a login's plan, as the account list in Settings shows it: the worst of its windows. */
const leftOf = (limits: Limits | null | undefined, t: ReturnType<typeof useT>["t"]) =>
  limits?.ok && limits.windows.length
    ? t("ag.accountLeft", { pct: Math.max(0, Math.round(100 - Math.max(...limits.windows.map(w => w.pct)))) })
    : undefined;

export function ConversationMenu({ chatKey, onMachine }: { chatKey: string; onMachine: boolean }) {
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
  // how it answers its own questions, as its host last said; of the conversation it was read for
  const [answers, setAnswers] = useState<{ key: string; mode: AnswerMode } | null>(null);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  useDismiss(root, open, () => setOpen(false));
  useEffect(() => {
    let current = true;
    conversationPin(chatKey).then(
      p => current && setLoaded({ key: chatKey, pin: p, error: "" }),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [chatKey]);
  // no network: the backend answers from what it last read, so the chip can name a machine's login before the menu opens
  useEffect(() => {
    if (open) void accountRoom("claude").then(setRoom);
    conversationAccount(chatKey).then(
      on => setRuns({ key: chatKey, on }),
      () => {},
    );
    conversationAnswers(chatKey).then(
      a => setAnswers({ key: chatKey, mode: a.mode }),
      () => {},
    );
  }, [open, chatKey]);

  const save = (next: ConversationPin) =>
    setConversationPin(chatKey, next).then(
      () => {
        setLoaded({ key: chatKey, pin: next, error: "" });
        void readRuns();
      },
      e => setLoaded({ key: chatKey, pin, error: String(e) }),
    );
  const answerMode = answers?.key === chatKey ? answers.mode : "";
  const saveAnswers = (mode: AnswerMode) =>
    setConversationAnswers(chatKey, mode).then(
      () => {
        setAnswers({ key: chatKey, mode });
        setLoaded({ key: chatKey, pin, error: "" });
      },
      e => setLoaded({ key: chatKey, pin, error: String(e) }),
    );
  const named = (dir: string) =>
    dir === ""
      ? t("ag.accountOwn", { agent: "Claude Code", dir: "~/.claude" })
      : (accounts.find(a => a.dir === dir)?.name ?? dir.split("/").pop()!);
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
  const answerRows: Row[] = [
    { id: DEFAULT, name: t("cm.answersAsk"), sub: t("cm.answersAskHelp") },
    { id: "decide", name: t("cm.answersDecide"), sub: t("cm.answersDecideHelp") },
    { id: "recommended", name: t("cm.answersRecommended"), sub: t("cm.answersRecommendedHelp") },
    { id: "first", name: t("cm.answersFirst"), sub: t("cm.answersFirstHelp") },
  ];
  const onName = !on ? "" : on.machine === undefined ? named(on.account) : loginName(on.account);
  const onSub = !on ? "" : on.machine === undefined ? (on.email ?? "") : on.machine;
  const accountPick = pin.account ?? DEFAULT;
  const rulePick = pin.auto === undefined ? DEFAULT : pin.auto ? "switch" : "stay";
  const chip = [
    pin.account === undefined
      ? ""
      : pin.account.startsWith("@")
        ? loginName(pin.account)
        : onMachine
          ? ""
          : named(pin.account),
    pin.auto === undefined ? "" : t(pin.auto ? "cm.chipSwitch" : "cm.chipStay"),
    answerMode ? t("cm.chipAnswers") : "",
  ]
    .filter(Boolean)
    .join(" · ");

  const group = (label: string, rows: Row[], value: string, pick: (id: string) => void) => (
    <div role="group" aria-label={label} className="grid">
      <div className="px-2.5 pt-2 pb-1 text-[11px] font-semibold uppercase tracking-wide text-secondary">{label}</div>
      {rows.map(row => (
        <button
          key={row.id}
          role="menuitemradio"
          aria-checked={row.id === value}
          className="flex items-start gap-2.5 px-2.5 py-1.5 rounded-md border-0 bg-transparent text-left text-sm text-label hover:bg-fill focus:bg-fill outline-none aria-checked:bg-accent-soft"
          onClick={() => pick(row.id)}
        >
          <span
            className={`mt-0.75 grid place-items-center size-3.5 flex-none rounded-full border-[1.5px] ${row.id === value ? "border-accent" : "border-separator-strong"}`}
          >
            {row.id === value ? <span className="size-1.5 rounded-full bg-accent" /> : null}
          </span>
          <span className="grid min-w-0">
            <span className="truncate font-medium">{row.name}</span>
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
          title={t("cm.chipHelp")}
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
          {on ? (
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
          {onMachine && !logins
            ? null
            : group(t("cm.account"), logins ? loginRows : accountRows, accountPick, id =>
                save({ ...pin, account: id === DEFAULT ? undefined : id }),
              )}
          {onMachine && !logins ? null : <div className="h-px mx-1.5 my-1 bg-separator" />}
          {group(t("cm.limit"), ruleRows, rulePick, id =>
            save({ ...pin, auto: id === DEFAULT ? undefined : id === "switch" }),
          )}
          <div className="h-px mx-1.5 my-1 bg-separator" />
          {group(t("cm.answers"), answerRows, answerMode || DEFAULT, id =>
            saveAnswers(id === DEFAULT ? "" : (id as AnswerMode)),
          )}
          {error ? <div className="px-2.5 py-1.5 text-xs text-late">{error}</div> : null}
          <div className="h-px mx-1.5 my-1 bg-separator" />
          <div className="px-2.5 py-1.5 text-xs text-secondary">{t("cm.defaults")}</div>
        </div>
      ) : null}
    </span>
  );
}
