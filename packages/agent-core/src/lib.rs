//! The agent contract: what the app needs from a coding-agent CLI (Claude Code, Codex, OpenCode, …), and
//! nothing specific to one of them. A provider is one package (`packages/agent-<id>`) with a `pub static
//! PROVIDER` implementing [`AgentProvider`], registered in `packages/agent-registry`.
//!
//! The app owns the process table, sessions.json, the pending folder, the settings and the Tauri commands.
//! A provider builds the command line, turns its output into [`Event`]s, reads its own transcripts and logs,
//! and reports its limits and token usage.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};
use std::process::{Command, Stdio};

/// The most characters of text a provider's `write` takes: it cuts the rest (the instruction does not count).
/// Callers budget from this so what matters is not what gets cut. Same value as `WRITE_MAX` in limits.ts.
pub const WRITE_MAX: usize = 20_000;
/// What Claude's `write` takes (on stdin): ~85k tokens, a meeting transcript of hours. Same value as in limits.ts.
pub const CLAUDE_WRITE_MAX: usize = 300_000;
pub mod account;
pub mod bridge;
pub mod discover;
pub use discover::{asked, discover_commands, discover_within, Op, Probe};
pub mod envelope;
pub mod files;
#[cfg(windows)]
pub mod job;
pub mod notice;
pub mod peer;
pub mod pending;
pub mod prompt;
pub mod usage;
pub mod util;
pub use util::*;

/// What a provider can do. The webview hides what is false (the effort pick, the terminal button, the
/// subagents strip, image paste, …) and the app skips the calls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    /// One long-lived process per conversation that takes each turn on stdin ([`AgentProvider::input`]).
    /// False: one process per turn, the message in its arguments ([`Launch::turn`]).
    pub persistent: bool,
    pub images: bool,
    pub thinking: bool,
    /// Asks before tool calls, through the pending folder (see [`pending`]).
    pub permissions: bool,
    /// Asks the user questions with options (kind "question" in the pending folder).
    pub questions: bool,
    pub subagents: bool,
    /// Can continue a terminal session as a copy ([`Launch::fork`]).
    pub fork: bool,
    /// Can continue a conversation in the terminal ([`AgentProvider::terminal`]).
    pub terminal: bool,
    /// Has sessions outside the app to list, attach to and stop ([`AgentProvider::sessions`]).
    pub background: bool,
    pub effort: bool,
    /// Reports plan or rate limits ([`AgentProvider::limits`]).
    pub limits: bool,
    /// Can title a new conversation with one quick call ([`AgentProvider::title`]).
    pub title: bool,
    /// Can write a text from an instruction in one call without tools ([`AgentProvider::write`]).
    pub write: bool,
    /// Runs on more than one login: `opts.accounts` lists the extra config folders, the app sets `opts.account`
    /// to the one a process or a limits call is for ("" for the CLI's own folder).
    pub accounts: bool,
    /// A conversation moves on to another of those logins, picked for it or when a limit is reached; false: it stays on
    /// the one it began on ([`AgentProvider::session_account`]) and only a new conversation gets another.
    pub switches: bool,
    /// Switches a running process to another model ([`AgentProvider::set_model`]); false: a new model restarts the process.
    pub live_model: bool,
    /// Has a control pipe on stdin/stdout where the app answers the in-process MCP servers it offers (mail, the
    /// orchestrator): [`AgentProvider::control_init`], [`Event::Control`], [`AgentProvider::control_reply`].
    pub control: bool,
    /// Can be the orchestrator's coordinator, a worker or an automation's run: honours [`Grants::orch`], `servers`,
    /// `trees`, `system` and `mode`, and honours or refuses `guest`. Needs `control`.
    pub orch: bool,
    /// Echoes a message when it takes it up ([`Event::Picked`]): one sent during a turn waits below the conversation
    /// until then, and often joins that turn.
    pub picked: bool,
    /// Its lines say where the conversation stands ([`AgentProvider::standing`]), so the app follows it through its
    /// broker's host rather than by its lines.
    pub hosted: bool,
    /// Can run on a work machine (Settings › Machines) and be moved there. Needs `hosted`.
    pub remote: bool,
    /// Lists its MCP servers with their state and signs in, reconnects and switches them ([`AgentProvider::mcp`]).
    pub mcp: bool,
    /// Can be continued from claude.ai or the Claude phone app while it runs ([`AgentProvider::remote_control`]).
    pub bridge: bool,
    /// Installs and removes plugins and their marketplaces ([`AgentProvider::plugins`]): Settings › Agents › Plugins.
    pub plugins: bool,
    /// Lists the vault's skills with where each comes from ([`AgentProvider::skills`]): Settings › Agents › Skills.
    pub skills: bool,
    /// Takes up skills and plugins changed on disk while it runs ([`AgentProvider::reload`]).
    pub reload: bool,
    /// Answers a side question (`/btw`) without it joining the conversation ([`AgentProvider::side_question`]).
    pub aside: bool,
    /// Does a job on its own, with tools and nobody to ask ([`AgentProvider::job`]): page actions, filing the Inbox.
    pub jobs: bool,
    /// Keeps each session in files of its own ([`AgentProvider::session_files`]): a deleted conversation's go to the
    /// Trash, and the day's time is read from them.
    pub files: bool,
    /// Who keeps a conversation in another vault than the main one inside it.
    pub fence: Fence,
}
/// How an agent is held to its vault in a workspace or another vault folder than the main one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fence {
    /// Nothing does: it runs in the main vault only.
    #[default]
    None,
    /// The CLI applies the app's deny rules itself ([`Grants::deny`]).
    Own,
    /// The CLI does not read them: the app checks each permission request it raises.
    App,
}

