import { useEffect, useState } from "react";
import {
  addAddress,
  enableNotifications,
  openNotifications,
  refresh,
  removeAddress,
  serverVersion,
  setNewAgent,
  startConversation,
  unstarted,
  updateServer,
  usePhoneStore,
} from "../../application/mobile/phone";
import { typeInto } from "../../application/conversations/actions";
import { useAgentsStore } from "../../application/agents/store";
import { addressKind } from "../../domain/settings/machines";
import { ADDRESS_KIND_KEY } from "../features/settings/MachineAddresses";
import { Icon } from "../components/Icon";
import { setPick } from "../../application/agents/agents";
import { Switch } from "../features/settings/Switch";
import { UpdateButton } from "../features/settings/UpdateButton";
import { BETA_PILL } from "../features/settings/blocks";
import { setVoiceModeBeta, useVoiceModeStore } from "../../application/mobile/voice-mode";
import { FilesCount, FilesList } from "../features/conversations/FilesList";
import { nameOf } from "../../shared/plugins";
import { useT } from "../hooks/useT";
import { Label, PairActions, PickPill, Sheet, usePick, type useAnswers } from "./PhoneParts";
import { ServerUsage } from "./PhoneUsage";
import { LockSetting } from "./PhoneLock";

/** Start a conversation: where it runs (the server; the Mac is for later), its agent when there is a choice, what to do, its model and effort. */
export function NewSheet({ onClose }: { onClose: () => void }) {
  const { t } = useT();
  // the one that could not start, to try again
  const [left] = useState(unstarted);
  const [text, setText] = useState(left?.[1] ?? "");
  const agent = useAgentsStore(s => s.status.default);
  const others = useAgentsStore(s => s.status.providers);
  const agents = ["claude", ...others.map(a => a.id)];
  const start = () => {
    if (!text.trim()) return;
    onClose();
    if (left) typeInto(left[0], "");
    void startConversation(text.trim());
  };
  return (
    <Sheet onClose={onClose}>
      <div className="flex items-center justify-between">
        <button className="flex h-11 min-w-16 items-center text-base text-accent-text" onClick={onClose}>
          {t("phone.cancel")}
        </button>
        <h2 className="text-lg font-semibold">{t("phone.new")}</h2>
        <span className="min-w-16" />
      </div>
      <div className="flex flex-col gap-2">
        <Label>{t("phone.runsOn")}</Label>
        <div role="radiogroup" aria-label={t("phone.runsOn")} className="grid grid-cols-2 gap-1 rounded-xl bg-well p-1">
          <button
            role="radio"
            aria-checked="true"
            className="h-10 rounded-lg bg-raised text-sm font-semibold shadow-sm"
          >
            {t("phone.server")}
          </button>
          <button
            role="radio"
            aria-checked="false"
            aria-disabled="true"
            className="flex h-10 flex-col items-center justify-center rounded-lg text-sm leading-tight text-tertiary"
            onClick={e => e.preventDefault()}
          >
            {t("phone.myMac")}
            <span className="text-xs">{t("phone.comingLater")}</span>
          </button>
        </div>
      </div>
      {agents.length > 1 ? (
        <div className="flex flex-col gap-2">
          <Label>{t("composer.agent")}</Label>
          <div
            role="radiogroup"
            aria-label={t("composer.agent")}
            className="grid grid-cols-2 gap-1 rounded-xl bg-well p-1"
          >
            {agents.map(id => (
              <button
                key={id}
                role="radio"
                aria-checked={id === agent}
                className={`h-10 rounded-lg text-sm ${id === agent ? "bg-raised font-semibold shadow-sm" : "text-secondary"}`}
                onClick={() => setNewAgent(id)}
              >
                {nameOf(id)}
              </button>
            ))}
          </div>
        </div>
      ) : null}
      <label className="flex flex-col gap-2">
        <Label>{t("phone.whatShould", { agent: nameOf(agent) })}</Label>
        <textarea
          autoFocus
          rows={4}
          className="resize-none rounded-2xl border border-separator-strong bg-bg px-3.5 py-3 text-base leading-snug outline-none placeholder:text-tertiary focus:border-accent"
          placeholder={t("phone.promptExample")}
          value={text}
          onChange={e => setText(e.target.value)}
        />
      </label>
      <div className="flex flex-wrap gap-2">
        <PickPill kind="model" chat="" />
        <PickPill kind="effort" chat="" />
      </div>
      <button
        className="h-13 rounded-2xl bg-accent text-lg font-semibold text-on-accent disabled:opacity-40"
        disabled={!text.trim()}
        onClick={start}
      >
        {t("phone.start")}
      </button>
    </Sheet>
  );
}

