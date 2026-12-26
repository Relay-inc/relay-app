import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { build, type Rolldown } from "vite";

// links.ts bundled with its real stores and rules; the tracker is a fake one that counts its moves
const here = import.meta.dirname.replaceAll("\\", "/");
const fakes: Record<string, string> = {
  "../../shared/plugins": `export const moves = [];
    export const provider = () => ({
      id: "fake",
      columns: async () => [{ id: "review", name: "Review", state: "doing" }],
      move: async (_ctx, _ref, card, column) => void moves.push([card.id, column]),
    });`,
  "../settings/pipeline": `export const pipelineOf = () => ({ review: "review", group: "" });`,
  "../board/ctx": `export const ctxOf = () => ({});`,
  "../../infrastructure/window": `export const isPrimary = () => true;`,
};
const all = ["./links", "./store", "../pull-requests/store"].map(file => `export * from "${here}/${file}.ts";`);
const [bundle] = (await build({
  configFile: false,
  logLevel: "error",
  root: here,
  plugins: [
    {
      name: "links-alone",
      enforce: "pre",
      resolveId(id, importer) {
        if (/[\\/]all$/.test(id)) return "\0all";
        return id in fakes && /([\\/]links\.ts|\0all)$/.test(importer ?? "") ? `\0${id}` : null;
      },
      load(id) {
        if (id === "\0all") return `${all.join("\n")}\nexport { moves } from "../../shared/plugins";`;
        return fakes[id.slice(1)] ?? null;
      },
    },
  ],
  build: { write: false, minify: false, lib: { entry: "/all", formats: ["es"] } },
})) as Rolldown.RolldownOutput[];

test("a card moved to review stands there on Today, so a second pull request leaves it alone", async t => {
  Object.assign(globalThis, {
    window: Object.assign(globalThis, { __TAURI_INTERNALS__: { invoke: async () => ({}) } }),
  });
  const dir = mkdtempSync(join(tmpdir(), "relay-links-"));
  t.after(() => rmSync(dir, { recursive: true }));
  const file = join(dir, "links.mjs");
  writeFileSync(file, bundle.output[0].code);
  // eslint-disable-next-line no-restricted-syntax -- the bundle made above, not a module of the app
  const { linkPrs, ticketOf, useTodayStore, usePullRequestsStore, moves } = await import(pathToFileURL(file).href);

  const pr = (n: number) => ({ url: `https://example.com/pull/${n}`, title: "AB-7 Export", project: "Shop" });
  const card = { id: "c1", number: "AB-7", title: "Export", column: "busy", state: "doing", placement: 1 };
  // through a draft, as the app does it: the store then freezes what it holds
  useTodayStore.setState((draft: { boards: object }) => {
    draft.boards = { Shop: { provider: "fake", ref: {}, cards: [card] } };
  });
  usePullRequestsStore.setState({ list: { review: [], mine: [pr(1), pr(2)] } });
  await linkPrs();
  assert.equal(ticketOf(pr(2).url)?.card, "c1");
  assert.equal(useTodayStore.getState().boards.Shop.cards[0].column, "review");
  assert.deepEqual(moves, [["c1", "review"]]);
});
