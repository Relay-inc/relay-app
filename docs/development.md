# Developing Relay

How Relay is built and how to run it from source. Using Relay: the [README](../README.md). Contributing:
[contributing.md](contributing.md). Design and layout: [`DESIGN.md`](../DESIGN.md). Frontend layers:
[frontend-architecture.md](frontend-architecture.md).

Relay is a Tauri shell around the real coding-agent CLIs (`claude`, `codex`, `opencode`, `pi`, `agy`), running on their own
logins, never an API key.

## Run

```sh
pnpm install
pnpm tauri dev
```

Needs Rust, pnpm, Claude Code at `~/.local/bin/claude` (logged in), and iTerm
for "open in terminal".

On first start the main window offers a starter vault: Start copies `src-tauri/resources/default-vault` to
`~/Relay` (a vault already there is kept) with `.claude -> System` linked, and uses it. "I have a vault" asks for
the vault folder instead and shows what it found in it. No conversation, terminal or snapshot runs until a vault is
saved. `scripts/check-default-vault.py --vault <your vault>` checks the starter vault (and the team starter a workspace starts as, `src-tauri/resources/team-vault`) holds nothing from a real one. Change it later in
Vault › Settings… (Cmd-,). Vaults differ, so the app keeps a mapping per vault in `settings.json`:

```json
"vault": "/Users/me/vault",
"vaults": { "/Users/me/vault": {
  "workState": "Contexts/Personal/State/work-state.md",
  "reminders": "Contexts/Personal/State/reminders.md",
  "notes": "Contexts" } }
```

Paths are relative to the vault (absolute ones work too). Picking a folder detects them: the
`System/` layout, the old `Resources/Meta/Claude/` one, else a search by file name; symlinks are
resolved. Only `workState` is required; a missing `reminders` file is created by the first reminder you add (default `reminders.md` in the vault root).

`pnpm tauri build` builds the .app.

## How it works

