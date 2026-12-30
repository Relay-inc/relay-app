import type { Listed, Trigger } from "../domain/automations/types";
import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Detected } from "../domain/cloudbuild/rules";
import type { AnswerMode, ConversationAnswers, ConversationPin, RunsOn } from "../domain/settings/accounts";
import type { FilingItem, InboxNote } from "../domain/inbox/rules";
import { emitTo, listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrent, onOpenUrl } from "@tauri-apps/plugin-deep-link";
import type { AgentEvent, AgentsStatus, Decision } from "../domain/agents/types";
import type { McpOp, McpServer } from "../domain/agents/mcp";
import type { SlashCommand } from "../domain/conversations/commands";
import type { Skill } from "../domain/agents/types";
import type { PluginLists, PluginOp } from "../domain/agents/plugins";
import type { Related } from "../domain/related/rules";
import type { Registry } from "../domain/types/registry";
import type { CommentThread, Member } from "../domain/workspace/comments";
import type { Change, Merge } from "../domain/workspace/changes";
import type { TidyMove, TidyPlan } from "../domain/workspace/tidy";
import type { GitRepo } from "../domain/git/git";
import type { CommitFile, GitCommit } from "../domain/git/graph";
import type { FileEntry, FileRoot } from "../domain/files/files";
import type { AgentUpdate, UpdateProgress, UpdatesStatus } from "../domain/settings/updates";
import type {
  AgentSession,
  Pending,
  Retry,
  RetryEvent,
  SessionOf,
  Sub,
  Transcript,
} from "../domain/conversations/types";
import type {
  ActionConfig,
  OrgConvertCheck,
  TeamServerInfo,
  ServerAgentUpdate,
  ServerLoginStatus,
  ServerTarget,
  VaultSync,
  ActionEntry,
  DeviceCode,
  Machine,
  MachineChoice,
  MachineGithub,
  MachineRepo,
  MachineStatus,
  MirrorProgress,
  MirrorStatus,
  ServerSetup,
  HostStatus,
  PhonePairing,
  MailAcct,
  Settings,
  SlackPerson,
  SharedInfo,
  SharedInvite,
  SharedRole,
  TeamMe,
  TeamSso,
  SharedStatus,
} from "../domain/settings/types";
import type {
  ExtraVault,
  IconKind,
  ProjectIcon,
  Snapshot,
  VaultMap,
  VaultNotes,
  VaultStatus,
} from "../domain/workspace/types";
import type { Mail, MailBody } from "../domain/mail/types";
import type { Meeting, Meetings } from "../domain/calendar/types";
import type { PrDetail, PRs } from "../domain/pull-requests/types";
import type { NotesGraph, Touch } from "../domain/graph/types";
import type { LinkedNote } from "../domain/workspace/linked";
import type { Row as CollectionRow } from "../domain/collections/rules";
import type { RailData } from "../domain/workspace/rail";
import type { AllTokens, ProvLimits } from "../domain/usage/types";
import type { OrchEvent, Worker } from "../domain/orchestrator/types";
import type { PipelineRepo, PipeToolCall, PrStatus, Ticket } from "../domain/pipeline/types";
import type { RelayCall } from "../domain/conversations/relay";
import type { SpeechModelInfo } from "../domain/settings/voice";
import type { Recording } from "../domain/calendar/rules";
import type { Plugin, PluginTest, PluginViewInfo, ToolResult } from "../domain/plugins/types";

// Every Tauri command the webview calls and every event it listens to, one typed function each (src-tauri/src/lib.rs
// has the other half). Nothing else in the app calls `invoke` or `listen`. The arguments are the backend's, unchanged.

/** An event the backend sends to one Relay window (the menu, a banner's click): a plain `listen` hears what is sent to
 *  any window, this only what is sent to this one or to all (src-tauri/src/windows.rs). */
const listenHere: typeof listen = (event, handler) => getCurrentWebview().listen(event, handler);

// ---------- files attached by their path (src-tauri/src/files.rs)
/** The files picked in the open dialog, as paths. */
export const pickFiles = () => invoke<string[]>("pick_files");
/** A picture at a path as [media type, base64], to send it inline. */
export const readImage = (path: string) => invoke<[string, string]>("read_image", { path });
/** A conversation's file (`path` on the agent's machine) as a path on this device: the same path for a conversation on
 *  this Mac, else a copy fetched through the server into the app's cache. Rejects with "offline", "too big",
 *  "not found" or another reason. */
export const fileFetch = (project: string, path: string) => invoke<string>("file_fetch", { project, path });
/** An attached file in its default app, or shown in Finder (`reveal`). Rejects when it is gone. */
export const openFile = (path: string, reveal: boolean) => invoke("open_file", { path, reveal });
/** The files copied in Finder, as paths: empty when the clipboard holds none. */
export const pastedFiles = () => invoke<string[]>("pasted_files");
/** Text on the clipboard, written by the app (the webview's clipboard API is refused now and then). */
export const copyText = (text: string) => invoke("copy_text", { text });
/** Files dragged over the window from Finder: `over` while they hover, then the dropped paths. */
export const onFileDrop = (
  handler: (event: { over: boolean; paths?: string[]; at?: { x: number; y: number } }) => void,
) =>
  getCurrentWebview().onDragDropEvent(e => {
    const { type } = e.payload;
    if (type === "leave") return handler({ over: false });
    // where the pointer is, in the page's own pixels (Tauri gives physical ones)
    const ratio = window.devicePixelRatio || 1;
    const at = { x: e.payload.position.x / ratio, y: e.payload.position.y / ratio };
    if (type === "enter" || type === "over") handler({ over: true, at });
    else handler({ over: false, paths: e.payload.paths, at });
  });

// ---------- settings, language, windows
export const getSettings = () => invoke<Settings>("get_settings");
/** `settings` was made from `base`: only what differs between the two is saved, on top of the newest settings. */
export const setSettings = (settings: Settings, base: Settings) => invoke<Settings>("set_settings", { settings, base });
/** The language from the settings ("system" or a code), resolved by the backend: the first macOS preferred language the
 * app has. Not navigator.language: WKWebView derives it from the bundle's localizations, not the macOS language list. */
export const uiLang = () => invoke<string>("ui_lang");
/** The macOS locale in the UI language (nl-BE for nl), for dates and sorting. */
export const uiLocale = () => invoke<string>("ui_locale");
export const openSettingsWindow = (tab?: string) => invoke("open_settings_window", tab ? { tab } : {});
/** Another Relay window (Ctrl-N on Windows, macOS has it in the menu bar). */
export const newWindow = () => invoke("new_window");
/** Relay's updates (src-tauri/src/updater.rs): the last check's answer, a new check, and installing what it found
 *  (restarts the app). */
export const updatesStatus = () => invoke<UpdatesStatus>("updates_status");
export const updatesCheck = () => invoke<UpdatesStatus>("updates_check");
export const updatesInstall = () => invoke("updates_install");
/** The agent CLIs' installed and latest versions, and updating one. */
export const agentUpdates = () => invoke<AgentUpdate[]>("agent_updates");
export const agentUpdate = (id: string) => invoke("agent_update", { id });
/** A web or mail link in the default browser or mail app: a webview window cannot open them itself. */
export const openUrl = (url: string) => invoke("plugin:opener|open_url", { url });
/** A banner; a click opens `key` (src-tauri/src/notify.rs). A newer banner replaces the one in its `slot`, the key
 *  when left out. */
export const notify = (key: string, title: string, body: string, slot?: string) =>
  invoke("notify", { key, title, body, ...(slot ? { slot } : {}) });

/** The record nudge (src-tauri/src/notify.rs): shown with a meeting that started without a recording, null hides it. */
export type Nudge = { id: string; title: string; time: string };
export const recordNudge = (meeting: Nudge | null) => invoke("record_nudge", { meeting });
export const recordNudgeNow = () => invoke<Nudge | null>("record_nudge_now");
export const onRecordNudge = (cb: (meeting: Nudge) => void) => listen<Nudge>("record-nudge", e => cb(e.payload));
/** Record or Skip in the nudge, to the main window, which keeps the recording. */
export const answerRecordNudge = (id: string, record: boolean) => emitTo("main", "record-nudge-answer", { id, record });
export const onRecordNudgeAnswer = (cb: (answer: { id: string; record: boolean }) => void) =>
  listen<{ id: string; record: boolean }>("record-nudge-answer", e => cb(e.payload));

// ---------- the vault
export const vaultStatus = () => invoke<VaultStatus>("vault_status");
export const extraVaultsStatus = () => invoke<ExtraVault[]>("extra_vaults_status");
export const snapshot = () => invoke<Snapshot>("snapshot");
export const vaultNotes = () => invoke<VaultNotes>("vault_notes");
/** The path of the meeting note whose `event:` is `event`, among the notes of `day` (YYYY-MM-DD); null when none. */
export const noteByEvent = (day: string, event: string) => invoke<string | null>("note_by_event", { day, event });
/** The folder a new note of `kind` for `day` (YYYY-MM-DD) goes into, relative to the vault (made when missing). */
export const noteHome = (kind: "meeting", day: string) => invoke<string>("note_home", { kind, day });
export const readNote = (target: string) => invoke<unknown>("read_note", { target });
/** Writes a page over its note; rejects with "changed" when the file is no longer the text with hash `expect`, unless
 *  `force`. Resolves to the new text's hash. */
/** A note changed outside Relay: in a shared workspace, a document's file change becomes an edit of the document. */
export const sharedDocAbsorb = (path: string, by: string) => invoke<void>("shared_doc_absorb", { path, by });
/** A page's note as a shared document: its id, everything this Mac has of it (Yjs v1, base64), this device and the name
 *  its cursor shows; null when the note is no document (it is saved as a file). */
