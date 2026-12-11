import { test } from "node:test";
import assert from "node:assert/strict";
import en from "../../shared/locales/en.ts";
import {
  chipsOf,
  DEFAULT_MODEL,
  diskUsed,
  englishOnly,
  filterLanguage,
  finalModelOf,
  isShortcut,
  languageCount,
  libraryRows,
  liveModelOf,
  meetingSpoken,
  MODEL_MAKERS,
  MODEL_NAMES,
  shortcutCode,
  shortcutLabel,
  shortcutOf,
  sizeOf,
  voiceOf,
} from "./voice.ts";

const key = (code: string, mods: string[] = []) => ({
  code,
  altKey: mods.includes("alt"),
  shiftKey: mods.includes("shift"),
  ctrlKey: mods.includes("ctrl"),
  metaKey: mods.includes("meta"),
});

test("a shortcut matches its key with exactly its modifiers", () => {
  assert.ok(isShortcut(key("Space", ["alt"]), "alt+Space"));
  assert.ok(!isShortcut(key("Space", ["alt", "shift"]), "alt+Space"));
  assert.ok(!isShortcut(key("Space"), "alt+Space"));
  assert.ok(isShortcut(key("KeyD", ["meta", "shift"]), "shift+meta+KeyD"));
  assert.equal(shortcutCode("ctrl+alt+Space"), "Space");
});

test("a key press makes a shortcut, written the Mac way", () => {
  assert.equal(shortcutOf(key("KeyD", ["meta", "shift"])), "shift+meta+KeyD");
  assert.equal(shortcutOf(key("AltLeft", ["alt"])), null);
  assert.equal(shortcutOf(key("KeyD")), null);
  assert.equal(shortcutOf(key("F5")), "F5");
  assert.equal(shortcutLabel("shift+meta+KeyD"), "⇧⌘D");
  assert.equal(shortcutLabel("ctrl+alt+Space"), "⌃⌥Space");
  assert.equal(shortcutLabel("alt+Digit1"), "⌥1");
});

test("voice settings fall back to their defaults", () => {
  assert.deepEqual(voiceOf(undefined), {
    on: true,
    shortcut: "alt+Space",
    chatOn: false,
    chatShortcut: "alt+shift+Space",
    pasteOn: false,
    pasteShortcut: "ctrl+alt+Space",
    model: "parakeet-v3",
    language: "auto",
    mode: "both",
    liveText: false,
    meetingModel: "",
    finalModel: "",
    meetingLanguage: "",
    keepAudio: true,
    summarize: true,
    diarize: true,
  });
  // live text is opt-in, telling voices apart opt-out
  assert.equal(voiceOf({ liveText: true }).liveText, true);
  assert.equal(voiceOf({ diarize: false }).diarize, false);
  assert.equal(voiceOf({ shortcut: "nonsense!" }).shortcut, "alt+Space");
  assert.equal(voiceOf({ on: false }).on, false);
});

test("a meeting's final model is one apart from its live model", () => {
  // live: the meeting's own model, else dictation's
  assert.equal(liveModelOf(voiceOf({ model: "parakeet-v3" })), "parakeet-v3");
  assert.equal(liveModelOf(voiceOf({ model: "parakeet-v3", meetingModel: "nemotron-unified" })), "nemotron-unified");
  // "Same as live" (unset or ""): the live lines are the transcript
  assert.equal(finalModelOf(voiceOf({})), null);
  assert.equal(finalModelOf(voiceOf({ finalModel: "" })), null);
  assert.equal(finalModelOf(voiceOf({ finalModel: "cohere-2" })), "cohere-2");
  // the live model picked again is no final pass, whichever way it is live
  assert.equal(finalModelOf(voiceOf({ finalModel: "parakeet-v3" })), null);
  assert.equal(finalModelOf(voiceOf({ meetingModel: "cohere-2", finalModel: "cohere-2" })), null);
  assert.equal(finalModelOf(voiceOf({ meetingModel: "cohere-2", finalModel: "parakeet-v3" })), "parakeet-v3");
});

test("every speech model has a name and a description, the default first", () => {
  const ids = Object.keys(MODEL_NAMES);
  assert.equal(ids[0], DEFAULT_MODEL);
  for (const id of ids) assert.ok(`voice.desc.${id}` in en, id);
  assert.ok(ids.includes("cohere-2") && ids.includes("qwen3-asr-0.6b") && ids.includes("granite-speech-5"));
  assert.ok(ids.includes("nemotron-unified"));
});

