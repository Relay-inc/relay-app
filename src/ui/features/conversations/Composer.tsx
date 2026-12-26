import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { isTerminal } from "../../../domain/navigation/keys";
import { FENCED_AGENTS } from "../../../domain/agents/rules";
import type { PickKind } from "../../../domain/agents/types";
import { useConversationsStore } from "../../../application/conversations/store";
import { typedOf, useDraftsStore } from "../../../application/conversations/drafts";
import {
  cancelDictation,
  dismissDictationError,
  downloadModel,
  startDictation,
  stopDictation,
  useDictationStore,
} from "../../../application/conversations/dictation";
import { atSpot, insertDictated, liveDone, type LiveSpot } from "../../../domain/conversations/dictation";
import { isShortcut, shortcutCode, shortcutLabel, voiceOf } from "../../../domain/settings/voice";
import { useSettingsStore } from "../../../application/settings/store";
import { isKey } from "../../../application/settings/settings";
import { useNavigationStore } from "../../../application/navigation/store";
import { ORCH } from "../../../domain/orchestrator/rules";
import { projectName as plainProject } from "../../../application/workspace/vault";
import { matchCommands, type SlashCommand } from "../../../domain/conversations/commands";
import { matchNotes, mentionAt, noteLabel } from "../../../domain/conversations/mention";
import { mentionNote, workspacePaths } from "../../../application/navigation/pages";
import {
  chatBar,
  commandsOf,
  machineChoice,
  workersOn,
  machineRepo,
  sharedVault,
  vaultChoice,
} from "../../../application/conversations/selectors";
import {
  acceptSuggestion,
  attach,
  attachPaths,
  dropSuggestion,
  pickAndAttach,
  sendMsg,
  setAgent,
  moveConversation,
  setMachine,
  setWorkersOn,
  setTyped,
  setVault,
  typeInto,
  unattach,
  unattachFile,
} from "../../../application/conversations/actions";
import { dropTarget } from "../../../application/conversations/attachments";
import { pollMachines } from "../../../application/conversations/polls";
import { isPhoneShared } from "../../../application/conversations/phoneShare";
import { agentOf, chatAgent, inherited, onAgents, picks, setPick } from "../../../application/agents/agents";
import { project } from "../../../application/workspace/vault";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";
import { Icon } from "../../components/Icon";
import { Glyph } from "../../components/Glyph";
import { agent as plugin } from "../../../shared/plugins";
import { ImageThumbs } from "../../components/ImageThumbs";
import { allowOnlyCard } from "../../components/PermissionCard";
import { PickMenu } from "./PickMenu";
import { QueueStack, WorkingRow } from "./WorkQueue";
import { ConversationMenu } from "./ConversationMenu";
import { accountsOf } from "../../../domain/settings/accounts";
import { FileChips } from "../../components/FileChips";
import { onPasteFiles } from "../../components/image-files";
import { uiRequests } from "../../../application/navigation/requests";
import "../../styles/conversations.css";

const glyphOf = (id: string) => {
  const svg = plugin(id)?.glyph;
  return svg ? <Glyph svg={svg} className="glyph size-3.5 flex-none" /> : null;
};

// called from a keydown: focus at once so the key lands in the field. A focus asked for while no composer is drawn (at
// the start, or coming from a view) waits here for the field to mount
let mounted: HTMLTextAreaElement | null = null;
let focusPending = false;
uiRequests.addEventListener("focus-composer", () => {
  if (mounted) mounted.focus();
  else focusPending = true;
});
const fieldMounted = (el: HTMLTextAreaElement | null) => {
  mounted = el;
  if (el && focusPending) {
    focusPending = false;
    el.focus();
  }
};