export type SharedDoc = { vault: string; doc: string; state: string; me: string; name: string };
/** A version in a page's history: a document's session (`added`/`removed` lines against the one before) or a commit. */
export type PageVersion = {
  key: string;
  author: string;
  by?: string[];
  at: number;
  text: string;
  added?: number;
  removed?: number;
};
export type PageHistory = { kind: "doc" | "git" | "none"; versions: PageVersion[] };
export const pageHistory = (path: string) => invoke<PageHistory>("page_history", { path });
export const pageRestore = (path: string, text: string) => invoke<void>("page_restore", { path, text });
/** A page's comment threads (ticket 11): "doc" a shared document's (`doc` its id, every member's), "file" this Mac's. */
export type PageComments = { kind: "doc" | "file"; doc?: string; members?: Member[]; threads: CommentThread[] };
export const pageComments = (path: string) => invoke<PageComments>("page_comments", { path });
/** A comment, reply, resolve, reopen or delete on a page; `on` the thread, `quote` and `anchor` for a new comment. */
export const pageComment = (
  path: string,
  kind: string,
  on: string,
  text: string,
  quote: string,
  anchor: unknown,
  mentions: string[],
) => invoke<string>("page_comment", { path, kind, on, text, quote, anchor, mentions });
/** A team workspace's Inbox (ticket 12): its open threads that mention you or are on a page you edited, with their page. */
export type InboxItem = { page: string; thread: CommentThread };
export const workspaceInbox = (folder: string) => invoke<InboxItem[]>("workspace_inbox", { folder });
export const sharedDocOpen = (path: string) => invoke<SharedDoc | null>("shared_doc_open", { path });
/** An edit made in a page's editor (Yjs v1 update, base64): into the document and sent. */
export const sharedDocEdit = (path: string, doc: string, update: string) =>
  invoke<void>("shared_doc_edit", { path, doc, update });
/** This Mac's cursor on a document's page (JSON), to the other members. */
export const sharedAwareness = (path: string, doc: string, body: string) =>
  invoke<void>("shared_awareness", { path, doc, body });
/** An update to a document this Mac's editor did not make: another member's, or its file's change taken in. */
export const onSharedDoc = (handler: (change: { vault: string; id: string; update: string }) => void) =>
  listen<{ vault: string; id: string; update: string }>("shared-doc", e => handler(e.payload));
/** Another member's cursor on a document's page. */
export const onSharedAwareness = (
  handler: (cursor: { vault: string; doc: string; from: string; body: string }) => void,
) => listen<{ vault: string; doc: string; from: string; body: string }>("shared-awareness", e => handler(e.payload));
export const writeNote = (target: string, text: string, expect: string, force: boolean) =>
  invoke<{ hash: string }>("write_note", { target, text, expect, force });
/** The values a frontmatter key has across a workspace folder's notes, most used first. */
/** The Pages tab's file operations: paths absolute, answers relative to the workspace. */
export const createNote = (parent: string, name: string, folder: boolean) =>
  invoke<string>("create_note", { parent, name, folder });
/** What a page's embeds are (src-tauri/src/attach.rs `info`): one answer per target, in order. */
export type EmbedInfo = {
  target: string;
  missing?: boolean;
  path?: string; // absolute
  rel?: string; // in the workspace
  kind?: "image" | "pdf" | "audio" | "note" | "base" | "file";
  size?: number;
  pages?: number | null;
  thumb?: string | null; // a PDF's first page, as a data URL
  text?: string; // a note's or a base's text
};
export const embedInfo = (page: string, targets: string[]) => invoke<EmbedInfo[]>("embed_info", { page, targets });
/** One file's answer when it was added to a page: where it is and what to embed it by, or too large (not copied). */
export type Attached = { path: string; link: string } | { tooLarge: true; name: string; size: number };
/** Files at paths (dropped, copied in Finder, picked) copied into the page's attachments folder. */
export const attachCopy = (page: string, paths: string[]) => invoke<Attached[]>("attach_copy", { page, paths });
/** A pasted file's bytes (base64) saved under `name` in the page's attachments folder. */
export const attachSave = (page: string, name: string, data: string) =>
  invoke<Attached>("attach_save", { page, name, data });
/** The folder, in the page's workspace, a file added to it is copied to ("Attachments/2026"). */
export const attachDest = (page: string) => invoke<string>("attach_dest", { page });
/** A workspace file as an address the webview loads (the `relay-file` scheme of attach.rs, not file://). */
export const fileUrl = (path: string) => convertFileSrc(path, "relay-file");
export const freePageName = (parent: string, name: string) => invoke<string>("free_page_name", { parent, name });
export const duplicateNote = (target: string) => invoke<string>("duplicate_note", { target });
export const movePath = (from: string, to: string, dry: boolean) =>
  invoke<{ links: number; notes: number; path: string }>("move_path", { from, to, dry });
export const trashPath = (target: string) =>
  invoke<{ root: string; trash: string; path: string }>("trash_path", { target });
export const restorePath = (root: string, trash: string, path: string) => invoke("restore_path", { root, trash, path });
export const createContext = (workspace: string, name: string) => invoke<string>("create_context", { workspace, name });
export const createProject = (workspace: string, context: string, name: string, kind: string, status: string) =>
  invoke<string>("create_project", { workspace, context, name, kind, status });
export const projectKinds = (workspace: string) => invoke<string[]>("project_kinds", { workspace });
export const setProjectState = (workspace: string, name: string, status: string) =>
  invoke("set_project_state", { workspace, name, status });
/** Without `row`: a project's row out of work-state, returned; with it: that row back in `context`. */
export const projectRow = (workspace: string, name: string, context: string, row: string | null) =>
  invoke<string | null>("project_row", { workspace, name, context, row });
/** A finding of the workspace check (vaultcheck.rs): `kind` what, `context` and `path` where, `paths` the notes (or
 *  for `card_fields` the fields) it is about, `fix` whether Repair puts it right. */
export type VaultFinding = { id: string; kind: string; context: string; path: string; paths: string[]; fix: boolean };
export const vaultCheck = (workspace: string) => invoke<VaultFinding[]>("vault_check", { workspace });
/** The garden (vaultcheck.rs): where the notes decay, in the same shape. */
export const vaultGarden = (workspace: string) => invoke<VaultFinding[]>("vault_garden", { workspace });
/** Claude does `action` (properties or about) on these notes in the background, as one entry of the Changes feed. */
export const gardenAsk = (workspace: string, action: string, paths: string[]) =>
  invoke("garden_ask", { workspace, action, paths });
/** A meeting's project picked: its `about:` set to a link to `project`. */
export const gardenAbout = (workspace: string, path: string, project: string) =>
  invoke("garden_about", { workspace, path, project });
/** What a repair would write (vaultcheck.rs `Change`): `key` the field with its `old` and `new` value; without one, `new`
 *  is the context whose table work-state gets, or empty for a new file. */
export type VaultChange = { path: string; key: string; old: string; new: string };
export const vaultRepairPreview = (workspace: string, ids: string[]) =>
  invoke<VaultChange[]>("vault_repair_preview", { workspace, ids });
/** Writes it; `tidyUndo` puts the last run back. */
export const vaultRepair = (workspace: string, ids: string[]) => invoke<number>("vault_repair", { workspace, ids });
/** Tidy structure (tidy.rs): every note outside the home of its `type:` and where it goes, with the links the move
 *  rewrites (`links` in `notes` notes) and how many notes of a type with a home already `stay`. */
export type { TidyMove, TidyPlan };
export const tidyPreview = (workspace: string) => invoke<TidyPlan>("tidy_preview", { workspace });
/** Moves them all as one run (an admin's, in a shared workspace); `tidyUndo` puts the last run back. */
export const tidyApply = (workspace: string) => invoke<TidyPlan>("tidy_apply", { workspace });
export const tidyUndo = (workspace: string) => invoke<number>("tidy_undo", { workspace });
export const propertyValues = (folder: string, key: string) => invoke<string[]>("property_values", { folder, key });
export const pickFolder = () => invoke<string | null>("pick_folder");
export const pickPath = (folder: boolean, start: string, extensions?: string[]) =>
  invoke<string | null>("pick_path", { folder, start, extensions });
export const detectVault = (path: string) => invoke<VaultStatus>("detect_vault", { path });
export const checkVault = (path: string, map: VaultMap) => invoke<VaultStatus>("check_vault", { path, map });
/** The starter vault copied to ~/Relay (kept when it is already there), with its status. */
export const createDefaultVault = () => invoke<VaultStatus>("create_default_vault");
export const projectIcons = () => invoke<Record<string, ProjectIcon>>("project_icons");
export const setProjectIcon = (project: string, kind: IconKind, value: string) =>
  invoke("set_project_icon", { project, kind, value });
export const favicons = (projects: { name: string; aliases: string[] }[]) =>
  invoke<Record<string, { site: string; data: string | null }>>("favicons", { projects });
export const findIconSites = (projects: { name: string; context: string; summary: string }[]) =>
  invoke<Record<string, string>>("find_icon_sites", { projects });
/** Write what a closed conversation leaves for the vault, straight in (lib.rs capture_vault). */
export const captureVault = (key: string, title: string) => invoke<void>("capture_vault", { key, title });
/** Claude does one job on a note in the background (`action`: summarise, next-steps, link, properties, split; a
 *  `selection` limits it to that text). What it wrote lands in the Changes feed (lib.rs page_action). */
