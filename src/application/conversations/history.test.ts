import { after, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { build, type Rolldown } from "vite";

// history.ts bundled on its own, with its real store and rules: what else it calls in the app does nothing here
const quiet = /^(\.\/(events|chats|images|selectors)|\.\.\/navigation\/(store|requests))$/;
const names = [
  "flush",
  "notify",
  "saveChats",
  "imageUrl",
  "releaseReplaced",
  "lastAi",
  "useNavigationStore",
  "request",
];
const [bundle] = (await build({
  configFile: false,
  logLevel: "error",
  root: import.meta.dirname,
  plugins: [
    {
      name: "history-alone",
      enforce: "pre",
      resolveId(id, importer) {
        if (/[\\/]both$/.test(id)) return "\0both";
        return quiet.test(id) && importer?.endsWith("history.ts") ? "\0quiet" : null;
      },
      load(id) {
        const here = import.meta.dirname.replaceAll("\\", "/");
        if (id === "\0both") return `export * from "${here}/history.ts"; export * from "${here}/store.ts";`;
        return id === "\0quiet" ? names.map(name => `export const ${name} = () => {};`).join("\n") : null;
      },
    },
  ],
  build: { write: false, minify: false, lib: { entry: "/both", formats: ["es"] } },
})) as Rolldown.RolldownOutput[];

type Answer = { resolve: (events: unknown[]) => void; reject: (error: unknown) => void };
let asked: Answer[] = [];
const invoke = (cmd: string) =>
  cmd === "history" ? new Promise((resolve, reject) => asked.push({ resolve, reject })) : Promise.resolve({});
Object.assign(globalThis, { window: Object.assign(globalThis, { __TAURI_INTERNALS__: { invoke } }) });

const dir = mkdtempSync(join(tmpdir(), "relay-history-"));
after(() => rmSync(dir, { recursive: true }));
writeFileSync(join(dir, "history.mjs"), bundle.output[0].code);
// eslint-disable-next-line no-restricted-syntax -- the bundle made above, not a module of the app
const history = await import(pathToFileURL(join(dir, "history.mjs")).href);
const { ensureHistory, rereadHistory } = history as typeof import("./history");
const store = (history as typeof import("./store")).useConversationsStore;

const key = "c:1";
const line = (text: string) => ({ type: "user", text, images: [] });
const shown = () => (store.getState().messages[key] ?? []).map(item => ("text" in item ? item.text : item.kind));
const live = (text: string) =>
  store.setState(draft => void (draft.messages[key] ??= []).push({ kind: "me", text, at: 1 }));
const tick = () => new Promise(resolve => setTimeout(resolve, 0));

beforeEach(() => {
  asked = [];
  store.setState(store.getInitialState(), true);
});

test("opening a conversation twice reads its transcript once", async () => {
  const both = Promise.all([ensureHistory(key), ensureHistory(key)]);
  assert.ok(store.getState().loading.has(key));
  asked[0].resolve([line("one")]);
  await both;
  assert.equal(asked.length, 1);
  assert.deepEqual(shown(), ["one"]);
  assert.ok(!store.getState().loading.has(key));
  await ensureHistory(key);
  assert.equal(asked.length, 1);
});

test("what comes while the transcript is on its way stays below it", async () => {
  const read = ensureHistory(key);
  live("sent meanwhile");
  asked[0].resolve([line("one")]);
  await read;
  assert.deepEqual(shown(), ["one", "sent meanwhile"]);
});

test("fresh reads asked for during a read become one read after it", async () => {
  const reads = [ensureHistory(key), ensureHistory(key, true), ensureHistory(key, true)];
  asked[0].resolve([line("one")]);
  await tick();
  assert.equal(asked.length, 2);
  asked[1].resolve([line("one"), line("two")]);
  await Promise.all(reads);
  assert.equal(asked.length, 2);
  assert.deepEqual(shown(), ["one", "two"]);
});

test("a failed read says so, leaves nothing loading and the next one works", async () => {
  const read = ensureHistory(key);
  asked[0].reject("offline");
  await assert.rejects(read, error => error === "offline");
  assert.ok(!store.getState().loading.has(key));
  const again = ensureHistory(key);
  asked[1].resolve([line("one")]);
  await again;
  assert.deepEqual(shown(), ["one"]);
});

test("a failed read with a fresh one behind it is as good as that one", async () => {
  const read = ensureHistory(key);
  void ensureHistory(key, true);
  asked[0].reject("offline");
  await tick();
  asked[1].resolve([line("one")]);
  await read;
  assert.deepEqual(shown(), ["one"]);
});

test("a reconnect reads an open conversation again, and leaves one never opened alone", async () => {
  rereadHistory(key);
  assert.equal(asked.length, 0);
  live("one");
  rereadHistory(key);
  asked[0].resolve([line("one"), line("while away")]);
  await tick();
  assert.deepEqual(shown(), ["one", "while away"]);
});