// live text (Settings › Voice): the words so far stand in the field where the dictation goes, rewritten as they come;
// the text of the whole recording replaces them at the end. Typing meanwhile stops the rewriting
let spot: (LiveSpot & { key: string; live: string }) | null = null;
useDictationStore.subscribe((now, before) => {
  if (now.live === before.live || now.phase !== "recording" || !now.live) return;
  const current = typedOf(now.key);
  if (!spot || spot.key !== now.key) {
    const el = mounted;
    const here = !!el && now.key === useNavigationStore.getState().selected && document.activeElement === el;
    const [start, end] = here ? [el.selectionStart, el.selectionEnd] : [current.length, current.length];
    spot = { key: now.key, value: current, start, end, shown: current, live: "" };
  }
  const next = atSpot(spot, current, now.live);
  if (!next) return;
  spot.shown = next.value;
  spot.live = now.live;
  typeInto(now.key, next.value);
});
const dropSpot = () => {
  const had = spot;
  spot = null;
  // thrown away (Escape): the live words go too
  if (had) {
    const back = atSpot(had, typedOf(had.key), "");
    if (back) typeInto(had.key, back.value);
  }
};

// dictation (src-tauri/src/dictation.rs): what was said lands at the cursor, or at the end when the field has no focus
async function dictateIntoField() {
  const { key } = useDictationStore.getState();
  const text = await stopDictation();
  // with live text: the final text in place of the words so far
  const live = spot;
  spot = null;
  if (live) {
    const done = liveDone(live, typedOf(live.key), live.live, text);
    if (done) {
      typeInto(live.key, done.value);
      if (live.key === useNavigationStore.getState().selected && mounted) {
        const el = mounted;
        requestAnimationFrame(() => {
          el.focus();
          el.setSelectionRange(done.cursor, done.cursor);
        });
      }
      return;
    }
  }
  if (!text) return;
  // switched to another conversation meanwhile: the text goes at the end of the one it started in
  if (key && key !== useNavigationStore.getState().selected) {
    const draft = typedOf(key);
    return typeInto(key, insertDictated(draft, draft.length, draft.length, text).value);
  }
  const el = mounted;
  if (!el) return;
  const value = typedOf(key);
  const focused = document.activeElement === el;
  const next = insertDictated(
    value,
    focused ? el.selectionStart : value.length,
    focused ? el.selectionEnd : value.length,
    text,
  );
  setTyped(next.value);
  requestAnimationFrame(() => {
    el.focus();
    el.setSelectionRange(next.cursor, next.cursor);
  });
}
const toggleDictation = () =>
  useDictationStore.getState().phase === "recording" ? dictateIntoField() : startDictation(true);
// the shortcut of Settings › Voice while a composer shows, recording as its mode says: held, until the key comes up;
// tapped, until the next press. Escape throws the recording away, before the window's Escape stops a running turn
const voice = () => voiceOf(useSettingsStore.getState().settings.voice);
let pressedAt = 0;
window.addEventListener(
  "keydown",
  e => {
    const phase = useDictationStore.getState().phase;
    if (e.key === "Escape" && (phase === "recording" || phase === "offer")) {
      e.preventDefault();
      e.stopImmediatePropagation();
      cancelDictation();
      dropSpot();
      return;
    }
    const { on, shortcut, mode } = voice();
    if (!on || !mounted || !isShortcut(e, shortcut)) return;
    e.preventDefault();
    if (e.repeat) return;
    if (phase === "recording") {
      if (mode !== "hold") dictateIntoField();
    } else {
      pressedAt = Date.now();
      startDictation(true);
    }
  },
  true,
);
window.addEventListener(
  "keyup",
  e => {
    const { shortcut, mode } = voice();
    if (e.code !== shortcutCode(shortcut) || !pressedAt) return;
    const held = Date.now() - pressedAt > 400;
    if (mode === "hold" || (mode === "both" && held)) dictateIntoField();
    pressedAt = 0;
  },
  true,
);

/** How full the context window is: a ring and the percentage, orange from 70% and red from 90%, when a new
 *  conversation from the Session Log is worth it. Only a conversation whose agent reports it (Claude Code) has one. */
