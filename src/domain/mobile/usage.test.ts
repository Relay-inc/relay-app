import { test } from "node:test";
import assert from "node:assert/strict";
import { loginLabel, tightestLogin, type ServerLogin } from "./usage.ts";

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

test("a conversation's login is named by its address, its folder or, for the server's own, in words", () => {
  const logins: ServerLogin[] = [
    { dir: "", email: null, limits: { ok: false, reason: "no-login" } },
    { dir: "/srv/claude/accounts/work", email: "work@example.com", limits: { ok: true, windows: [] } },
    { dir: "/srv/claude/accounts/spare", limits: { ok: false, reason: "no-login" } },
  ];
  assert.equal(loginLabel(logins, "/srv/claude/accounts/work", "own"), "work@example.com");
  assert.equal(loginLabel(logins, "/srv/claude/accounts/spare", "own"), "spare");
  assert.equal(loginLabel(logins, "", "own"), "own");
  assert.equal(loginLabel(logins, "/elsewhere/new", "own"), "new");
});

test("the login is not shown with one login, before the logins are known, or without an account", () => {
  assert.equal(loginLabel([read("", 1)], "", "own"), null);
  assert.equal(loginLabel(null, "", "own"), null);
  assert.equal(loginLabel([read("", 1), read("/b", 1)], undefined, "own"), null);
});