/// Where the provider runs. `bin` is the settings' override or [`AgentProvider::default_bin`].
pub struct Env<'a> {
    pub home: &'a str,
    /// The vault folder, "" before one is chosen. Conversations run with it as cwd.
    pub vault: &'a str,
    /// The login-shell PATH, so the agent's tools find gh, node, …
    pub path: &'a str,
    pub bin: &'a str,
    /// The pending folder: `<id>.json` requests, `<id>.answer.json` answers.
    pub pending: &'a Path,
    /// What the app grants or fences for this conversation.
    pub grants: &'a Grants,
    /// The provider's own settings, `settings.agents.providers.<id>` (`on`, `bin` and the keys of its
    /// options, see `options` in src/types.ts), and the account keys of [`Caps::accounts`]. Null when there are none.
    pub opts: &'a Value,
}
impl Env<'_> {
    /// A string option, "" when unset.
    pub fn opt(&self, key: &str) -> &str { self.opts[key].as_str().unwrap_or("") }
    /// An option that is one of `from`, the first one when it is unset or something else.
    pub fn pick<'b>(&self, key: &str, from: &[&'b str]) -> &'b str { from.iter().copied().find(|c| *c == self.opt(key)).unwrap_or(from[0]) }
    /// `Err("<name> is not installed")` without the CLI, or before a vault is chosen.
    pub fn installed(&self, name: &str) -> Result<(), String> {
        if self.vault.is_empty() || !Path::new(self.bin).is_file() { Err(format!("{name} is not installed")) } else { Ok(()) }
    }
}

/// What the app grants or fences for one conversation, as opposed to the provider's own settings ([`Env::opts`]):
/// set per start by the app, read by the provider that can honour it (so far Claude Code's `command` and `terminal`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grants {
    /// Extra tool rules the conversation may never use (the fence around other vaults and the app's own data).
    pub deny: Vec<String>,
    /// A shared vault, or another vault than the main one: only the app's own MCP servers, no hooks, no auto memory.
    pub fenced: bool,
    /// The relay-mail tools, answered by the app over the control pipe.
    pub mail: bool,
    /// The app's in-process MCP servers for this conversation, each `{name, instructions, tools}` (`tools` as MCP lists
    /// them), for a provider that must name their tools when it starts rather than ask over the pipe.
    pub servers: Vec<Value>,
    /// Runs on a work machine: the mode comes with the machine's mirrored settings.
    pub machine: bool,
    /// The orchestrator's role, "coordinator", "pipeline" (a board pipeline's coordinator) or "worker": the relay-orch tools.
    pub orch: Option<String>,
    /// The git worktrees outside the vault this conversation works and commits in (an orchestrator's worker).
    pub trees: Vec<String>,
    /// Appended to the system prompt (after [`envelope::HINT`]).
    pub system: Option<String>,
    /// A permission mode the app sets for this conversation (an automation's run: "default", "acceptEdits" or
    /// "bypassPermissions"), over the user's own; not in a fenced vault or on a work machine, and never for a guest.
    pub mode: Option<String>,
    /// Someone else's request runs on the user's account (a trusted asker in Slack): it asks before anything but
    /// reading, whatever the user's mode, and gets no mail, no `relay` actions and no secrets.
    pub guest: bool,
}
/// No grants, for a call that is not a conversation (and for tests).
pub static NO_GRANTS: Grants = Grants { deny: Vec::new(), fenced: false, mail: false, servers: Vec::new(), machine: false, orch: None, trees: Vec::new(), system: None, mode: None, guest: false };

/// Installed, which version, logged in. `None` where the provider cannot tell.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detect {
    pub installed: bool,
    pub bin: String,
    pub version: Option<String>,
    pub logged_in: Option<bool>,
    /// One line on what is missing, in English (a command to run), or None.
    pub note: Option<String>,
}

/// A model or effort option for the composer: `id` goes to the CLI, `label` is shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice { pub id: String, pub label: String }
impl Choice { pub fn new(id: &str, label: &str) -> Self { Choice { id: id.into(), label: label.into() } } }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Image { pub media_type: String, pub data: String }
/// The media types the webview pastes, base64 in `data`.
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// One user message. `human`: the person wrote it or asked for it in the app (the composer, a button), not Relay on
/// its own (the orchestrator's briefs and reports).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn { pub text: String, pub images: Vec<Image>, pub human: bool }

/// Starting the process for a conversation. `model` and `effort` are "" for the CLI's default, else one of
/// [`AgentProvider::models`] (or a model id the user typed, checked by [`safe_model`]) and [`AgentProvider::efforts`].
pub struct Launch<'a> {
    /// The app's conversation key, for the pending requests of this process.
    pub key: &'a str,
    /// A readable name for the session ("Project: title").
    pub name: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    /// The provider's session id to continue.
    pub resume: Option<&'a str>,
    /// A session to copy into a new one (only with `caps.fork`, only without `resume`).
    pub fork: Option<&'a str>,
    /// Per-turn providers: the message this process answers. Always None for persistent ones.
    pub turn: Option<&'a Turn>,
}

/// One call that does a job on its own, no conversation and nobody to ask: the prompt goes to its stdin, what it says
/// at the end is its stdout.
pub struct Job<'a> {
    /// The vault it works in, with that vault's own instructions; None: outside any vault, without settings.
    pub dir: Option<&'a str>,
    pub tools: JobTools,
    /// It continues a copy of this session (not kept).
    pub copy_of: Option<&'a str>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JobTools {
    /// Web search only.
    Web,
    /// Reading and searching the vault's files.
    Read,
    /// Reading and writing them.
    Write,
}

/// The `error` of a turn that was interrupted ([`AgentProvider::interrupt`]), whichever agent ran it.
pub const INTERRUPTED: &str = "interrupted";

/// What one line of an agent's output says about where its conversation stands: for the broker's host, relay-server and
/// the phone, which follow a conversation without drawing it ([`AgentProvider::standing`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Standing {
    pub session: Option<String>,
    /// A message of the user, as a title: one line, at most 80 characters. The first one names the conversation.
    pub title: Option<String>,
    /// A turn runs, or ended.
    pub running: Option<bool>,
    /// What the turn that ended came to, for its notification.
    pub said: Option<String>,
    /// The turn that ended was interrupted ([`AgentProvider::interrupt`]): it did not finish, nobody is told it did.
    pub interrupted: bool,
    /// The background tasks that run, the whole set as the CLI lists it; null when none does.
    pub tasks: Option<Value>,
    /// Remote Control went on or off ([`AgentProvider::remote_control`]).
    pub remote: Option<bool>,
    /// The permission card or question it opens.
    pub card: Option<pending::Request>,
    /// It may close open cards: [`AgentProvider::closes`] says which.
    pub closing: bool,
}

