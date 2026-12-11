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
  meetingModel?: string; // the live model, while the meeting runs; "" or unset: the dictation model
  finalModel?: string; // the final transcript's after Stop, over the whole recording; "" or unset: the live lines are it
  meetingLanguage?: string; // "" or unset: the dictation language; a meeting note's own language still wins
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
  /** how far its download is (0..1) while `downloading`, when the backend can tell */
  progress?: number | null;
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
    finalModel: cfg?.finalModel || "",
    meetingLanguage: cfg?.meetingLanguage || "",
    keepAudio: cfg?.keepAudio !== false,
    summarize: cfg?.summarize !== false,
    diarize: cfg?.diarize !== false,
  };
};

export type Voice = ReturnType<typeof voiceOf>;
/** The language a meeting is transcribed in when its note names none: its own, else dictation's ("auto": heard). */
export const meetingSpoken = (voice: Pick<Voice, "language" | "meetingLanguage">) =>
  voice.meetingLanguage || voice.language;

/** The model a meeting's live transcript uses: its own, else dictation's. */
export const liveModelOf = (voice: Pick<Voice, "model" | "meetingModel">) => voice.meetingModel || voice.model;
/** The model that makes a meeting's final transcript after Stop, null when the live lines are the transcript: "Same as
 *  live", or the live model picked again (src-tauri/src/dictation.rs `final_of`). */
export const finalModelOf = (voice: Pick<Voice, "model" | "meetingModel" | "finalModel">) =>
  voice.finalModel && voice.finalModel !== liveModelOf(voice) ? voice.finalModel : null;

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

/** Who made each model, shown under its name. */
export const MODEL_MAKERS: Record<string, string> = {
  "parakeet-v3": "NVIDIA",
  "nemotron-unified": "NVIDIA",
  "parakeet-v2": "NVIDIA",
  "canary-1b-v2": "NVIDIA",
  "cohere-2": "Cohere",
  cohere: "Cohere",
  "qwen3-asr-0.6b": "Qwen",
  "qwen3-asr-1.7b": "Qwen",
  "whisper-turbo": "OpenAI",
  "granite-speech-5": "IBM",
  "moonshine-base": "Useful Sensors",
};
/** The models that came with transcribe.cpp (PR #701, #702), marked new next to their maker. */
export const NEW_MODELS = new Set([
  "nemotron-unified",
  "cohere-2",
  "qwen3-asr-0.6b",
  "qwen3-asr-1.7b",
  "granite-speech-5",
]);
/** The nemotron-unified model: the one that streams, what Live text needs. */
export const STREAM_MODEL = "nemotron-unified";

/** What a model is good for, as chips: `live` and `hears`/`fixed` follow from what the backend says (`stream`,
 *  `auto`), the rest is how they compare (MODELS in src-tauri/src/dictation.rs, the old descriptions). */
export type Chip = "live" | "fast" | "mostAccurate" | "accurate" | "mostLanguages" | "hears" | "fixed";
const STRENGTHS: Record<string, Chip[]> = {
  "parakeet-v3": ["fast"],
  "nemotron-unified": ["fast"],
  "parakeet-v2": ["fast", "accurate"], // English only, and the best at it
  "canary-1b-v2": ["accurate"], // more accurate and slower than Parakeet
  "cohere-2": ["mostAccurate"],
  cohere: ["accurate"],
  "qwen3-asr-0.6b": [],
  "qwen3-asr-1.7b": ["accurate"],
  "whisper-turbo": ["mostLanguages"],
  "granite-speech-5": ["fast"],
  "moonshine-base": ["fast"],
};
export const chipsOf = (model: Pick<SpeechModelInfo, "id" | "auto" | "stream">): Chip[] => [
  ...(model.stream ? (["live"] as const) : []),
  ...(STRENGTHS[model.id] ?? []),
  model.auto ? "hears" : "fixed",
];
/** How many languages a model knows, as the table shows it: Whisper knows about 100, more than the picker names. */
export const languageCount = (model: Pick<SpeechModelInfo, "id" | "langs">) =>
  model.id === "whisper-turbo" ? "~100" : String(model.langs.length);
export const englishOnly = (model: Pick<SpeechModelInfo, "langs">) =>
  model.langs.length === 1 && model.langs[0] === "en";

/** A size in MB as the page writes it: MB under a GB, else GB with one decimal (2.4), its number in `locale`. */
export function sizeOf(mb: number, locale = "en") {
  if (mb < 1000) return { unit: "mb" as const, n: String(Math.round(mb)) };
  const n = new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(mb / 1000);
  return { unit: "gb" as const, n };
}
/** What the downloaded models take on disk, the speaker model included, in MB. */
export const diskUsed = (models: Pick<SpeechModelInfo, "mb" | "installed">[]) =>
  models.reduce((sum, model) => sum + (model.installed ? model.mb : 0), 0);

/** The language the models table filters on: the dictation language when one is set, else the Mac's (its first
 *  subtag, "nl" of "nl-BE"). */
export const filterLanguage = (language: string, mac: string) =>
  language && language !== "auto" ? language : (mac.split(/[-_]/)[0] || "en").toLowerCase();

export type ModelFilter = "all" | "speaks" | "downloaded";
/** The rows of the models table for `filter`: the models in use first (always shown, whatever the filter), then the
 *  others in the backend's order. English-only models collapse into a line of their own (`englishOnly`) unless the
 *  filter is All or `language` is English. */
export function libraryRows<M extends Pick<SpeechModelInfo, "id" | "langs" | "installed" | "downloading">>(
  models: M[],
  filter: ModelFilter,
  language: string,
  inUse: string[],
) {
  const fold = filter !== "all" && language !== "en";
  const shown = (model: M) =>
    filter === "all" || (filter === "speaks" ? model.langs.includes(language) : model.installed || model.downloading);
  const used = (model: M) => inUse.includes(model.id);
  const rank = (model: M) => (used(model) ? inUse.indexOf(model.id) : inUse.length);
  const rows = models
    .filter(model => used(model) || (!(fold && englishOnly(model)) && shown(model)))
    .sort((a, b) => rank(a) - rank(b));
  return { rows, englishOnly: fold ? models.filter(model => englishOnly(model) && !used(model)) : [] };
}
