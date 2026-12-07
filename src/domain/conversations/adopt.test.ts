import { test } from "node:test";
import assert from "node:assert/strict";
import { adoptedProject } from "./adopt.ts";

const projects = [
  { name: "Aernoudt (Shopware + MPlus-kassa)" },
  { name: "Kestrel\u001fteam", label: "Kestrel (team)" },
];

test("a rebuilt conversation goes back to the project its first message named, else it stays general", () => {
  assert.equal(adoptedProject("Aernoudt (Shopware + MPlus-kassa)", projects), "Aernoudt (Shopware + MPlus-kassa)");
  assert.equal(adoptedProject("Kestrel (team)", projects), "Kestrel\u001fteam");
  assert.equal(adoptedProject("Gone", projects), null);
  assert.equal(adoptedProject(undefined, projects), null);
});
