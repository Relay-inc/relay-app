import { type ReactNode, useEffect, useRef, useState } from "react";
import type { BgTask, Item } from "../../domain/conversations/types";
import { catchUp, changeSummary, foldable, openProblem, readFirst } from "../../domain/mobile/rules";
import { formatDuration } from "../../domain/conversations/rules";
import { liveTasks } from "../../domain/conversations/tasks";
import { filesOf } from "../../domain/conversations/files";
import { agent } from "../../shared/plugins";
import { chatAgent } from "../../application/agents/agents";
import { useConversationsStore } from "../../application/conversations/store";
import { useDraftsStore } from "../../application/conversations/drafts";
import { attach, sendMsg, setTyped, typeInto, unattach, unattachFile } from "../../application/conversations/actions";
import { slide } from "../../application/motion";
import { showAgent } from "../../application/navigation/navigation";
import { request } from "../../application/navigation/requests";
import { loadServerUsage, useServerUsageStore } from "../../application/mobile/usage";
import { loginLabel } from "../../domain/mobile/usage";
import { attachPicked } from "../../application/mobile/attach";
import { closeConversation, retryOpen, stopPhoneTask, titleOf, usePhoneStore } from "../../application/mobile/phone";
import { cancelVoice, startVoice, stopVoice, useVoiceStore } from "../../application/mobile/voice";
import { endVoiceMode, startVoiceMode, useVoiceModeStore } from "../../application/mobile/voice-mode";
import { ConversationView } from "../features/conversations/ConversationView";
import { ToLatest } from "../features/conversations/ScrollArrows";
import { QueueStack, TurnStatus, WorkingRow } from "../features/conversations/WorkQueue";
import { FileChips } from "../components/FileChips";
import { ImageThumbs } from "../components/ImageThumbs";
import { Icon } from "../components/Icon";
import { changeOf } from "../components/tool-change";
import { useDerived } from "../hooks/useDerived";
import { useStickToBottom } from "../hooks/useStickToBottom";
import { useT } from "../hooks/useT";
import { DockedCard } from "./PhoneCards";
import { ConversationSheet, FilesSheet } from "./PhoneSheets";
import { RoundButton, Sheet, useAgo, useAnswers, usePick, VoiceProblem } from "./PhoneParts";
import { PhoneVoiceMode } from "./PhoneVoiceMode";

const NONE: never[] = [];
const NO_FILES: string[] = [];
const TASKS: BgTask[] = [];
const RESULT = { completed: "tasks.completed", failed: "tasks.failed", killed: "tasks.killed" } as const;
const minutesSince = (at: number) => Math.max(0, Math.floor((Date.now() / 1000 - at) / 60));

// what the file edits of a conversation added and removed: the provider's patch when it sent one, else the old and new text
function editsOf(items: Item[] | undefined) {
  return (items ?? []).flatMap(item => {
    const tool = item.tool;
    const path = item.path ?? (typeof tool?.input?.file_path === "string" ? tool.input.file_path : "");
    if (!tool || !path) return [];
    if (item.hunks?.length) {
      const lines = item.hunks.flatMap(hunk => hunk.lines);
      return [{ path, add: lines.filter(l => l[0] === "+").length, del: lines.filter(l => l[0] === "-").length }];
    }
    const change = changeOf(tool.name, tool.input);
    return change ? [{ path, add: change.add.length, del: change.del.length }] : [];
  });
}

/** What runs on in the background of a conversation, subagents included (the phone has no agents list): per task what
 *  it is, how far it is and how long it runs. A subagent opens its page (not in a conversation shared from the Mac,
 *  which passes no subagent transcripts on), a running task can be stopped; a finished one stays a few seconds with its
 *  result. */
