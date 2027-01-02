import type { Artifact } from "../agents/types";
import type { Item, Pending } from "./types";

// Files attached by their path: the agent reads them where they are, nothing is copied. The paths go after the
// message between markers, so the conversation shows them as chips and a transcript gives them back.
export const FILES_OPEN = "<relay-files>";
export const FILES_CLOSE = "</relay-files>";
const FILES_RE = new RegExp(`\\s*${FILES_OPEN}\\n[^\\n]*\\n([\\s\\S]*?)\\n${FILES_CLOSE}\\s*$`);

/** The text the agent gets: `text` with the attached `paths` after it, one per line. */
export const withFiles = (text: string, paths: string[]) =>
  paths.length
    ? `${text}${text ? "\n\n" : ""}${FILES_OPEN}\nAttached files, read them from these paths:\n${paths.join("\n")}\n${FILES_CLOSE}`
    : text;
/** A text another agent wrote, without the markers: only what the user attached reads as attached, and nothing in it
 *  ends or starts what Relay puts in front of a message (agent_core::envelope). */
export const noMarkers = (text: string) => text.replace(/<(\/?relay-(?:files|note|project))>/g, "‹$1›");
/** A sent text split back into what was typed and the attached paths. */
export function splitFiles(text: string): { text: string; files: string[] } {
  const found = text.match(FILES_RE);
  return found
    ? { text: text.slice(0, found.index), files: found[1].split("\n").filter(Boolean) }
    : { text, files: [] };
}
/** A note attached by its absolute path (a conversation may run in a code repo, where a vault-relative path would not
 *  resolve): a markdown file under one of the workspace `roots`. Its root and its path in that workspace. */
export function noteIn(path: string, roots: string[]) {
  const root = roots.find(r => r && path.startsWith(r.replace(/\/+$/, "") + "/"));
  return root && /\.md$/i.test(path) ? { root, path: path.slice(root.replace(/\/+$/, "").length + 1) } : null;
}
/** The name a path shows: its last part, without the time the server puts before a file the phone sent (attach_put). */
export const fileName = (path: string) =>
  path
    .replace(/\/+$/, "")
    .replace(/(\/Attachments\/Shared\/)\d{13}-/, "$1")
    .split("/")
    .pop() || path;

/** A path to a picture the app can show. */
export const PICTURE = /\.(png|jpe?g|gif|webp)$/i;
/** The pictures a question is likely about: those Claude sent since the user's last message (`paths`), else the last
 *  ones a tool gave back since then (`urls`: a screenshot, a picture it read). The newest `max`, in their order. */
export function picturesAsked(items: Item[] | undefined, max = 6): { paths: string[]; urls: string[] } {
  const all = items ?? [];
  const since = all.slice(all.map(item => item.kind).lastIndexOf("me") + 1);
  const sent = since.flatMap(item => item.sent?.files ?? []).filter(path => PICTURE.test(path));
  const paths = [...new Set(sent)].slice(-max);
  if (paths.length) return { paths, urls: [] };
  const urls = since.filter(item => item.kind === "tool").flatMap(item => item.imgs ?? []);
  return { paths, urls: urls.filter(Boolean).slice(-max) };
}

/** Every path attached in a conversation's messages. */
export const attachedIn = (items: Item[] | undefined) => (items ?? []).flatMap(item => item.files ?? []);
// a path that steps out of where it starts (`..`) or is not absolute never counts as attached
const plain = (path: string) => path.startsWith("/") && !/(^|\/)\.\.?(\/|$)/.test(path);
/** True when a permission card only asks to read what the user attached in that conversation: Read of an attached
 *  file, or Read, Glob or Grep inside an attached folder. Those go through without a card: the drop was the ask. The whole
 *  disk (`/`) is never one. */
export function readsAttached(request: Pending, attached: string[]) {
  if (!["Read", "Glob", "Grep"].includes(request.tool_name)) return false;
  const path = request.input?.file_path ?? request.input?.path;
  if (!path || !plain(path)) return false;
  return attached.some(
    file => plain(file) && /[^/]/.test(file) && (path === file || path.startsWith(file.replace(/\/+$/, "") + "/")),
  );
}

/** A file of a conversation as its Files list shows it: where it came from, when (its item's `at`), a sent file's
 *  caption, an Artifact's record (it opens in the Artifact drawer). */
export type ConversationFile = {
  path: string;
  from: "artifact" | "claude" | "you";
  at?: number;
  caption?: string;
  artifact?: Artifact;
};
/** A conversation's files, newest first and once per path (the latest mention wins): the Artifacts published from a
 *  local file, the files Claude sent (SendUserFile), the files the user attached to a message. */
export function filesOf(items: Item[] | undefined) {
  const seen = new Map<string, ConversationFile>();
  const add = (file: ConversationFile) => {
    seen.delete(file.path);
    seen.set(file.path, file);
  };
  for (const item of items ?? []) {
    if (item.artifact?.path) add({ path: item.artifact.path, from: "artifact", at: item.at, artifact: item.artifact });
    for (const path of item.sent?.files ?? []) add({ path, from: "claude", at: item.at, caption: item.sent?.caption });
    if (item.kind === "me") for (const path of item.files ?? []) add({ path, from: "you", at: item.at });
  }
  const all = [...seen.values()].reverse();
  return {
    artifacts: all.filter(file => file.from === "artifact"),
    claude: all.filter(file => file.from === "claude"),
    you: all.filter(file => file.from === "you"),
    count: all.length,
  };
}