| Part                                                                                               | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| -------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `src-tauri/src/lib.rs`                                                                             | All Tauri commands. Starts one process per conversation through its agent provider, with the vault as cwd and the login-shell PATH, and passes the provider's normalised events to the webview. See [Agent providers](#agent-providers).                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `packages/agent-registry`, `src-tauri/src/agents.rs`, `src/shared/plugins.ts`                      | The registry of the agent providers, `settings.agents` and sessions.json.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `packages/relay-orch`, `src-tauri/src/orch.rs`                                                     | The orchestrator: its workers, their tools, worktrees, checks, reviews and pull requests. The crate knows nothing of Tauri, what it needs goes through its `Host` trait; `orch.rs` is the app's host, `packages/relay-server/src/orch.rs` the server's.                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `src-tauri/src/snapshot.rs`                                                                        | One read-only JSON snapshot of the vault: work-state index, each project's `## Open`, reminders, `claude agents --json`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `packages/agent-claude/src/permission.rs`                                                          | Claude Code's permission requests and questions over the pipe (`--permission-prompt-tool stdio`): a `can_use_tool` control request becomes a card in `pending/<id>.json`, the user's answer a control response on stdin. The card is a file, so a waiting question survives an app restart.                                                                                                                                                                                                                                                                                                                                                                                  |
| `src/shared/`                                                                                      | What every layer uses: `i18n.ts` + `locales/` (UI strings in English, Dutch, French and German; `useT()` in a component, `t(key)` elsewhere, `tr()` in `lib.rs` for the menu bar and errors; the language follows macOS unless set in the settings), `plugins.ts` (the provider and agent registries), `icons.ts`, `markdown.ts`.                                                                                                                                                                                                                                                                                                                                            |
| `src/domain/<context>/`                                                                            | Pure types and rules per bounded context (conversations, agents, workspace, navigation, mail, board, reminders, pull-requests, usage, settings), unit tested with `node --test`. The agent events go through one reducer, `applyAgentEvent`.                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `src/application/<context>/`                                                                       | One Zustand + Immer store per context (`use<Context>Store`) and its use cases: loaders, actions, polls. `boot.ts` is the main window's start: settings, language and vault, the conversations from earlier versions, the listeners and polls.                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `src/infrastructure/`                                                                              | The only code that talks to the outside: `backend.ts` (every Tauri command and event, typed), `storage.ts` (localStorage), `window.ts`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `src/ui/`                                                                                          | React 19 with the React Compiler, styled with Tailwind: `app/` (the window's grid, shortcuts and link handling), `features/<context>/` (`<Context>View.tsx` is the container), `components/` (permission card, image thumbnails, tool line, markdown), `hooks/`, `styles/`. Layers and rules: [docs/frontend-architecture.md](frontend-architecture.md).                                                                                                                                                                                                                                                                                                                     |
| `src/application/reminders/`, `src/ui/features/reminders/`                                         | Reminders. Klaar, Morgen, +1 week and a date picker go through the vault's `System/scripts/reminder-digest.py`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `src-tauri/src/calendar.rs`, `src/domain/calendar/`, `src/application/calendar/`                   | Google calendars, read through each one's secret iCal address (kept in the keychain, service `relay-calendar`, never in settings.json or the webview). The meetings of the next 12 hours, recurring ones expanded; the ones about to start sit at the top of Waiting with a banner 5 minutes before, and a meeting note or a briefing about one starts from its card (restricted, like a conversation about a mail).                                                                                                                                                                                                                                                         |
| `src/application/board/`, `src/ui/features/board/`                                                 | The board in the sidebar, one per switched-on integration. Moving a card writes to the tracker right away. See [Integrations](#integrations).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `src-tauri/src/providers.rs`                                                                       | The backend registry of the integrations: token in the keychain, the curl call, settings migration.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `src-tauri/src/secrets.rs`                                                                         | Every secret of the app (integrations, plugins, mail, calendars) on one set of names: the login keychain through `/usr/bin/security` on macOS (the tool made every existing entry, so reading them from the app itself would ask for approval per entry), Credential Manager through the `keyring` crate on Windows (`<account>.<service>`). Tests use a map in memory.                                                                                                                                                                                                                                                                                                      |
| `packages/`                                                                                        | The integrations and the agent providers, one package each (TypeScript + Rust + strings + tests), and `board-core` and `agent-core`, their contracts.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `src-tauri/src/vault.rs`, `src/application/workspace/vault-setup.ts`, `src/ui/features/workspace/` | The per-vault mapping: detection, found / missing, the first-launch screen and the mapping rows in Settings.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `src-tauri/src/machines.rs`, `mirror.rs`, `machine_git.rs`                                         | Work machines (relay-server in the LAN, `packages/relay-server`): pairing, where a conversation runs, the vault's mirror there. A machine's page on Organisations and servers connects it to GitHub with a code typed on github.com (the token stays on the machine, sealed like the mirror) and lists its repos with Push and To Mac (a snapshot on `relay/<machine>`, fetched into this Mac's checkout without checking it out). A conversation about a project with a repo gets that repo at its first start there, cloned or fetched, as an extra folder next to the mirrored vault it runs in. Moving it back to this Mac with work not pushed in that repo asks first. |
| `src/settings.tsx`, `src/application/settings/`, `src/ui/features/settings/`                       | Settings window: vault folder, per-project icon and label, Integrations (board providers, GitHub), Agents, language, Workspaces (the shared workspaces, a page each), Organisation (a server's organisation and SSO, shown with a fully paired machine), Machines.                                                                                                                                                                                                                                                                                                                                                                                                           |

State lives in `~/Library/Application Support/be.laurentmeersman.relay/`: `settings.json`,
`sessions.json` (conversation to session id, and to its provider when that is not Claude Code) and `pending/`. Board provider tokens sit
in the keychain (`vault-app.<provider>`, account `token`, so `vault-app.productive`) and never reach the webview.

## Integrations

The sidebar board shows one of these per vault project. (The agents that answer in the conversations are the other kind of package: [Agent providers](#agent-providers).) Set them up under Vault › Settings… › Integrations; every
secret goes to the keychain (service `vault-app.<id>`), never to settings.json or the webview. How to get a
key and what the backend lets through is in each package's README.

| Tracker         | Project › board                       | Package                                                                                     |
| --------------- | ------------------------------------- | ------------------------------------------------------------------------------------------- |
| Productive      | project › board                       | [`packages/integration-productive`](../packages/integration-productive/README.md)           |
| Trello          | workspace › board                     | [`packages/integration-trello`](../packages/integration-trello/README.md)                   |
| Linear          | team › all issues or a Linear project | [`packages/integration-linear`](../packages/integration-linear/README.md)                   |
| GitHub Projects | user or organization › project        | [`packages/integration-github-projects`](../packages/integration-github-projects/README.md) |

### Layout

Each tracker is one self-contained package in a pnpm workspace (`pnpm-workspace.yaml`) and a Cargo workspace
(the root `Cargo.toml`, with `src-tauri` as a member). The app depends on them and registers them at compile
time, no plugin loading (plugins, below, are a separate thing).

```
packages/
  board-core/                 the contract, nothing tracker-specific
    src/types.ts, i18n.ts     BoardProvider, Card, Column, Field, Ctx, …; Locales, translator
    src/lib.rs                Provider, Text + t, path_ok, only_keys
  integration-<id>/           one tracker (productive, trello, linear)
    src/index.ts              the BoardProvider, with its glyph
    src/map.ts                the response mapping, pure (Trello, Linear)
    src/locales.ts            its UI strings in en, nl, fr, de
    src/lib.rs                the backend Provider: base URL, allowlist, headers, errors, secrets
    tests/, tests/fixtures/   the mapping on fixture JSON; the Rust tests sit in lib.rs
    README.md                 setup and what the allowlist permits
src/shared/plugins.ts         PROVIDERS, the webview registry
src-tauri/src/providers.rs    PROVIDERS, the backend registry; keychain, curl, settings migration
```

Strings: a package's `locales.ts` is typed with `Locales<Key>` (English is the reference), so a missing key in
any language fails `tsc`, as it does for the app's own `src/shared/locales/`. The app merges them into its dictionaries
as `<id>.<key>` (`src/shared/i18n.ts`); in the package, `translator<Key>(id)` is its `t`. Its native error strings
are a `Text` table in `lib.rs`.

### The contract

**Backend**, the package's Rust crate: a `board_core::Provider` (`pub const PROVIDER`), registered in `PROVIDERS` in `src-tauri/src/providers.rs`.

| Field                               | What it does                                                                                                                                                                  |
| ----------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`, `name`                        | `"productive"`, `"Productive"`. The id keys `settings.integrations.<id>` and the keychain service `vault-app.<id>`.                                                           |
| `text`                              | Its native strings (errors) in en, nl, fr, de, looked up with `board_core::t`.                                                                                                |
| `defaults(&mut cfg)`, `check(&cfg)` | Fill in and validate `settings.integrations.<id>` on every load and save. Keep `on` (bool, sidebar row shown).                                                                |
| `ready(&cfg)`, `not_ready`          | Whether the config is complete enough to call the API, and the `text` key of the error when not.                                                                              |
| `secrets`                           | The keychain accounts under `vault-app.<id>` that must all be there: `["token"]` for Productive and Linear, `["key", "token"]` for Trello.                                    |
| `url(cfg, method, path, body)`      | The full URL for a call the webview asks for, `None` when that method and path are not allowed. This is the allowlist: keep it to reads plus the one write that moves a card. |
| `headers(cfg, secrets)`             | The headers carrying the secrets, in the order of `secrets` (and content type).                                                                                               |
| `ok(body)`                          | Whether a 2xx answer is a success. `true` for REST; Linear (GraphQL) answers errors with 200 and `errors`.                                                                    |
| `error(code, body)`                 | An error answer as one line.                                                                                                                                                  |
| `actions`                           | What an agent may do with the tracker through `relay` (see [Agent actions](#agent-actions)): each builds its own request from checked arguments, so it is its own allowlist.  |

The app's commands (all take `provider`): `integration_status` (on, ready and a token), `integration_has_token`,
`integration_token(token, account?)` (save one secret, `token` by default; `""` without an account removes them all), `integration_call(method, path, body)`. The call runs curl
with the token over stdin; the webview never sees it. The keychain, curl and the commands are the app's, not a package's.

**Webview**, the package's TypeScript (`src/index.ts`, default export): a `BoardProvider<Key>` from `@relay/board-core`, registered in `PROVIDERS` in `src/shared/plugins.ts`.

```ts
interface BoardProvider {
  id: string; name: string; glyph: string;             // glyph: 16×16 SVG body
  strings: Locales<Key>;                               // its UI strings, en/nl/fr/de
  projects(ctx): Promise<Opt[]>;                       // level 1: Productive project, Trello workspace, Linear team
  boards(ctx, project): Promise<Opt[]>;                // level 2: Productive board, Trello board, Linear project
  groupings?: { id: string; label: Key }[];           // more than one column layout (Productive: lists, statuses); first is default
  columns(ctx, ref, group?): Promise<Column[]>;        // task lists, lists, workflow states
  cards(ctx, ref): Promise<Card[]>;
  move(ctx, ref, card, toColumn, group?): Promise<number | void>; // resolves with the new placement if known
  search?(ctx, q): Promise<Hit[]>;                     // Cmd-K: matching cards on any board, each with its BoardRef
  url(ctx, ref, cardId): Promise<string>;              // the card in the browser
  detail?: CardDetail;                                 // right panel as data: view(d) gives fields, description, feed, files,
                                                       // actions; the app draws it. act() runs comment, status, assignee, attach
  reset?(): void;                                      // drop caches
  settings: { fields: Field<Key>[]; tokenLabel: Key; help: Key; test(ctx): Promise<string>;
              allBoards?(ctx): Promise<BoardOpt[]>; import?: {...} };
}
```

`ctx` is `{ config: settings.integrations.<id>, call(method, path, body?), upload(url, fields, file) }`; `upload` posts a
file as a form to a URL the backend's `upload` allows (Productive: its S3 bucket), without the secrets. A card's column in a
grouping other than the first is `card.in[group]`. `ref` is a `BoardRef`
`{ provider, project, board }`. Settings › Integrations draws a pane per provider from `settings.fields`
(each a string in `integrations.<id>`; a `secret` field goes to the keychain under its key instead, a `check`
field is a checkbox stored as a boolean), with the sidebar switch, the token and a Save that runs `test`.
A provider with `allBoards` (one call for every board) also gets a board picker per vault project there.

A vault project maps to at most one board: `settings.boards[<vault project>] = BoardRef`, set from the
board's header. Opening the board after a conversation in that project shows the linked board.

Settings from before the providers (a top-level `productive: { org, user }`) move to
`integrations.productive` with `on: true` when they are read.

### Adding an integration

1. `packages/integration-<id>/` with a `package.json` (`@relay/integration-<id>`, depending on
   `@relay/board-core`) and a `Cargo.toml` (crate `integration-<id>`, depending on `board-core`).
2. `src/lib.rs`: `pub const PROVIDER: Provider`. Keep the allowlist to reads plus the one write that moves a
   card, and test it (and the error mapping) in the same file.
3. `src/index.ts`: the `BoardProvider<Key>` with its glyph and `strings`; `src/locales.ts` in all four
   languages; the response mapping in a pure module with fixture tests in `tests/`.
4. A README: how to get the key or token, what the allowlist permits.
5. Register it: a dependency line and a `PROVIDERS` entry on each side, `src-tauri/Cargo.toml` +
   `src-tauri/src/providers.rs` and `package.json` + `src/shared/plugins.ts`, then `pnpm install`.

## Plugins (MCP Apps)

A plugin is an MCP server that Relay starts on this Mac and hosts the views of ([MCP Apps](https://github.com/modelcontextprotocol/ext-apps),
spec revision 2026-01-26). Add one under Settings › Plugins (a command, arguments, environment and secrets) or import it
from Claude Code's MCP config; saving it starts the server and lists its tools and views. Secrets live in the keychain
(`vault-app.plugin.<id>`, one entry per name), never in `settings.json` (`plugins`) or the webview.

A plugin with a `ui://` resource (`_meta.ui.resourceUri` on a tool, or a listed resource) shows in the sidebar, with a tab per view when it has more than one. Its HTML is
served from the `relay-plugin://` scheme with the Content-Security-Policy its `_meta.ui.csp` declares (default: nothing
but inline script and style, no network) and shown in an iframe with `sandbox="allow-scripts"`: an opaque origin, so no
Tauri IPC and no access to the app. The view talks to Relay over postMessage (`ui/initialize`, `tools/call`,
`ui/open-link`; `src/domain/plugins/bridge.ts`), and the backend (`src-tauri/src/plugins.rs`) runs only tools the plugin
allows and whose `_meta.ui.visibility` includes `app`. The agent is not involved: it reaches MCP servers through Claude
Code. Not yet: views inside conversations, display modes, model context and permissions requests (camera, microphone).
`packages/plugin-example` is a server and view without dependencies to start from.

## Agent providers

The conversations run on a coding-agent CLI: Claude Code, Codex, OpenCode, Pi or Antigravity. Each is one package `packages/agent-<id>/` (Rust + TypeScript + strings + tests) implementing the contract in
[`packages/agent-core`](../packages/agent-core/README.md). The app owns the processes, `sessions.json`, the pending folder,
the settings and the commands; a provider builds its command line, turns its output into normalised events, reads its
own transcripts and logs, and reports its limits and tokens.

|                        | Claude Code                                                                  | Codex                                                                                                                                                                                                                                                                                                                       | OpenCode                                                                              | Pi                                                                                        | Antigravity                                                                                                                  |
| ---------------------- | ---------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Package                | [`agent-claude`](../packages/agent-claude/README.md)                         | [`agent-codex`](../packages/agent-codex/README.md)                                                                                                                                                                                                                                                                          | [`agent-opencode`](../packages/agent-opencode/README.md)                              | [`agent-pi`](../packages/agent-pi/README.md)                                              | [`agent-antigravity`](../packages/agent-antigravity/README.md)                                                               |
| Permissions            | cards, over the pipe (`--permission-prompt-tool stdio`), with "Always allow" | cards: command and patch approvals                                                                                                                                                                                                                                                                                          | cards: `permission.asked` (edits, commands, fetches ask by default)                   | none (pi runs every tool call)                                                            | cards: `session/request_permission` (edits and commands ask by default)                                                      |
| Runs as                | `claude -p` stream-json, one process per conversation                        | `codex app-server` (JSON-RPC over stdio) behind its bridge (`relay --codex-bridge`)                                                                                                                                                                                                                                         | a private `opencode serve` (HTTP + SSE) behind its bridge (`relay --opencode-bridge`) | `pi --mode rpc` (JSON lines over stdio), no bridge                                        | `agy acp` (Agent Client Protocol, JSON-RPC over stdio) behind its bridge (`relay --antigravity-bridge`)                      |
| Questions              | yes (AskUserQuestion)                                                        | yes (request_user_input, MCP elicitations)                                                                                                                                                                                                                                                                                  | yes (`question.asked`)                                                                | no                                                                                        | no (declined)                                                                                                                |
| Thinking, images       | –, yes                                                                       | yes, yes                                                                                                                                                                                                                                                                                                                    | yes, yes                                                                              | yes, yes                                                                                  | yes, yes                                                                                                                     |
| Resume, fork           | yes, yes                                                                     | yes, yes (`thread/fork`)                                                                                                                                                                                                                                                                                                    | yes, yes                                                                              | yes (`--session-id`), yes (`--fork`)                                                      | yes (`session/resume`), –                                                                                                    |
| Subagents, titles      | yes, yes                                                                     | yes (`thread_spawn_edges`), yes (`codex exec`)                                                                                                                                                                                                                                                                              | –, –                                                                                  | –, –                                                                                      | –, –                                                                                                                         |
| Background jobs        | yes (`claude -p`)                                                            | yes (`codex exec` in Relay's own permission profile: only the vault, no network)                                                                                                                                                                                                                                            | no                                                                                    | no                                                                                        | no                                                                                                                           |
| Models, efforts        | built-in list, efforts                                                       | `~/.codex/models_cache.json`                                                                                                                                                                                                                                                                                                | `opencode models --verbose` (configured providers), model variants                    | `pi --list-models`, thinking levels                                                       | `agy models` (the account's models, the thinking level in the id), no efforts                                                |
| Session list, terminal | `claude agents`, attach / stop                                               | `state_5.sqlite` threads, `codex resume`                                                                                                                                                                                                                                                                                    | `opencode.db` sessions, `opencode --session`                                          | session files, `pi --session`                                                             | –, `agy --conversation`                                                                                                      |
| Tokens                 | `~/.claude/projects/**/*.jsonl`, priced at API list prices                   | rollout `token_count` events, unpriced                                                                                                                                                                                                                                                                                      | `opencode.db` assistant messages, with the cost OpenCode recorded                     | session files, with the cost pi computed from its prices                                  | the log its bridge keeps per conversation, unpriced                                                                          |
| Limits                 | plan limits (`api.anthropic.com/api/oauth/usage`)                            | rate-limit windows from the rollouts and the app-server                                                                                                                                                                                                                                                                     | none (OpenCode has none)                                                              | none (pi has none)                                                                        | the plan's name, no windows (Antigravity does not report what is left)                                                       |
| Workspaces             | yes: the fence's deny rules, strict MCP, auto mode (`policy::fence_in`)      | yes: Relay's guard declines a request outside the fence before it is a card, sandbox and approvals kept (`policy::guard`), a permission profile keeps `.claude` and the agents' files read-only and closes reads outside the workspace, no MCP servers, plugins or apps (`bridge::thread_params`, codex-cli 0.163 or newer) | no, main vault only                                                                   | no, main vault only                                                                       | no, main vault only                                                                                                          |
| Known gaps             | see its README                                                               | no accept-for-session; tokens unpriced                                                                                                                                                                                                                                                                                      | no limits, subagents or titles; no "always"; cost 0 where OpenCode has no price       | no permissions or questions; extension dialogs unanswered; no limits, subagents or titles | no questions, fork, subagents, titles or session list; no "always"; history only of conversations Relay ran; tokens unpriced |

**Backend**, `agent_core::AgentProvider` (`packages/agent-core/src/lib.rs`), a `pub static PROVIDER` in the package,
registered in `PROVIDERS` in `packages/agent-registry/src/lib.rs`:

| Method                                                                       | What                                                                                                                                                                            |
| ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`, `name`, `caps()`                                                       | `Caps`: persistent, images, thinking, permissions, questions, subagents, fork, terminal, background, effort, limits, title. The webview hides what is false.                    |
| `default_bin(home)`, `detect(env)`                                           | Where the CLI installs itself (the settings can override it), and `Detect { installed, bin, version, logged_in, note }`.                                                        |
| `models()`, `efforts()`                                                      | `Choice { id, label }` for the composer's picks; "" is the CLI's default.                                                                                                       |
| `command(env, launch)`                                                       | The `Command` for a conversation: args and provider env. The app sets cwd (the vault), PATH (login shell) and stdio. `Launch { key, name, model, effort, resume, fork, turn }`. |
| `input(turn)`                                                                | Persistent providers: the stdin line for a turn (`Turn { text, images }`). Per-turn providers get the turn in `launch.turn` and exit after it.                                  |
| `parser()`                                                                   | A stateful stdout-line → `Vec<Event>` function, one per process.                                                                                                                |
| `respond(request, decision)`                                                 | The stdin line that answers a permission the provider raised as an event.                                                                                                       |
| `history(env, sid, from)`                                                    | A session's messages as events from a byte offset, and the next offset.                                                                                                         |
| `in_pieces()`                                                                | Whether the pieces between offsets add up to the whole, so a phone keeps what it read and asks for the rest. False when not told.                                               |
| `sessions`, `subagents`, `agent_log`, `terminal`, `stop_background`, `title` | Terminal and background sessions, subagents, "open in terminal" (`Terminal::Resume/New/Attach` → a shell command), the conversation title. All optional.                        |
| `limits(env)`, `usage(env, since)`                                           | Usage, below.                                                                                                                                                                   |

`env` is `Env { home, vault, path, bin, pending, opts }`; `opts` is the provider's own settings object
(`settings.agents.providers.<id>`, read with `env.opt(key)`).

**Accounts** (`caps.accounts`, Claude Code and Codex): `opts.accounts` lists extra logins as `{name, dir}`, each its
own config folder (`account_env()`: `CLAUDE_CONFIG_DIR`, `CODEX_HOME`); `opts.active` is the one new conversations start on ("" is the CLI's own, `~/.claude`) and
`opts.auto` switches. The app sets `opts.account` to the folder a process or a limits call is for, keeps it per
conversation in `sessions.json` (`{provider, sid, account}`) and reads every account's limits. With `auto` on, a
conversation whose account is used up (a window at 100% that applies to its model, or a turn refused for its limit) moves
to the next signed-in account with room on its next message, once idle: the process restarts there and the provider takes
its transcript along (`carry`). Without `caps.switches` (Codex) a conversation stays on the account it began on
(`session_account`): `auto` and the composer's own pick do nothing, only new conversations go elsewhere. A removed account keeps its conversations: they resume on the folder `sessions.json` recorded.

**Events** (`agent_core::Event`, JSON with `type` in snake_case), sent as the Tauri event `agent` with
`{project, provider, event}`: `session {id}`, `text {text, delta}`, `thinking {text, delta}`, `tool_call {id, name, input}`,
`tool_result {id, error}`, `permission {request}`, `turn_end {ok, error, usage, duration_ms}`, `error {text}`; the app adds
`stderr {text}` and `exit`. History uses the same events plus `user {text, images}` and `time {at}` (before the events of each
transcript line, so the app can time a turn it follows from the transcript). Tool calls use the canonical names
where they match (Read, Write, Edit, Bash, Grep, Glob, WebSearch, WebFetch, Agent, Skill, TodoWrite, with input keys
file_path, command, pattern, query, url, description), so the webview words them well.

**Permissions** go through one folder for every provider (`agent_core::pending`): a request is `pending/<id>.json`
(`{id, project, provider, kind: "tool" | "question", tool_name, input, relay, at}`, plus `request_id` and `suggestions` for
Claude), the answer `<id>.answer.json` (`{behavior: "allow", updatedInput, updatedPermissions?}` or `{behavior: "deny", message}`;
a question has `input.questions` and is answered with `updatedInput.answers`). A provider raises `Event::Permission` (Claude's
`can_use_tool` request is turned into a card by the app): the app writes the file with `relay: true` and passes the user's
decision to `respond`, writing its line to the process's stdin. A card of Claude's is also in the broker's replay after an app
restart, with the same id. Files from before the providers read as Claude's.

**Usage**: `limits(env)` gives `Limits::On { plan, windows: [Window { id, label, name, pct, resets }] }` or
`Limits::Off(reason)`; `label` and `off.<reason>` are keys in the provider's own strings. The app asks at most once a
minute per provider. `usage(env, since)` gives `Record { at, model, session, vault, input, output, cache_read,
cache_write, cost }`, read incrementally (`agent_core::usage::Tail` keeps an offset per log file). The app aggregates
per provider (today, this week, by model, the vault's conversations) and over all of them (`usage_tokens`,
`usage_limits`). The Usage view shows a section per switched-on provider and the total; the sidebar count is the most
constrained window over all providers.

**Webview**, the package's TypeScript (`src/index.ts`, default export): an `AgentProvider<Key>` from
`@relay/agent-core` (`id`, `name`, `glyph`, `strings` in en/nl/fr/de, optional `modelName` and `options`: selects shown
in Settings › Agents and stored next to `on` and `bin`, the first choice the default), registered in `AGENTS` in
`src/shared/plugins.ts`. Its strings are merged into the app's as `<id>.<key>`; the app looks up `limits.loading`,
`off.<reason>`, each window's `label`, `tokens.reading` and `set.help`.

**Settings** (Settings › Agents): `settings.agents = { default, providers: { <id>: { on, bin, …options } } }`, Claude Code
on by default, the others off. The composer shows an agent pick next to model and effort when more than one is on; a conversation keeps its
agent once it has a message. `sessions.json` maps a conversation key to a session id string (Claude Code, as before the
providers, so old files and old builds keep working) or to `{provider, sid}`. Terminal keys are `t:<sid>` (Claude Code)
or `t:<provider>:<sid>`.

### Adding an agent provider

1. `packages/agent-<id>/` with a `package.json` (`@relay/agent-<id>`, depending on `@relay/agent-core`) and a `Cargo.toml`
   (crate `agent-<id>`, depending on `agent-core`).
2. `src/lib.rs`: `pub static PROVIDER` implementing `AgentProvider`. Set `caps` honestly: the webview hides what is false.
   - `default_bin` and `detect`: where the CLI installs itself; not installed, `installed: false` and a `note` with the
     install command (Settings shows it next to the status); `logged_in` only when the provider can really tell.
   - `command` (+ `input` for persistent providers): remove API keys from the environment when it should run on the
     user's subscription; check every id that goes on a command line (`valid_session`, `safe_model`).
   - `parser`: the output as `Event`s, in its own module, tested on fixture files in `tests/fixtures/` (live runs,
     trimmed, where you can; say which were written from docs). One `turn_end` per turn, also when it fails.
   - Permissions: raise `Event::Permission` and answer in `respond`, or use the pending folder directly. A request the
     app has no card for must be declined, never left waiting.
   - `history`, `sessions`, `terminal` from the CLI's own storage, read-only.
   - Usage: `usage(env, since)` as `Record`s (`cost` None when there is no price), `limits(env)` only where the CLI
     reports them, else `caps.limits` false.
3. `src/index.ts` with its glyph, `strings` and optional `options` (settings selects, read back as `env.opt(key)`);
   `src/locales.ts` in all four languages with `limits.loading`, `off.<reason>`, each window's `label`,
   `tokens.reading` and `set.help` (which should say how to install it); tests in `tests/` (at least the keys of every
   language and `modelName`).
4. A README: how to install it, how it runs, where it logs, how it asks for permissions and reports usage, what ran
   live and what did not, known gaps. A column in the table above.
5. Register it: a dependency line and a `PROVIDERS` entry on each side, `src-tauri/Cargo.toml` +
   `packages/agent-registry` and `package.json` + `src/shared/plugins.ts`, then `pnpm install`.
6. `pnpm build`, `pnpm test` and `cargo test --workspace`.

## Agent actions

Everything an extension can do is also a shell command for the agent in a conversation, whatever provider runs
it: `relay help` lists the actions available there, `relay <extension>.<action> key=value …` (or one JSON object,
or `-` for JSON on stdin) runs one and prints JSON. `src-tauri/src/actions.rs` holds the registry, the policies,
the socket the app listens on and the CLI side.

- `relay` is a script the app writes to its data folder (`bin/relay`, `exec <this binary> --cli "$@"`) and puts first
  on every agent's PATH, with `RELAY_CONVERSATION` set to the conversation's key. The CLI asks the app over
  `$TMPDIR/relay-agents/relay.sock` (mode 0600); a call from anything that is not a running conversation is refused.
- Extensions: the board providers' `actions` (Productive projects, task lists, task search and read, comments,
  services, time entries; Trello boards, lists, card search and read, cards, comments; Linear teams, issue search
  and read, issues), mail (`search`, `read`, `thread`,
  `attachment`, `save_draft`, the relay-mail tools), the vault's reminders (`list`, `add`, `done`, `push`),
  `knowledge.search` (docs/workspaces.md, Teams) and the app's own conversations (`conversation.list`, `search`,
  `read`, `waiting`, `start`, `send`, `stop`, `rename`, `move`, `archive`, `reopen`) and projects (`project.list`, `read`,
  `create`, `create_context`, `set_state`, `set_repos`) and, with Files on, pages (`page.search`, `list`, `links`,
  `history`, `templates`, `create`, `daily`, `duplicate`, `move`, `restore`, `pin`, `open`), the user's day (`today.queue`,
  `time`, `snooze`, `hide`, `bring_back`, `plan`) and its meetings (`meeting.read`, `prepare`,
  `wrap_up`, `recordings`, `record`, `stop_recording`, `retry_recording`, `import_recording`, `cancel_recording`)
  and, with GitHub on, pull requests (`pr.list`, `read`, `diff`, `start_review`, `review`, `merge`) and, with a tracker
  connected, its boards (`board.list`, `read`, `search`, `card`, `create`, `move`, `comment`, `assign`, `label`, `start`). Only set-up extensions are listed.
- What the app's window does (its conversations, projects and pages, and what follows) is defined in `commands/window.json`: name,
  arguments, read or write, default policy. The registry reads that file and, once the caller, its access and the
  policy are checked, passes the call to the window used last (`windows::ask`, event `relay-command`).
  `src/application/relay-commands.ts` (pages: `relay-pages.ts`, Today and meetings: `relay-today.ts`, pull requests: `relay-prs.ts`, boards: `relay-boards.ts`) answers it with the use case the app's own buttons call. A new one is an entry in
  that file and a function there; a test compares the two.
- A conversation sees the conversations of its own workspace only, never the orchestrator's own. One about a mail is
  listed without its title, and a conversation that reads it counts as one that read mail itself. Text of a
  conversation is as untrusted as what its agent read. On Windows these actions are off (Windows, below).
- Changing a conversation asks first by default. The window checks such a call before the card shows (`check`), so the
  card names the conversation by its title and a call that cannot work never reaches the user. A message starts with
  the conversation it came from (`prompts/conversation/from-conversation.md`): its agent must not take it for the user's
  word. An agent whose conversation holds mail text is asked for each change whatever the policy, and what it starts or
  writes to counts as holding it too. The orchestrator's workers are left alone.
- There is no command to read or write a page's text: a page is a file, an agent has its own tools for that. What
  `page.*` adds is what a file tool does not know: the index, links that follow a move, templates and versions. A page
  is one the workspace lists, so no link leads out of it, and the pages the workspace runs on (`CLAUDE.md`, `System/`,
  the templates) are not changed this way.
- `today.*`, `meeting.*` and `pr.*` are for conversations in the user's own vault only, to read and to change: the day holds
  items of every workspace. An item about a mail comes without its title. An agent cannot put away an item an agent
  waits on, nor mark one done (that can archive a mail or close a ticket). It drafts a wrap-up; the user accepts it.
- `always_asks` in `commands/window.json` marks an action that shows a card each time, also when the user lets the
  extension's actions run: turning on the microphone, throwing a recording away, posting a review, merging. Settings
  offers no Runs for it.
- `pr.*` reaches the pull requests of the projects' repos and the ones in the user's lists, not every repo their GitHub
  login reads. What the card showed comes back with the call that runs (`shown`): a review or a merge is refused when
  the pull request is at another commit by then, and gh gets the commit too (`--match-head-commit`). A merge needs green
  checks, as on the phone.
- `board.*` is one set of actions for every tracker with a board (`BoardProvider`), next to the trackers' own (`productive.*`,
  `trello.*`, `linear.*`), which reach what only that tracker has. What the user keeps agents from in a tracker holds
  for its boards too (`keptOut` in `src/domain/board/relay.ts`: access off, or the same action on Never).
- `commands/coverage.json` is the inventory: every Tauri command, by the action that does it, the area that still needs
  one, or why it stays with the user (agent access and policies, answering a card, secrets and sign-ins, devices,
  people). `pnpm test` fails for a new command that is in none of them.
- Per extension, **agent access** on or off (off: not listed, every call refused), and per action a policy:
  `auto` runs, `ask` shows a card in the conversation (the pending folder, like a permission; the command waits for
  it), `deny` refuses. Reads default to `auto`, writes to `ask`, a mail draft and the reminders to `auto`. Both are set in each
  extension's Agent access section in Settings (Integrations › the extension, reminders under General, knowledge under Workspaces, conversations, projects, pages, Today, meetings, pull requests and boards under Privacy & access) and kept in
  the vault's `.relay/config.json`, read on every call, so a hand edit applies at once:

  ```json
  "actions": { "productive": { "*": "ask", "add_time": "auto" }, "trello": { "access": false }, "linear": "auto" }
  ```

  The agent works in the vault, so Claude Code is denied `Edit(./.relay/**)` and Codex's sandbox keeps `.relay`
  read-only (its default sandbox, on macOS): it cannot hand itself permissions.

- Mail actions only run for an agent with a control pipe (`caps.control`: Claude Code and Codex). A session that holds mail text keeps its own permission mode, it only stays
  on this Mac (see `mark_tainted` in lib.rs).
- Claude Code runs `relay` without a Bash card (`Bash(relay *)` in its allowed tools, so the action's own policy
  decides) and learns about it from one `--append-system-prompt` line. The other providers have `relay` on their
  PATH but are not told about it, and their own approval asks for each command.

## Prompts

Every prompt Relay sends to a model is a markdown file in `prompts/`, one folder per area (`mail/`, `meetings/`,
`pull-requests/`, `time/`, `pipeline/`, `orchestrator/`, `conversation/`). The files hold the text as sent, in the
language it is sent in (the prompts are not localised), without the trailing newline an editor adds: read that way.
To change a prompt, edit its file.

- The frontend imports them as text in `src/shared/prompts.ts` (`?raw`; `pnpm test` loads them with
  `scripts/raw-register.mjs`): `prompts.mail.draft`. Rust reads the same files with `include_str!` and
  `agent_core::prompt::text`.
- A prompt with values has `{{name}}` placeholders, filled by `fill(template, { name: value })` in TypeScript and
  `agent_core::prompt::fill(template, &[("name", value)])` in Rust. A placeholder without a value, or a value without a
  placeholder, throws (panics), and a value that itself holds `{{x}}` is left alone.
- What is data stays in the code: a meeting's title and guests, the lines of a ticket, a status. A new prompt is a new
  file, imported in `src/shared/prompts.ts` or `include_str!`'d where it is used. `src/shared/prompts.test.ts` and the
  Rust tests render every prompt and check nothing is left unfilled.

## Other folders

- `design/`: mockups and screenshots per iteration, most of it gitignored.
- `spike/`: the throwaway scripts that proved stream-json plus a permission MCP tool works.

## Tests

```sh
cd src-tauri && cargo test   # the app
cargo test --workspace        # the app and every integration crate, from the repo root
pnpm test                     # the packages' and src/domain's pure TypeScript (node --test)
pnpm exec tsc --noEmit        # types
pnpm lint                     # ESLint, the layer boundaries and the React hooks rules included
pnpm check:compiler           # the React Compiler compiles every component and hook in src/ui
pnpm format:check             # Prettier
```

CI (`.github/workflows/checks.yml`) runs the TypeScript checks plus `vite build` on macOS and Windows, and beside them,
as a second job, `cargo check`: on macOS with the tests. On Windows the app's unit tests build but do not run yet (a test that makes a
symlink or reads a Unix file mode is `#[cfg(unix)]`), relay-server's unit tests run, its e2e tests build, and its update
test runs.
Unix-only calls that remain sit behind `cfg` gates with stand-ins (`src-tauri/src/platform.rs`), each with a
`ponytail:` comment. A vault works there: `.claude` is a directory junction, sync leaves out names NTFS refuses, and
the vault check lists Git Bash, jq and Python 3 when they are missing (docs/workspaces.md, Members on Windows).
The window on Windows comes from `src-tauri/tauri.windows.conf.json` (merged over `tauri.conf.json`): the native title
bar, opaque, no sidebar material, so the css paints the sidebar (`:root[data-os="windows"]`). It has no menu bar: the
main window takes the menu's keys itself (`menuKey` in `src/application/boot.ts`). A default shortcut says `mod` for
the command key, ⌘ on macOS and Ctrl on Windows, and `bindingLabel` writes it the platform's way
(`src/domain/settings/shortcuts.ts`, the platform from `src/shared/platform.ts`). Banners are toasts through
`tauri-plugin-notification`, a second start and a `relay://` link reach the running window through
`tauri-plugin-single-instance`, both Windows-only dependencies. The harness runs the Windows side with
`?platform=windows`.
A meeting on Windows records the microphone and the default output device, which cpal opens as WASAPI loopback, then
reads and resamples the tracks in-process at Stop (`read_16k` in `src-tauri/src/meeting.rs`) instead of `afconvert`,
and keeps the 16 kHz WAV mix (~115 MB an hour) where the Mac keeps m4a. Whether the microphone is switched off comes
from the privacy settings in the registry (`src-tauri/src/permissions.rs`), checked before the recording starts.
The speech models (dictation and meetings, `src-tauri/src/dictation.rs`) run on transcribe.cpp through the
transcribe-cpp crate, linked statically: on Metal on an Apple silicon Mac, on the CPU on an Intel Mac (as in Handy,
ggml-metal's shader compile can hang on an AMD GPU) and on Windows. transcribe-cpp-sys builds transcribe.cpp and ggml
with cmake and MSVC and ships its bindings generated, so no libclang: the `windows-latest` runner has cmake and MSVC, so
`cargo check` there compiles it for real. A build on another Windows machine needs the Visual Studio C++ tools and
cmake. ggml optimises for the CPU it is built on: a Windows release build sets `TRANSCRIBE_CMAKE_ARGS=-DGGML_NATIVE=OFF`
in its environment (transcribe-cpp-sys passes it to cmake), which builds for AVX2, or the app may not start on an
older CPU. Vulkan (transcribe-cpp's `vulkan`) is not in: it needs the Vulkan SDK on the build machine and ships as DLLs
(`dynamic-backends`). Each model is one GGUF file from Handy's catalog (`@handy-computer/models`), pinned to a commit
of its Hugging Face repo with its SHA-256, downloaded from Hugging Face or else Handy's mirror; the download checks it
with `sha2`, curl comes with Windows 10 and later.
Dictation from any app (`src-tauri/src/anywhere.rs`) registers its shortcuts through tauri-plugin-global-shortcut on
Windows too (global-hotkey's `RegisterHotKey`, a release is polled). Pasting there needs no permission: the window in
front when the shortcut went down (`GetForegroundWindow`) gets the focus back if it lost it, the clipboard's formats
that are plain memory are kept aside (GDI handles such as `CF_BITMAP` are not, Windows makes them again from
`CF_DIB`), the text goes on it, Ctrl+V goes out through `SendInput` once the shortcut's modifiers are up, and the
clipboard comes back 400 ms later unless something else was copied. The defaults there use Ctrl instead of the Win key,
Alt+Space and Alt+Shift (`keys` in `anywhere.rs`, `defaultShortcuts` in `src/domain/settings/voice.ts`).
The Artifact drawer's live page (`src-tauri/src/design.rs`) is the same Tauri child webview on Windows, a WebView2. Its sign-in
popup needs no code there: wry answers an allowed `NewWindowRequested` with `SetHandled(false)`, so WebView2 opens its
own popup window with the opener's profile, and handles that window's `window.close()` (the macOS side needs a
WKUIDelegate for that). The picture for `--screenshot` (`screenshot.rs`) is `ICoreWebView2::CapturePreview` as PNG into a memory
stream, through `with_webview`.

The fence for Claude Code on Windows (`policy::fence`): Claude Code turns a Windows path into its POSIX form before it
matches a permission rule, `C:\Users\alice` is `/c/Users/alice` (code.claude.com/docs/en/permissions, read 2026-11-10).
`platform::claude_rule_path` writes every path of the fence that way (`Read(//c/Users/alice/Team/**)`: `/` separators,
the drive as `/c`, `\\?\` dropped, the case of the rest kept), and Relay's guard reads a rule back through
`platform::from_claude_rule_path` before it compares paths the Windows way (`norm_path`). A vault on Windows must be on
a drive letter (`policy::fenceable`): those docs name no rule form for a network share and tell to map one to a drive.
The transcript folder under `<config>/projects/` is `agent_claude::slug` of the path as on macOS, `C:\Users\me\x` is
`C--Users-me-x` (as shown in anthropics/claude-code issues 39413 and 86685). Not verified on Windows yet: whether
Claude Code matches rules there without regard to case, what it does with a rule for a share (`///server/share/...`, when
Relay's data folder or a Claude config folder is on one), and whether its own slug lowercases the drive letter (those
issues show both `C--` and `c--`).

Processes and local sockets work on Windows:

- **Local sockets** (`packages/relay-remote/src/sock.rs`): named pipes behind the same calls as a Unix socket, for
  the broker, the `relay` CLI and relay-server's attach. The socket's path stays the address: `bind` makes a pipe
  `\\.\pipe\relay-<pid>-<n>` and writes its name into the file at the path, `connect` reads it there, so removing the
  file closes the address as unlinking a socket does. The pipe's DACL allows only the user, remote clients are
  refused, a client connects at identification level and only to a pipe served by a process of the same user (a
  dead broker's address file could otherwise lead to a pipe another user made under that name). Timeouts and non-blocking reads are overlapped I/O.
- **Caller tracing** (`agent_core::peer`): the pid Windows recorded when the CLI opened the pipe
  (`GetNamedPipeClientProcessId`), then up through the parents. Windows keeps a parent's pid, not the parent, so a
  parent that started after its child (a reused pid) or one the user may not inspect ends the walk: the call then
  counts as untraced, as a terminal of the user's own does on macOS. The walk picks the conversation but proves
  nothing: any process of the user may start a child with another process named as its parent, or run code inside
  another process. So `relay` reads none of the user's own mail, reminders, calendar, conversations, projects or pages on Windows, for any caller
  (`TRACE_PROVES` in `src-tauri/src/actions.rs`).
- **Process groups** (`agent_core::job`): a Job Object that ends everything in it when it is killed or its last
  handle closes. Discovery runs its probes in one, a plugin and the codex and OpenCode bridges' CLI in one each, the
  broker its agent (and ends the job once the agent exits, so nothing that holds the agent's pipes outlives it).
  Every child starts without a console window. Windows has no SIGTERM for these processes, so `agent_core::terminate`
  is a hard stop there.
- **This PC as a work machine** (`src-tauri/src/host_windows.rs`, relay-server): a scheduled task at logon instead of
  a LaunchAgent, registered from XML through `schtasks` (`relay_server::task_xml`: as the user, no elevation, no time
  limit, restarted a minute after a failure). relay-server keeps its data in `%LOCALAPPDATA%\Relay\server`, sets a
  DACL for the user alone on it and on the working copy (`private_dir`, there is no RAM disk), links the transcripts
  with a junction, and updates by starting the new binary and exiting: the new one waits for the old one's lock on
  `serve.lock`. Only `relay-server.exe` takes an update, the Relay app as server updates with Relay, as on a Mac.
- **PATH**: `login_path` reads the stored PATH (machine, then user) through PowerShell instead of a login shell, PATH
  folders are split on `;` (`agent_core::PATH_SEP`), and `agent_core::which` also tries `.exe`, `.cmd`, `.bat` and
  `.com`. The app writes `relay.cmd` next to the `relay` script.

Type-checking the Windows side from a Mac needs a stand-in C toolchain, the build scripts of ring, SQLite and the
Windows resource file otherwise want the Windows SDK. With `rustup target add x86_64-pc-windows-msvc` and a folder
first on the PATH that holds `fakecc` (touches the file after `-o` or in `-Fo`), `fakear` (touches the `-out:` file)
and `llvm-rc` (touches the `/fo` file):

```sh
CC_x86_64_pc_windows_msvc=fakecc CXX_x86_64_pc_windows_msvc=fakecc AR_x86_64_pc_windows_msvc=fakear \
  DOCS_RS=1 \
  cargo check --workspace --exclude relay-mobile --target x86_64-pc-windows-msvc --no-default-features
# relay-server with its tests
CC_x86_64_pc_windows_msvc=fakecc CXX_x86_64_pc_windows_msvc=fakecc AR_x86_64_pc_windows_msvc=fakear \
  DOCS_RS=1 \
  cargo check -p relay-server --all-targets --target x86_64-pc-windows-msvc
# the app's unit tests
CC_x86_64_pc_windows_msvc=fakecc CXX_x86_64_pc_windows_msvc=fakecc AR_x86_64_pc_windows_msvc=fakear \
  DOCS_RS=1 \
  cargo check -p relay --lib --tests --target x86_64-pc-windows-msvc --no-default-features
```

`--no-default-features` leaves the `speech` feature out: transcribe-cpp-sys builds transcribe.cpp with cmake, which the
stand-in compilers cannot do. Only Rust is checked, nothing is compiled or linked for Windows: CI on `windows-latest` is
the real check.

The frontend has a harness (`harness/`, see its README) that runs the real webview against a mocked Tauri backend,
on the dev server (`pnpm exec vite --config harness/vite.config.ts`, http://127.0.0.1:1430):

```sh
node harness/behaviour.mjs --url http://127.0.0.1:1430 --label mine   # user flows, recorded
node harness/behaviour.mjs --compare lit mine                         # against the Lit baseline
node harness/screens.mjs --url http://127.0.0.1:1430 --label mine     # a screenshot per view
node harness/diff.mjs lit mine                                        # pixel diff against the baseline
node harness/perf.mjs --label mine                                    # streaming, typing and view switches
```

The transcript and vault tests read the vault in `$VAULT` (`VAULT=/path/to/vault cargo test`) and
skip themselves without it.

## Releasing for Windows

Relay for Windows x64 is an NSIS installer, `Relay_<version>_x64-setup.exe`. It is not built in GitHub Actions (those
minutes cost money): `scripts/release-windows.ps1` builds it on a Windows machine (`pnpm tauri build --bundles nsis`,
with `GGML_NATIVE=OFF` for transcribe.cpp, see Tests above) and says where it is. It needs the Visual Studio C++ build
tools, cmake, Node, pnpm and Rust, listed at the top of the script. A first build without a Rust cache took 17
to 21 minutes on a CI runner, 14.5 to 18 of them in `tauri build`. The script is not tested on a Windows machine yet
(it was written from the CI workflow it replaces), and the install-and-uninstall check that workflow ran is gone: try
the installer by hand once per release (install, `relay` in a new terminal, `relay://`, uninstall).

What the installer does (`src-tauri/tauri.windows.conf.json` › `bundle.windows.nsis`, Tauri's NSIS template and
`src-tauri/windows/hooks.nsh`):

- It installs for the current user only (`installMode: currentUser`), into `%LOCALAPPDATA%\Relay`, without admin
  rights, with its Apps entry under `HKCU`.
- WebView2: Tauri's default (`downloadBootstrapper`), the Evergreen bootstrapper is downloaded and run when the PC
  has no WebView2 runtime. Windows 11 has one.
- `relay://` is registered under `HKCU\Software\Classes\relay` (from `plugins.deep-link` in `tauri.conf.json`).
- `bin\relay.cmd` in the install folder runs `relay.exe --cli`, and that folder goes on the user's Path, so `relay`
  works in cmd and PowerShell (a new terminal, an open one keeps its Path). On a Mac `relay` is only on the PATH of
  the agents Relay starts. The hook writes the Path raw (`DoNotExpandEnvironmentNames`), so `%USERPROFILE%`-style
  entries stay as they are.
- Uninstalling removes the files, the `relay://` key, the Path entry and Task Scheduler's `Relay server` task (This PC
  as a work machine). relay-server's data, `%LOCALAPPDATA%\Relay\server` (its identity and pairings), stays, and with
  it the install folder. An update (`/UPDATE`) leaves all of it in place.

**Updates.** Copy the setup.exe to the Mac and run `RELAY_WINDOWS_SETUP=/path/to/Relay_<version>_x64-setup.exe
scripts/release.sh`. It checks that the file exists and that its name carries the version, signs it for the updater
with `tauri signer sign` (the updater key stays on the Mac, so the Windows build makes no updater artifacts), uploads it
to the release and writes `latest-windows.json`: the setup.exe's API url and its signature. Windows has a file of its own
(the endpoint in `tauri.windows.conf.json`) because the updater fails on a file without its platform: without
`RELAY_WINDOWS_SETUP` the release has no Windows installer and says so, and Windows PCs stay on the last one that had
one. Relay up to 0.0.106 on Windows still reads `latest.json`, so an installer goes in there too. The app checks the minisign signature against the `pubkey` in `tauri.conf.json` after the download, on
Windows as on macOS (tauri-plugin-updater's `download`), then starts the installer with `/P /UPDATE /R` (passive: a
progress bar only, no questions) and ends Relay with `process::exit`. That skips `RunEvent::Exit`, so `updater.rs`
does what quitting does in its `on_before_exit`. The installer closes every process that still runs the installed
`relay.exe` through the Restart Manager (without asking, in passive mode), replaces the files and starts the new
Relay.

That reaches two kinds of processes that run `relay.exe` in the background, which a Mac update leaves running (macOS
replaces the .app while they keep the old binary open, Windows cannot replace a running .exe):

- The brokers (`relay.exe --broker`): a turn that is running when the update installs stops. The conversation's
  session resumes with the next message, as after a crash.
- relay-server for This PC as a work machine (`relay.exe --relay-server serve`, `host_windows.rs`): the conversations
  other devices run here stop. The new Relay registers the task again at start (`host_windows::refresh`, its XML holds
  the version) and that starts the server. A `relay-server.exe` installed on its own is another file and updates
  itself.

**Signing (off).** The installer and `relay.exe` are not Authenticode-signed until there is a certificate. Until then
Windows shows SmartScreen's "Windows protected your PC" when the downloaded installer is opened: More info, then Run
anyway. Microsoft's comparison gives unsigned code a strong SmartScreen block, which enterprises may make a full block, and
says a new signature builds reputation over time, EV included since 2024
(learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options, dated 2026-08-29). Not verified:
whether an update through the updater shows SmartScreen too (it downloads the file itself, not through a browser).

The switch is the environment variable `WINDOWS_SIGN` on the Windows machine. The Signing step of
`scripts/release-windows.ps1` writes the build's config from it, Tauri then signs `relay.exe`, the installer and its uninstaller:

| `WINDOWS_SIGN` | Variables                                                                  | Secrets                                                                  |
| -------------- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| unset          |                                                                            |                                                                          |
| `azure`        | `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE` | `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_TENANT_ID`              |
| `pfx`          | `WINDOWS_TIMESTAMP_URL` (the certificate issuer's)                         | `WINDOWS_CERTIFICATE` (the .pfx, base64), `WINDOWS_CERTIFICATE_PASSWORD` |

`azure` is Azure Artifact Signing (formerly Trusted Signing) through `artifact-signing-cli`, as Tauri documents it
(v2.tauri.app/distribute/sign/windows, updated 2026-10-27): `signCommand` is
`artifact-signing-cli -e <endpoint> -a <account> -c <profile> -d Relay %1` with the three `AZURE_*` variables in the
environment. Setting it up (learn.microsoft.com/en-us/azure/artifact-signing/quickstart, updated 2026-10-08):

1. Register the resource provider (`az provider register --namespace "Microsoft.CodeSigning"`) and create an Artifact
   Signing account (`az artifact-signing create -n <account> -l <region> -g <group> --sku Basic`).
2. Request identity validation in the Azure portal (it cannot be done from the CLI), which needs the Artifact Signing
   Identity Verifier role. For an organisation it takes 1 to 20 business days. Public-trust certificates go to
   organisations in, among others, the EU, and to individual developers only in the US and Canada.
3. Create a certificate profile (`az artifact-signing certificate-profile create ... --profile-type PublicTrust
--identity-validation-id <id>`).
4. Give an app registration the right to sign with that profile and put its client id, secret and tenant in the
   secrets. Which role that is: Microsoft's "Assign roles in Artifact Signing" tutorial, not checked for this page.
5. Set the variables: the endpoint of the account's region (West Europe is `https://weu.codesigning.azure.net`, the
   quickstart lists them all), the account and the profile name, then `WINDOWS_SIGN=azure`.

`pfx` imports the certificate into the user's store and signs by thumbprint. Tauri's page says that route only
applies to OV certificates acquired before June 1st 2023: a newer certificate's key is on a hardware token or in a
cloud HSM, and then the issuer's signing tool goes into `signCommand` (the `azure` branch of the Signing step shows
where). `scripts/release.sh` itself needs nothing for Authenticode: the file is signed on the Windows machine, before the Mac adds the
updater's signature, which covers the signed file. Once signing is on, drop the SmartScreen line from the release
notes in `release.sh`.