/** The machine the phone is paired with, as it says (the list asks it again here), its addresses (each labelled, the one
 *  in use marked, Add address), Pair again, and the notifications through the ntfy app. */
export function SettingsSheet({ onClose }: { onClose: () => void }) {
  const { t, tn } = useT();
  const server = usePhoneStore(s => s.server);
  const machine = usePhoneStore(s => s.machine);
  const busy = usePhoneStore(s => s.busy);
  const [input, setInput] = useState("");
  const [problem, setProblem] = useState("");
  const [copied, setCopied] = useState(false);
  // the server older than this phone: it can be updated from here. `working`: the conversations that would stop, on a Mac
  const [update, setUpdate] = useState<{
    target: string;
    state: "offer" | "busy" | "done";
    working?: number;
  } | null>(null);
  useEffect(() => {
    serverVersion()
      .then(v => setUpdate(v.update ? { target: v.target, state: "offer" } : null))
      .catch(() => {});
  }, []);
  const startUpdate = (target: string, force = false) => {
    setUpdate({ target, state: "busy" });
    setProblem("");
    updateServer(force)
      .then(done =>
        setUpdate(
          "busy" in done ? { target, state: "offer", working: done.busy } : { target: done.version, state: "done" },
        ),
      )
      .catch(error => {
        setUpdate({ target, state: "offer" });
        setProblem(String(error));
      });
  };
  const hosts = machine?.hosts ?? [];
  const add = async () => {
    const failed = await addAddress(input);
    setProblem(failed);
    if (!failed) setInput("");
  };
  const push = usePhoneStore(s => s.push);
  const voiceModeBeta = useVoiceModeStore(s => s.beta);
  const topic = machine?.ntfy ?? "";
  const turnOn = () => enableNotifications().catch(() => setProblem(t("phone.pushFailed")));
  const notify = () => openNotifications(topic).catch(() => setProblem(t("phone.ntfyMissing")));
  const copy = () => {
    navigator.clipboard.writeText(topic).catch(() => {});
    setCopied(true);
  };
  const row = (label: string, value: string) => (
    <div className="flex min-h-11 items-center justify-between gap-3 border-b border-separator last:border-b-0">
      <span className="text-secondary">{label}</span>
      <span className="font-medium">{value}</span>
    </div>
  );
  return (
    <Sheet onClose={onClose}>
      <div className="flex items-center justify-between">
        <span className="min-w-16" />
        <h2 className="text-lg font-semibold">{t("phone.settingsTitle")}</h2>
        <button
          className="flex h-11 min-w-16 items-center justify-end text-base font-semibold text-accent-text"
          onClick={onClose}
        >
          {t("phone.done")}
        </button>
      </div>
      {server ? (
        <div className="flex flex-col">
          {row(t("phone.machine"), server.host)}
          {row(t("phone.version"), server.version)}
          {row(t("phone.vault"), t(server.mirror_open ? "phone.vaultStateOpen" : "phone.vaultStateLocked"))}
        </div>
      ) : null}
      <ServerUsage />
      {update?.state === "done" ? (
        <p className="flex items-center gap-1.5 text-sm text-ok">
          <Icon name="check" className="dl-wipe glyph size-4 flex-none stroke-2" />
          {t("mc.updated", { version: update.target })}
        </p>
      ) : update?.working ? (
        <div className="flex flex-col gap-2" role="alert">
          <p className="text-sm leading-snug text-secondary">{tn("mc.updateBusy", update.working)}</p>
          <button
            className="h-11 rounded-xl bg-bad/10 font-semibold text-bad"
            onClick={() => startUpdate(update.target, true)}
          >
            {t("mc.updateAnyway")}
          </button>
          <button
            className="h-11 rounded-xl bg-well font-semibold"
            onClick={() => setUpdate({ target: update.target, state: "offer" })}
          >
            {t("move.tasksWait")}
          </button>
        </div>
      ) : update ? (
        <UpdateButton
          className="h-11 rounded-xl bg-accent font-semibold text-on-accent"
          label={t("mc.update", { version: update.target })}
          busyLabel={t("mc.updating")}
          busy={update.state === "busy"}
          onClick={() => startUpdate(update.target)}
        />
      ) : null}
      <button
        className="h-11 rounded-xl border border-separator-strong font-semibold disabled:opacity-50"
        disabled={busy}
        onClick={refresh}
      >
        {t("phone.retry")}
      </button>
      <div className="flex flex-col gap-2">
        <Label>{t("phone.addresses")}</Label>
        <div className="flex flex-col">
          {hosts.map(host => (
            <div key={host} className="flex min-h-11 items-center gap-2 border-b border-separator last:border-b-0">
              <span className="min-w-0 flex-1 truncate font-mono text-sm">{host}</span>
              <span className="rounded-full bg-fill-2 px-2 py-0.5 text-xs text-secondary">
                {t(ADDRESS_KIND_KEY[addressKind(host)])}
              </span>
              {machine?.via === host ? <span className="text-xs text-ok">✓ {t("mc.addrInUse")}</span> : null}
              {hosts.length > 1 ? (
                <button
                  className="grid size-11 flex-none place-items-center text-secondary"
                  aria-label={t("mc.addrRemove", { host })}
                  onClick={() => removeAddress(host).then(setProblem)}
                >
                  ✕
                </button>
              ) : null}
            </div>
          ))}
        </div>
        <div className="flex gap-2">
          <input
            className="h-11 min-w-0 flex-1 rounded-xl bg-well px-3.5 font-mono text-sm outline-none placeholder:text-tertiary focus:ring-3 focus:ring-accent-soft"
            placeholder={t("mc.addrPlaceholder")}
            aria-label={t("mc.addrAdd")}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            value={input}
            onChange={e => {
              setInput(e.target.value);
              setProblem("");
            }}
          />
          <button
            className="h-11 rounded-xl bg-fill-2 px-4 font-semibold disabled:opacity-50"
            disabled={!input.trim()}
            onClick={add}
          >
            {t("mc.addrSave")}
          </button>
        </div>
        {problem ? <p className="phone-error">{problem}</p> : null}
      </div>
      <div className="flex flex-col gap-2">
        <Label>{t("phone.pairAgain")}</Label>
        <PairActions quiet />
      </div>
      <div className="flex flex-col gap-2">
        <Label>{t("phone.notifications")}</Label>
        {push?.endpoint ? (
          row(t("phone.push"), t("phone.pushOn"))
        ) : (
          <button className="h-11 rounded-xl bg-accent font-semibold text-on-accent" onClick={turnOn}>
            {t("phone.notifyOn")}
          </button>
        )}
        {push?.distributor === false ? <p className="text-sm text-secondary">{t("phone.pushNoDistributor")}</p> : null}
        <p className="text-sm text-secondary">{t("phone.notifyHelp")}</p>
        {topic ? (
          <div className="flex items-center gap-2">
            <span className="min-w-0 flex-1 truncate font-mono text-xs text-secondary">{topic}</span>
            <button className="h-11 px-3 font-medium text-accent-text" onClick={notify}>
              {t("phone.ntfyOpen")}
            </button>
            <button className="h-11 px-3 font-medium text-accent-text" onClick={copy}>
              {t(copied ? "phone.copied" : "phone.copy")}
            </button>
          </div>
        ) : null}
      </div>
      <LockSetting />
      <div className="flex flex-col gap-2">
        <Label>{t("phone.labs")}</Label>
        <label htmlFor="voicemode" className="flex min-h-11 items-center gap-3">
          <span className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="inline-flex items-center gap-2 font-medium">
              {t("phone.voiceMode.title")}
              <span className={BETA_PILL}>{t("set.beta")}</span>
            </span>
            <span className="text-sm text-secondary">{t("phone.voiceMode.labsHelp")}</span>
          </span>
          <Switch id="voicemode" on={voiceModeBeta} onToggle={setVoiceModeBeta} />
        </label>
      </div>
    </Sheet>
  );
}

