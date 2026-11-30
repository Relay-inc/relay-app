// What Relay keeps of Notion: per vault project the page or database (data source) it is linked to, and how a search
// answer from api.notion.com reads as options. packages/integration-notion's `title` and `hit` do the same in Rust.

/** A vault project's Notion page or database: its meetings go there, agents read it with `relay notion.read`. */
export type NotionRef = { id: string; kind: "page" | "data_source"; title: string };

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
export function refsOf(answer: unknown): NotionRef[] {
  const results = ((answer as { results?: Hit[] } | null)?.results ?? []).filter(
    hit => typeof hit.id === "string" && (hit.object === "page" || hit.object === "data_source"),
  );
  return results.map(hit => ({
    id: hit.id!.replace(/-/g, ""),
    kind: hit.object as NotionRef["kind"],
    title: titleOf(hit).trim() || "Untitled",
  }));
}
