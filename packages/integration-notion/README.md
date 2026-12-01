# integration-notion

Notion: search and read, and one write, a new page. Not a board: there is no webview package, the settings' side is
`src/application/settings/notion.ts`. It searches and reads the pages a Notion workspace shared with Relay's internal
integration, for the user in Settings and for agents through `relay notion.*`.

## Setup

1. In Notion, a workspace owner creates an internal integration at `notion.so/my-integrations` with the *Read content*
   and *Insert content* capabilities (insert only to publish meetings), and copies its token.
2. In Vault › Settings… › Integrations › Notion, paste the token and Add workspace (checks it with
   `GET /v1/users/me`, then one search: "<workspace> connected, N pages shared with Relay"). For another workspace, its
   own integration's token the same way.
3. In Notion, share each page or teamspace Relay may read: ••• › Connections › the integration. Relay sees nothing else.

## Sign in with Notion (OAuth)

For a workspace where you can't create an internal connection (only owners can), each user signs in with their own
OAuth connection (`src-tauri/src/notion.rs`). Relay's repo is public, so no client secret ships with it:

1. At `notion.so/profile/integrations`, create a connection with OAuth, installable in any workspace, redirect URI
   `https://relay-inc.github.io/relay-app/notion/callback.html`.
2. Paste its client ID and secret under Settings › Integrations › Notion (keychain `vault-app.notion`,
   `oauth.client_id` / `oauth.client_secret`), then *Sign in with Notion* and pick the pages Relay may use.

Notion only accepts web addresses as redirect URIs (no IP, no custom scheme), so it sends the browser to that page
(branch `gh-pages`, `notion/callback.html`), which hands `code` and `state` to `relay://notion/callback`. Relay checks
the state, exchanges the code at `POST /v1/oauth/token` (the client as HTTP Basic) and keeps the access token under
`ws.<bot id>` with its refresh token under `rt.<bot id>`, then adds the workspace. A call Notion refuses with 401 is
tried once more after a refresh. The code alone is useless without the client secret.

## Workspaces

One internal integration per Notion workspace (`src-tauri/src/notion.rs`): each token is in the macOS keychain at
`vault-app.notion`, account `ws.<id>` (the id of the integration's bot user), and settings.json lists them as
`integrations.notion.workspaces` = `[{ id, name }]`, in the order they were added. A call carries the token of the
workspace it names, by id or name (`integration_call`'s `workspace`, an action's `workspace=`, a project link's
`workspace`); without one, the first. Sent as `Authorization: Bearer` with `Notion-Version: 2026-03-11`.

## What the backend allows

Only these, to `https://api.notion.com`:

- `POST /v1/search` with a JSON body
- `GET /v1/users/me` (which integration and workspace a token is)
- `GET /v1/pages/<id>`
- `GET /v1/pages/<id>/markdown?markdown_version=v2`
- `GET /v1/data_sources/<id>` (a database's schema, for its title property)
- `POST /v1/data_sources/<id>/query` with a JSON body (a database's rows, for `notion.meetings`)
- `POST /v1/pages` whose `parent` is exactly `{ page_id }` or `{ data_source_id }`
- `PATCH /v1/pages/<id>/markdown` with only `{ type: "replace_content", replace_content: { new_str } }` (and
  `markdown_version: "v2"`): a published meeting's content replaced; never `allow_deleting_content`, so child pages
  and databases stay

where `<id>` is 32 hex digits, with or without a UUID's dashes. Anything else is refused before it leaves the app:
Relay only adds pages and replaces the content of a page it published; it never moves, archives or deletes one.

## Agent actions

Listed in `relay help` while Notion is on and a workspace is connected. The reads are `auto`, `publish` asks first.
Each takes `workspace=<name>`; a `project=` link brings its own.

- `relay notion.search query=<words> [limit=1..50]`: pages and data sources by title, most recently edited first:
  `id`, `kind` (`page` or `data_source`), `title`, `url`, `edited`.
- `relay notion.read page=<id or link>` or `project=<vault project>` (the page linked in Settings › Projects, settings.json
  `notion.<vault project>` = `{ id, kind, title }`; a project linked to a database answers to use `notion.search`): the page as Notion-flavored markdown, with `truncated` and
  `unknown_block_ids` (read those ids the same way). A link as "Copy link" gives it works too.
- `relay notion.publish title=<title> markdown=<content> project=<vault project>` (or `page=<parent id or link>`):
  a new page under the linked page, or a row in the linked database (its title property read from the schema first).
  Answers `id` and `url`.
- `relay notion.meetings project=<vault project> [limit=1..50]` (in `src-tauri/src/notion.rs`, several calls): the rows
  of the Meetings database (Settings › Integrations › Notion › Meetings) whose project relation holds the project's
  Notion page, newest first: `id`, `title`, `url`, `created`, `edited`. The relation is the one picked in Settings, or
  the one pointing at the database the project's page is in. A meeting's prep uses it when a Meetings database is set.

## Publishing a meeting

Once a meeting's wrap-up is accepted and its project is linked to a Notion page or database, Wrap-up shows *Publish to
Notion* (`src/application/calendar/notion.ts`): the note's `## Summary` (with its Next Steps) becomes a new page titled
like the note, and the page's link goes into the note's frontmatter as `notion:`, after which the button opens it.
*Update in Notion* then replaces that page's content with the summary as it is now (its title and fields stay).

Where it goes (`src/domain/notion/meetings.ts`): a project linked to a database of its own puts its meetings there;
otherwise Settings › Integrations › Notion › Meetings (`integrations.notion.meetings`) holds every meeting, related to
the project's page when the project is linked to one in the same workspace; without that target, a meeting goes under
its project's page. A database row gets its title plus, where its schema has them: the meeting's start and end in the
only date property, the project's page in the relation that points at the database that page is in (read from
`GET /v1/pages/<id>`'s parent), and the attendees' names in a text property named like attendees. Each can be picked
by hand or left empty in Settings (`meetings.fields`).