/** The conversation's files, as the desktop's drawer lists them. A tap fetches the file and opens it. */
export function FilesSheet({ onClose }: { onClose: () => void }) {
  const { t } = useT();
  return (
    <Sheet onClose={onClose}>
      <div className="flex items-center justify-between">
        <span className="min-w-16" />
        <h2 className="text-lg font-semibold">
          {t("files.title")}
          <FilesCount />
        </h2>
        <button
          className="flex h-11 min-w-16 items-center justify-end text-base font-semibold text-accent-text"
          onClick={onClose}
        >
          {t("phone.done")}
        </button>
      </div>
      <FilesList phone />
      <p className="text-sm text-secondary">{t("files.phoneHint")}</p>
    </Sheet>
  );
}

const ANSWERS = [
  ["", "cm.answersAsk", "cm.answersAskHelp"],
  ["decide", "cm.answersDecide", "cm.answersDecideHelp"],
  ["recommended", "cm.answersRecommended", "cm.answersRecommendedHelp"],
  ["first", "cm.answersFirst", "cm.answersFirstHelp"],
] as const;

/** A conversation's settings in one sheet: its model, its effort and how it answers its own questions while nobody is
 *  there. During a turn (`busy`) the model and effort can't change, the answers can: that is when one walks away.
 *  The answers only show once the conversation runs, its host keeps them. */