/// What the webview draws, normalised. Emitted as the Tauri event `agent` with `{project, provider, event}`,
/// serialised with `type` in snake_case. The app adds `{"type":"stderr","text"}` and `{"type":"exit"}`.
/// History ([`AgentProvider::history`]) is the same events: `user` for the user's messages, tool calls as done.
///
/// Tool calls use the canonical names where they match, so the webview words them well: Read, Write, Edit,
/// Bash, Grep, Glob, WebSearch, WebFetch, Agent, Skill, TodoWrite, with input keys file_path, command,
/// pattern, query, url, description. Anything else is shown by its name.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Live work began or resumed; idempotent, not another queued user message.
    Working,
    /// The provider's session id: stored in sessions.json, used for resume.
    Session { id: String },
    /// A user message (history only). An image that is not inline is None, shown as a placeholder.
    User { text: String, images: Vec<Option<Image>> },
    /// Live: the agent took up a user message sent to it, at this point of its work (`caps.picked`: Claude Code's
    /// echo of `--replay-user-messages`, Codex's `userMessage` item). A message sent while a turn runs can join that turn instead of starting its own.
    Picked { text: String },
    /// A message another agent sent this conversation (Claude Code's `<agent-message from>`: a subagent's report, a
    /// teammate's or another session's message), shown folded instead of as the user's words.
    AgentMessage { from: String, text: String },
    /// Remote Control: turned on (`url` the session to open on claude.ai, none when only its `state` changed, "ready",
    /// "connected" or "failed") or off. Off with a `state` is the reason it did not turn on. Claude Code only.
    Remote { on: bool, url: Option<String>, state: Option<String> },
    /// Assistant text: a whole block, or with `delta` a piece appended to the last one.
    Text { text: String, delta: bool },
    Thinking { text: String, delta: bool },
    ToolCall { id: String, name: String, input: Value },
    ToolResult { id: String, error: bool },
    /// The change a file tool made, as unified-diff hunks with line numbers, when the provider reports it.
    Patch { id: String, hunks: Vec<Hunk> },
    /// The images a tool returned (a Read of a picture, a screenshot), inline as base64, when the provider keeps them.
    ToolImages { id: String, images: Vec<Image> },
    /// What a command printed, as the agent got it back, whole (Bash only; Codex sends it again as the command runs).
    ToolOutput { id: String, text: String },
    /// A page the agent published as a claude.ai Artifact (Claude Code's `Artifact` tool), from the result it got back.
    Artifact { id: String, artifact: Artifact },
    /// The files the agent handed to the user (Claude Code's `SendUserFile`): absolute paths, from the result it got back.
    SentFiles { id: String, caption: Option<String>, files: Vec<String> },
    /// A permission request or question raised in the provider's own protocol. The app writes it to the
    /// pending folder; the answer comes back through [`AgentProvider::respond`].
    Permission { request: pending::Request },
    /// The turn is over. `error` when it failed ("" when the provider gave no reason, [`INTERRUPTED`] when it was stopped), `duration_ms` how long it took when the provider says.
    TurnEnd { ok: bool, error: Option<String>, usage: Option<TurnUsage>, duration_ms: Option<u64> },
    /// History only: when the transcript line after it was written (RFC 3339), also for a line that gives no
    /// other event, so the app can tell how long a turn it did not start has been running.
    Time { at: String },
    Error { text: String },
    /// The conversation started over (`/clear`): what came before is gone; a new Session follows.
    Reset,
    /// The provider began compacting the conversation (summarising it to free context); `Compacted` ends it.
    Compacting,
    /// The turn that ends next was started by the agent itself, not by a message: a comment sent to Claude on an
    /// artifact it watches, or a background task that finished. Claude Code only.
    Woke,
    /// The account's limit is used up: the turn is refused, and the app moves the next message to another account or
    /// retries once it resets. `resets_at` (epoch ms) when the provider says. Not shown in the webview.
    Limited { resets_at: Option<i64> },
    /// The turn that ends next was refused for the limit, going by its error text ([`limited`]). Unlike
    /// [`Event::Limited`] it names no reset: one that came before stays. Not shown in the webview.
    TurnLimited,
    /// The events of this stdout line are the provider's own message (a refusal, a notice), not work the turn did.
    /// Not shown in the webview.
    Synthetic,
    /// A request on the control pipe ([`Caps::control`]): `server` the in-process MCP server it is for with the JSON-RPC
    /// `message` for it, None for any other request, which the app answers as unsupported. `id` goes back to
    /// [`AgentProvider::control_reply`]. Not shown in the webview.
    Control { id: Value, server: Option<String>, message: Value },
    /// A control request the app sent failed: what the provider said, for the log. Shown as stderr.
    Stderr { text: String },
    /// The slash commands and skills the vault has, as the provider's control pipe lists them on opening.
    Commands { commands: Value },
    /// The answer to a [`AgentProvider::reload`]: done, or refused because the session was busy.
    Reload { busy: bool },
    /// The answer to a side question ([`AgentProvider::side_question`]): `id` is the one it was asked with, `text` the
    /// answer, or the failure when `error`. Not part of the conversation.
    SideAnswer { id: String, text: String, error: bool },
    /// The conversation was compacted: what triggered it ("manual" or "auto") and the context's size in tokens before and after.
    Compacted { trigger: Option<String>, pre_tokens: Option<u64>, post_tokens: Option<u64> },
    /// A one-line status of how the turn that just ended left the conversation, written by the provider after each
    /// turn (Claude Code only). `category`: blocked, waiting, completed, review_ready or failed; `needs_action` is
    /// empty unless the user has to do something.
    TurnSummary { category: String, detail: String, needs_action: String },
    /// How full the context is: tokens in use now and/or the model's window, each when the provider says.
    Context { used: Option<u64>, window: Option<u64> },
    /// The next message the user will probably send, predicted after a turn (Claude Code with `--prompt-suggestions`).
    /// The composer shows it as its placeholder. Live only, never in history.
    Suggestion { text: String },
    /// The model (and effort, when the CLI says) it runs on, its own defaults resolved. The app passes it on as
    /// `resolved` with which of the two the conversation left to the CLI, so the composer can name the defaults.
    Resolved { model: String, effort: Option<String> },
    /// Claude Code's background tasks (Bash commands, subagents) after a change: the whole set, it replaces what was shown.
    Tasks { tasks: Vec<Task> },
    /// How far a background task is, as far as the provider says.
    TaskProgress { id: String, tool_uses: Option<u64>, tokens: Option<u64>, last_tool: Option<String>, summary: Option<String> },
    /// A background task ended: "completed", "failed" or "killed".
    TaskEnded { id: String, status: String },
    /// What a background task printed (or why it could not be read), the answer to [`AgentProvider::task_output`].
    TaskOutput { id: String, text: String },
    /// The one-line phrase of what the agent does now, mid-turn; None clears it.
    TaskSummary { detail: Option<String> },
}

