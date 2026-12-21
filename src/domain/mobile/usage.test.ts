import { test } from "node:test";
import assert from "node:assert/strict";
import { tightestLogin, type ServerLogin } from "./usage.ts";

const win = (id: string, pct: number) => ({ id, label: "limit.session", pct, resets: null });
const read = (dir: string, ...pcts: number[]): ServerLogin => ({
  dir,
  email: `${dir || "own"}@example.com`,
  limits: { ok: true, windows: pcts.map((pct, i) => win(`w${i}`, pct)) },
});

test("the tightest window names the login it belongs to", () => {
  const top = tightestLogin([read("", 20, 40), read("/work", 10, 91), read("/spare", 85)]);
  assert.equal(top?.login.dir, "/work");
  assert.equal(top?.limitWindow.pct, 91);
});

test("logins that are not signed in or could not be read are left out", () => {
  const off: ServerLogin = { dir: "/old", limits: { ok: false, reason: "no-login" } };
  assert.equal(tightestLogin([off]), null);
  assert.equal(tightestLogin([off, read("", 5)])?.login.dir, "");
  assert.equal(tightestLogin([]), null);
});