export const pageAction = (workspace: string, path: string, action: string, selection: string | null) =>
  invoke<void>("page_action", { workspace, path, action, selection });
/** The Changes feed of a workspace: what Relay-run Claude jobs of this Mac wrote, newest first (changes.rs). */
export const changesList = (workspace: string) => invoke<Change[]>("changes_list", { workspace });
/** Notes the app wrote itself (a meeting's prep or wrap-up) as one entry of the Changes feed (`path` relative to the main vault). */
export const changeRecord = (
  source: string,
  subject: string,
  reason: string,
  files: { path: string; before: string | null; after: string | null }[],
) => invoke<void>("change_record", { source, subject, reason, files });
/** A note of a change (every open one without `path`) marked as read. */
export const changeKeep = (workspace: string, id: string, path: string | null) =>
  invoke<void>("change_keep", { workspace, id, path });
/** Undo one note of a change. `merge` false: it is back as it was. Else the note changed since: the three texts, nothing written. */
export const changeUndo = (workspace: string, id: string, path: string) =>
  invoke<{ merge: false } | ({ merge: true } & Merge)>("change_undo", { workspace, id, path });
/** Write a merge, only while the note still is `expect` (null: still missing). */
export const changeResolve = (workspace: string, id: string, path: string, expect: string | null, text: string) =>
  invoke<void>("change_resolve", { workspace, id, path, expect, text });
export const onChangesChanged = (handler: () => void) => listen("changes-changed", () => handler());
export const projectRepos = () => invoke<Record<string, string[]>>("project_repos");
export const setProjectRepos = (project: string, repos: string[]) => invoke("set_project_repos", { project, repos });
/** What moving or copying a project to another workspace takes along (src-tauri migrate.rs), or, without `dry`, done. */
export type MigratePlan = {
  files: string[]; // the notes as they land in the target workspace
  scratch: number;
  skipped: string[]; // left behind: links, and what a team workspace does not take
  conflicts: string[]; // in the way in the target: nothing is written while there are any
  row: boolean; // a work-state row or card goes along
  card: boolean; // the target keeps its projects as cards
  icon: boolean;
  repos: number;
  contexts: string[];
  context: string;
  team: boolean;
  key: string; // the project's key in the target workspace
  /** on a move, each started conversation: whether it goes along, else why not ("provider", "mail", "elsewhere") */
  chats: { key: string; title: string; moves: boolean; why: string }[];
};
export const migrateProject = (
  project: string,
  to: string,
  context: string,
  mode: "move" | "copy",
  dry: boolean,
  chats: { key: string; title: string; mail: boolean }[],
) => invoke<MigratePlan>("migrate_project", { project, to, context, mode, dry, chats });
/** One conversation to the workspace `to` with its transcript (src-tauri `move_chat_workspace`). */
export const moveChatWorkspace = (key: string, title: string, mail: boolean, to: string) =>
  invoke("move_chat_workspace", { key, title, mail, to });
/** A page Claude Code published as an Artifact, from its file (the `relay-artifact` scheme of artifact.rs): each part
 *  of the path its own segment, so the page's relative links reach the files beside it. */
export const artifactSrc = (path: string, theme: "light" | "dark" | "system") =>
  convertFileSrc("", "relay-artifact") +
  path.replace(/^\/+/, "").split("/").map(encodeURIComponent).join("/") +
  `?theme=${theme}`;
/** The Artifact drawer's native claude.ai webview (design.rs), placed by the drawer's bounds in logical px. */
export const designShow = (url: string, r: DOMRect) =>
  invoke("design_show", { url, x: r.x, y: r.y, w: r.width, h: r.height });
export const designBounds = (r: DOMRect) => invoke("design_bounds", { x: r.x, y: r.y, w: r.width, h: r.height });
export const designHide = () => invoke("design_hide");
/** A GitHub repo no project has, an answered "not now": no conversation asks about it again. */
export const ignoreRepo = (repo: string) => invoke("ignore_repo", { repo });
export const reminder = (action: "done" | "push", id: string, date: string | null) =>
  invoke("reminder", { action, id, date });
export const reminderAdd = (text: string, date: string, project: string | null, repeat: string | null) =>
  invoke("reminder_add", { text, date, project, repeat });

// ---------- agents and conversations
export const agentsStatus = () => invoke<AgentsStatus>("agents_status");
/** The next message moves the conversation to its pinned account. */
export const conversationPin = (key: string) => invoke<ConversationPin>("conversation_pin", { key });
export const setConversationPin = (key: string, pin: ConversationPin) =>
  invoke<void>("set_conversation_pin", { key, pin });
export const conversationAccount = (key: string) => invoke<RunsOn>("conversation_account", { key });
/** How the conversation answers its own questions, kept by its host: set only while it runs. */
export const conversationAnswers = (key: string) => invoke<ConversationAnswers>("conversation_answers", { key });
export const setConversationAnswers = (key: string, mode: AnswerMode) =>
  invoke<void>("set_conversation_answers", { key, mode });
/** A provider's slash commands and skills for the current vault. */
export const agentCommands = (provider: string) => invoke<SlashCommand[]>("agent_commands", { provider });
/** One action on a provider's MCP servers in the vault (`caps.mcp`): the servers after it. A sign-in answers when done. */
export const agentMcp = (provider: string, op: McpOp) => invoke<McpServer[]>("agent_mcp", { provider, op });
/** A provider's skills for the current vault, each with where it comes from. */
export const agentSkills = (provider: string) => invoke<Skill[]>("agent_skills", { provider });
/** One action on a provider's plugins and marketplaces (`claude plugin`), answered with the lists after it. A change
 *  also reaches the running conversations (reload). Rejects with the CLI's own sentence. */
export const agentPlugins = (provider: string, op: PluginOp) => invoke<PluginLists>("agent_plugins", { provider, op });
/** A running conversation picks up changed skills and plugins; false when none runs. The answer comes as a `reload` event. */
export const agentReload = (project: string) => invoke<boolean>("agent_reload", { project });
/** Every conversation key the backend has a session for (older versions' keys too). */
export const chats = () => invoke<string[]>("chats");
/** Sign the conversation's agent in on this Mac: resolves once the login in the browser is done. */
export const agentLogin = (key: string) => invoke("agent_login", { key });
/** For each of these conversations with a Claude session, the project its first message names. */
export const chatProjects = (keys: string[]) => invoke<Record<string, string>>("chat_projects", { keys });
export const chatProviders = () => invoke<Record<string, string>>("chat_providers");
type SendArgs = {
  project: string;
  text: string;
  images: { media_type: string; data: string }[];
  name: string;
  fork: string | null;
  mail: boolean;
  model: string;
  effort: string;
  provider: string;
  machine: string | null; // where a new conversation runs: "" this Mac, a machine id, null the default
  /** The project to tell the agent about; the backend puts the project line in front of `text`. */
  told: string | null;
  /** The conversation's project, sent on every message. */
  about: string | null;
  context: string | null;
  /** The vault folder picked for a general conversation, null for the main one. The backend checks it is a vault here. */
  vault: string | null;
};
export const send = (args: SendArgs) => invoke("send", args);
/** `/btw`: a side question for a conversation; the answer comes back as a `side_answer` event with `id`. `history`: the
 *  earlier question and response pairs of the aside. The other arguments are those of `send`. */
export const sideQuestion = (
  args: Pick<SendArgs, "project" | "name" | "model" | "effort" | "provider" | "machine" | "about" | "vault"> & {
    question: string;
    id: string;
    history: { question: string; response: string }[];
  },
) => invoke("side_question", args);
export const stop = (project: string) => invoke("stop", { project });
/** Stop a background task of the conversation, or ask what it printed (it comes back as the agent event `task_output`). */
export const taskStop = (project: string, task: string) => invoke("task_stop", { project, task });
export const taskOutput = (project: string, task: string) => invoke("task_output", { project, task });
/** Remote Control: continue a running conversation from claude.ai or the phone (`on`), or stop that. The answer
 *  comes as an agent event of type `remote`. Rejects when the conversation has no running process. */
export const remoteControl = (project: string, on: boolean) => invoke<void>("remote_control", { project, on });
/** Removes the git worktrees a conversation made; the ones with work git would lose stay. */
export const dropWorktrees = (project: string) =>
  invoke<{ removed: number; kept: number }>("drop_worktrees", { project });
/** Conversation `to` goes on from `from`: the git worktrees that one made are both theirs, so archiving one keeps them.
 *  Their paths. */
export const shareWorktrees = (from: string, to: string) => invoke<string[]>("share_worktrees", { from, to });
/** Delete's last step, after its Undo: a Claude Code conversation's transcript goes to the Trash. The number of items
 *  moved; 0 for a terminal session, another agent, a work machine or off the Mac, where the transcript stays. */
export const trashConversation = (key: string) => invoke<number>("trash_conversation", { key });
/** What a conversation changed, per repo, from git: the repos of the paths it wrote and the worktrees it made. */
// the Git drawer (src-tauri/src/git.rs): a project's checkouts, open in conversation `key` (its worktrees count too)
export const gitRepos = (key: string, project: string) => invoke<GitRepo[]>("git_repos", { key, project });
export const gitStage = (key: string, project: string, repo: string, paths: string[], on: boolean) =>
  invoke<void>("git_stage", { key, project, repo, paths, on });
export const gitDiscard = (key: string, project: string, repo: string, path: string) =>
  invoke<void>("git_discard", { key, project, repo, path });
export const gitCommit = (key: string, project: string, repo: string, message: string) =>
  invoke<void>("git_commit", { key, project, repo, message });