/// A background task as Claude Code lists it: its id, kind (`local_bash`, `local_agent`, ..), the subagent's type, what it was asked,
/// and its run: a subagent resumed with SendMessage runs again under the same id, with a new run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task { pub id: String, pub kind: String, pub agent: Option<String>, pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")] pub run: Option<String> }

/// One hunk of a change: where it starts in the old and the new file, and its lines prefixed " ", "-" or "+".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk { pub old_start: u64, pub new_start: u64, pub lines: Vec<String> }

/// A published claude.ai Artifact: its link, the name and icon word it got, the local file it was published from and
/// the folder its other files came from, which version this is, whether it replaced an earlier one, and the Artifact
/// type it was made from (a design, slides, a dashboard), when it was.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub url: String,
    pub title: Option<String>,
    pub icon: Option<String>,
    pub path: Option<String>,
    pub root: Option<String>,
    pub version: Option<u64>,
    pub updated: bool,
    pub from_type: Option<String>,
    /// the publish asked to open the page for the user (`auto_open`)
    #[serde(default)]
    pub open: bool,
}

/// Tokens of one turn, as the provider reports them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnUsage { pub input: u64, pub output: u64, pub cache_read: u64, pub cache_write: u64, pub cost: Option<f64> }

/// What to run in the terminal (iTerm): the app wraps the command in AppleScript.
pub enum Terminal<'a> { Resume(&'a str), New(&'a str), Attach(&'a str) }

/// A stdout line to events. One per process, so it may keep state (deltas, a request in flight).
pub type Parser = Box<dyn FnMut(&str) -> Vec<Event> + Send>;

/// What a sign-in asks: the page to open, and the code to enter there (None: the page shows one, for the CLI's prompt).
#[derive(Debug, PartialEq)]
pub struct SignIn { pub url: String, pub code: Option<String> }
/// The first web address in `text`.
pub fn first_url(text: &str) -> Option<String> {
    let url: String = text[text.find("https://")?..].chars().take_while(|c| !c.is_whitespace()).collect();
    (url.len() > "https://".len()).then_some(url)
}

