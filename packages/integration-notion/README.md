# integration-notion

Notion, read-only for now. Not a board: there is no webview package, the settings' side is
`src/application/settings/notion.ts`. It searches and reads the pages a Notion workspace shared with Relay's internal
integration, for the user in Settings and for agents through `relay notion.*`.

## Setup

1. In Notion, a workspace owner creates an internal integration at `notion.so/my-integrations` with only the
   *Read content* capability, and copies its token.
2. In Vault › Settings… › Integrations › Notion, paste the token and Save (runs one search: "Connected, N pages
   shared with Relay").
3. In Notion, share each page or teamspace Relay may read: ••• › Connections › the integration. Relay sees nothing else.

The token is in the macOS keychain at `vault-app.notion`, account `token`, and is sent as `Authorization: Bearer` with
`Notion-Version: 2026-03-11`.

## What the backend allows

Only these, to `https://api.notion.com`:

- `POST /v1/search` with a JSON body
- `GET /v1/pages/<id>`
- `GET /v1/pages/<id>/markdown?markdown_version=v2`

where `<id>` is 32 hex digits, with or without a UUID's dashes. Anything else, including every write, is refused before
it leaves the app.

## Agent actions

Read-only, `auto`, listed in `relay help` while Notion is on and a token is stored.

- `relay notion.search query=<words> [limit=1..50]`: pages and data sources by title, most recently edited first:
  `id`, `kind` (`page` or `data_source`), `title`, `url`, `edited`.
- `relay notion.read page=<id or link>` or `project=<vault project>` (the page linked in Settings › Projects, settings.json
  `notion.<vault project>` = `{ id, kind, title }`; a project linked to a database answers to use `notion.search`): the page as Notion-flavored markdown, with `truncated` and
  `unknown_block_ids` (read those ids the same way). A link as "Copy link" gives it works too.