export function ConversationSheet({
  chat,
  busy,
  answers,
  onClose,
}: {
  chat: string;
  busy: boolean;
  answers: ReturnType<typeof useAnswers>;
  onClose: () => void;
}) {
  const { t } = useT();
  const model = usePick("model", chat);
  const effort = usePick("effort", chat);
  const heading = "text-xs font-semibold uppercase tracking-wide text-secondary";
  const row = (key: string, on: boolean, name: string, help: string | undefined, pick: () => void) => (
    <button
      key={key}
      aria-pressed={on}
      className={`-mx-2 flex min-h-12 items-center gap-3 rounded-xl px-3 py-2 text-left active:bg-fill ${on ? "bg-accent-soft" : ""}`}
      onClick={pick}
    >
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className={`text-base ${on ? "font-semibold" : ""}`}>{name}</span>
        {help ? <span className="text-sm text-secondary">{help}</span> : null}
      </span>
      {on ? <Icon name="check" className="glyph size-4 flex-none text-accent-text" /> : null}
    </button>
  );
  return (
    <Sheet onClose={onClose}>
      <div className="flex items-center justify-between">
        <span className="min-w-16" />
        <h2 className="text-lg font-semibold">{t("cm.title")}</h2>
        <button
          className="flex h-11 min-w-16 items-center justify-end text-base font-semibold text-accent-text"
          onClick={onClose}
        >
          {t("phone.done")}
        </button>
      </div>
      <fieldset className={`grid gap-1 ${busy ? "opacity-50" : ""}`} disabled={busy}>
        <legend className={`${heading} mb-1`}>{t("composer.model")}</legend>
        {model.options.map(option =>
          row(option.id, option.id === model.value, option.id ? option.label : t("cm.default"), undefined, () =>
            setPick("model", option.id),
          ),
        )}
      </fieldset>
      <fieldset className={`grid gap-2 ${busy ? "opacity-50" : ""}`} disabled={busy}>
        <legend className={`${heading} mb-2`}>{t("composer.effort")}</legend>
        <div className="flex flex-wrap gap-1.5">
          {effort.options.map(option => (
            <button
              key={option.id}
              aria-pressed={option.id === effort.value}
              className={`h-11 rounded-full border px-4 text-sm font-medium ${option.id === effort.value ? "border-accent bg-accent-soft text-accent-text" : "border-separator text-secondary"}`}
              onClick={() => setPick("effort", option.id)}
            >
              {option.id ? option.label : t("cm.default")}
            </button>
          ))}
        </div>
      </fieldset>
      {answers.live ? (
        <fieldset className="grid gap-1">
          <legend className={`${heading} mb-1`}>{t("cm.answers")}</legend>
          {ANSWERS.map(([id, name, help]) =>
            row(id || "ask", id === answers.mode, t(name), t(help), () => void answers.set(id)),
          )}
          {answers.error ? <p className="text-sm text-late">{answers.error}</p> : null}
          <p className="text-sm text-secondary">{t("cm.answersNote")}</p>
        </fieldset>
      ) : null}
    </Sheet>
  );
}