pub trait AgentProvider: Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    /// The name in a sentence or a notification: "Claude", "Codex".
    fn short_name(&self) -> &'static str { self.name().split(' ').next().unwrap_or("") }
    fn caps(&self) -> Caps;
    /// Where the CLI is when the settings do not say.
    fn default_bin(&self, home: &str) -> String;
    fn detect(&self, env: &Env) -> Detect;
    /// The npm package the CLI is published as, for its latest version (Settings › Updates).
    fn npm_package(&self) -> Option<&'static str> { None }
    /// The CLI's own update command, for an install outside npm and Homebrew (the native installer).
    fn self_update(&self) -> &'static [&'static str] { &[] }
    /// The CLI's own login, run on this machine for the account in `env`: it opens the browser and ends once signed in.
    fn login(&self, _env: &Env) -> Option<std::process::Command> { None }
    fn models(&self) -> Vec<Choice>;
    /// Executable slash commands/skills in this vault, without starting a conversation.
    fn commands(&self, _env: &Env) -> Value { serde_json::json!([]) }
    /// The skills in this vault with where each comes from (`{name, description, source, state}`), without starting a conversation.
    fn skills(&self, _env: &Env) -> Value { serde_json::json!([]) }
    fn efforts(&self) -> Vec<Choice> { vec![] }
    /// `caps.mcp`: one action on the MCP servers in this vault, from a short-lived process: `{op:"status"}` answers
    /// the servers (`[{name, status, error, connector}]`), `{op:"signin"|"reconnect"|"toggle", server, on?}` do it and
    /// answer the servers after. `open` shows a sign-in page in the browser.
    fn mcp(&self, _env: &Env, _op: &Value, _open: &dyn Fn(&str)) -> Result<Value, String> { Err("no MCP servers here".into()) }
    /// `caps.plugins`: an action on the provider's plugins and marketplaces, answered with the lists after it.
    fn plugins(&self, _env: &Env, _op: &Value) -> Result<Value, String> { Err("no plugins here".into()) }
    /// Whether a session id may go on a command line.
    fn valid_session(&self, id: &str) -> bool { safe_id(id) }

    /// The process for a conversation, without cwd, PATH and stdio: the app sets those (cwd = the vault).
    /// Remove API keys from the environment here when the provider should run on the user's subscription.
    fn command(&self, env: &Env, launch: &Launch) -> Result<Command, String>;
    /// Persistent providers: the stdin line (without newline) that sends a turn.
    fn input(&self, _turn: &Turn) -> Option<String> { None }
    fn parser(&self) -> Parser;
    /// `caps.control`: the stdin line that opens the control pipe, naming the in-process MCP servers the app answers for.
    fn control_init(&self, _servers: &[&str]) -> Option<String> { None }
    /// `caps.control`: the stdin line answering an [`Event::Control`] with the MCP server's JSON-RPC reply, or an error.
    fn control_reply(&self, _id: &Value, _reply: Result<Value, String>) -> Option<String> { None }
    /// `caps.live_model`: the stdin line that changes the model for the turns after it ("": the CLI's own).
    fn set_model(&self, _model: &str) -> Option<String> { None }
    /// The stdin lines that stop a background task, and ask for what it printed (answered as [`Event::TaskOutput`]).
    fn stop_task(&self, _id: &str) -> Option<String> { None }
    /// The stdin line that interrupts the turn running, as Esc does in the terminal: it ends with its turn end. Sent
    /// before a process is stopped, so what the turn wrote so far is in the transcript: a kill alone loses it.
    fn interrupt(&self) -> Option<String> { None }
    fn task_output(&self, _id: &str) -> Option<String> { None }
    /// The stdin line that has a running process pick up skills and plugins changed on disk, refused while it is busy.
    /// Its answer is [`Event::Reload`] and a fresh [`Event::Commands`].
    fn reload(&self) -> Option<String> { None }
    /// `caps.bridge`: the stdin line that turns Remote Control on or off, answered by [`Event::Remote`].
    fn remote_control(&self, _on: bool) -> Option<String> { None }
    /// `caps.aside`: the stdin line that asks the running process a side question (`/btw`), answered from the
    /// conversation's context without joining it and also while a turn runs, as an [`Event::SideAnswer`] for `id`.
    /// `history`: the earlier `{question, response}` pairs of the same aside.
    fn side_question(&self, _id: &str, _question: &str, _history: &Value) -> Option<String> { None }
    /// Slash commands (without the slash) that take no attachments: refused in the webview before they are sent.
    fn text_only_commands(&self) -> Vec<&'static str> { vec![] }
    /// The stdin line answering a request this provider raised as [`Event::Permission`] (relay = true).
    /// `decision` is `{behavior:"allow", updatedInput}` or `{behavior:"deny", message}`.
    fn respond(&self, _req: &pending::Request, _decision: &Value) -> Option<String> { None }

    /// A session's messages from byte offset `from` of its transcript, and the offset to continue from.
    fn history(&self, env: &Env, sid: &str, from: u64) -> (Vec<Event>, u64);
    /// The same for a reply over the network: only the newest pictures (`keep_recent_images`). An agent whose transcripts
    /// hold the pictures themselves leaves the others out while it reads, so they are never in memory together.
    fn history_to_send(&self, env: &Env, sid: &str, from: u64) -> (Vec<Event>, u64) {
        let (mut items, next) = self.history(env, sid, from);
        keep_recent_images(&mut items, SENT_IMAGES);
        (items, next)
    }
    /// Whether a transcript read in pieces gives the events the whole gives, so a device can keep what it read
    /// ([`history_reply`]). Not for an agent whose lines need the ones before them.
    fn in_pieces(&self) -> bool { false }
    /// The files a session names ([`files::of`]).
    fn files_named(&self, env: &Env, sid: &str) -> Vec<String> { files::of(&serde_json::json!(self.history(env, sid, 0).0)) }
    /// The files a session is kept in, its transcript first, those that are there. None for an agent that keeps its
    /// sessions in a database.
    fn session_files(&self, _env: &Env, _sid: &str) -> Vec<PathBuf> { vec![] }
    /// The (from, to) copies that let a resume in the vault `to` find a session of `env`'s vault, none when a resume
    /// finds it anyway. None: a session of this agent stays in the vault it started in.
    fn move_session(&self, _env: &Env, _sid: &str, _to: &str) -> Option<Vec<(PathBuf, PathBuf)>> { None }
    /// The project the session's first message names ([`envelope::wrap`]).
    fn session_project(&self, _env: &Env, _sid: &str) -> Option<String> { None }
    /// When the user wrote in a session (epoch ms), oldest first.
    fn user_times(&self, env: &Env, sid: &str) -> Vec<i64> { user_times(&self.history(env, sid, 0).0) }
    /// The files a session's tool calls read and wrote since `since` (epoch ms).
    fn session_touches(&self, env: &Env, sid: &str, since: i64) -> Vec<usage::Touch> { touches(&self.history(env, sid, 0).0, env.vault, since) }
    /// What a line of the agent's output says about where the conversation stands. `project` is the conversation's key:
    /// a card's id is made of it and the CLI's own id, so everyone who reads the line has the same card.
    fn standing(&self, _project: &str, _line: &Value) -> Standing { Standing::default() }
    /// Whether that line closes this card, as it was answered elsewhere or its turn ended. `replay`: the line is from
    /// before the reader was there, it may be older than a card still waiting.
    fn closes(&self, _card: &pending::Request, _line: &Value, _replay: bool) -> bool { false }
    /// The event for a set of background tasks kept from [`Standing::tasks`] (null: none).
    fn tasks_event(&self, _set: &Value) -> Option<Event> { None }
    /// The environment variable that names an account's config folder.
    fn account_env(&self) -> Option<&'static str> { None }
    /// The account a session has to run on, for an agent whose conversations stay with their login (`!caps.switches`).
    /// None: the one the app picks.
    fn session_account(&self, _env: &Env, _sid: &str) -> Option<String> { None }
    /// On a server, for an agent that keeps every session in one folder: makes `dir` an account folder of one device's own,
    /// on the login of the CLI's own folder under `home`, with its sessions in `sessions` (which the server seals) and the
    /// device's own instructions and skills for the agent from `brought`.
    fn device_home(&self, _home: &str, _dir: &Path, _sessions: &Path, _brought: &Path) -> Result<(), String> { Err("unsupported".into()) }
    /// On a server, without a browser: the arguments that sign the CLI in there (empty: not from Relay), and what it asks
    /// of the user in what it printed so far (without terminal escapes), None while it has not asked.
    fn sign_in(&self) -> &'static [&'static str] { &[] }
    fn sign_in_asks(&self, _said: &str) -> Option<SignIn> { None }
    /// The shell line of its own installer, for a server without it.
    fn installer(&self) -> Option<&'static str> { None }
    /// The arguments that run something in its own sandbox, which succeed where the sandbox works (empty: it has none), and
    /// a command line of [`AgentProvider::command`] for where it does not: without it, asking before what it runs.
    fn sandbox_check(&self) -> &'static [&'static str] { &[] }
    fn without_sandbox(&self, _args: &mut [String]) {}
    /// A session continued on another account (`env.opts.account`): what it needs of the old one goes along.
    fn carry(&self, _env: &Env, _sid: &str) -> Result<(), String> { Ok(()) }
    /// The session a command line of [`AgentProvider::command`] resumes, and the same line resuming another one.
    fn resumes(&self, _args: &[String]) -> Option<String> { None }
    fn resume_with(&self, _args: &mut Vec<String>, _sid: &str) {}
    /// The address of an account's login ("" the CLI's own), as the CLI keeps it: how two machines tell they hold the same one.
    fn login_email(&self, _home: &str, _account: &str) -> Option<String> { None }
    /// `caps.jobs`: the process for a job, without stdio (the caller sets it).
    fn job(&self, _env: &Env, _job: &Job) -> Result<Command, String> { Err("unsupported".into()) }
    /// `caps.remote`: a session's whole transcript, as moving the conversation to another machine takes it along.
    fn read_session(&self, _env: &Env, _sid: &str) -> Result<Vec<u8>, String> { Err("unsupported".into()) }
    /// `caps.remote`: stores a transcript as the session's own for `env`'s vault and account, so a resume finds it.
    fn write_session(&self, _env: &Env, _sid: &str, _bytes: &[u8]) -> Result<(), String> { Err("unsupported".into()) }
    /// `caps.remote`: whose sessions `env`'s account can continue, for a provider that ties them to an account: a session only
    /// moves to a machine signed in to the same one. None: any login goes on with it. Asks the CLI.
    fn session_owner(&self, _env: &Env) -> Result<Option<String>, String> { Ok(None) }
    /// `caps.remote`: the folder of the provider's own memory for `env`'s vault, whose paths move with a conversation (None without one).
    fn memory_dir(&self, _env: &Env) -> Option<String> { None }
    /// Sessions outside the app (terminal, background), each `{id, sessionId, name?, kind, status, state?}`
    /// with status "busy" | "idle" and kind "interactive" | "background".
    fn sessions(&self, _env: &Env) -> Vec<Value> { vec![] }
    /// The subagents of a session: `{id, description, agentType?, model?, running, started_at, last_at, tool?, input?, text?}`.
    fn subagents(&self, _env: &Env, _sid: &str) -> Vec<Value> { vec![] }
    /// A subagent's messages from byte offset `from` of its transcript, and the offset to continue from.
    fn agent_history(&self, _env: &Env, _sid: &str, _id: &str, _from: u64) -> (Vec<Event>, u64) { (vec![], 0) }
    /// The same for a reply over the network, see `history_to_send`.
    fn agent_history_to_send(&self, env: &Env, sid: &str, id: &str, from: u64) -> (Vec<Event>, u64) {
        let (mut items, next) = self.agent_history(env, sid, id, from);
        keep_recent_images(&mut items, SENT_IMAGES);
        (items, next)
    }
    /// The shell command for the terminal, None when the provider has none.
    fn terminal(&self, _env: &Env, _t: Terminal) -> Option<String> { None }
    /// Stop a background session, keeping its conversation.
    fn stop_background(&self, _env: &Env, _id: &str) -> Result<(), String> { Err("unsupported".into()) }
    /// A 2 to 5 word title for a conversation that starts with `text`.
    fn title(&self, _env: &Env, _text: &str) -> Result<String, String> { Err("unsupported".into()) }
    /// A text written from `text` following `system`, with no tools: a reply draft, a rewrite.
    fn write(&self, _env: &Env, _system: &str, _text: &str) -> Result<String, String> { Err("unsupported".into()) }
    /// An answer about the checkout `dir` following `system`: it may read there (files, git), not write, no network.
    /// The board pipeline's review of a worker's diff with the code around it.
    fn review(&self, _env: &Env, _dir: &str, _system: &str, _text: &str) -> Result<String, String> { Err("unsupported".into()) }

    /// Plan or rate limits. The app calls it at most once a minute.
    fn limits(&self, _env: &Env) -> usage::Limits { usage::Limits::Off("unsupported".into()) }
    /// Token usage since `since` (epoch ms), read incrementally from the provider's logs ([`usage::Tail`]).
    fn usage(&self, _env: &Env, _since: i64) -> Vec<usage::Record> { vec![] }
    /// The files its tool calls read, wrote and searched since `since` (epoch ms), read incrementally like `usage`;
    /// the app keeps the vault's for the Usage view's Vault tab.
    fn vault_touches(&self, _env: &Env, _since: i64) -> Vec<usage::Touch> { vec![] }
}

