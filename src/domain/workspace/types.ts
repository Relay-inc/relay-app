import type { Reminder } from "../reminders/types";

// The vault as snapshot.rs reads it (projects with their open items and status, reminders, the terminal sessions),
// the project icons from its .relay/config.json, and the vault mapping.
/** A project from the vault index (work-state), with what snapshot.rs read from its note. */
export type Project = {
  name: string;
  context: string;
  state: string;
  last: string; // when the work-state row was last touched
  summary: string;
  open: number | null; // the number of open items, null without an Open section
  open_items: string[];
  stand: string | null; // the note's status section, markdown
  aliases: string[];
  vault?: string; // the vault folder it lives in: its conversations run there and stay there
  // the name to show: `name` is the project's key, opaque for another vault's project. "Name (folder)" when another
  // vault has that name too
  label?: string;
};
/** A Claude Code session in the transcripts, with the project snapshot.rs guessed from what was asked in it. */
export type SessionItem = { sessionId: string; project: string | null; last_user: string; last_at: string };
/** One read of the vault (snapshot.rs, plus the reminders and the vault mapping from lib.rs). */
export type Snapshot = {
  today?: string;
  projects: Project[];
  sessions: { error?: string | null; items: SessionItem[] };
  reminders: Reminder[];
  vault?: VaultStatus;
  contexts?: Record<string, string[]>; // per workspace folder its contexts, also those without a project
  error?: string | null; // what of the workspace could not be read (its config, the reminders); the rest is here
};
/** An extra vault folder as the last snapshot read it: why it could not be read. */
export type ExtraVault = { vault: string; error: string | null };
export const EMPTY_SNAPSHOT: Snapshot = { projects: [], reminders: [], sessions: { items: [] } };

// Project icons live in the vault's .relay/config.json (src-tauri/src/relay_config.rs, `icons`): an image file in
// .relay/icons/, an emoji, a website whose favicon the app fetches, or "" for none. Shared by both windows.
/** One project's icon: the raw value from the config, and what to show (`img` a data url, or `icon` an emoji). */
export type ProjectIcon = { value: string; img?: string | null; icon?: string };
export type IconKind = "img" | "favicon" | "emoji" | "site" | "none" | "reset";

// The vault and its mapping: which file or folder the app reads for each piece, relative to the vault.
// Shared by the first-launch screen and the settings window. The backend detects, checks and saves.
export type MapKey = "workState" | "reminders" | "notes";
export type VaultMap = Record<MapKey, string>;
export type VaultStatus = { vault: string; map: VaultMap; found: Record<MapKey, boolean>; ok: boolean };
// key, is a folder, required: the same list as KEYS in src-tauri/src/vault.rs
export const KEYS: [MapKey, boolean, boolean][] = [
  ["workState", false, true],
  ["reminders", false, false],
  ["notes", true, false],
];
/** The vault's notes as vault_notes lists them: the vault folder and every note path in it. */
export type VaultNotes = { root: string; notes: string[] };

/** A page's note as read or written: its text with "\n" line endings (`crlf` when the file has "\r\n"), the hash of the
 *  file, which a save checks it against, and when it was changed. */
export type PageFile = { path: string; text: string; hash: string; modified: number; crlf?: boolean };
/** What an editor holds that its file does not: the head and the body as typed, and the file they were made from with
 *  its own head and body as that editor had them. */
export type UnsavedPage = { head: string; body: string; headRead: string; saved: string; base: PageFile };
