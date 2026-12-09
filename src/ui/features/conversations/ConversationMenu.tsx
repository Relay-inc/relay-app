import { useEffect, useRef, useState } from "react";
import { accountsOf, type ConversationPin } from "../../../domain/settings/accounts";
import { accountRoom, conversationPin, setConversationPin } from "../../../application/settings/agents-page";
import { useSettingsStore } from "../../../application/settings/store";
import { useDismiss } from "../../hooks/useDismiss";
import { useT } from "../../hooks/useT";
import { Icon } from "../../components/Icon";

type Row = { id: string; name: string; sub?: string };
// the pick that leaves a choice to Settings › Agents; account folders are absolute paths or "", never this
const DEFAULT = "default";

/** The composer's "…": the conversation's own account and what happens at its limit, over Settings › Agents (the
 *  backend's pins.json). A pin shows as a chip next to it, so a conversation that differs is never hidden. On a work
 *  machine the account is one of that machine's logins: only the limit rule is offered there. */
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
  useEffect(() => {
    if (open) void accountRoom("claude").then(setRoom);
  }, [open]);

  const save = (next: ConversationPin) =>
    setConversationPin(chatKey, next).then(
      () => setLoaded({ key: chatKey, pin: next, error: "" }),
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
  const ruleRows: Row[] = [
    { id: DEFAULT, name: t("cm.ruleDefault"), sub: t(auto ? "cm.nowSwitch" : "cm.nowStay") },
    { id: "switch", name: t("cm.ruleSwitch"), sub: t("cm.ruleSwitchHelp") },
    { id: "stay", name: t("cm.ruleStay"), sub: t("cm.ruleStayHelp") },
  ];
  const accountPick = pin.account ?? DEFAULT;
  const rulePick = pin.auto === undefined ? DEFAULT : pin.auto ? "switch" : "stay";
  const chip = [
    !onMachine && pin.account !== undefined ? named(pin.account) : "",
    pin.auto === undefined ? "" : t(pin.auto ? "cm.chipSwitch" : "cm.chipStay"),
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
          {onMachine
            ? null
            : group(t("cm.account"), accountRows, accountPick, id =>
                save({ ...pin, account: id === DEFAULT ? undefined : id }),
              )}
          {onMachine ? null : <div className="h-px mx-1.5 my-1 bg-separator" />}
          {group(t("cm.limit"), ruleRows, rulePick, id =>
            save({ ...pin, auto: id === DEFAULT ? undefined : id === "switch" }),
          )}
          {error ? <div className="px-2.5 py-1.5 text-xs text-late">{error}</div> : null}
          <div className="h-px mx-1.5 my-1 bg-separator" />
          <div className="px-2.5 py-1.5 text-xs text-secondary">{t("cm.defaults")}</div>
        </div>
      ) : null}
    </span>
  );
}