/** Push the repo's branch, to its upstream or to origin when it has none. */
export const gitPush = (key: string, project: string, repo: string) => invoke<void>("git_push", { key, project, repo });
/** The newest 200 commits of a repo: its branch and upstream, or every branch (`all`). */
export const gitLog = (key: string, project: string, repo: string, all: boolean) =>
  invoke<GitCommit[]>("git_log", { key, project, repo, all });
// the Files drawer (src-tauri/src/explorer.rs): a project's code folders and its vault folder, only inside those
export const fileRoots = (project: string) => invoke<{ vault: string; roots: FileRoot[] }>("file_roots", { project });
export const listDir = (project: string, path: string) => invoke<FileEntry[]>("list_dir", { project, path });
/** A text file, rejected with "binary" for one to open in its own app. */
export const readFileText = (project: string, path: string) => invoke<string>("read_file_text", { project, path });
/** Pull a repo from its upstream, fast-forward only. */
export const gitPull = (key: string, project: string, repo: string) => invoke<void>("git_pull", { key, project, repo });
/** One commit's whole message and its files with their diffs, against its first parent. */
export const gitShow = (key: string, project: string, repo: string, hash: string) =>
  invoke<{ body: string; files: CommitFile[] }>("git_show", { key, project, repo, hash });
export const answer = (id: string, decision: Decision) => invoke("answer", { id, decision });
/** A background or terminal session: hide is the app's own, stop and attach (open in iTerm) go to the backend. */
export const backgroundSession = (action: "stop" | "attach", id: string) => invoke("bg", { action, id });
/** A conversation (`project`: its key) resumed in iTerm; `about` its vault project, null for a general one: a new
 *  conversation runs in that project's vault. */
export const openTerminal = (
  project: string,
  session: string | null,
  name: string,
  about: string | null,
  vault: string | null,
) => invoke("open_terminal", { project, session, name, about, vault });
export const aiTitle = (text: string, provider: string) => invoke<string>("ai_title", { text, provider });
export const agentHistory = (key: string, id: string, from: number) =>
  invoke<Transcript<AgentEvent>>("agent_history", { key, id, from });
export const history = (project: string) => invoke<AgentEvent[]>("history", { project });
/** A transcript by session id from an offset; `provider` for an app conversation's session, none for a terminal one. */
export const historySid = (sid: string, from: number, provider?: string) =>
  invoke<Transcript<AgentEvent>>("history_sid", provider === undefined ? { sid, from } : { sid, from, provider });
/** The conversations whose process the app runs, with the turns each has in flight (0: idle but alive). */
export const running = () => invoke<Record<string, number>>("running");
export const pending = () => invoke<Pending[]>("pending");
export const subagents = (keys: string[]) => invoke<Record<string, Sub[]>>("subagents", { keys });
export const agents = () => invoke<AgentSession[]>("agents");
export const appSids = () => invoke<string[]>("app_sids");
export const appSessions = () => invoke<SessionOf>("app_sessions");
/** When the user wrote in each of these Claude Code sessions on a day (yyyy-mm-dd, local), in ms. */
export const activity = (date: string, sessions: string[]) =>
  invoke<Record<string, number[]>>("activity", { date, sessions });

// ---------- the orchestrator (packages/relay-orch): its coordinator talks through `send` like any conversation
/** Every worker the coordinator started, also the ones made while no page listened. */
export const orchWorkers = () => invoke<Worker[]>("orch_workers");
/** The conversations waiting for a provider limit to reset (src-tauri/src/retry.rs). */
export const retries = () => invoke<Retry[]>("retries");
export const retryCancel = (key: string) => invoke("retry_cancel", { key });
/** Stops a worker; the backend reports its new state as an `orch` event. */
export const orchStop = (key: string) => invoke<boolean>("orch_stop", { key });
/** The board pipeline (orch.rs): a worker on a ticket, a follow-up to one, its PR as gh reads it, and what the pipeline
 *  did on the board for it. */
export const orchDispatchTicket = (a: {
  title: string;
  task: string;
  project: string;
  /** the checkouts the worker gets a worktree of, each with its checks */
  repos: { path: string; checks: string }[];
  base: string;
  /** the branch the PRs go to; empty: `base` */
  into: string;
  ticket: Ticket;
  validate: { checks: string; review: string; rounds: number };
  plan: boolean;
  skill: string;
}) => invoke<Worker>("orch_dispatch_ticket", a);
/** `task`: the worker's brief from now on, for a ticket that changed since it started (its review judges against it).
 *  `read`: up to when (ms) the comments on its PR are in `text`, so the next look takes only later ones */
export const orchMessage = (key: string, text: string, task: string | null = null, read: number | null = null) =>
  invoke<void>("orch_message", { key, text, task, read });
/** Every automation with its project, next run and runs (automations.rs). */
export const automations = () => invoke<Listed[]>("automations");
/** Run now: at once, without the precheck. */
export const automationRun = (id: string) => invoke<void>("automation_run", { id });
/** A trigger's next three runs (ms); rejects with why it is no trigger. */
export const automationNext = (trigger: Trigger) => invoke<number[]>("automation_next", { trigger });
export const orchAnswer = (key: string, answer: string) => invoke<Worker | null>("orch_answer", { key, answer });
export const orchAskReport = (key: string) => invoke<void>("orch_ask_report", { key });
export const orchRestart = (key: string) => invoke<Worker>("orch_restart", { key });
export const orchPr = (key: string) => invoke<PrStatus[]>("orch_pr", { key });
/** The checkouts on this Mac of a project's repos, for its board pipeline; `extra` the ones picked by hand. */
export const pipelineRepos = (project: string, extra: string[]) =>
  invoke<PipelineRepo[]>("pipeline_repos", { project, extra });
export const orchBoard = (key: string, mark: string) => invoke<Worker | null>("orch_board", { key, mark });
/** A ticket a person took to review: the PRs on the worker's branch become its own and its done is on the board, so
 *  the review loop follows them. Null when no repo has a PR on that branch. */
export const orchAdopt = (key: string) => invoke<Worker | null>("orch_adopt", { key });
/** A done whose push failed, pushed once more (orch.rs republish): the worker with its PR, rejects when it failed again. */
export const orchRepublish = (key: string) => invoke<Worker>("orch_republish", { key });
/** The runner's facts after a pass, into the pipeline's conversation as Relay's turn (orch.rs pipe_say). */
export const orchPipeSay = (project: string, text: string) => invoke<void>("orch_pipe_say", { project, text });
/** The orchestrator's conversation starts over, its workers run on (orch.rs forget). */
export const orchReset = () => invoke<void>("orch_reset");
/** A pipeline's conversation starts over, `text` its first turn (orch.rs pipe_reset). */
export const orchPipeReset = (project: string, text: string) => invoke<void>("orch_pipe_reset", { project, text });
/** The answer to what the backend asked this window (windows.rs `ask`): `onPipeTool`, `onRelayCommand`. */
export const windowAnswer = (id: number, ok: boolean, text: string) => invoke<void>("window_answer", { id, ok, text });
/** A pipeline conversation's tool call, for the runner (orch.rs pipe_webview). */
export const onPipeTool = (handler: (call: PipeToolCall) => void) =>
  listenHere<PipeToolCall>("pipe-tool", e => handler(e.payload));
/** An agent's `relay` command this window does (actions.rs in_window). */
export const onRelayCommand = (handler: (call: RelayCall) => void) =>
  listenHere<RelayCall>("relay-command", e => handler(e.payload));

// ---------- work machines (relay-server in the LAN)
/** The machine each conversation runs on, by conversation key. */
export const chatMachines = () => invoke<Record<string, { machine: string; id: string; cwd: string }>>("chat_machines");
/** Moves a conversation, between two turns, to another place: "" this Mac, or a machine id. Back to this Mac, a repo
 *  of the project it is `about` with work not pushed on the machine refuses it (an error starting with "repo-work:"),
 *  until `choice` says to push that work first ("push") or to move anyway ("move"). Background tasks still running
 *  refuse it too (an error starting with "bg-tasks:"), until `stopTasks` says to stop them. */
export const moveConversation = (
  key: string,
  to: string,
  mail: boolean,
  about: string | null,
  choice: "push" | "move" | null = null,
  stopTasks = false,
) => invoke("move_conversation", { key, to, mail, about, choice, stopTasks });
/** Every paired machine as the backend last heard it, no network: for the composer's pick. */
export const machinesList = () => invoke<MachineChoice[]>("machines_list");
/** Pairs with the line `relay-server pair` printed; the backend saves the machine and emits settings-changed. */
export const machinePair = (line: string, name: string, sharedOnly: boolean) =>
  invoke<Machine>("machine_pair", { line, name, sharedOnly });
export const machineStatus = (id: string) => invoke<MachineStatus>("machine_status", { id });
/** A one-time pairing for a phone of this Mac on a machine, valid 10 minutes: the line (with the mirror's key) and a QR (SVG). */
export const machinePairPhone = (id: string) => invoke<PhonePairing>("machine_pair_phone", { id });
/** `/share-phone`: the conversation (and its title for the phone's list) shared with this Mac's phone, or not any more.
 *  Refused for a conversation about a mail, one on a machine and before a phone is added. */
export const phoneShare = (key: string, on: boolean, title: string, mail: boolean) =>
  invoke("phone_share", { key, on, title, mail });
