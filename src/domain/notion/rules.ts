// What Relay keeps of Notion: per vault project the page or database (data source) it is linked to, and how a search
// answer from api.notion.com reads as options. packages/integration-notion's `title` and `hit` do the same in Rust.

/** A vault project's Notion page or database: its meetings go there, agents read it with `relay notion.read`.
 *  `workspace`: the id of the Notion workspace it is in (settings `integrations.notion.workspaces`); left out, the first. */
export type NotionRef = { id: string; kind: "page" | "data_source"; title: string; workspace?: string };
/** A connected Notion workspace: the id of its integration's bot user and the workspace's name. */
export type NotionWorkspace = { id: string; name: string };
/** The connected workspaces in a Notion integration config, in the order they were added. */
export const workspacesOf = (cfg: unknown): NotionWorkspace[] =>
  ((cfg as { workspaces?: unknown } | undefined)?.workspaces as NotionWorkspace[] | undefined)?.filter(
    w => typeof w?.id === "string" && typeof w?.name === "string",
  ) ?? [];

type RichText = { plain_text?: string }[];
type Hit = {
  object?: string;
  id?: string;
  title?: RichText;
  properties?: Record<string, { type?: string; title?: RichText }>;
};

const plain = (rich: RichText | undefined) => (rich ?? []).map(r => r.plain_text ?? "").join("");
/** A page's title (its property of type `title`) or a data source's (`title` itself). */
export const titleOf = (hit: Hit) =>
  Array.isArray(hit.title)
    ? plain(hit.title)
    : plain(Object.values(hit.properties ?? {}).find(p => p.type === "title")?.title);

/** A search answer as refs, in Notion's order; untitled ones get Notion's own "Untitled". */
export function refsOf(answer: unknown, workspace?: string): NotionRef[] {
  const results = ((answer as { results?: Hit[] } | null)?.results ?? []).filter(
    hit => typeof hit.id === "string" && (hit.object === "page" || hit.object === "data_source"),
  );
  return results.map(hit => ({
    id: hit.id!.replace(/-/g, ""),
    kind: hit.object as NotionRef["kind"],
    title: titleOf(hit).trim() || "Untitled",
    ...(workspace ? { workspace } : {}),
  }));
}

/** The body of a new page under `parent`, as packages/integration-notion's `new_page`: under a page its title is the
 *  `title` property, in a database (data source) it is the one `titleKey` names, next to `extra` (a row's other fields).
 *  Content as Notion-flavored markdown. */
export function newPage(parent: NotionRef, titleKey: string, title: string, markdown: string, extra = {}) {
  const key = parent.kind === "page" ? "page_id" : "data_source_id";
  return {
    parent: { [key]: parent.id },
    properties: {
      ...(parent.kind === "page" ? {} : extra),
      [parent.kind === "page" ? "title" : titleKey]: {
        title: [{ text: { content: [...title].slice(0, 2000).join("") } }],
      },
    },
    markdown,
    markdown_version: "v2",
  };
}
/** A data source's title property, from its schema (every data source has exactly one). */
export const titleKeyOf = (schema: unknown) =>
  Object.entries((schema as { properties?: Record<string, { type?: string }> } | null)?.properties ?? {}).find(
    ([, p]) => p.type === "title",
  )?.[0] ?? null;

/** The page id at the end of a Notion link (as a published note's `notion:` holds it), without dashes; null otherwise. */
export function pageIdOf(url: string) {
  const m =
    /^https:\/\/(?:www\.notion\.so|notion\.so|app\.notion\.com|[\w-]+\.notion\.site)\/[^?#]*?([0-9a-f]{32}|[0-9a-f-]{36})(?:[?#]|$)/i.exec(
      url.trim(),
    );
  const id = m?.[1].replace(/-/g, "") ?? "";
  return /^[0-9a-f]{32}$/i.test(id) ? id : null;
}
