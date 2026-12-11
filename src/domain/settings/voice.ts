/** Settings › Voice: three ways to dictate, each switched on with its own shortcut (in the composer; from any app into a
 *  new conversation; from any app pasted where the cursor is), the speech model and language, and meetings. */
import { isMac } from "../../shared/platform.ts";
import { bindingLabel } from "./shortcuts.ts";
export type VoiceMode = "both" | "hold" | "tap"; // both: held records until release, tapped until the next tap
export type VoiceCfg = {
  on?: boolean; // dictation in the composer, on unless false
  shortcut?: string; // its shortcut, only while Relay is in front
  chatOn?: boolean; // the shortcut works in any app and starts a new conversation with what was said, off unless true
  chatShortcut?: string;
  pasteOn?: boolean; // the shortcut works in any app and pastes there (src-tauri/src/anywhere.rs), off unless true
  pasteShortcut?: string;
  model?: string;
  language?: string;
  mode?: VoiceMode;
  liveText?: boolean; // the composer shows the words while they are said, with a model that streams; off unless true
  meetingModel?: string; // "" or unset: the dictation model
  keepAudio?: boolean; // a recorded meeting's audio goes into the vault, on unless false
  summarize?: boolean; // a recorded meeting starts the conversation that writes its note, on unless false
  diarize?: boolean; // a meeting's voices told apart (Speaker 1, 2…) when the diarizer is downloaded, on unless false
};
/** A speech model as `dictation_models` lists it: `langs` the languages it knows, `auto` whether it hears which,
 *  `stream` whether it can show the words while they are said (live text). */
export type SpeechModelInfo = {
  id: string;
  mb: number;
  langs: string[];
  auto: boolean;
  stream: boolean;
  installed: boolean;
  downloading: boolean;
};

export const DEFAULT_MODEL = "parakeet-v3";
/** Each way's shortcut until one is set, as `keys` in src-tauri/src/anywhere.rs. ⌃Space is left out on the Mac: macOS
 *  switches the input source with it. Windows opens the window menu with Alt+Space and switches the keyboard with
 *  Alt+Shift, so Ctrl takes their place there (Ctrl+Space only while Relay is in front, the composer's). */
const MAC_SHORTCUTS = {
  shortcut: "alt+Space",
  chatShortcut: "alt+shift+Space",
  pasteShortcut: "ctrl+alt+Space",
} as const;
const WIN_SHORTCUTS = {
  shortcut: "ctrl+Space",
  chatShortcut: "ctrl+shift+Space",
  pasteShortcut: "ctrl+alt+Space",
} as const;
export const defaultShortcuts = (): Record<ShortcutKey, string> => (isMac() ? MAC_SHORTCUTS : WIN_SHORTCUTS);
export type ShortcutKey = keyof typeof MAC_SHORTCUTS;
const MODS = ["ctrl", "alt", "shift", "meta"] as const;
const valid = (id: string | undefined): id is string => !!id && /^((ctrl|alt|shift|meta)\+)*[A-Za-z0-9]+$/.test(id);

/** The voice settings with their defaults filled in. */
export const voiceOf = (cfg: VoiceCfg | undefined) => {
  const defaults = defaultShortcuts();
  return {
    on: cfg?.on !== false,
    shortcut: valid(cfg?.shortcut) ? cfg!.shortcut! : defaults.shortcut,
    chatOn: cfg?.chatOn === true,
    chatShortcut: valid(cfg?.chatShortcut) ? cfg!.chatShortcut! : defaults.chatShortcut,
    pasteOn: cfg?.pasteOn === true,
    pasteShortcut: valid(cfg?.pasteShortcut) ? cfg!.pasteShortcut! : defaults.pasteShortcut,
    model: cfg?.model || DEFAULT_MODEL,
    language: cfg?.language || "auto",
    mode: cfg?.mode || "both",
    liveText: cfg?.liveText === true,
    meetingModel: cfg?.meetingModel || "",
    keepAudio: cfg?.keepAudio !== false,
    summarize: cfg?.summarize !== false,
    diarize: cfg?.diarize !== false,
  };
};

/** A shortcut as the platform writes it: ⌃⌥⇧⌘ then the key on the Mac ("KeyD" as D), Ctrl+Alt+D on Windows. */
export const shortcutLabel = (id: string) => bindingLabel(id);
/** The shortcut a key press makes, or null while only modifiers are down or none is (a plain letter would type).
 *  Function keys may go alone. */
export function shortcutOf(e: Pick<KeyboardEvent, "code" | "altKey" | "shiftKey" | "ctrlKey" | "metaKey">) {
  if (/^(Shift|Alt|Control|Meta|OS|CapsLock|Fn)/.test(e.code) || !/^[A-Za-z0-9]+$/.test(e.code)) return null;
  const mods = MODS.filter(mod => e[`${mod}Key`]);
  if (!mods.length && !/^F\d{1,2}$/.test(e.code)) return null;
  return [...mods, e.code].join("+");
}

type Keys = Pick<KeyboardEvent, "code" | "altKey" | "shiftKey" | "ctrlKey" | "metaKey">;
/** Whether a key event is the shortcut: its key (by `code`, so ⌥ does not change it) with exactly its modifiers. */
export function isShortcut(e: Keys, shortcut: string) {
  const parts = shortcut.split("+");
  const code = parts.pop();
  const has = (mod: string) => parts.includes(mod);
  return (
    e.code === code &&
    e.altKey === has("alt") &&
    e.shiftKey === has("shift") &&
    e.ctrlKey === has("ctrl") &&
    e.metaKey === has("meta")
  );
}
/** The key the shortcut ends in, whose release ends a held recording (the modifiers may come up first). */
export const shortcutCode = (shortcut: string) => shortcut.split("+").pop()!;
/** The models' names (their makers', not translated), in the order Settings › Voice lists them. */
export const MODEL_NAMES: Record<string, string> = {
  "parakeet-v3": "Parakeet V3",
  "nemotron-unified": "Nemotron Unified ASR",
  "parakeet-v2": "Parakeet V2",
  "canary-1b-v2": "Canary 1B v2",
  "cohere-2": "Cohere Transcribe 2",
  cohere: "Cohere Transcribe",
  "qwen3-asr-0.6b": "Qwen3-ASR 0.6B",
  "qwen3-asr-1.7b": "Qwen3-ASR 1.7B",
  "whisper-turbo": "Whisper Large v3 Turbo",
  "granite-speech-5": "Granite Speech 5",
  "moonshine-base": "Moonshine Base",
};