test("a meeting is spoken in its own language, else dictation's", () => {
  assert.equal(meetingSpoken(voiceOf({ language: "nl" })), "nl");
  assert.equal(meetingSpoken(voiceOf({ language: "nl", meetingLanguage: "fr" })), "fr");
  // its own "auto" lets the model hear it even when dictation has a fixed one
  assert.equal(meetingSpoken(voiceOf({ language: "nl", meetingLanguage: "auto" })), "auto");
  assert.equal(meetingSpoken(voiceOf(undefined)), "auto");
});

const EU = ["nl", "en", "de", "fr"];
const model = (
  id: string,
  langs: string[],
  more: Partial<{ auto: boolean; stream: boolean; installed: boolean; downloading: boolean; mb: number }> = {},
) => ({
  id,
  langs,
  mb: more.mb ?? 100,
  auto: more.auto ?? true,
  stream: more.stream ?? false,
  installed: more.installed ?? false,
  downloading: more.downloading ?? false,
});

test("a model's chips follow what the backend says it can", () => {
  assert.deepEqual(chipsOf(model("nemotron-unified", EU, { stream: true })), ["live", "fast", "hears"]);
  assert.deepEqual(chipsOf(model("parakeet-v3", EU)), ["fast", "hears"]);
  assert.deepEqual(chipsOf(model("canary-1b-v2", EU, { auto: false })), ["accurate", "fixed"]);
  assert.deepEqual(chipsOf(model("cohere-2", EU)), ["mostAccurate", "hears"]);
  assert.deepEqual(chipsOf(model("whisper-turbo", EU)), ["mostLanguages", "hears"]);
  // a model the page does not know yet still says whether it hears the language
  assert.deepEqual(chipsOf(model("someday", EU, { auto: false })), ["fixed"]);
  for (const id of Object.keys(MODEL_NAMES)) assert.ok(MODEL_MAKERS[id], id);
  assert.equal(languageCount(model("whisper-turbo", EU)), "~100");
  assert.equal(languageCount(model("parakeet-v3", EU)), "4");
  assert.ok(englishOnly(model("moonshine-base", ["en"])));
  assert.ok(!englishOnly(model("parakeet-v3", EU)));
});

test("sizes in MB under a GB, else GB with a decimal, and the disk the downloaded models take", () => {
  assert.deepEqual(sizeOf(740), { unit: "mb", n: "740" });
  assert.deepEqual(sizeOf(2352), { unit: "gb", n: "2.4" });
  assert.deepEqual(sizeOf(1144, "nl"), { unit: "gb", n: "1,1" });
  assert.equal(
    diskUsed([
      model("a", EU, { installed: true, mb: 740 }),
      model("b", EU, { mb: 2352 }),
      model("c", [], { installed: true, mb: 109 }),
    ]),
    849,
  );
});

test("the models table filters on the spoken language, else the Mac's", () => {
  assert.equal(filterLanguage("fr", "nl-BE"), "fr");
  assert.equal(filterLanguage("auto", "nl-BE"), "nl");
  assert.equal(filterLanguage("auto", ""), "en");
  const models = [
    model("parakeet-v3", EU, { installed: true }),
    model("parakeet-v2", ["en"]),
    model("cohere-2", ["nl", "en"], { installed: true }),
    model("qwen", ["zh", "en"], { downloading: true }),
    model("moonshine-base", ["en"], { installed: true }),
    model("whisper-turbo", EU),
  ];
  const ids = (rows: { id: string }[]) => rows.map(row => row.id);
  // the models in use first (dictation's, then meetings'), whatever the filter
  const speaks = libraryRows(models, "speaks", "nl", ["cohere-2", "parakeet-v3"]);
  assert.deepEqual(ids(speaks.rows), ["cohere-2", "parakeet-v3", "whisper-turbo"]);
  assert.deepEqual(ids(speaks.englishOnly), ["parakeet-v2", "moonshine-base"]);
  // a model in use that is English only stays in the table
  assert.deepEqual(ids(libraryRows(models, "speaks", "nl", ["moonshine-base"]).englishOnly), ["parakeet-v2"]);
  const downloaded = libraryRows(models, "downloaded", "nl", ["parakeet-v3"]);
  assert.deepEqual(ids(downloaded.rows), ["parakeet-v3", "cohere-2", "qwen"]);
  // All and English show the English-only ones in the table
  const all = libraryRows(models, "all", "nl", ["parakeet-v3"]);
  assert.deepEqual(ids(all.rows), [
    "parakeet-v3",
    "parakeet-v2",
    "cohere-2",
    "qwen",
    "moonshine-base",
    "whisper-turbo",
  ]);
  assert.deepEqual(all.englishOnly, []);
  assert.deepEqual(libraryRows(models, "speaks", "en", ["parakeet-v3"]).englishOnly, []);
});