/** The conversations shared with the phone. */
export const phoneShared = () => invoke<string[]>("phone_shared");
/** Whether a phone is paired on any machine: the pipelines are only published to the phone's server then. */
export const phoneWorkWanted = () => invoke<boolean>("phone_work_wanted");
/** The pipelines for the phone (one JSON text, domain/mobile/work.ts), put on every machine a phone is paired on. */
export const phoneWorkPut = (snapshot: string) => invoke<void>("phone_work_put", { snapshot });
/** This Relay's version and the relay-server image that speaks its protocol, for setting up a machine. */
export const serverSetup = () => invoke<ServerSetup>("server_setup");
/** This Mac as a work machine: whether its LaunchAgent and server run. */
export const hostStatus = () => invoke<HostStatus>("host_status");
/** Turns this Mac as a machine on or off, gives the new status. */
export const hostSet = (on: boolean) => invoke<HostStatus>("host_set", { on });
/** A one-time pairing line for another Mac, valid 10 minutes. */
export const hostPair = () => invoke<string>("host_pair");
export const machineForget = (id: string) => invoke("machine_forget", { id });
/** Resolves with the version it went to, or how many conversations work on that Mac: it then waits for `force`. */
export const machineUpdate = (id: string, force: boolean) =>
  invoke<{ version: string } | { busy: number }>("machine_update", { id, force });
/** An organisation's server (team server `fp`): its version for an organisation admin, and updated to this Relay's. */
export const teamServerInfo = (fp: string) => invoke<TeamServerInfo>("team_server_info", { fp });
export const teamServerUpdate = (fp: string) => invoke<{ version: string }>("team_server_update", { fp });
/** An agent on a machine, or on an organisation's server, updated there with its own `update`, or installed. */
export const machineAgentUpdate = (id: string, agent: string) =>
  invoke<ServerAgentUpdate>("machine_agent_update", { id, agent });
/** An agent's login on a server: start gives the sign-in link, and the code to enter there when its page asks for one;
 *  code the status once signed in (relay-server sign_in.rs). */
export const serverLoginStart = (target: ServerTarget, agent: string) =>
  invoke<{ url: string; code?: string | null }>("server_login", { ...target, agent, step: "start" });
export const serverLogin = (target: ServerTarget, agent: string, step: "code" | "status" | "cancel", code = "") =>
  invoke<ServerLoginStatus>("server_login", { ...target, agent, step, code });
export const teamServerAgentUpdate = (fp: string, agent: string) =>
  invoke<ServerAgentUpdate>("team_server_agent_update", { fp, agent });
/** Where new conversations run without a pick ("" this Mac); the backend emits settings-changed. */
export const setMachinesDefault = (id: string) => invoke("set_machines_default", { id });
/** The vault folders that stay on this Mac, out of a machine's mirror. */
export const setMachineMirror = (id: string, exclude: string[], every: number) =>
  invoke("set_machine_mirror", { id, exclude, every });
/** A machine's addresses in the order they are tried; the backend refuses one that is not a host. */
export const setMachineHosts = (id: string, hosts: string[]) => invoke("set_machine_hosts", { id, hosts });
/** The last sync round of a machine's mirror, null before the first. */
export const mirrorStatus = (id: string) => invoke<MirrorStatus | null>("mirror_status", { id });
/** The deletes a machine's mirror holds back go through in its next round. */
export const mirrorAllowDeletes = (id: string, paths: string[]) => invoke("mirror_allow_deletes", { id, paths });
/** Or are undone: the next round copies those files back. */
export const mirrorRestoreHeld = (id: string) => invoke("mirror_restore_held", { id });
/** Where the running round of a machine's mirror is, null between rounds. */
export const mirrorProgress = (id: string) => invoke<MirrorProgress | null>("mirror_progress", { id });
/** GitHub on a machine: connected or not, and as whom. */
export const machineGithub = (id: string) => invoke<MachineGithub>("machine_github", { id });
/** Starts connecting a machine to GitHub: the code to type there. */
export const machineGithubConnect = (id: string) => invoke<DeviceCode>("machine_github_connect", { id });
/** Where connecting stands: `pending` until the code is typed. */
export const machineGithubPoll = (id: string) => invoke<MachineGithub>("machine_github_poll", { id });
export const machineGithubDisconnect = (id: string) => invoke("machine_github_disconnect", { id });
/** The repos on a machine with what is not pushed. */
export const machineRepos = (id: string) => invoke<MachineRepo[]>("machine_repos", { id });
export const machineRepoPush = (id: string, name: string) => invoke<MachineRepo>("machine_repo_push", { id, name });
/** The work in a repo there on `relay/<machine>`, fetched into this Mac's checkout of it: that branch and folder. */
export const machineRepoToMac = (id: string, name: string) =>
  invoke<{ branch: string; dir: string }>("machine_repo_to_mac", { id, name });
/** Before a conversation's first start on a machine: its project's repo cloned or fetched there (may take minutes).
 *  Null on a machine from before repos there. */
export const machineRepoEnsure = (id: string, key: string, repo: string) =>
  invoke<MachineRepo | null>("machine_repo_ensure", { id, key, repo });

// ---------- usage
export const usageLimits = () => invoke<ProvLimits[]>("usage_limits");
export const usageTokens = (period: { today: number; week: number }) => invoke<AllTokens>("usage_tokens", period);

// ---------- GitHub
export const githubPrs = () => invoke<PRs>("github_prs");
export const githubPr = (repo: string, number: number) => invoke<PrDetail>("github_pr", { repo, number });
/** A PR's files with their patch, for the review screen. */
export const githubPrFiles = (repo: string, number: number) =>
  invoke<{ path: string; status: string; additions: number; deletions: number; patch?: string | null }[]>(
    "github_pr_files",
    { repo, number },
  );
/** Post a review on GitHub: only after the user confirmed it. `head`: the commit it is about, else the newest. */
export const githubPrReview = (
  repo: string,
  number: number,
  event: "APPROVE" | "REQUEST_CHANGES" | "COMMENT",
  body: string,
  comments: { path: string; line: number; side: "LEFT" | "RIGHT"; body: string }[],
  head?: string,
) => invoke<void>("github_pr_review", { repo, number, event, body, comments, head });
/** Merge a PR with the repo's own merge method: only from a phone's confirmed tap (application/pipeline/phone-work.ts). */
export const githubPrMerge = (repo: string, number: number, head?: string) =>
  invoke<void>("github_pr_merge", { repo, number, head });
export const githubStatus = () => invoke<string>("github_status");
/** The Google account gcloud is signed in with (Cloud Build). */
export const gcloudStatus = () => invoke<string>("gcloud_status");
/** The GCP projects and locations the project's Terraform points Cloud Build at, with the files they came from. */
export const cloudbuildDetect = (project: string, extra: string[]) =>
  invoke<Detected[]>("cloudbuild_detect", { project, extra });

// ---------- the Pages graph and Recent
export const notesGraph = (folder: string) => invoke<NotesGraph>("notes_graph", { folder });
/** The notes of a workspace that point at another through `about:`, `context:` or `with:`. */
export const notesLinked = (folder: string) => invoke<LinkedNote[]>("notes_linked", { folder });
/** Every note of a workspace with its frontmatter values: what the collections' table and board are made of. */
/** The workspace's type registry (types.rs). */
export const noteTypes = (workspace: string) => invoke<Registry>("note_types", { workspace });
export const notesCollection = (folder: string) => invoke<CollectionRow[]>("notes_collection", { folder });
/** The saved collection views of a workspace (`.relay/views/<name>.json`). */
export const viewsList = (workspace: string) => invoke<{ name: string; view: unknown }[]>("views_list", { workspace });
export const viewSave = (workspace: string, name: string, view: unknown) =>
  invoke<void>("view_save", { workspace, name, view });
export const viewDelete = (workspace: string, name: string) => invoke<void>("view_delete", { workspace, name });
/** A note's right rail: its backlinks and unlinked mentions with the line around each, and the notes near it. `path` is
 *  the note in the workspace `folder`. */
export const noteRail = (folder: string, path: string) => invoke<RailData>("note_rail", { folder, path });
/** One line of ⌘K's content matches: `line` counts from the top of the note, `hit` the matched words. */
export type ContentHit = { path: string; title: string; line: number; before: string; hit: string; after: string };
export type NameHit = { path: string; title: string; type: string };
/** ⌘K over a workspace's notes: names and content for a typed query (`type:`, `in:`, `#tag` and words). */
export const findNotes = (folder: string, query: string) =>
  invoke<{ names: NameHit[]; content: ContentHit[] }>("find_notes", { folder, query });
/** A conversation in which the words searched for were said: the line around them. */
export type ChatHit = { key: string; before: string; hit: string; after: string };
/** Which of the conversations `keys` said `query`, best first. An empty query only brings the index up to date. */
export const searchChats = (query: string, keys: string[]) => invoke<ChatHit[]>("search_chats", { query, keys });
/** When each note of a workspace last changed (seconds), for a folder sorted by modified. */
export const noteTimes = (folder: string) => invoke<Record<string, number>>("note_times", { folder });
/** The notes of a workspace with an `icon:` key, {path: its value}. */
export const noteIcons = (folder: string) => invoke<Record<string, string>>("note_icons", { folder });
/** The templates New ▸ offers in a workspace. */
export const noteTemplates = (workspace: string) => invoke<string[]>("note_templates", { workspace });
/** A new note from a template, saved in its type's home or in `folder`; returns its path in the workspace. */
export const newFromTemplate = (
  workspace: string,
  template: string,
  folder: string,
  about: string,
  context: string,
  title = "",
) => invoke<string>("new_from_template", { workspace, template, folder, about, context, title });
/** Today's note of a workspace, made once; returns its path in the workspace. */
export const dailyNote = (workspace: string) => invoke<string>("daily_note", { workspace });
/** The notes pinned above Recent, kept in the workspace's `.relay/config.json`. */
export const favourites = (workspace: string) => invoke<string[]>("favourites", { workspace });
export const setFavourites = (workspace: string, paths: string[]) =>
  invoke<string[]>("set_favourites", { workspace, paths });
