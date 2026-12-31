# @relay/agent-codex / agent-codex

OpenAI Codex as an agent provider. Written against codex-cli 0.159.2 (`codex app-server` protocol v2).

## Install and log in

    npm install -g @openai/codex     # or: brew install codex
    codex login                      # the ChatGPT login; the app never reads ~/.codex/auth.json, only checks it exists

Then Settings › Agents › Codex › Use. The program defaults to the first of `/opt/homebrew/bin/codex`,
`/usr/local/bin/codex`, `~/.local/bin/codex`, `~/.npm-global/bin/codex` that exists. `$CODEX_HOME` is honoured
(default `~/.codex`).

## How it runs

- **Runs** `relay --codex-bridge <codex> '<config>'` (the app's own binary, src/bridge.rs) in the vault, one process per conversation (`caps.persistent`).
  The bridge starts `codex app-server` (JSON-RPC 2.0 over stdio), does the handshake (`initialize`, `initialized`,
  `thread/resume` for a known session, else `thread/start`, with cwd, model, `model_reasoning_effort`, sandbox and approval
  policy) and then passes lines through. It fills in the thread id (and model and effort) of each `turn/start` the Rust
  side writes, and declines server requests the app has no card for (dynamic tool calls, auth token refreshes, …),
  so a turn never waits on something nobody can answer. Closing its stdin stops codex.
- **Fork** (`caps.fork`): `thread/fork` of the given thread (`excludeTurns`, with the new thread's own params) instead of
  `thread/start`; when codex refuses it, a new thread.
- **Messages during a turn** (`caps.picked`): codex takes a `turn/start` while a turn runs into that turn (0.179), so one
  `turn/completed` answers both. Its `userMessage` item says when it took a message up and becomes `picked`, by which
  the app counts what a turn end answers.
- **Side question** (`caps.aside`, `/btw`): the bridge's own `relay/aside`. It forks the thread (`ephemeral`, read-only,
  never asks, effort low, every tool, MCP server and web search off), also while a turn runs, asks the question there and gives the app only the answer.
  Before the first message there is nothing to fork and a new ephemeral thread answers. The copy leaves no rollout.
- **Subagents** (`caps.subagents`): each is a thread of its own, whose events come over the same pipe with its own
  `threadId`. Those become the running tasks (`subAgentActivity` names it), never the conversation's text or turn end; only
  its approval requests and questions are cards. The list and each one's page come from `thread_spawn_edges` in
  `state_5.sqlite` and the subagent's rollout, without the parent's turns it starts with
  (`subagent_history_start_ordinal`). Its task is encrypted, so the row shows the name the model gave it.
  `stop_task` interrupts its turn. Codex doesn't tell the turn that waits for it, so the bridge does
  (`turn/steer`, `prompts/conversation/agent-stopped.md`).
- **Mail** (`caps.control`): the app's relay-mail tools are codex's `dynamicTools`, a namespace per server, named at
  `thread/start` (`Grants.servers`, an experimental part of the protocol, so `initialize` asks for it only then). A call
  comes back as `item/tool/call` and becomes `Event::Control`, answered by the app as for Claude Code: a workspace's
  conversation reads no mail, one that read mail stays marked. Codex keeps the tools with the thread, so a resumed one still
  names them, and the bridge refuses a server the conversation is not given now (mail switched off).
- **Orchestrator** (`caps.orch`): the coordinator, its workers and an automation's run get the relay-orch tools the same way as mail and
  their role prompt (`Grants.system`) with the developer instructions. An automation's permissions go over the settings: Ask is
  the read-only sandbox with `untrusted`, Accept edits `workspace-write` with `untrusted` (codex asks for edits too then, so
  the bridge accepts one whose files are all in the vault or worktree and not the agents' own, `within`), Full access no
  sandbox and no asking. The worktrees (`Grants.trees`) are outside the vault: the sandbox profile opens them, with of the
  checkout's `.git` only what a commit writes, never its hooks or config (`worktree_rules`). Someone else's request
  (`Grants.guest`) is refused: codex reads files without asking and cannot be told to leave `.env` and keys out.
- **Skills** (`caps.skills`, Settings › Agents › Codex › Skills): `skills/list` for the vault, from a short-lived
  app-server: the user's, the project's (`repo`), a plugin's and codex's own.
- **Model switch** (`caps.liveModel`): `set_model` writes the bridge's own `relay/setModel`; the bridge puts that model
  on every `turn/start` after it, so the process and thread stay. "" is the model the thread resolved when started
  without one, else `model/list`'s default. An effort change still restarts the process once idle, as for Claude Code.
- **Interrupt**: `turn/interrupt` with the turn id of the last `turn/started`; the turn ends `interrupted`, the
  process and thread stay. The app sends it before it stops a conversation, for Stop, Send now and a move: the turn's
  answer so far is in the rollout then. The process is killed after it, as for every provider.
- **Title** (`caps.title`): Claude Code's title prompt through `write` (`codex exec`, no tools).
- **Jobs** (`caps.jobs`: page actions, filing the Inbox, a closed conversation's vault capture, finding icons): one
  `codex exec --ephemeral` in the vault, `codex exec fork <thread>` when it continues a copy of a conversation, the prompt
  on stdin and the answer on stdout. Always in the profile `relay-workspace` below, in the main vault too: it runs
  without anyone watching. So it reads only the vault, writes there only when the job may, and has no network. The icon
  job runs in the temp folder with web search as its only tool. No user config, rules, MCP servers, plugins or apps, and
  effort `medium` (without the user's config codex starts at none, and then said it made edits that had failed).
- **Account**: `OPENAI_API_KEY` and `CODEX_API_KEY` are removed from the environment, so it runs on the ChatGPT login,
  unless Settings › Agents › Codex › Account is "OPENAI_API_KEY from the environment".
- **Sandbox and approvals** (Settings › Agents › Codex, stored as `settings.agents.providers.codex.{sandbox, approval}`):
  `workspace-write` + `on-request` by default; also `read-only` / `danger-full-access` and `untrusted` / `never`. An
  approval request (a command that needs more than the sandbox: the network, a folder outside the vault) goes to
  Codex's own reviewer by default (`approvalsReviewer: auto_review`, a subagent that weighs the risk and approves or
  refuses, a few seconds per request), so it is no card; Settings › Agents › Codex › Approvals "Every one on a card"
  (`reviewer: user`) puts each on a card again. Measured with codex-cli 0.163 on a ChatGPT login: a `curl` the sandbox
  blocked was approved by the reviewer, and asked on a card with `user`. In a
  workspace or another vault folder (`grants.fenced`) `danger-full-access` runs as `workspace-write`, `never` as
  `on-request`, and `approvalsReviewer` is `user`, so every approval reaches the app, where Relay's guard declines one
  outside the fence before it is a card (`docs/workspaces.md` › Trust). The fileChange approval carries every changed
  path (`input.paths`) for that check. Fenced, `workspace-write` becomes the permission profile `relay-workspace`
  (`default_permissions` and `permissions` in the thread's `config`, no `sandbox`: codex takes one or the other): it
  extends `:workspace` and keeps `.claude`, `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md`, `AGENTS.override.md`, `.relay`, `.codex`, `.agents` and `.git`
  read-only. Outside the workspace it reads only `:minimal`, `/opt/homebrew` (not `var`), git's global config and
  `$TMPDIR` (`bridge::readable`, `:root` and `/tmp` are `none`; `TMPPREFIX` points zsh's here-documents at `$TMPDIR`), and the `read-only` sandbox gets the same as a profile
  that extends `:read-only`. The bridge reads `config/read` for the folder first and sets each MCP server in it `enabled = false`,
  with `features.plugins` and `features.apps` off. It refuses a codex older than 0.163 (from initialize's `userAgent`),
  which would ignore the profile. Checked against codex-cli 0.163.0.
- **Events** (`src/app_server.rs`): the thread/start or resume response and `thread/started` → session;
  `item/agentMessage/delta` → text (whole `agentMessage` items when not streamed); reasoning summary deltas → thinking;
  `item/started` / `item/completed` of `commandExecution` → Bash, `fileChange` → Edit (Write when it only adds files),
  `mcpToolCall` → `mcp__<server>__<tool>`, `webSearch` → WebSearch; `turn/completed` → turn end with `durationMs`, the
  error, and the turn's tokens (the thread total from `thread/tokenUsage/updated` minus the total at `turn/started`);
  `error` (not retried) and JSON-RPC errors → error. `thread/tokenUsage/updated` → context (`last.totalTokens` of
  `modelContextWindow`); `item/commandExecution/outputDelta` → tool output, the command's whole text so far (the
  completed item's `aggregatedOutput` after it: the deltas can miss the start); a completed `fileChange` → patch, its
  files' diffs as hunks one after the other; a `contextCompaction` item → compacting, then compacted with the context
  before and the token update codex sends during it as after. `thread/prediction/updated` is not mapped: it answers
  `thread/prediction/request` or a fork in `experimentalPredictionMode` (0.179: "not implemented yet"), never a turn.
- **Permissions**: `item/commandExecution/requestApproval` and `item/fileChange/requestApproval` (and the v1
  `execCommandApproval` / `applyPatchApproval`) become `Event::Permission` (kind "tool", Bash or Edit with the command
  or the file and diff); `tool_use_id` is `v2:<json-rpc id>`. `respond()` answers `{"decision": "accept" | "decline"}`
  (v1: `"approved"` / `{"denied": …}`). `item/permissions/requestApproval` (more sandbox access) is a "Permissions"
  card with the paths for Relay's guard (`perm:<id>`): allow grants the profile asked for for the turn, "always" for
  the session, deny grants nothing.
- **Questions**: `item/tool/requestUserInput` (`input:<id>`, Codex's request_user_input tool, which 0.179 offers in
  plan mode) is a question card, answered `{"answers": {<question id>: {"answers": [<the card's answer>]}}}`; skipped,
  no answers. `mcpServer/elicitation/request` (`elicit:<id>`): a form of plain fields (text, number, boolean, enums)
  is a question card per field, its answers sent back as typed `content`; a URL or another form is a card to accept
  or decline. A secret question shows as plain text, and a request codex resolves itself (`serverRequest/resolved`)
  leaves its card until answered.
- **Models and efforts**: the CLI's own `~/.codex/models_cache.json` (visibility "list", by priority); efforts are the
  ones any listed model supports (minimal … ultra), else low/medium/high. "" is Codex's default from its config.
- **History**: the thread's rollout, `rollout_path` from `state_5.sqlite` (table `threads`), else found by file name under
  `sessions/`: user messages (not `<environment_context>` and other harness text), assistant text, `shell`/`exec_command`
  calls as Bash, `apply_patch` as Edit/Write, their outputs as results (`exit_code` ≠ 0 is an error), each with its time.
  The `event_msg` `item_completed` copies of commands and file changes (codex-cli 0.179) give them as live, with output
  and patch, in place of code mode's `exec` that ran them; `token_count` gives the context, `compacted` and the
  `ContextCompaction` item a compaction. A fork's rollout holds only what came after (`history_base`): the turns before
  it are read from the thread it was forked from.
- **Sessions** (the conversation list, `caps.background`): the vault's threads in `state_5.sqlite` (`archived = 0`, cwd the
  vault or below, as given or as its real path), newest first, as idle interactive sessions; without the database, the
  rollouts' `session_meta` stand in. Terminal: `codex resume <id>` in the vault, or `codex` for a new one.
- **Usage** (`src/rollout.rs`): token records from the `event_msg` `token_count` lines of every rollout under
  `$CODEX_HOME/sessions` (read incrementally with `agent_core::usage::Tail`): `last_token_usage` per model call, a
  repeated `total_token_usage` skipped, input without the cached tokens, the model from the file's `turn_context`,
  unpriced. Rate limits: the newest of the rollouts' `token_count.rate_limits` and the app-server's
  `account/rateLimits/updated` (snake_case and camelCase both read): primary and secondary windows with used %,
  `resets_at` (or the older `resets_in_seconds`), the plan type. 300 minutes is "Current window, 5 hours", 10080 "This
  week", anything else "Window of {n}". A window whose reset has passed shows 0 %. No snapshot yet: `off.no-data`
  (no login: `off.no-login`).
- **Accounts** (`caps.accounts`, not `caps.switches`): each extra login is a `CODEX_HOME` of its own, signed in with
  `CODEX_HOME=<folder> codex login`, with its own `config.toml`, MCP servers, skills and plugins. Threads, usage and
  subagents are read from all of them. A thread is resumed, copied and opened in the terminal in the folder its rollout is
  in (`session_account`) and never changes login: codex marks a thread with the ChatGPT account that made it (`account_scoped`,
  `creator_account_id`), and its own terminal is getting a check that refuses to resume it on another. Limits are kept per
  folder; with more than one login, codex is asked (`account/rateLimits/read`) when they are older than 15 minutes.
- **To another machine and back** (`read_session`, `write_session`): the rollout is copied with its folders rewritten;
  `thread/resume` goes on from a rollout its index does not know, and from a newer one over an older copy (0.179). Only between
  two logins of the same ChatGPT account (`session_owner`: `account/read`'s `workspaceRouting.chatgptAccountId`). The pages
  of subagents from before the move stay behind.
- The system's `/usr/bin/sqlite3 -readonly -json` reads the thread index; nothing under `~/.codex` is written.

Tests: `cargo test -p agent-codex` (fixtures in `tests/fixtures/`: an app-server stream and a rollout written from the
generated protocol schema and the field names in the codex binary, the two live runs below trimmed and anonymised, a
`threads` query result, a stand-in app-server for the bridge, still python), `pnpm test`.

## What ran live, what did not

Ran against the installed codex-cli 0.159.2 on its ChatGPT login, each bounded to 90 s, from a fresh temp folder:

1. the bridge (then python) → new thread → one turn ("reply ok"): handshake, session id, streamed text, token usage, rate limits
   (`account/rateLimits/updated`: only a weekly primary window on this plan), `turn/completed`. The rollout and the
   `threads` row it left were read back and match the parsers (`tests/fixtures/*-live.jsonl`).
2. The same thread resumed, read-only sandbox, a turn that needs a write: `item/commandExecution/requestApproval` came
   in, the answer in `respond()`'s shape (`decline`) went back, the command ended `declined`, no file was written, the
   turn completed.

3. codex-cli 0.179 (`interrupt_and_model_switch_on_a_live_app_server`, `--ignored`): a turn interrupted mid-answer
   ended `interrupted`, the next turn on a model switched over the pipe ran on it (the rollout's `turn_context`), a
   `thread/fork` of that thread answered from its history, and `title()` named a conversation.

4. codex-cli 0.179 (`a_subagent_on_a_live_app_server`, `--ignored`): a subagent running `sleep 40` was on the list as
   running, `stop_task` ended it, and the conversation's turn went on at once.

Not run live: the app itself (spawning through Tauri, the permission card, the Usage view, Settings), accepting an
approval, `item/fileChange/requestApproval` (codex asked for a shell command in the live run), images, effort and
model picks on a live turn, a resume that fails (only in the stand-in test), the v1 approval names, the terminal
commands. The two live runs left one thread (cwd a temp folder) in `~/.codex`.

3. codex-cli 0.179.0, a python client on `codex app-server` (`approvalPolicy: never`, `workspace-write`): a turn running a
   command that prints over three seconds, a `cat`, an `apply_patch` and a command writing a file (all in code mode),
   then `thread/compact/start`. Its notifications and its rollout are `tests/fixtures/*-live-tools.jsonl` (account,
   MCP and skills notifications, the harness's messages and the compaction's replacement history left out).

## On a work machine

relay-server runs this same bridge (`relay-server --codex-bridge`). `device_home` gives each device a `CODEX_HOME` in its
working copy: `auth.json` and `config.toml` are links to the server's own, `sessions` is the device's sealed folder,
`AGENTS.md` and `skills` come from the device's vault context. `state_5.sqlite` is not kept: codex 0.179 resumes a
thread from its rollout alone (`real_codex_through_the_server` in relay-server's e2e tests, `--ignored`, with a
made-up login and a stand-in model). `auth.json` is linked and checked for existence, never read.

A server without a browser signs in with `codex login --device-auth` (`sign_in`), and installs with OpenAI's
`install.sh` (`installer`). `sandbox_check` runs `true` in the read-only sandbox: where that fails (a container with
Docker's default seccomp profile, codex 0.179 on Debian) `without_sandbox` makes it full access with `untrusted`
approvals. Both ways were run with the real codex in a container: with the sandbox no card for a write in the vault,
without it one.

## Known gaps

- A conversation started while mail was off, or before Relay gave codex the mail tools, doesn't get them: codex takes tools
  only when a thread starts.
- Subagents of a codex that still starts them with `spawnAgent` (before 0.179) are not listed.
- "Accept for the session" and exec-policy amendments are not offered: a card is allow or deny once.
- Sessions from the thread index are all reported idle, so the app does not follow a Codex turn running in a terminal.
- Tokens are unpriced (no public per-token prices for the ChatGPT plan's models); the Usage view counts them as such.
- Models and efforts are global lists; a model that does not take the chosen effort is left to Codex to refuse.
- Archived rollouts (`archived_sessions/`) are not counted.
- The bridge is Rust, run as a subcommand of the app. Only the test's stand-in app-server needs python3.
