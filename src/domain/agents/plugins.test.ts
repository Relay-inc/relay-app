import { test } from "node:test";
import assert from "node:assert/strict";
import {
  can,
  editable,
  installedOp,
  isPluginsCommand,
  matchPlugins,
  pluginsPage,
  pluginsPageAgent,
  type AvailablePlugin,
  type InstalledPlugin,
} from "./plugins.ts";

const plugin = (scope: string): InstalledPlugin => ({
  id: "acme-tools@acme-marketplace",
  name: "acme-tools",
  marketplace: "acme-marketplace",
  version: "1.2.0",
  scope,
  enabled: true,
  description: null,
});
const available = (name: string, description: string | null, installs: number | null): AvailablePlugin => ({
  id: `${name}@acme-marketplace`,
  name,
  marketplace: "acme-marketplace",
  description,
  installs,
});
const list = [
  available("lint-kit", "Lint everything", 5),
  available("deploy-kit", "Ships it, with lint hooks", 90),
  available("kit-of-parts", null, null),
];

test("the slash commands that open the Plugins page", () => {
  for (const text of ["/plugin", "/plugins", " /marketplace "]) assert.equal(isPluginsCommand(text), true);
  for (const text of ["/plugin install x", "plugin", "/pluginx", "/btw"]) assert.equal(isPluginsCommand(text), false);
});

test("a row's action runs in the scope the plugin was installed in", () => {
  assert.deepEqual(installedOp("disable", plugin("project")), {
    op: "disable",
    plugin: "acme-tools@acme-marketplace",
    scope: "project",
  });
  assert.equal(editable(plugin("user")), true);
  assert.equal(editable(plugin("managed")), false);
});

test("the filter needs every word, names that start with it first, then the most installed", () => {
  assert.deepEqual(
    matchPlugins(list, "").map(p => p.name),
    ["deploy-kit", "lint-kit", "kit-of-parts"],
  );
  assert.deepEqual(
    matchPlugins(list, "lint").map(p => p.name),
    ["lint-kit", "deploy-kit"],
  );
  assert.deepEqual(
    matchPlugins(list, "ship lint").map(p => p.name),
    ["deploy-kit"],
  );
  assert.deepEqual(matchPlugins(list, "nothing"), []);
  assert.equal(matchPlugins(list, "", 1).length, 1);
});

test("an agent's Plugins page and what its lists say it can do", () => {
  assert.equal(pluginsPageAgent(pluginsPage("codex")), "codex");
  assert.equal(pluginsPageAgent("agents"), null);
  const lists = { installed: [], available: [], marketplaces: [] };
  assert.equal(can(lists, "enable"), true);
  assert.equal(can(null, "scope"), true);
  assert.equal(can({ ...lists, can: ["install"] }, "install"), true);
  assert.equal(can({ ...lists, can: ["install"] }, "scope"), false);
});