export const noteTouches = (days: number) => invoke<Touch[]>("note_touches", { days });

// ---------- mail
export const mailList = (account: string, page: number) => invoke<Mail[]>("mail_list", { account, page });
export const mailRead = (account: string, id: string) => invoke<MailBody>("mail_read", { account, id });
export const mailSeen = (account: string, id: string, seen: boolean) => invoke("mail_seen", { account, id, seen });
/** Archive (`trash` false) or move to Trash, the mails the user picked. The backend refuses with the experimental mail flag off. */
/** Today's mail detail: a mail's thread, its reply headers (`read` with `headers`), or a draft saved in Drafts. */
export const mailTool = <T = unknown>(
  name: "thread" | "read" | "save_draft" | "attachment",
  args: Record<string, unknown>,
) => invoke<T>("mail_tool", { name, args });
/** A text the agent writes from `text` following `system`, with no tools (a reply draft, a rewrite). */
export const aiWrite = (system: string, text: string, provider?: string) =>
  invoke<string>("ai_write", { system, text, provider });
export const mailMove = (account: string, ids: string[], trash: boolean) =>
  invoke<void>("mail_move", { account, ids, trash });
/** Gmail without a server; a generic IMAP account with its host and port. */
export const mailConnect = (email: string, password: string, imap?: { host: string; port: number }) =>
  invoke<{ account: MailAcct; result: string }>("mail_connect", { email, password, ...imap });
export const mailTest = (account: MailAcct) => invoke<string>("mail_test", { account });
/** Deletes the passwords this app keeps for these addresses (service relay-mail), not ones an account brought along. */
export const mailForget = (emails: string[]) => invoke<void>("mail_forget", { emails });

// ---------- calendar (read-only; the secret iCal address goes to the keychain and never comes back)
/** Save a calendar's secret iCal address in the keychain after a test fetch: the meetings in the next 7 days. An empty
 *  address removes it. */
export const calendarConnect = (email: string, url: string) => invoke<number>("calendar_connect", { email, url });
/** The meetings of every switched-on calendar from an hour ago to 12 hours ahead. */
export const calendarMeetings = () => invoke<Meetings>("calendar_meetings");
/** The meetings of `days` days from `from` (YYYY-MM-DD): Today's days on the phone. */
export const calendarDays = (from: string, days: number) => invoke<Meetings>("calendar_days", { from, days });
/** The Today snapshot to the machines this Mac has a phone on, with the results of commands run; the phone's queued
 *  commands come back; without a snapshot only whether there is a phone (null: none). */
export const todaySync = (snapshot: unknown, results: unknown[]) =>
  invoke<unknown[] | null>("today_sync", { snapshot, results });

// ---------- board integrations (the token never reaches the webview)
/** `workspace`: for Notion, the workspace whose token the call carries (its id or name; the first one when left out). */
export const integrationCall = (provider: string, method: string, path: string, body: unknown, workspace?: string) =>
  invoke<unknown>(
    "integration_call",
    workspace ? { provider, method, path, body, workspace } : { provider, method, path, body },
  );
/** A Notion workspace from its integration's token: checked with Notion, kept in the keychain; its id and name back. */
export const notionAdd = (token: string) => invoke<{ id: string; name: string }>("notion_add", { token });
/** Forget a Notion workspace's token. */
export const notionRemove = (id: string) => invoke<void>("notion_remove", { id });
/** Keep the user's Notion OAuth connection (both "" forgets it), or with nothing given only ask; whether one is kept. */
export const notionOauthClient = (clientId?: string, clientSecret?: string) =>
  invoke<boolean>("notion_oauth_client", clientId === undefined ? {} : { clientId, clientSecret });
/** Sign in with Notion: its authorize page in the browser; the answer comes as `onNotionSignedIn`. */
export const notionOauthStart = () => invoke<void>("notion_oauth_start");
/** Notion came back from a sign-in: the workspace's name, or why it failed. */
export const onNotionSignedIn = (handler: (r: { ok: boolean; name?: string; error?: string }) => void) =>
  listen<{ ok: boolean; name?: string; error?: string }>("notion-signed-in", e => handler(e.payload));
export const integrationUpload = (args: {
  provider: string;
  url: string;
  fields: Record<string, string>;
  name: string;
  mime: string;
  data: string;
}) => invoke<string>("integration_upload", args);
/** A picture's preview from a URL the provider's `thumb` allows, fetched without secrets, as a data URL. */
export const integrationThumb = (provider: string, url: string) =>
  invoke<string>("integration_thumb", { provider, url });
/** A ticket's pictures ([name, url]) saved on this Mac for an agent, with the viewer window's login; the paths that came. */
export const ticketPictures = (provider: string, files: [string, string][]) =>
  invoke<string[]>("ticket_pictures", { provider, files });
/** A picture's original in Relay's viewer window (the tracker's login once, then the picture). */
export const openViewer = (provider: string, url: string, name: string) =>
  invoke<void>("open_viewer", { provider, url, name });
/** Switched on, config complete and a token in the keychain. */
export const integrationStatus = (provider: string) => invoke<boolean>("integration_status", { provider });
export const integrationHasToken = (provider: string) => invoke<boolean>("integration_has_token", { provider });
/** Can the provider take its credentials from Claude Code, and does Claude Code have them. */
export const integrationMcp = (provider: string) =>
  invoke<{ supported: boolean; found: boolean }>("integration_mcp", { provider });
/** A secret into the keychain under `account` ("token" when left out); "" removes the token. */
export const integrationToken = (provider: string, token: string, account?: string) =>
  invoke("integration_token", account === undefined ? { provider, token } : { provider, token, account });
export const integrationImport = (provider: string) =>
  invoke<Record<string, string>>("integration_import", { provider });

// ---------- plugins: MCP servers and their views (src-tauri/src/plugins.rs)
/** Which of each plugin's secrets are in the keychain: `{ id: { NAME: true } }`. */
export const pluginsList = () => invoke<Record<string, Record<string, boolean>>>("plugins_list");
/** A secret of a plugin into the keychain; "" removes it. */
export const pluginSecret = (id: string, name: string, value: string) => invoke("plugin_secret", { id, name, value });
/** Before a plugin leaves the settings: stops its server and deletes its secrets. */
export const pluginForget = (id: string) => invoke("plugin_forget", { id });
/** Starts the plugin afresh and lists what it offers. */
export const pluginTest = (id: string) => invoke<PluginTest>("plugin_test", { id });
/** Reads the plugin's view and has it served: the URL for the sandboxed frame. */
export const pluginView = (id: string, uri?: string) =>
  invoke<PluginViewInfo>("plugin_view", uri ? { id, uri } : { id });
/** A tool call from the plugin's view; the backend refuses a tool that is not allowed. */
export const pluginCall = (id: string, tool: string, args: Record<string, unknown>) =>
  invoke<ToolResult>("plugin_call", { id, tool, args });
/** The names of Claude Code's MCP servers that can become plugins, and importing one. */
export const pluginImportList = () => invoke<string[]>("plugin_import_list");
export const pluginImport = (name: string) => invoke<Plugin>("plugin_import", { name });

// ---------- agent access to extensions (the vault's .relay/config.json)
export const actionConfig = () => invoke<ActionConfig>("action_config");
export const setActionConfig = (ext: string, entry: ActionEntry) =>
  invoke<ActionConfig["config"]>("set_action_config", { ext, entry });

// ---------- the vault's git backup (the vault's .relay/config.json `sync`, src-tauri/src/vaultsync.rs)
export const vaultSync = () => invoke<VaultSync>("vault_sync");
export const setVaultSync = (remote: string, on: boolean, minutes: number) =>
  invoke<VaultSync>("set_vault_sync", { remote, on, minutes });
/** A sync round ended. */
export const onVaultSync = (handler: (last: NonNullable<VaultSync["last"]>) => void) =>
  listen<NonNullable<VaultSync["last"]>>("vault-sync", e => handler(e.payload));

// ---------- shared vaults on a relay-server (src-tauri/src/shared_vaults.rs)
/** The last round of every shared vault, by id; then every round as it ends. */
export const sharedVaultsStatus = () => invoke<Record<string, SharedStatus>>("shared_vaults_status");
export const onSharedVaults = (handler: (status: Record<string, SharedStatus>) => void) =>
  listen<Record<string, SharedStatus>>("shared-vaults", e => handler(e.payload));
/** A new vault on a paired machine; `recovery` is its key (64 hex), shown again with `sharedVaultRecovery`. */
export const sharedVaultCreate = (machine: string, name: string, folder: string) =>
  invoke<{ id: string; recovery: string }>("shared_vault_create", { machine, name, folder });
/** Join with an invite link into an empty folder. */
export const sharedVaultJoin = (link: string, folder: string) =>
  invoke<{ id: string; name: string }>("shared_vault_join", { link, folder });
export const sharedVaultInvite = (id: string, role: SharedRole) =>
  invoke<{ link: string; invite: SharedInvite }>("shared_vault_invite", { id, role });
