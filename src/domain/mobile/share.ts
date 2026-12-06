// What another app shares to Relay on the phone (Android's share sheet): the payload ShareIntake.kt hands over, what
// to ask about it, and the first message that carries it into a conversation.

/** The biggest file taken, the same as ShareIntake.kt and the server's attach_put. */
export const MAX_SHARED_BYTES = 20 << 20;

/** One shared file: copied to the app's cache at `path` (empty when it could not be: `error`). */
export type SharedFile = { name: string; mime: string; size: number; path: string; error?: "tooBig" | "unreadable" };
/** `where`: the direct share target it was shared to (a conversation's key, "new" for a new one), "" from the plain share sheet. */
export type Share = { subject: string; text: string; files: SharedFile[]; where?: string };

/** The payload from the plugin, checked: fields of the wrong type are left out, a file without a name or a path gets
 *  an error or a placeholder name, a size over the limit is `tooBig`. Null when nothing usable was shared. */
export function parseShare(raw: unknown): Share | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const str = (v: unknown) => (typeof v === "string" ? v : "");
  const files = (Array.isArray(r.files) ? r.files : []).flatMap((f: unknown): SharedFile[] => {
    if (!f || typeof f !== "object") return [];
    const o = f as Record<string, unknown>;
    const size = typeof o.size === "number" && o.size >= 0 ? o.size : 0;
    const path = str(o.path);
    const error =
      o.error === "tooBig" || size > MAX_SHARED_BYTES
        ? "tooBig"
        : o.error === "unreadable" || !path
          ? "unreadable"
          : undefined;
    return [{ name: str(o.name) || "file", mime: str(o.mime) || "application/octet-stream", size, path, error }];
  });
  const share = { subject: str(r.subject).trim(), text: str(r.text).trim(), files, where: str(r.where) };
  return share.subject || share.text || files.length ? share : null;
}

/** The files that go with the message. */
export const usable = (share: Share) => share.files.filter(f => !f.error);

export type ShareKind = "mail" | "text" | "image" | "file";
/** What was shared: a mail (an .eml), text (alone or with a subject), pictures only, or other files. */
export function kindOf(share: Share): ShareKind {
  const { files } = share;
  if (!files.length) return "text";
  if (files.some(f => f.mime === "message/rfc822" || /\.eml$/i.test(f.name))) return "mail";
  return files.every(f => f.mime.startsWith("image/")) ? "image" : "file";
}

/** The asks offered as chips, by kind: each is a locale key `phone.share.ask.<id>`, whose text is also what the message
 *  starts with when it is picked. */
const ASKS: Record<ShareKind, string[]> = {
  mail: ["estimate", "reply", "ticket", "thread"],
  text: ["estimate", "reply", "ticket", "thread"],
  image: ["describe", "context"],
  file: ["summarize", "context"],
};
export const asksFor = (share: Share) => ASKS[kindOf(share)];

/** A size as the chips say it: 340 KB, 1.4 MB. */
export function sizeOf(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** The first message: the user's own words, then what was shared (subject and text), then where its files are on the
 *  machine (`paths`, one per usable file in order). Written for the agent, so always English. */
export function messageOf(share: Share, own: string, paths: string[]) {
  const parts = [own.trim()];
  const body = [share.subject && `Subject: ${share.subject}`, share.text].filter(Boolean).join("\n\n");
  if (body) parts.push(`Shared to Relay from my phone:\n\n${body}`);
  const files = usable(share).map((f, i) => `- ${paths[i]} (${f.name}, ${f.mime})`);
  if (files.length)
    parts.push(`Files shared from my phone, in the vault; read them with your tools:\n${files.join("\n")}`);
  return parts.filter(Boolean).join("\n\n");
}

/** Where a direct share target presets the Where choice: the conversation it names when the list has it, else a new one (null). */
export const whereOf = (share: Share, keys: string[]) => (keys.includes(share.where ?? "") ? share.where! : null);
