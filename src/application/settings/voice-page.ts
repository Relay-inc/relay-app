import type { Settings } from "../../domain/settings/types";
import type { ModelFilter, SpeechModelInfo, VoiceCfg } from "../../domain/settings/voice";
import {
  dictationAccess,
  dictationAskAccess,
  dictationDelete,
  dictationDiarizer,
  dictationDownload,
  dictationModels,
  dictationPauseShortcuts,
} from "../../infrastructure/backend";
import { shortcutLabel, voiceOf, type ShortcutKey } from "../../domain/settings/voice";
import { bindingsOf, COMMANDS, reserved, type CommandId } from "../../domain/settings/shortcuts";
import { t } from "../../shared/i18n";
import { isMac } from "../../shared/platform";
import { makeStore } from "../make-store";
import { useSettingsStore } from "./store";
import { save } from "./window";

// Settings › Voice: the three ways to dictate with their shortcuts, the speech model (downloaded here, or removed), its
// language, and meetings. The models and their downloads are this page's own store; the choices are settings.
type VoicePageState = {
  models: SpeechModelInfo[];
  progress: Record<string, number>;
  errors: Record<string, string>;
  diarizer: SpeechModelInfo | null; // the speaker model (Meetings › Tell speakers apart), null until asked
  filter: ModelFilter; // what the models table shows
  access: boolean | null; // Accessibility for pasting into other apps, null until asked
  shortcutError: Partial<Record<ShortcutKey, string>>; // why a shortcut was not taken
};
export const useVoicePageStore = makeStore<VoicePageState>(() => ({
  models: [],
  diarizer: null,
  filter: "speaks",
  progress: {},
  errors: {},
  access: null,
  shortcutError: {},
}));
const set = useVoicePageStore.setState;
const current = (): Settings => useSettingsStore.getState().settings;

/** The models and the speaker model, asked for each time the page shows and while one downloads in the background. */
export async function loadModels() {
  const [models, diarizer] = await Promise.all([dictationModels(), dictationDiarizer().catch(() => null)]);
  set(draft => {
    draft.models = models;
    draft.diarizer = diarizer;
  });
}
export const setFilter = (filter: ModelFilter) =>
  set(draft => {
    draft.filter = filter;
  });
/** One voice setting changed, the others kept. */
export const saveVoice = (patch: VoiceCfg) => save({ ...current(), voice: { ...current().voice, ...patch } });

export async function downloadModel(id: string) {
  set(draft => {
    draft.progress[id] = 0;
    delete draft.errors[id];
  });
  try {
    await dictationDownload(id, done =>
      set(draft => {
        draft.progress[id] = done;
      }),
    );
  } catch (e) {
    set(draft => {
      draft.errors[id] = String(e);
    });
  }
  set(draft => {
    delete draft.progress[id];
  });
  await loadModels();
}
/** Picking a model, for dictation, a meeting's live transcript (`meetingModel`) or its final one (`finalModel`), that is
 *  not on this Mac yet downloads it. "": the same as dictation (live), the same as live (final). */
export async function pickModel(id: string, use: "model" | "meetingModel" | "finalModel" = "model") {
  await saveVoice({ [use]: id });
  const model = useVoicePageStore.getState().models.find(m => m.id === id);
  if (model && !model.installed && !model.downloading) await downloadModel(id);
}
export async function removeModel(id: string) {
  try {
    await dictationDelete(id);
  } catch (e) {
    set(draft => {
      draft.errors[id] = String(e);
    });
  }
  await loadModels();
}

/** Whether Relay may paste into other apps; asked again while the page shows, since it is switched in System Settings. */
export async function loadAccess() {
  const access = await dictationAccess().catch(() => false);
  set(draft => {
    draft.access = access;
  });
}
export async function askAccess() {
  await dictationAskAccess().catch(() => false);
  await loadAccess();
}

const KEYS: ShortcutKey[] = ["shortcut", "chatShortcut", "pasteShortcut"];
/** One way's shortcut, unless another way or one of Relay's own keys (Settings › Shortcuts) already has it: then it
 *  stays and the field says why. */
export async function saveShortcut(key: ShortcutKey, shortcut: string) {
  const voice = voiceOf(current().voice);
  const taken = KEYS.some(other => other !== key && voice[other] === shortcut);
  const command = (Object.keys(COMMANDS) as CommandId[]).find(
    id => COMMANDS[id].scope === "app" && bindingsOf(current(), id).includes(shortcut),
  );
  const label = shortcutLabel(shortcut);
  // Windows keeps every Win key and the edit keys for itself (a global one would take Ctrl+V from every app)
  const system = !isMac() && reserved(shortcut);
  set(draft => {
    draft.shortcutError[key] = taken
      ? t("voice.shortcutTaken", { key: label })
      : command
        ? t("keys.taken", { key: label, name: t(`keys.${command}`) })
        : system
          ? t("keys.reservedWin", { key: label })
          : undefined;
  });
  if (!taken && !command && !system) await saveVoice({ [key]: shortcut });
}
export const pauseShortcuts = (paused: boolean) => dictationPauseShortcuts(paused).catch(() => {});