function ContextUse() {
  const { t } = useT();
  const selected = useNavigationStore(s => s.selected);
  const context = useConversationsStore(s => s.context[selected]);
  if (!context?.used) return null;
  const pct = Math.min(100, Math.round((context.used / context.window) * 100));
  const tokens = (n: number) => n.toLocaleString();
  const tone = pct >= 90 ? "text-late" : pct >= 70 ? "text-soon" : "text-secondary";
  return (
    <span
      className={`flex items-center gap-1 px-1.5 text-xs whitespace-nowrap ${tone}`}
      title={t("composer.contextHelp", { used: tokens(context.used), window: tokens(context.window) })}
    >
      <svg viewBox="0 0 16 16" className="size-3.5 -rotate-90" aria-hidden="true">
        <circle cx="8" cy="8" r="6" fill="none" stroke="var(--color-separator-strong)" strokeWidth="2.5" />
        <circle
          cx="8"
          cy="8"
          r="6"
          fill="none"
          stroke="currentColor"
          strokeWidth="2.5"
          pathLength="100"
          strokeDasharray={`${pct} 100`}
        />
      </svg>
      {t("composer.context", { pct })}
    </span>
  );
}

// one empty list for every conversation with nothing attached: a fresh [] per read would re-render forever
const NONE: never[] = [];
/** The message field with the images and files waiting, the agent, model and effort picks and the send button. */
export function Composer({ className }: { className: string }) {
  const { t } = useT();
  const selected = useNavigationStore(s => s.selected);
  // in the orchestrator the composer talks to the coordinator or the open worker: their model is set, only a new
  // coordinator's agent is to pick
  const workerPage = useNavigationStore(s => s.orchDetail);
  const inOrchestrator = selected === ORCH || workerPage;
  const typed = useDraftsStore(s => s.typed[selected] ?? "");
  const attached = useDraftsStore(s => s.attached[selected] ?? NONE);
  const files = useDraftsStore(s => s.files[selected] ?? NONE);
  const busy = useConversationsStore(s => s.status[selected] === "busy");
  // Claude Code's guess at the next message: the placeholder of an empty field while nothing runs. Gone with the first
  // key typed (the field is no longer empty), a new turn, or switching to another conversation
  const suggestion = useConversationsStore(s => (busy || typed ? "" : (s.suggestion[selected] ?? "")));
  useEffect(() => () => dropSuggestion(selected), [selected]);
  const dictation = useDictationStore(s => s.phase);
  const level = useDictationStore(s => s.level);
  const progress = useDictationStore(s => s.progress);
  const dictationError = useDictationStore(s => s.error);
  const voiceCfg = useSettingsStore(s => s.settings.voice);
  const config = useSettingsStore(s => s.settings.agents?.providers?.claude);
  const { on: voiceOn, shortcut } = voiceOf(voiceCfg);
  // a conversation of a project bound to a machine runs there
  const machine = useConversationsStore(s => s.machines[selected]?.machine);
  // the agent is fixed once a conversation has a message, and the sidebar shows it then
  const agentFixed = useConversationsStore(
    s => !s.chats[selected] || !!s.sidOf[selected] || !!s.messages[selected]?.length || !!s.chats[selected]?.fork,
  );
  const view = useDerived(() => {
    const { session, projectName } = chatBar(selected);
    const agentId = chatAgent(selected);
    return {
      terminal: !!session,
      projectName: project(projectName) ? projectName : null,
      agentId,
      agent: agentOf(agentId),
      agents: onAgents().filter(option => selected !== ORCH || option.caps.orch),
      model: picks("model"),
      effort: picks("effort"),
      inherited: { model: inherited("model"), effort: inherited("effort") },
    };
  });
  // where the conversation runs or is to start: the machines are asked every few seconds while it shows
  const hasChat = useConversationsStore(s => !!s.chats[selected]);
  const where = useDerived(() => machineChoice(selected));
  const workers = useDerived(() => (selected === ORCH ? workersOn() : null));
  const inShared = useDerived(() => sharedVault(selected));
  // which vault a new conversation runs in: its project's, else the one picked
  const vaults = useDerived(() => vaultChoice(selected));
  // the repo the agent gets on that machine, next to the pick
  const repoThere = useDerived(() => machineRepo(selected));
  const [moving, setMoving] = useState(false);
  useEffect(() => {
    if (!hasChat) return;
    pollMachines();
    const timer = window.setInterval(pollMachines, 3000);
    return () => window.clearInterval(timer);
  }, [hasChat]);
  // the open conversation's agent's slash commands and skills
  const commands = useDerived(() => commandsOf(selected));
  const phoneShared = useDerived(() => isPhoneShared(selected));
  const [dropping, setDropping] = useState(false);
  const [picked, setPicked] = useState(0);
  // the text Escape closed the list on: it stays closed until the text changes
  const [dismissed, setDismissed] = useState("");
  // where the caret is: an `@` and a name before it lists the workspace's notes
  const [caret, setCaret] = useState(0);
  const field = useRef<HTMLTextAreaElement | null>(null);

  // files dropped anywhere on the window land here, unless Cmd-K is open over it
  useEffect(
    () =>
      dropTarget({
        over: setDropping,
        drop: paths => attachPaths(paths).then(() => field.current?.focus()),
      }),
    [],
  );

  // the field grows with its text, also when switching puts another conversation's text in it
  useLayoutEffect(() => {
    const el = field.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = el.scrollHeight + "px";
  }, [typed]);

  // the agent's slash commands and skills while the field is a `/` and a name
  const completions: SlashCommand[] = typed === dismissed ? [] : matchCommands(commands, typed);
  const mention = typed === dismissed ? null : mentionAt(typed, caret);
  const notes = useDerived(() => (mention ? matchNotes(workspacePaths(), mention.query) : []));
  const count = completions.length || notes.length;
  const current = Math.min(picked, count - 1);
  const complete = (command: SlashCommand) => {
    setTyped(`/${command.name} `);
    setPicked(0);
    field.current?.focus();
  };
  // a picked note becomes a chip and its `@name` leaves the text; a refused one (another workspace) stays typed
  const take = async (path: string) => {
    if (!mention || !(await mentionNote(path))) return;
    setTyped(typed.slice(0, mention.from) + typed.slice(caret));
    setCaret(mention.from);
    setPicked(0);
    field.current?.focus();
    requestAnimationFrame(() => field.current?.setSelectionRange(mention.from, mention.from));
  };
  // arrows move through the list, Tab or Enter takes one, Escape closes it
  const onCompletionKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (!count || e.nativeEvent.isComposing) return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      const step = e.key === "ArrowDown" ? 1 : -1;
      setPicked((picked + step + count) % count);
    } else if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
      if (completions.length) complete(completions[current]);
      else void take(notes[current]);
    } else if (e.key === "Escape") {
      // the list's own Escape: not the window's, which would start stopping a running turn
      e.stopPropagation();
      setDismissed(typed);
    } else return false;
    e.preventDefault();
    return true;
  };
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (onCompletionKey(e)) return;
    // as in the terminal: Tab or → takes the suggestion, Enter on the empty field still sends nothing
    if (suggestion && (e.key === "Tab" || e.key === "ArrowRight") && !e.nativeEvent.isComposing && !e.shiftKey) {
      e.preventDefault();
      acceptSuggestion();
      return;
    }
    // Settings › Shortcuts may move sending to ⌘↵, the textarea then makes the new line on Enter itself
    if (isKey(e.nativeEvent, "chat.send") && !e.nativeEvent.isComposing) {
      e.preventDefault();
      // nothing to send: Enter allows the permission card that waits, as its button shows
      if (!e.repeat && !typed.trim() && !attached.length && !files.length && allowOnlyCard()) return;
      sendMsg();
    }
  };

  // the default names what the agent ran on, once a conversation has shown it
  const defaultLabel = (kind: PickKind) => {
    const value = view.inherited[kind];
    return value
      ? t("composer.resolvedDefault", { value })
      : t(kind === "model" ? "composer.defaultModel" : "composer.defaultEffort");
  };
  // a switch restarts the process, so not while a turn runs
  const pick = (kind: PickKind, show: boolean) => {
    const { list, value } = view[kind];
    return show ? (
      <PickMenu
        options={[{ id: "", name: defaultLabel(kind) }, ...list.map(option => ({ id: option.id, name: option.label }))]}
        value={value}
        label={t(`composer.${kind}`)}
        disabled={busy}
        onPick={id => setPick(kind, id)}
      />
    ) : null;
  };

  // "<repo> · on <machine>": no click, the agent works in that repo there
  const repoChip = repoThere ? (
    <span
      className="ml-1 px-1.5 py-0.5 rounded-md bg-fill-2 text-xs text-secondary whitespace-nowrap"
      title={t("composer.repoChipHelp", { repo: repoThere.slug })}
    >
      {t("composer.repoChip", { repo: repoThere.repo, name: repoThere.machine })}
    </span>
  ) : null;
  const agent = view.agent;
  const showEffort = !agent || (agent.caps.effort && agent.efforts.length > 0);
  const placeholder = view.terminal
    ? t("ph.term")
    : selected === ORCH
      ? t("orch.ph.coord")
      : workerPage
        ? t("orch.ph.worker", { name: plainProject(view.projectName) })
        : view.projectName
          ? t("ph.project", { name: plainProject(view.projectName) })
          : t("ph.general");
  return (
    <div className={`relay-composer flex-none ${className}`}>
      <WorkingRow className="px-1 pb-2" />
      <div
        className={`relative rounded-[14px] bg-raised border pt-3 pr-3 pb-2 pl-3.5 shadow-md focus-within:border-accent ${dropping ? "border-accent" : "border-separator-strong"}`}
      >
        <QueueStack />
        {count ? (
          <ul
            className="absolute bottom-full inset-x-0 mb-1.5 py-1 rounded-lg bg-bg border border-separator shadow-md overflow-hidden"
            role="listbox"
            aria-label={t(completions.length ? "composer.commands" : "composer.notes")}
          >
            {notes.map((path, i) =>
              completions.length ? null : (
                <li
                  key={path}
                  className={`flex items-baseline gap-2 px-3 py-1.5 text-sm cursor-default ${i === current ? "bg-fill" : ""}`}
                  role="option"
                  aria-selected={i === current}
                  onMouseDown={e => e.preventDefault()}
                  onClick={() => void take(path)}
                  onMouseEnter={() => setPicked(i)}
                >
                  <span className="font-medium whitespace-nowrap">{noteLabel(path)}</span>
                  <span className="text-secondary truncate">{path.split("/").slice(0, -1).join("/")}</span>
                </li>
              ),
            )}
            {completions.map((command, i) => (
              <li
                key={command.name}
                className={`flex items-baseline gap-2 px-3 py-1.5 text-sm cursor-default ${i === current ? "bg-fill" : ""}`}
                role="option"
                aria-selected={i === current}
                onMouseDown={e => e.preventDefault()}
                onClick={() => complete(command)}
                onMouseEnter={() => setPicked(i)}
              >
                <span className="font-medium whitespace-nowrap">/{command.name}</span>
                {command.argumentHint ? (
                  <span className="text-secondary whitespace-nowrap">{command.argumentHint}</span>
                ) : null}
                <span className="text-secondary truncate">{command.description}</span>
              </li>
            ))}
          </ul>
        ) : null}
        {dictation === "offer" || dictation === "downloading" || dictationError ? (
          <div className="flex items-center gap-2 mb-2 text-xs text-secondary">
            <span className="flex-1">
              {dictationError
                ? dictationError === "microphone"
                  ? t("rec.micOff")
                  : t(dictationError === "silent" ? "composer.dictationSilent" : "composer.dictationFailed", {
                      error: dictationError,
                    })
                : dictation === "downloading"
                  ? t("composer.dictationDownloading", { pct: Math.round(progress * 100) })
                  : t("composer.dictationModel")}
            </span>
            {dictation === "offer" ? (
              <button className="text-accent bg-transparent border-0 p-0" onClick={downloadModel}>
                {t("composer.dictationDownload")}
              </button>
            ) : null}
            {dictation !== "downloading" ? (
              <button
                className="grid place-items-center size-5 rounded border-0 bg-transparent text-secondary hover:bg-fill-2"
                aria-label={t("nav.close")}
                onClick={() => {
                  dismissDictationError();
                  cancelDictation();
                  dropSpot();
                }}
              >
                <Icon name="close" className="glyph size-3" />
              </button>
            ) : null}
          </div>
        ) : null}
        {attached.length ? (
          <ImageThumbs
            className="mb-2"
            urls={attached.map(image => image.url)}
            onRemove={i => {
              unattach(i);
              field.current?.focus();
            }}
          />
        ) : null}
        {files.length ? (
          <FileChips
            className="mb-2"
            paths={files}
            onRemove={i => {
              unattachFile(i);
              field.current?.focus();
            }}
          />
        ) : null}
        <textarea
          ref={el => {
            field.current = el;
            fieldMounted(el);
          }}
          rows={1}
          value={typed}
          placeholder={suggestion || placeholder}
          onKeyDown={onKeyDown}
          onSelect={e => setCaret(e.currentTarget.selectionStart)}
          onChange={e => {
            setDismissed("");
            setCaret(e.target.selectionStart);
            setTyped(e.target.value);
            setPicked(0);
          }}
          onPaste={e => onPasteFiles(e, attach, attachPaths)}
        ></textarea>
        <div className="flex flex-wrap items-center gap-x-0.5 gap-y-1 mt-2 -ml-1.5 text-secondary">
          {/* the + opens the file dialog; what it picks joins what is pasted or dropped, by its path */}
          <button
            className="grid place-items-center size-7 rounded-[7px] border-0 bg-transparent text-secondary hover:bg-fill-2 hover:text-label"
            title={t("composer.attach")}
            aria-label={t("composer.attach")}
            onClick={() => pickAndAttach().then(() => field.current?.focus())}
          >
            <Icon name="add" className="glyph size-4" />
          </button>
          {/* with one agent there is nothing to pick */}
          {view.agents.length > 1 && !isTerminal(selected) && !agentFixed && !workerPage ? (
            <>
              {/* another vault than the main one runs Claude Code or Codex only (FENCED_AGENTS) */}
              <PickMenu
                pill
                options={view.agents.map(option => ({
                  ...option,
                  icon: glyphOf(option.id),
                  disabled: !!inShared && !FENCED_AGENTS.includes(option.id),
                }))}
                value={view.agentId}
                label={t("composer.agent")}
                title={inShared ? t("composer.agentSharedVault") : t("composer.agent")}
                onPick={setAgent}
              />
              {inOrchestrator && !workers ? null : <span className="w-px h-3.5 bg-separator-strong mx-1"></span>}
            </>
          ) : null}
          {workers ? (
            <>
              <span className="pl-1.5 text-xs text-tertiary whitespace-nowrap">{t("composer.workersOn")}</span>
              <PickMenu
                options={[
                  { id: "", name: t("composer.thisMac") },
                  ...workers.list.map(option => ({
                    id: option.id,
                    name: option.name,
                    // only Claude Code runs workers there (relay-server orch.rs)
                    disabled: !option.online || !option.runs.includes("claude"),
                  })),
                ]}
                value={workers.value}
                label={t("composer.workersOn")}
                title={t("composer.workersOnHelp")}
                onPick={setWorkersOn}
              />
            </>
          ) : null}
          {hasChat && !agentFixed && !inOrchestrator && !isTerminal(selected) && vaults.list.length ? (
            <>
              {/* before the first message: the vault it runs in, fixed for a project's conversation */}
              <Icon name="folder" className="glyph size-3.5 ml-1 text-tertiary" />
              <PickMenu
                options={vaults.list.map(option => ({
                  id: option.folder,
                  name: option.main ? t("composer.yourVault") : option.name,
                }))}
                value={vaults.value}
                label={t("composer.vault")}
                title={t(vaults.fixed ? "composer.vaultProject" : "composer.vaultPick")}
                disabled={vaults.fixed}
                onPick={setVault}
              />
              <span className="w-px h-3.5 bg-separator-strong mx-1"></span>
            </>
          ) : hasChat && inShared ? (
            <>
              {/* started in another vault than the main one: it runs there and stays there, no pick */}
              <span
                className="px-1.5 py-0.5 rounded-md bg-fill-2 text-xs text-secondary whitespace-nowrap"
                title={t("composer.vaultHelp")}
              >
                {`${t("composer.vault")}: ${inShared}`}
              </span>
              <span className="w-px h-3.5 bg-separator-strong mx-1"></span>
            </>
          ) : null}
          {/* another vault than the main one runs on this Mac: a machine has the main vault's mirror only */}
          {hasChat && !inShared && where.value !== null ? (
            <>
              {/* before the first message: where it starts. After it: where it runs, and another pick moves it */}
              <PickMenu
                options={[
                  { id: "", name: t("composer.thisMac"), disabled: where.started && !!where.why },
                  ...where.list.map(option => ({
                    id: option.id,
                    name: option.name,
                    icon: (
                      <span
                        className={`size-1.5 rounded-full flex-none ${option.online && option.runs.includes(where.agent) ? "bg-ok" : "bg-late"}`}
                        title={
                          option.online && !where.why && !option.runs.includes(where.agent)
                            ? t("composer.machineNoAgent", { agent: agent?.name ?? "" })
                            : t(option.online ? "composer.available" : "composer.unavailable")
                        }
                      ></span>
                    ),
                    disabled: !!where.why || !option.online || !option.runs.includes(where.agent),
                  })),
                ]}
                value={where.value}
                label={t("composer.runOn")}
                title={where.why ? t(where.why) : t(where.started ? "composer.moveHelp" : "composer.runOn")}
                disabled={where.started && (busy || moving)}
                onPick={async id => {
                  if (!where.started) return setMachine(id);
                  setMoving(true);
                  await moveConversation(id);
                  setMoving(false);
                }}
              />
              {repoChip}
              <span className="w-px h-3.5 bg-separator-strong mx-1"></span>
            </>
          ) : machine ? (
            <>
              <span className="px-1.5 text-xs text-secondary whitespace-nowrap" title={t("composer.onMachineHelp")}>
                {t("composer.onMachine", { name: machine })}
              </span>
              {repoChip}
              <span className="w-px h-3.5 bg-separator-strong mx-1"></span>
            </>
          ) : null}
          {phoneShared ? (
            <>
              <span
                className="flex items-center gap-1 px-1.5 text-xs text-secondary whitespace-nowrap"
                title={t("composer.phoneSharedHelp")}
              >
                <Icon name="link" className="glyph size-3" />
                {t("composer.phoneShared")}
              </span>
              <span className="w-px h-3.5 bg-separator-strong mx-1"></span>
            </>
          ) : null}
          {inOrchestrator ? null : pick("model", true)}
          {inOrchestrator ? null : pick("effort", showEffort)}
          <ContextUse />
          {/* a narrow column wraps the pickers; the mic and send stay together on the right */}
          <span className="ml-auto flex items-center">
            {/* this conversation's own account and limit rule, for an agent with more than one login */}
            {!inOrchestrator &&
            !view.terminal &&
            view.agent?.caps.switches &&
            accountsOf(config ?? {}).accounts.length ? (
              <ConversationMenu chatKey={selected} onMachine={!!machine || !!where.value} />
            ) : null}
            {/* dictates, or stops dictating; the ring grows with the voice */}
            {voiceOn ? (
              <button
                className={`grid place-items-center size-7 mr-1 rounded-full border-0 ${dictation === "recording" ? "bg-late text-on-accent" : "bg-transparent text-secondary hover:bg-fill-2 hover:text-label"}`}
                style={
                  dictation === "recording"
                    ? { boxShadow: `0 0 0 ${Math.round(level * 6)}px var(--color-fill-2)` }
                    : undefined
                }
                title={t(
                  dictation === "recording"
                    ? "composer.dictateStop"
                    : dictation === "transcribing"
                      ? "composer.transcribing"
                      : "composer.dictate",
                  { key: shortcutLabel(shortcut) },
                )}
                aria-label={t(dictation === "recording" ? "composer.dictateStop" : "composer.dictate", {
                  key: shortcutLabel(shortcut),
                })}
                disabled={dictation === "transcribing" || dictation === "downloading"}
                onClick={toggleDictation}
              >
                <Icon name="mic" className={`glyph size-4 ${dictation === "transcribing" ? "animate-pulse" : ""}`} />
              </button>
            ) : null}
            {/* only sends: while a turn runs the message is queued, and Stop is on the working line above */}
            <button
              className="grid place-items-center size-7 rounded-full border-0 bg-accent hover:bg-accent-hover text-on-accent disabled:opacity-40 disabled:hover:bg-accent"
              aria-label={t("composer.send")}
              disabled={!typed.trim() && !attached.length && !files.length}
              onClick={() => sendMsg()}
            >
              <Icon name="send" className="glyph size-3.75 stroke-2" />
            </button>
          </span>
        </div>
      </div>
    </div>
  );
}
