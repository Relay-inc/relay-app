import { limitOf, said, textOf, type RelayCall } from "../conversations/relay.ts";
import type { RailData, RailNote } from "../workspace/rail";
import { isSystemPage, noteName } from "./pages.ts";

// What an agent gets of its workspace's pages through the `relay` command (commands/window.json). A page is named by its
// path in the workspace, or the whole path. It is one of the notes the workspace lists, which follows no link out of it.

type Args = RelayCall["args"];
/** A path as the agent wrote it, made one of the workspace at `root`. */
function inWorkspace(asked: string, root: string) {
  const path = asked.startsWith(`${root}/`) ? asked.slice(root.length + 1) : asked;
  const parts = path.split("/");
  if (path.startsWith("/") || parts.includes("..")) throw new Error(`not in this workspace: ${asked}`);
  // one spelling per path, so that what is checked is what is changed
  return parts.filter((part, i) => part !== "." && (part || i === parts.length - 1)).join("/");
}
/** The page an argument names. */
export function pageFor(args: Args, paths: string[], root: string, name = "path") {
  const path = inWorkspace(textOf(args, name), root);
  const page = paths.find(p => p === path) ?? paths.find(p => p === `${path}.md`);
  if (!page) throw new Error(`no page '${path}' in this workspace: page.search finds them`);
  return page;
}
/** A page an agent may change: not one the workspace runs on (its rules, templates and scripts), in any case, as the
 *  Mac's file system takes them. */
export function changeable(page: string) {
  if (isSystemPage(page, true)) throw new Error("the workspace runs on that page: only the user changes it here");
  return page;
}
/** The folder an argument names, one with pages in it; undefined when it is left out, "" the top. */
export function folderFor(args: Args, paths: string[], root: string) {
  const asked = said(args.folder);
  if (!asked) return undefined;
  const folder = [root, "/", "."].includes(asked) ? "" : inWorkspace(asked, root).replace(/\/+$/, "");
  if (folder && !paths.some(p => p.startsWith(`${folder}/`))) throw new Error(`no folder '${folder}' with pages in it`);
  return folder;
}
/** Where a page goes: the whole new path, or a folder (with a / at its end) it keeps its name in. */
export function movedTo(args: Args, page: string, root: string) {
  const to = inWorkspace(textOf(args, "to"), root);
  const path = to.endsWith("/") ? to + page.split("/").pop() : /\.md$/i.test(to) ? to : `${to}.md`;
  if (path === page) throw new Error("it is there already");
  return changeable(path);
}
/** The name of a new page. */
export function pageName(args: Args) {
  const name = textOf(args, "name").replace(/\.md$/i, "");
  if (/[/\\]/.test(name) || name.startsWith(".")) throw new Error("name is a name, not a path: folder says where");
  return name;
}

type Found = {
  names: { path: string; title: string; type: string }[];
  content: { path: string; title: string; line: number; before: string; hit: string; after: string }[];
};
export const foundPages = ({ names, content }: Found, root: string) => ({
  workspace: root,
  by_name: names,
  by_text: content.map(({ path, title, line, before, hit, after }) => ({
    path,
    title,
    line,
    text: before + hit + after,
  })),
});

type Row = { p: string; k: string; at: number; props: Record<string, string[]> };
/** The workspace's pages with their properties, newest first. */
export function listPages(rows: Row[], args: Args, folder: string | undefined, root: string) {
  const type = said(args.type).toLowerCase();
  const linked = noteName(said(args.linked).replace(/^\[\[|\]\]$/g, "")).toLowerCase();
  const found = rows
    .filter(row => !isSystemPage(row.p))
    .filter(row => !folder || row.p.startsWith(`${folder}/`))
    .filter(row => !type || row.k.toLowerCase() === type)
    .filter(
      row =>
        !linked ||
        ["about", "context", "with"].some(key => row.props[key]?.some(to => noteName(to).toLowerCase() === linked)),
    )
    .sort((a, b) => b.at - a.at);
  return {
    workspace: root,
    total: found.length,
    pages: found.slice(0, limitOf(args.limit, 200, 50)).map(row => ({
      path: row.p,
      type: row.k || null,
      changed: new Date(row.at * 1000).toISOString(),
      properties: row.props,
    })),
  };
}

const line = ({ p, t, line, before, hit, after, f }: RailNote) => ({
  path: p,
  title: t,
  line,
  text: before + hit + after,
  ...(f && { property: f }),
});
export const pageLinks = ({ backlinks, mentions, related }: RailData) => ({
  linked_from: backlinks.map(line),
  mentioned_in: mentions.map(line),
  related: related.map(({ p, t }) => ({ path: p, title: t })),
});

type Version = { key: string; author: string; at: number; text: string; added?: number; removed?: number };
const versionRow = ({ key, author, at, added, removed }: Version) => ({
  version: key,
  author,
  at: new Date(at).toISOString(),
  ...(added !== undefined && { added, removed }),
});
export function versionFor(versions: Version[], args: Args) {
  const key = textOf(args, "version");
  const version = versions.find(v => v.key === key);
  if (!version) throw new Error(`no version '${key}': page.history has them`);
  return { ...versionRow(version), text: version.text };
}
/** A page's versions, newest first, or with `version` the text of that one. */
export const pageVersions = (versions: Version[], args: Args) =>
  said(args.version) ? versionFor(versions, args) : versions.slice(0, limitOf(args.limit, 100, 20)).map(versionRow);