/** The vault's key as this Mac holds it (64 hex), for any member: what the create gave. */
export const sharedVaultRecovery = (id: string) => invoke<string>("shared_vault_recovery", { id });
/** An admin trusts a member's new key (they set up Relay again): this Mac pins what the member publishes now. */
export const sharedVaultTrust = (id: string, fp: string) => invoke("shared_vault_trust", { id, fp });
export const sharedVaultDocs = (id: string, on: boolean) => invoke("shared_vault_docs", { id, on });
/** An admin makes a member an admin (`on`), or an admin a member again: a signed entry in the member list. */
export const sharedVaultAdmin = (id: string, fp: string, on: boolean) => invoke("shared_vault_admin", { id, fp, on });
/** An admin adds a member the server has and the member list lacks (a signed entry, as member). */
export const sharedVaultAdd = (id: string, fp: string) => invoke("shared_vault_add", { id, fp });
export const sharedVaultInfo = (id: string) => invoke<SharedInfo>("shared_vault_info", { id });
export const sharedVaultInviteRevoke = (id: string, invite: string) =>
  invoke("shared_vault_invite_revoke", { id, invite });
/** Remove a member, or leave the vault with this Mac's own fingerprint (the folder stays). */
export const sharedVaultRemove = (id: string, fp: string) => invoke("shared_vault_remove", { id, fp });
/** The held deletes of a vault the user saw (`paths`): through in its next round, or the files put back. */
export const sharedVaultHeld = (id: string, allow: boolean, paths: string[]) =>
  invoke("shared_vault_held", { id, allow, paths });
/** The invite link that opened Relay, taken: the backend keeps it until then. */
export const sharedVaultPendingInvite = (peek = false) =>
  invoke<string | null>("shared_vault_pending_invite", { peek });
/** Team servers (src-tauri/src/team.rs): log in with a link (an invite in it, or the server's provider in the browser). */
export const teamLogin = (link: string) =>
  invoke<{ email: string; admin: boolean; name?: string }>("team_login", { link });
/** What a team server says before this Mac logs in: the organisation's name ("" none) and its sign-in. */
export const teamPeek = (link: string) => invoke<{ name?: string; sso: TeamSso | null }>("team_peek", { link });
/** A server of this Mac's made an organisation in place (src-tauri/src/team.rs `team_convert`): what it takes, then the
 *  change, with every device's address ("" for one that goes). This Mac is then logged in to it as to a team server. */
export const teamConvertCheck = (fp: string) => invoke<OrgConvertCheck>("team_convert_check", { fp });
export const teamConvert = (fp: string, name: string, email: string, devices: Record<string, string>) =>
  invoke<{ email: string; admin: boolean; name?: string }>("team_convert", { fp, name, email, devices });
export const teamMe = (fp: string) => invoke<TeamMe>("team_me", { fp });
export const teamOpen = (fp: string, id: string, folder: string) => invoke("team_open", { fp, id, folder });
export const teamCreate = (fp: string, name: string, folder: string, nohistory: boolean) =>
  invoke("team_create", { fp, name, folder, nohistory });
/** An admin op: team_invite (answers with `link`), team_invite_revoke, team_member, team_overview, team_account, team_sso. */
export const teamCall = <T = Record<string, unknown>>(fp: string, req: Record<string, unknown>) =>
  invoke<T>("team_call", { fp, req });
export const teamLink = (fp: string) => invoke<string>("team_link", { fp });
export const teamLogout = (fp: string) => invoke("team_logout", { fp });
export const ssoCancel = () => invoke("sso_cancel");
/** A new invite link waits in the backend (`sharedVaultPendingInvite`): a ping, no payload. */
export const onVaultInvite = (handler: () => void) => listen("vault-invite", () => handler());
/** A note changed outside Relay (watch.rs): its page path, its text's hash ("" when it is gone), and whether it was a
 *  move of Relay's own that rewrote its links. */
export type NoteChange = { path: string; hash: string; relinked: boolean };
export const onNoteChanged = (handler: (change: NoteChange) => void) =>
  listen<NoteChange>("note-changed", e => handler(e.payload));
/** The team's changes came into a shared vault's folder. */
export const onVaultPulled = (handler: () => void) => listen("vault-pulled", () => handler());

// ---------- the embedded terminals (src-tauri/src/pty.rs)
/** A shell in the project's vault folder, first continuing the conversation `chat` when given. `onData` gets its
 *  output bytes, `onExit` its exit code; resolves with the shell's id. */
export const ptySpawn = (
  project: string,
  cols: number,
  rows: number,
  onData: (bytes: Uint8Array) => void,
  onExit: (code: number) => void,
  chat?: { key: string; name: string },
) => {
  const channel = new Channel<ArrayBuffer | number>();
  channel.onmessage = msg => (msg instanceof ArrayBuffer ? onData(new Uint8Array(msg)) : onExit(msg));
  return invoke<number>("pty_spawn", { project, chat: chat?.key, name: chat?.name, cols, rows, onData: channel });
};
export const ptyWrite = (id: number, data: string) => invoke("pty_write", { id, data });
export const ptyResize = (id: number, cols: number, rows: number) => invoke("pty_resize", { id, cols, rows });
export const ptyKill = (id: number) => invoke("pty_kill", { id });

// ---------- the Inbox and quick capture (src-tauri/src/inbox.rs, anywhere.rs)
export const inboxList = (workspace: string) => invoke<InboxNote[]>("inbox_list", { workspace });
/** The folder notes of this type go to (meeting, daily, thread), null for a type without a home of its own. */
export const inboxHome = (workspace: string, kind: string) => invoke<string | null>("inbox_home", { workspace, kind });
/** File with Claude: one read-only run, a proposal per note. Nothing is written. */
export const inboxPropose = (workspace: string) =>
  invoke<{ at: number; items: FilingItem[] }>("inbox_propose", { workspace });
/** Accept proposals: each note gets its frontmatter and moves; one entry in the Changes feed (source "inbox"). */
export const inboxAccept = (workspace: string, items: FilingItem[]) =>
  invoke<{ filed: { path: string; to: string }[]; failed: { path: string; error: string }[] }>("inbox_accept", {
    workspace,
    items,
  });
export const onInboxChanged = (handler: () => void) => listen("inbox-changed", () => handler());
/** The capture window's: save the text as an Inbox note of the main vault, hide the window. */
export const quickCaptureSave = (text: string) => invoke<string>("quick_capture_save", { text });
export const quickCaptureHide = () => invoke("quick_capture_hide");
/** The window was brought forward (the shortcut, the menu bar item): take the focus. */
export const onCaptureOpen = (handler: () => void) => listen("capture-open", () => handler());

// ---------- dictation in the composer (src-tauri/src/dictation.rs)
/** Every speech model Settings › Voice offers, with whether it is on this Mac. */
export const dictationModels = () => invoke<SpeechModelInfo[]>("dictation_models");
/** The speaker model meetings use to tell voices apart: its size, whether it is here, how far its download is. */
export const dictationDiarizer = () => invoke<SpeechModelInfo>("dictation_diarizer");
/** Whether the model picked in Settings › Voice is on this Mac. */
export const dictationModel = () => invoke<boolean>("dictation_model");
/** Downloads a speech model (`id`, or the picked one), `onProgress` from 0 to 1. Rejects with "busy" while it already
 *  downloads. */
export const dictationDownload = (id: string | null, onProgress: (done: number) => void) => {
  const channel = new Channel<number>();
  channel.onmessage = onProgress;
  return invoke("dictation_download", { id, onProgress: channel });
};
export const dictationDelete = (id: string) => invoke("dictation_delete", { id });
/** Whether Relay may send ⌘V to other apps (Accessibility), for dictating into any app (src-tauri/src/anywhere.rs). */
export const dictationAccess = () => invoke<boolean>("dictation_access");
/** The global dictation shortcuts step aside while Settings › Voice records a new one (macOS would swallow it). */
export const dictationPauseShortcuts = (paused: boolean) => invoke("dictation_pause_shortcuts", { paused });
/** What was said with the new-conversation shortcut, from any app (src-tauri/src/anywhere.rs). */
export const onDictatedChat = (handler: (text: string) => void) =>
  listenHere<string>("dictated-chat", e => handler(e.payload));
/** Shows macOS's Accessibility dialog; resolves with whether it is already allowed. */
export const dictationAskAccess = () => invoke<boolean>("dictation_ask_access");
/** What macOS lets Relay do, per permission: "ok", "missing", "ask" (not asked yet) or null when it cannot be told
 *  (src-tauri/src/permissions.rs). */
export const permissions = () => invoke<Record<string, "ok" | "missing" | "ask" | null>>("permissions");
/** Opens the pane of System Settings where one permission is switched. */
export const permissionsOpen = (which: string) => invoke("permissions_open", { which });
/** What the dictation pill shows, sent by the backend to its window. */
export type PillState = {
  phase: "hidden" | "recording" | "transcribing" | "copied" | "error";
  level?: number;
  error?: string;
};
export const onPill = (handler: (state: PillState) => void) => listen<PillState>("pill", e => handler(e.payload));
/** Starts recording the microphone, its level (0..1) on `onLevel`. Rejects with "model" while the model is missing.
 *  `onText` (the composer's): the words so far while it records, when Settings › Voice has live text on and the model
 *  streams; what `dictationStop` resolves with replaces them. */
export const dictationStart = (onLevel: (level: number) => void, onText?: (text: string) => void) => {
  const channel = new Channel<number>();
  channel.onmessage = onLevel;
  const text = new Channel<string>();
  if (onText) text.onmessage = onText;
  return invoke("dictation_start", { onLevel: channel, live: !!onText, onText: text });
};
/** Stops recording; resolves with the text, rejects with "silent" when the microphone gave nothing. */
export const dictationStop = () => invoke<string>("dictation_stop");
export const dictationCancel = () => invoke("dictation_cancel");