function PhoneTasks({ id }: { id: string }) {
  const { t, tn } = useT();
  const tasks = useConversationsStore(s => s.tasks[id] ?? TASKS);
  const shared = usePhoneStore(s => !!s.list.find(c => c.key === id)?.shared);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const shown = liveTasks(tasks, now);
  if (!shown.length) return null;
  const kind = (task: BgTask) =>
    task.kind === "local_agent"
      ? task.agent || t("tasks.agent")
      : task.kind === "local_bash"
        ? t("tasks.command")
        : task.kind.replace(/^local_/, "");
  return (
    <ul className="mx-3 mb-2 flex max-h-40 flex-none flex-col gap-1 overflow-y-auto rounded-2xl bg-well px-3.5 py-2.5">
      {shown.map(task => (
        <li key={task.id} className="flex items-center gap-3">
          <TaskRow id={task.id} agent={task.kind === "local_agent" && !shared}>
            <span
              className={`size-2 flex-none rounded-full ${task.status === "running" ? "bg-accent" : task.status === "failed" ? "bg-late" : "bg-separator"}`}
            />
            <span className="flex min-w-0 flex-1 flex-col">
              <span className={`truncate ${task.status === "running" ? "" : "text-secondary"}`}>
                {task.description}
              </span>
              <span className="truncate text-xs text-secondary">
                {[
                  kind(task),
                  task.status === "running"
                    ? task.summary ||
                      [task.tools ? tn("tasks.steps", task.tools) : "", task.last].filter(Boolean).join(" · ")
                    : t(RESULT[task.status]),
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </span>
            </span>
            <span className="flex-none text-xs text-secondary tabular-nums">
              {formatDuration(((task.end ?? now) - task.since) / 1000)}
            </span>
          </TaskRow>
          {task.status === "running" ? (
            <RoundButton
              label={t(task.kind === "local_agent" ? "subs.stop" : "tasks.stop", { description: task.description })}
              className="-mr-2 text-secondary"
              onClick={() => stopPhoneTask(task.id)}
            >
              <Icon name="close" className="glyph size-4 stroke-2" />
            </RoundButton>
          ) : null}
        </li>
      ))}
    </ul>
  );
}

// a task's line: a button that opens a subagent's page, 44px high (its page gives the focus back to it); a command's only shows
function TaskRow({ id, agent, children }: { id: string; agent: boolean; children: ReactNode }) {
  const row = "flex min-h-11 min-w-0 flex-1 items-center gap-2 text-left text-sm";
  return agent ? (
    <button className={row} data-task={id} onClick={() => slide("in", () => showAgent(id))}>
      {children}
    </button>
  ) : (
    <div className={row}>{children}</div>
  );
}

// a step in a line: the tool and what it works on
const stepLine = (item: Item) => {
  const input = item.tool?.input ?? {};
  const on = [input.command, item.path, input.pattern, input.description].find(v => typeof v === "string" && v);
  return [item.tool?.name, typeof on === "string" ? on.split("\n")[0].slice(0, 80) : ""].filter(Boolean).join(" · ");
};

/** On top of a conversation opened after being away: how long, what happened since (Claude Code's own one-line summary
 *  of the turn when it came, else the start of the last thing it said) and the steps it took, unfolded on demand. */
function CatchUp({ id }: { id: string }) {
  const { t, tn } = useT();
  const ago = useAgo();
  const [open, setOpen] = useState(false);
  const left = usePhoneStore(s => s.left[id]);
  const items = useConversationsStore(s => s.messages[id]);
  const recap = useConversationsStore(s => s.recap[id]?.detail ?? "");
  const [now] = useState(Date.now);
  const got = catchUp(items, left, now, recap);
  if (!got) return null;
  return (
    <section className="flex flex-col gap-2 rounded-2xl bg-accent-soft p-3.5">
      <span className="text-xs font-semibold tracking-wide text-accent-text uppercase">
        {t("phone.awayFor", { time: ago(left.at / 1000) })}
      </span>
      {got.summary ? <p className="text-sm leading-snug">{got.summary}</p> : null}
      {got.steps.length ? (
        <>
          <button
            className="-mb-1 h-9 self-start text-sm font-semibold text-accent-text"
            onClick={() => setOpen(!open)}
          >
            {open ? t("phone.hideSteps") : tn("phone.showSteps", got.steps.length)}
          </button>
          {open ? (
            <ul className="flex flex-col gap-1 text-xs text-secondary">
              {got.steps.map((step, i) => (
                <li key={step.id ?? i} className="truncate">
                  {stepLine(step)}
                </li>
              ))}
            </ul>
          ) : null}
        </>
      ) : null}
    </section>
  );
}

// what fixes a conversation that did not open, per problem (the Mac's own card says it for a closed Mac)
const FIX = {
  locked: ["phone.problem.locked", "phone.problem.lockedHelp"],
  offline: ["phone.unreachable", "phone.unreachableHelp"],
  update: ["phone.problem.update", "phone.problem.updateHelp"],
  other: ["phone.problem.other", "phone.problem.otherHelp"],
  unread: ["phone.problem.unread", "phone.problem.unreadHelp"],
} as const;

/** A conversation that did not open: what to do about it, Try again, and the machine's own words underneath. `short`:
 *  one line, when a card needs the room. `unread`: it is connected, only what was said before did not come. */
function OpenFailure({ text, short, unread }: { text: string; short: boolean; unread?: boolean }) {
  const { t } = useT();
  const opening = usePhoneStore(s => !!s.opening);
  const problem = openProblem(text);
  const [title, help] = FIX[unread ? "unread" : problem === "mac" ? "other" : problem];
  if (short)
    return (
      <section className="mx-3 mb-2 flex flex-none items-center gap-2 rounded-2xl bg-well p-1.5 pl-3.5" role="alert">
        <span className="min-w-0 flex-1 text-sm leading-snug font-medium">{t(title)}</span>
        <RetryButton busy={opening} />
      </section>
    );
  return (
    <section className="mx-3 mb-2 flex flex-none flex-col gap-2 rounded-2xl bg-well p-3.5" role="alert">
      <span className="text-base font-medium">{t(title)}</span>
      <p className="text-sm leading-snug text-secondary">{t(help)}</p>
      <RetryButton busy={opening} />
      <p className="text-xs break-words text-tertiary">{text}</p>
    </section>
  );
}

function RetryButton({ busy }: { busy: boolean }) {
  const { t } = useT();
  return (
    <button
      className="inline-flex h-11 items-center justify-center gap-2 self-start rounded-2xl bg-accent px-5 font-semibold text-on-accent disabled:opacity-50"
      disabled={busy}
      onClick={retryOpen}
    >
      {busy ? <span className="spinner" /> : null}
      {t("phone.retry")}
    </button>
  );
}

/** One conversation: the desktop's own log, what changed, the card that waits, and the composer. */
export function Conversation({ id }: { id: string }) {
  const { t, tn } = useT();
  const busy = useConversationsStore(s => s.status[id] === "busy");
  const card = useConversationsStore(s => s.pendingList.find(p => p.project === id));
  const items = useConversationsStore(s => s.messages[id]);
  const typed = useDraftsStore(s => s.typed[id] ?? "");
  const attached = useDraftsStore(s => s.attached[id] ?? NONE);
  const files = useDraftsStore(s => s.files[id] ?? NO_FILES);
  const entry = usePhoneStore(s => s.list.find(c => c.key === id));
  const failure = usePhoneStore(s => (s.failure?.key === id ? s.failure : null));
  const opening = usePhoneStore(s => (s.opening?.key === id ? s.opening.step : null));
  const title = useDerived(() => titleOf(id));
  // which Claude login it runs on now, when the server has several: the logins from the phone's cache, never a fresh read
  const logins = useServerUsageStore(s => s.logins);
  useEffect(() => {
    if (!useServerUsageStore.getState().logins) void loadServerUsage();
  }, []);
  const login =
    entry?.shared || (entry && entry.provider !== "claude")
      ? null
      : loginLabel(logins, entry?.account, t("phone.usageOwn"));
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const [attachOpen, setAttachOpen] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [attachProblem, setAttachProblem] = useState("");
  const pick = (accept: string) => {
    setAttachOpen(false);
    picker.current!.accept = accept;
    picker.current!.click();
  };
  const onPicked = async (picked: File[]) => {
    setAttachProblem("");
    // the server's files do not reach a conversation on the Mac: pictures only, they go inline
    if (entry?.shared) return attach(picked);
    setUploading(true);
    setAttachProblem(await attachPicked(id, picked));
    setUploading(false);
  };
  const { stickRef, onScroll } = useStickToBottom(scroller, content);
  const name = useDerived(() => agent(chatAgent(id))?.name ?? "");
  const macAsleep = !!failure?.mac;
  const lost = !macAsleep && failure?.running !== undefined && !failure.unread;
  const changes = changeSummary(editsOf(items));
  const fileCount = filesOf(items).count;
  // the card the user folded or opened; one they left alone is open, unless there is something to read first
  const [fold, setFold] = useState({ card: "", folded: false });
  const folded = !!card && (fold.card === card.id ? fold.folded : readFirst(card, items));
  const [filesOpen, setFilesOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const model = usePick("model", id);
  const effort = usePick("effort", id);
  const answers = useAnswers(id, busy, settingsOpen);
  const minutes = card?.at ? minutesSince(card.at) : 0;
  const voice = useVoiceStore(s => s.state);
  const voiceModeBeta = useVoiceModeStore(s => s.beta);
  const voiceMode = useVoiceModeStore(s => s.phase !== "off" && s.key === id);
  // Claude Code's guess at the next message (the desktop's Tab), once the turn is over and nothing is typed
  const suggestion = useConversationsStore(s => (busy || typed ? "" : (s.suggestion[id] ?? "")));
  // leaving the conversation stops the mic
  useEffect(
    () => () => {
      void cancelVoice();
      // voice mode moved on with the Desk ("switch to …") keeps going in the next conversation
      if (useVoiceModeStore.getState().key === id) void endVoiceMode();
    },
    [id],
  );
  // the field grows with what is typed, to six lines
  useEffect(() => {
    const el = field.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 144)}px`;
  }, [typed]);
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-none items-center gap-1 border-b border-separator px-2 pb-2">
        <RoundButton
          label={t("phone.back")}
          className="text-accent-text"
          onClick={() => slide("back", closeConversation)}
        >
          <Icon name="left" className="glyph size-5.5 stroke-2" />
        </RoundButton>
        <div className="flex min-w-0 flex-1 flex-col items-center gap-0.5">
          <span className="max-w-full truncate text-base font-semibold">{title}</span>
          {/* while it opens: the step it is at; when it did not open: not connected, the card below says why */}
          <span className="inline-flex items-center gap-1.5 text-xs text-secondary" role="status">
            {opening ? (
              <>
                <span className="spinner size-3" />
                {opening === "history" ? t("phone.opening.history") : t("phone.opening.agent", { agent: name })}
              </>
            ) : (
              <>
                <span className={`size-1.75 rounded-full ${macAsleep ? "bg-soon" : lost ? "bg-late" : "bg-ok"}`} />
                {lost ? t("phone.notConnected") : entry?.shared ? t("phone.onMac") : t("phone.server")}
                {login ? <span className="min-w-0 truncate">· {login}</span> : null}
              </>
            )}
          </span>
        </div>
        {voiceModeBeta ? (
          <RoundButton
            label={t("phone.voiceMode.start")}
            className="text-accent-text"
            onClick={() => void startVoiceMode()}
          >
            <Icon name="headphones" className="glyph size-5.5" />
          </RoundButton>
        ) : null}
        {fileCount ? (
          <button
            className="flex h-11 min-w-11 flex-none items-center justify-center gap-1 text-accent-text"
            aria-label={`${t("files.title")} ${fileCount}`}
            onClick={() => setFilesOpen(true)}
          >
            <Icon name="folder" className="glyph size-5.5" />
            <span className="text-sm tabular-nums">{fileCount}</span>
          </button>
        ) : (
          <span className="size-11 flex-none" />
        )}
      </header>
      {filesOpen ? <FilesSheet onClose={() => setFilesOpen(false)} /> : null}
      {settingsOpen ? (
        <ConversationSheet chat={id} busy={busy} answers={answers} onClose={() => setSettingsOpen(false)} />
      ) : null}
      {attachOpen ? (
        <Sheet onClose={() => setAttachOpen(false)}>
          <h2 className="text-center text-lg font-semibold">{t("phone.attach")}</h2>
          <div className="flex gap-2">
            {/* no type at all: Android then offers every file */}
            {[
              ["image/*", t("phone.capture.gallery")],
              ["", t("files.title")],
            ].map(([accept, label]) => (
              <button
                key={label}
                className="h-12 flex-1 rounded-xl bg-well text-base font-semibold"
                onClick={() => pick(accept)}
              >
                {label}
              </button>
            ))}
          </div>
        </Sheet>
      ) : null}
      {voiceMode ? <PhoneVoiceMode title={title} /> : null}
      <div ref={scroller} onScroll={onScroll} className="min-h-0 flex-1 overflow-y-auto px-4.5 py-3.5">
        <div ref={content} className="flex flex-col gap-3">
          <CatchUp id={id} />
          <ConversationView cards={false} empty={t("phone.emptyChat", { agent: name })} />
          {changes.files ? (
            <div className="flex items-center gap-2.5 rounded-2xl border border-separator px-3.5 py-3">
              <Icon name="branch" className="glyph size-4.5 flex-none text-secondary" />
              <span className="min-w-0 flex-1 text-sm font-semibold">{tn("phone.filesChanged", changes.files)}</span>
              <span className="font-mono text-xs">
                <span className="text-add-fg">+{changes.add}</span> <span className="text-del-fg">−{changes.del}</span>
              </span>
            </div>
          ) : null}
          {card ? (
            <div className="flex items-center gap-2 text-sm text-accent-text">
              <span className="size-2 rounded-full bg-accent" />
              {minutes ? t("phone.waitingLine", { min: minutes }) : t("phone.waitingNow")}
            </div>
          ) : null}
        </div>
        <ToLatest
          phone
          log={scroller}
          selected={id}
          following={() => stickRef.current}
          go={() => request("scroll-bottom")}
        />
      </div>
      {failure && !macAsleep ? (
        failure.running !== undefined ? (
          <OpenFailure text={failure.text} short={!!card} unread={failure.unread} />
        ) : (
          <p className="phone-error mx-3 mb-2 flex-none">{failure.text}</p>
        )
      ) : null}
      {macAsleep ? (
        <section className="mx-3 mb-2 flex flex-none flex-col gap-2 rounded-2xl bg-well p-3.5">
          <div className="flex items-center gap-3">
            <span className="grid size-9 flex-none place-items-center rounded-full bg-fill-2 text-secondary">
              <Icon name="laptop" className="glyph size-5" />
            </span>
            <div className="flex min-w-0 flex-col">
              <span className="truncate text-base font-medium">{title}</span>
              <span className="text-xs text-secondary">{t("phone.macAsleep")}</span>
            </div>
          </div>
          <p className="text-sm leading-snug">{t("phone.macOffline")}</p>
          {failure?.running !== undefined ? <RetryButton busy={!!opening} /> : null}
        </section>
      ) : null}
      {/* an open tall card needs the room: they are back when it is folded or answered */}
      {card && foldable(card) && !folded ? null : <PhoneTasks id={id} />}
      {card ? (
        <DockedCard
          key={card.id}
          request={card}
          folded={folded}
          onFold={folded => setFold({ card: card.id, folded })}
        />
      ) : null}
      <VoiceProblem className="mx-3 mb-2 flex-none" />
      <div className="flex flex-none flex-col gap-2 px-3 pt-2 pb-[max(env(safe-area-inset-bottom),0.75rem)]">
        {suggestion && !card && !macAsleep ? (
          <button
            className="min-h-11 self-start rounded-full border border-accent bg-accent-soft px-4 py-2 text-left text-sm font-medium text-accent-text"
            onClick={() => {
              typeInto(id, suggestion);
              field.current?.focus();
            }}
          >
            <span className="line-clamp-2">{suggestion}</span>
          </button>
        ) : null}
        {/* while a turn runs the picks can't change: the working line takes their place */}
        <TurnStatus />
        {busy ? <WorkingRow phone className="pl-2" /> : null}
        <div className={`flex flex-col rounded-3xl border border-separator-strong ${macAsleep ? "opacity-50" : ""}`}>
          <QueueStack phone />
          {attached.length ? (
            <ImageThumbs className="px-3 pt-3" urls={attached.map(image => image.url)} onRemove={unattach} />
          ) : null}
          {files.length ? <FileChips className="px-3 pt-3" paths={files} chat={id} onRemove={unattachFile} /> : null}
          {attachProblem ? <p className="phone-error mx-3 mt-3 whitespace-pre-line">{attachProblem}</p> : null}
          <textarea
            ref={field}
            className="max-h-36 min-h-11 w-full resize-none bg-transparent px-4 pt-3 pb-1 text-base leading-snug outline-none placeholder:text-tertiary"
            rows={1}
            disabled={macAsleep}
            placeholder={t("phone.message", { agent: name })}
            value={typed}
            // typing while it listens would be overwritten by the next words: the mic pauses first
            onFocus={() => voice === "listening" && void stopVoice()}
            onChange={e => {
              void cancelVoice();
              setTyped(e.target.value);
            }}
          />
          {/* the bar under the words: a photo or a file, the conversation's settings in one sheet, then dictate and send */}
          <div className="flex items-center gap-1 py-1 pr-1 pl-1.5">
            <button
              className="grid size-11 flex-none place-items-center text-secondary"
              aria-label={t(entry?.shared ? "phone.addPhoto" : "phone.attach")}
              aria-busy={uploading}
              disabled={macAsleep || uploading}
              onClick={() => (entry?.shared ? pick("image/*") : setAttachOpen(true))}
            >
              {uploading ? <span className="spinner" /> : <Icon name="add" className="glyph size-5 stroke-2" />}
            </button>
            <input
              ref={picker}
              type="file"
              multiple
              hidden
              onChange={e => {
                void onPicked(Array.from(e.target.files ?? []));
                e.target.value = "";
              }}
            />
            <button
              className="relative inline-flex h-8 min-w-0 items-center gap-1 rounded-full bg-fill px-3 text-xs font-medium text-label before:absolute before:-inset-y-1.5 before:inset-x-0 before:content-['']"
              aria-label={t("cm.title")}
              aria-haspopup="dialog"
              disabled={macAsleep}
              onClick={() => setSettingsOpen(true)}
            >
              <span className="truncate">
                {model.shown}
                {effort.value ? ` · ${effort.shown}` : ""}
              </span>
              <Icon name="down" className="glyph size-3 flex-none" />
            </button>
            {answers.mode ? (
              <button
                className="relative inline-flex h-8 flex-none items-center rounded-full bg-accent-soft px-3 text-xs font-semibold text-accent-text before:absolute before:-inset-y-1.5 before:inset-x-0 before:content-['']"
                aria-label={t("cm.chipAnswers")}
                onClick={() => setSettingsOpen(true)}
              >
                {t("phone.answersChip")}
              </button>
            ) : null}
            <span className="flex-1" />
            <button
              className={`grid size-11 flex-none place-items-center rounded-full ${voice === "off" ? "text-secondary" : "bg-late text-on-accent"}`}
              aria-label={t(voice === "off" ? "phone.voice" : "phone.voiceStop")}
              aria-pressed={voice !== "off"}
              disabled={macAsleep || voice === "finishing" || voiceMode}
              onClick={() => void (voice === "off" ? startVoice() : stopVoice())}
            >
              <Icon name="mic" className={`glyph size-5 stroke-2 ${voice === "listening" ? "animate-pulse" : ""}`} />
            </button>
            {/* only sends: during a turn the message is queued, Stop is on the working line above */}
            <button
              className="grid size-11 flex-none place-items-center rounded-full bg-accent text-on-accent disabled:opacity-40"
              aria-label={t("phone.send")}
              disabled={macAsleep || uploading || (!typed.trim() && !attached.length && !files.length)}
              onClick={() => {
                void cancelVoice();
                setAttachProblem("");
                void sendMsg();
              }}
            >
              <Icon name="send" className="glyph size-5 stroke-2" />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