/// When the user wrote, from a session's history: the time of the line each of their messages is in.
pub fn user_times(history: &[Event]) -> Vec<i64> {
    let (mut at, mut out) = (None, vec![]);
    for e in history {
        match e {
            Event::Time { at: t } => at = usage::parse_ts(t),
            // one line can give a text and images: one time
            Event::User { .. } => out.extend(at.take()),
            _ => {}
        }
    }
    out
}
/// The files a session's tool calls touched since `since`, from its history: the file tools by their path, a command by
/// the notes it names. `cwd` is what a relative path is taken from.
pub fn touches(history: &[Event], cwd: &str, since: i64) -> Vec<usage::Touch> {
    use usage::{Act, Touch};
    let (mut at, mut out) = (0, vec![]);
    for e in history {
        match e {
            Event::Time { at: t } => at = usage::parse_ts(t).unwrap_or(at),
            Event::ToolCall { name, input, .. } if at >= since => {
                let file = |act| input["file_path"].as_str().map(|p| vec![(act, usage::resolve(p, cwd))]).unwrap_or_default();
                let acts = match name.as_str() {
                    "Read" => file(Act::Read),
                    "Write" => file(Act::Write),
                    "Edit" | "MultiEdit" => file(Act::Edit),
                    "Bash" => usage::shell_touches(input["command"].as_str().unwrap_or(""), cwd),
                    _ => vec![],
                };
                out.extend(acts.into_iter().map(|(act, path)| Touch { at, act, path }));
            }
            _ => {}
        }
    }
    out
}

/// A turn's error that says the account's limit is used up: "You've hit your limit", "You've hit your weekly limit ·
/// resets 9pm", "usage limit reached". Every parser pushes [`Event::TurnLimited`] before the [`Event::TurnEnd`] it applies to.
pub fn limit_text(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("usage limit") || (e.contains("hit your") && e.contains("limit"))
}
/// `Event::TurnLimited` when `error` says the limit is used up.
pub fn limited(error: Option<&str>, out: &mut Vec<Event>) {
    if error.is_some_and(limit_text) { out.push(Event::TurnLimited); }
}