// ---------- recording a meeting (src-tauri/src/meeting.rs)
/** A quarter-second tick while recording: the seconds, and the levels (0..1) of `me` and, when tapped, `others`. */
/** A line live transcription heard: seconds into the recording, the track (0 me, 1 the Mac) and the text. */
export type LiveLine = { at: number; track: number; text: string };
/** `lines`: new since the last tick; `upto`: seconds transcribed so far; `live` false once the model stalled. */
export type RecordingTick = {
  secs: number;
  me?: number;
  others?: number;
  lines?: LiveLine[];
  upto?: number;
  live?: boolean;
  lost?: string[]; // the tracks ("me", "others") that get nothing now: their device went
};
/** Starts recording the microphone and, when macOS allows it, what the Mac plays (`system`, else `why` not). */
export const meetingRecordStart = (
  onTick: (tick: RecordingTick) => void,
  language?: string,
  meeting?: unknown, // kept beside the recording, so a retry knows its meeting
) => {
  const channel = new Channel<RecordingTick>();
  channel.onmessage = onTick;
  return invoke<{ system: boolean; why: string | null }>("meeting_record_start", {
    onTick: channel,
    language,
    meeting,
  });
};
/** How far writing a recording out is (meeting.rs `write_out`): `share` 0..1, the model's windows `done` of `total`,
 *  and `model` the final model's id while the final transcript is made with it after Stop (null: the live model). */
export type SaveProgress = { share: number; done: number; total: number; model: string | null };
/** Stops, then writes the audio and transcript into the vault, `onProgress` while it transcribes. `note`: the
 *  meeting note's name, which the transcript names as its meeting (null for none). */
export const meetingRecordStop = (
  title: string,
  note: string | null,
  me: string,
  others: string,
  speaker: string, // a voice the diarizer told apart: "Speaker" 1, 2…
  onProgress: (progress: SaveProgress) => void,
) => {
  const channel = new Channel<SaveProgress>();
  channel.onmessage = onProgress;
  return invoke<Recording>("meeting_record_stop", { title, note, me, others, speaker, onProgress: channel });
};
/** The folders of recordings a failure kept, newest first; their names are their start times (20261029-152600). */
export const meetingKept = () =>
  invoke<{ folder: string; meeting: Pick<Meeting, "id" | "title" | "start" | "end" | "people" | "join"> | null }[]>(
    "meeting_kept",
  );
/** Throws one of those recordings away. */
export const meetingKeptDiscard = (folder: string) => invoke("meeting_kept_discard", { folder });
/** Writes out one of those recordings, as `meetingRecordStop`. */
export const meetingRecordRetry = (
  folder: string,
  title: string,
  note: string | null,
  me: string,
  others: string,
  speaker: string,
  onProgress: (progress: SaveProgress) => void,
) => {
  const channel = new Channel<SaveProgress>();
  channel.onmessage = onProgress;
  return invoke<Recording>("meeting_record_retry", { folder, title, note, me, others, speaker, onProgress: channel });
};
/** Writes out an audio file recorded elsewhere as the recording of `meeting`, as `meetingRecordStop`; every line of the
 *  transcript is `speaker`'s. */
export const meetingImport = (
  path: string,
  language: string | undefined,
  meeting: unknown, // kept beside the recording, as at `meetingRecordStart`
  title: string,
  note: string | null,
  speaker: string,
  onProgress: (progress: SaveProgress) => void,
) => {
  const channel = new Channel<SaveProgress>();
  channel.onmessage = onProgress;
  return invoke<Recording>("meeting_import", { path, language, meeting, title, note, speaker, onProgress: channel });
};
/** The recordings the phone sent that are all in the vault now: their manifests, as the phone wrote them. */
export const phoneRecordings = () => invoke<unknown[]>("phone_recordings");
/** One of them as a single audio file (the path for `meetingImport`); rejects "taken" while another window has it. */
export const phoneRecordingJoin = (id: string) => invoke<string>("phone_recording_join", { id });
/** Done with one (written out, or kept as a recording to retry): its files leave the vault. */
export const phoneRecordingDone = (id: string) => invoke("phone_recording_done", { id });
export const meetingRecordCancel = () => invoke("meeting_record_cancel");
/** The meeting being recorded, for the menu bar icon (tray.rs); null when none is. */
export const trayRecording = (title: string | null) => invoke("tray_recording", { title });
/** The menu bar's Stop recording or Open meeting. */
export const onTrayRecording = (cb: (action: "stop" | "open") => void) =>
  listen<"stop" | "open">("tray-recording", e => cb(e.payload));

// ---------- events from the backend
/** One normalised event of an agent process. */
export const onAgent = (handler: (key: string, event: AgentEvent, provider: string) => void) =>
  listen<{ project: string; provider: string; event: AgentEvent }>("agent", e =>
    handler(e.payload.project, e.payload.event, e.payload.provider),
  );
/** A worker made or changed, or a user turn Relay wrote into a conversation itself. */
/** An automation ran, was skipped or missed. */
export const onAutomations = (handler: () => void) => listen("automations", () => handler());
export const onOrch = (handler: (event: OrchEvent) => void) => listen<OrchEvent>("orch", e => handler(e.payload));
/** The waiting retries changed, or one is due: send it. */
export const onRetry = (handler: (event: RetryEvent) => void) => listen<RetryEvent>("retry", e => handler(e.payload));
/** A notification banner was clicked: open that conversation. */
export const onOpenChat = (handler: (key: string) => void) => listenHere<string>("open-chat", e => handler(e.payload));
/** A link clicked inside a mail's sandboxed frame. */
export const onMailLink = (handler: (url: string) => void) => listen<string>("mail-link", e => handler(e.payload));
/** The settings were saved: by a window, or by the backend itself. */
export const onSettingsChanged = (handler: (settings: Settings) => void) =>
  listen<Settings>("settings-changed", e => handler(e.payload));
/** A check for Relay updates finished (the daily one too). */
export const onUpdates = (handler: (status: UpdatesStatus) => void) =>
  listen<UpdatesStatus>("updates", e => handler(e.payload));
export const onUpdateProgress = (handler: (progress: UpdateProgress) => void) =>
  listen<UpdateProgress>("update-progress", e => handler(e.payload));
/** The open settings window is asked to show a page (Relay › Check for Updates). */
export const onSettingsGo = (handler: (tab: string) => void) => listen<string>("settings-go", e => handler(e.payload));
/** An item of the app menu (new-project, new-general, reopen-chat, close-chat). */
export const onMenu = (handler: (item: string) => void) => listenHere<string>("menu", e => handler(e.payload));
export const onIconsChanged = (handler: () => void) => listen("icons-changed", () => handler());
/** The GitHub repos of a project changed (the settings, or a link answered in a conversation). */
export const onReposChanged = (handler: () => void) => listen("repos-changed", () => handler());
/** A conversation committed to a repo no project has. */
export const onRepoUnlinked = (handler: (key: string, repo: string) => void) =>
  listen<{ key: string; repo: string }>("repo-unlinked", e => handler(e.payload.key, e.payload.repo));
export const onRemindersChanged = (handler: () => void) => listen("reminders-changed", () => handler());
/** A conversation this Mac's phone started on a work machine, now this Mac's too (its first thing said, when known). */
export const onRemoteChat = (handler: (chat: { key: string; title: string | null; provider: string }) => void) =>
  listen<{ key: string; title: string | null; provider: string }>("remote-chat", e => handler(e.payload));
/** The phone closed a conversation this Mac shared with it (share.rs stopped and unshared it already). */
export const onPhoneClose = (handler: (key: string) => void) => listen<string>("phone-close", e => handler(e.payload));
/** The relay:// links that launched the app: they arrive before anything listens. */
export const launchLinks = async () => (await getCurrent()) ?? [];
/** Every relay:// link opened while the app runs. */
export const onDeepLink = (handler: (url: string) => void) => onOpenUrl(urls => urls.forEach(handler));

// ---------- related notes: the vault's full-text index (src-tauri/src/related.rs)
export const relatedNotes = (text: string) => invoke<Related[]>("related_notes", { text });

// ---------- Slack over Socket Mode (src-tauri/src/slack.rs): Settings › Mentions
/** The connection as Settings › Mentions shows it, and the last mention, DM or click it received. */
export type SlackStatus = {
  state: "off" | "connecting" | "connected" | "error";
  reason?: string | null;
  machine: string;
  last?: { kind: string; channel: string; at: number } | null;
};
/** The manifest of this person's Slack app, as JSON for Slack's "From an app manifest". */
export const slackManifest = () => invoke<string>("slack_manifest");
export const slackStatus = () => invoke<SlackStatus>("slack_status");
export const onSlackStatus = (handler: (status: SlackStatus) => void) =>
  listen<SlackStatus>("slack-status", e => handler(e.payload));
/** Check the tokens and member id with Slack, keep them, connect; answers the saved settings. */
export const slackConnect = (appToken: string, botToken: string, me: string) =>
  invoke<Settings>("slack_connect", { appToken, botToken, me });
export const slackDisconnect = () => invoke<Settings>("slack_disconnect");
/** The channels the bot is in. */
export const slackChannels = () => invoke<{ id: string; name: string }[]>("slack_channels");
/** A Slack user by member id, with their name. */
export const slackPerson = (id: string) => invoke<SlackPerson>("slack_person", { id });
/** A Slack thread's conversation: whether the end of a turn is posted in the thread. Answers the worker. */
export const slackPost = (key: string, on: boolean) => invoke<Worker>("slack_post", { key, on });