/// A session or request id: hex digits and dashes only.
pub fn safe_id(s: &str) -> bool { !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-') }
/// A model alias or id, never a stray flag.
pub fn safe_model(s: &str) -> bool { !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-.[]/:_".contains(c)) }

/// `bin args…` with the login PATH and no stdin, its stdout when it exits 0.
pub fn run(bin: &str, path: &str, args: &[&str]) -> Option<String> {
    Command::new(bin).args(args).env("PATH", path).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()
        .filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}
/// Windows: the PATH as it stands now for this machine and user (where npm, winget and the CLIs' installers add
/// themselves), not the one this process inherited at its start, so a CLI installed meanwhile is found. Read through
/// PowerShell, UTF-8 so a folder with an accent survives. None when that fails. The app and relay-server both use it.
// ponytail: PowerShell over cmd, which has no way to read the stored PATH but `reg query` output to parse. A folder
// added only in a PowerShell profile is missed (-NoProfile keeps it fast and quiet), load the profile if users ask
#[cfg(windows)]
pub fn stored_path() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const READ: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')";
    Command::new("powershell.exe").args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", READ]).creation_flags(job::NO_WINDOW)
        .stdin(Stdio::null()).output().ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches(';').to_string())
        .filter(|p| !p.is_empty())
}
/// What separates the folders of a PATH.
pub const PATH_SEP: char = if cfg!(windows) { ';' } else { ':' };
/// A program by name on the PATH. On Windows also with the extensions it runs a bare name with (`claude.exe`,
/// `codex.cmd` from npm).
pub fn which(name: &str, path: &str) -> Option<String> {
    let exts: &[&str] = if cfg!(windows) { &["", ".exe", ".cmd", ".bat", ".com"] } else { &[""] };
    path.split(PATH_SEP).flat_map(|d| exts.iter().map(move |e| format!("{d}/{name}{e}")))
        .find(|p| Path::new(p).is_file())
}
/// The first line of `bin --version`, the way most CLIs answer it. Read once per binary file and modification time:
/// a conversation start asks every time, and each ask would spawn the CLI.
pub fn version(bin: &str, path: &str) -> Option<String> {
    type Seen = HashMap<(PathBuf, SystemTime), Option<String>>;
    static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Default::default);
    let file = if bin.contains('/') { Some(bin.to_string()) } else { which(bin, path) };
    let key = file.and_then(|f| { let f = PathBuf::from(f); let m = f.metadata().and_then(|m| m.modified()).ok()?; Some((f, m)) });
    if let Some(v) = key.as_ref().and_then(|k| SEEN.lock().unwrap().get(k).cloned()) { return v; }
    let v = run(bin, path, &["--version"]).and_then(|o| o.lines().next().map(|l| l.trim().to_string())).filter(|l| !l.is_empty());
    if let Some(k) = key { SEEN.lock().unwrap().insert(k, v.clone()); }
    v
}

/// `run`, but killed (and None) when it has not exited within `within`.
pub fn run_within(bin: &str, path: &str, args: &[&str], within: Duration) -> Option<String> {
    use std::io::Read;
    let mut child = Command::new(bin).args(args).env("PATH", path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let mut b = vec![]; out.read_to_end(&mut b).ok(); tx.send(b).ok(); });
    let Ok(raw) = rx.recv_timeout(within) else { child.kill().ok(); child.wait().ok(); return None };
    child.wait().ok().filter(|s| s.success())?;
    Some(String::from_utf8_lossy(&raw).into_owned())
}

/// `run` (at most 15 s), but a result younger than `ttl` is returned as it was. Callers that ask within it share one
/// spawn, also when they ask at the same time: the lock is held while it runs. Only the last result is kept, per command.
// ponytail: one lock for every command; per-command locks if a second caller with a slow command shows up
pub fn run_cached(bin: &str, path: &str, args: &[&str], ttl: Duration) -> Option<String> {
    type Last = HashMap<String, (Instant, Option<String>)>;
    static LAST: LazyLock<Mutex<Last>> = LazyLock::new(Default::default);
    let key = format!("{bin}\0{path}\0{}", args.join("\0"));
    let mut last = LAST.lock().unwrap();
    if let Some((_, out)) = last.get(&key).filter(|(at, _)| at.elapsed() < ttl) { return out.clone(); }
    let out = run_within(bin, path, args, Duration::from_secs(15));
    last.insert(key, (Instant::now(), out.clone()));
    out
}

/// The answer to a device that asks for a session's history: `{items, next}`, and for an agent that reads `in_pieces` the
/// session and where the items begin (`sid`, `from`). A device that kept an earlier answer asks from its `next` and says
/// whose that was (`of`): it gets all of it when this is another session by now, or a transcript that got shorter.
pub fn history_reply(agent: &dyn AgentProvider, env: &Env, sid: &str, req: &Value) -> Value {
    let mut from = req["from"].as_u64().unwrap_or(0);
    if let Some(of) = req["of"].as_str() {
        let len = agent.session_files(env, sid).first().and_then(|f| std::fs::metadata(f).ok()).map_or(0, |m| m.len());
        if of != sid || from > len || !agent.in_pieces() { from = 0; }
    }
    let (items, next) = agent.history_to_send(env, sid, from);
    if agent.in_pieces() { serde_json::json!({"items": items, "next": next, "sid": sid, "from": from}) } else { serde_json::json!({"items": items, "next": next}) }
}

/// What a transcript read over the network keeps of its pictures: about this much base64, the newest.
pub const SENT_IMAGES: usize = 8 << 20;
/// The pictures of a transcript, newest first, until `budget` bytes of base64; every older one is left out (a user's
/// picture becomes a placeholder, a tool's thumbnails go). A long conversation full of screenshots then still fits one
/// reply (the phone reads at most 64 MB) and opens fast on mobile data.
pub fn keep_recent_images(items: &mut Vec<Event>, budget: usize) {
    let mut left = budget;
    // once one does not fit, none older does either
    let mut fits = |img: &Image| { if img.data.len() <= left { left -= img.data.len(); true } else { left = 0; false } };
    for item in items.iter_mut().rev() {
        match item {
            Event::User { images, .. } => for slot in images.iter_mut().rev() { if slot.as_ref().is_some_and(|i| !fits(i)) { *slot = None; } },
            Event::ToolImages { images, .. } => { let kept: Vec<Image> = images.drain(..).rev().filter(|i| fits(i)).collect(); *images = kept.into_iter().rev().collect(); }
            _ => {}
        }
    }
    items.retain(|item| !matches!(item, Event::ToolImages { images, .. } if images.is_empty()));
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_only_the_newest_pictures() {
        let img = |n: usize| Image { media_type: "image/png".into(), data: "a".repeat(n) };
        let mut items = vec![
            Event::User { text: "old".into(), images: vec![Some(img(5))] },
            Event::ToolImages { id: "t1".into(), images: vec![img(1)] },
            Event::User { text: "mid".into(), images: vec![Some(img(4)), None] },
            Event::ToolImages { id: "t2".into(), images: vec![img(3), img(3)] },
        ];
        keep_recent_images(&mut items, 7);
        // t2's two fit (6), mid's 4 does not, and then the older 1 does not sneak in either
        assert_eq!(items, vec![
            Event::User { text: "old".into(), images: vec![None] },
            Event::User { text: "mid".into(), images: vec![None, None] },
            Event::ToolImages { id: "t2".into(), images: vec![img(3), img(3)] },
        ]);
    }

    use super::*;
    fn script(name: &str, body: &str) -> (PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("agent-core-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (bin, log) = (d.join("tool"), d.join("calls"));
        std::fs::write(&log, "").unwrap();
        std::fs::write(&bin, format!("#!/bin/sh\necho x >> '{}'\n{body}\n", log.display())).unwrap();
        std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        (bin, log)
    }
    fn calls(log: &Path) -> usize { std::fs::read_to_string(log).unwrap().lines().count() }
    #[test]
    fn version_is_read_once_per_binary_and_mtime() {
        let (bin, log) = script("version", "echo '1.2.3 (Tool)'");
        let b = bin.to_str().unwrap();
        assert_eq!(version(b, "/usr/bin:/bin").as_deref(), Some("1.2.3 (Tool)"));
        assert_eq!(version(b, "/usr/bin:/bin").as_deref(), Some("1.2.3 (Tool)"));
        assert_eq!(calls(&log), 1);
        std::fs::File::options().write(true).open(&bin).unwrap().set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
        version(b, "/usr/bin:/bin");
        assert_eq!(calls(&log), 2, "a changed binary is asked again");
    }
    #[test]
    fn run_cached_answers_within_the_ttl_and_refreshes_after() {
        let (bin, log) = script("cached", "echo out");
        let b = bin.to_str().unwrap();
        let long = Duration::from_secs(60);
        assert_eq!(run_cached(b, "/bin", &["a"], long).as_deref(), Some("out\n"));
        run_cached(b, "/bin", &["a"], long);
        assert_eq!(calls(&log), 1);
        run_cached(b, "/bin", &["a"], Duration::ZERO);
        assert_eq!(calls(&log), 2);
    }
    #[test]
    fn run_within_gives_up_on_a_hung_command() {
        let (bin, _) = script("hung", "exec sleep 30");
        let at = Instant::now();
        assert_eq!(run_within(bin.to_str().unwrap(), "/bin", &[], Duration::from_millis(300)), None);
        assert!(at.elapsed() < Duration::from_secs(5));
        let (bin, _) = script("fails", "echo half; exit 1");
        assert_eq!(run_within(bin.to_str().unwrap(), "/bin", &[], Duration::from_secs(5)), None);
    }
    #[test]
    fn times_and_touches_come_from_any_history() {
        let time = |s: &str| Event::Time { at: format!("2026-10-05T08:00:{s}Z") };
        let user = || Event::User { text: "hoi".into(), images: vec![] };
        let call = |name: &str, input: Value| Event::ToolCall { id: "1".into(), name: name.into(), input };
        let h = [time("00"), user(), time("05"), call("Read", serde_json::json!({"file_path": "a.md"})), time("09"), call("Bash", serde_json::json!({"command": "echo x > /v/b.md"})),
            time("10"), user(), user(), call("Edit", serde_json::json!({"file_path": "/v/c.md"}))];
        let t0 = usage::parse_ts("2026-10-05T08:00:00Z").unwrap();
        assert_eq!(user_times(&h), [t0, t0 + 10_000]);
        let got = touches(&h, "/v", t0 + 6_000);
        assert_eq!(got.iter().map(|t| (t.at - t0, t.act, t.path.as_str())).collect::<Vec<_>>(), [(9_000, usage::Act::Write, "/v/b.md"), (10_000, usage::Act::Edit, "/v/c.md")]);
        assert_eq!(touches(&h, "/v", 0)[0].path, "/v/a.md");
    }
    #[test]
    fn events_serialise_for_the_webview() {
        let e = serde_json::to_value(Event::ToolCall { id: "t1".into(), name: "Read".into(), input: serde_json::json!({"file_path": "/a"}) }).unwrap();
        assert_eq!(e, serde_json::json!({"type": "tool_call", "id": "t1", "name": "Read", "input": {"file_path": "/a"}}));
        let e = serde_json::to_value(Event::TurnEnd { ok: true, error: None, usage: Some(TurnUsage { input: 1, cache_read: 2, ..Default::default() }), duration_ms: Some(5) }).unwrap();
        assert_eq!(e["usage"]["cacheRead"], 2);
        let e = serde_json::to_value(Event::Patch { id: "t1".into(), hunks: vec![Hunk { old_start: 4, new_start: 5, lines: vec!["+a".into()] }] }).unwrap();
        assert_eq!(e, serde_json::json!({"type": "patch", "id": "t1", "hunks": [{"oldStart": 4, "newStart": 5, "lines": ["+a"]}]}));
        assert_eq!(serde_json::to_value(Caps { persistent: true, ..Default::default() }).unwrap()["persistent"], true);
    }
    #[test]
    fn limit_texts() {
        for t in ["You've hit your limit \u{b7} resets 9pm", "You've hit your weekly limit", "Claude AI usage limit reached|1760000000", "You've hit your usage limit"] { assert!(limit_text(t), "{t}"); }
        assert!(!limit_text("error_max_turns") && !limit_text("hit your head"));
        let mut out = vec![];
        limited(None, &mut out);
        limited(Some("boom"), &mut out);
        assert!(out.is_empty());
        limited(Some("Usage limit reached"), &mut out);
        assert_eq!(out, [Event::TurnLimited]);
    }
    #[test]
    fn ids_and_models() {
        assert!(safe_id("36099ce4-d17c-482a") && !safe_id("") && !safe_id("a b"));
        assert!(safe_model("opus") && safe_model("claude-opus-5-5[1m]") && safe_model("openai/gpt-5") && !safe_model("--x") && !safe_model("a b"));
    }
}
