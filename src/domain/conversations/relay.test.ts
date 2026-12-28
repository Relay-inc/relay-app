import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  cannotSend,
  NO_MAIL,
  changing,
  chatFor,
  foundChats,
  limitOf,
  listChats,
  projectFor,
  readChat,
  searchable,
  textOf,
  waitingFor,
} from "./relay.ts";
import { initialConversations } from "./state.ts";
import type { Chat, Pending } from "./types";
import type { Project, Snapshot } from "../workspace/types";

const project = (name: string, vault: string, label?: string) => ({ name, vault, label }) as Project;
const snap = {
  vault: { vault: "/Own" },
  projects: [project("Orchard", "/Own"), project("Beacon#1a", "/Northwind", "Beacon")],
} as unknown as Pick<Snapshot, "projects" | "vault">;
const t = ((key: string) => key) as Parameters<typeof listChats>[3];
const chat = (key: string, extra: Partial<Chat> = {}): Chat => ({ key, project: null, title: key, at: 1, ...extra });

function state() {
  const s = initialConversations({
    chats: Object.fromEntries(
      [
        chat("c:me", { at: 5 }),
        chat("c:orchard", { project: "Orchard", title: "Fix the login", at: 9, provider: "claude" }),
        chat("c:mail", { title: "Invoice of Sofie Claes", fromMail: true, at: 3 }),
        chat("c:old", { closed: 20, at: 2 }),
        chat("c:draft", { draft: true }),
        chat("c:orch"),
        chat("c:orch:Orchard", { project: "Orchard" }),
        chat("c:team", { project: "Beacon#1a", title: "Team plan" }),
        chat("c:team2", { vault: "/Northwind", title: "Team notes" }),
      ].map(c => [c.key, c]),
    ),
    hidden: [],
    forked: [],
  });
  return s;
}
const call = (vault: string, args: Record<string, unknown> = {}) => ({ from: "c:me", vault, args });
const keys = (rows: { key: string }[]) => rows.map(r => r.key);

test("a conversation lists those of its own workspace, newest first", () => {
  const s = state();
  assert.deepEqual(keys(listChats(s, snap, call(""), t)), ["c:orchard", "c:me", "c:mail"]);
  assert.deepEqual(keys(listChats(s, snap, call("/Northwind"), t)).sort(), ["c:team", "c:team2"]);
  assert.deepEqual(keys(listChats(s, snap, call("/Elsewhere"), t)), []);
  const [first, me, mail] = listChats(s, snap, call(""), t);
  assert.deepEqual([first.project, first.agent, first.state], ["Orchard", "claude", "idle"]);
  assert.equal((me as { this?: boolean }).this, true);
  // the title of one about a mail is the mail's subject
  assert.deepEqual([mail.title, mail.mail], [null, true]);
  assert.ok(!JSON.stringify(listChats(s, snap, call("", { query: "invoice" }), t)).includes("Invoice"));
});

test("the list filters on project, title and archive, and takes a limit", () => {
  const s = state();
  const list = (args: Record<string, unknown>, vault = "") => keys(listChats(s, snap, call(vault, args), t));
  assert.deepEqual(list({ project: "Orchard" }), ["c:orchard"]);
  assert.deepEqual(list({ project: "-" }), ["c:me", "c:mail"]);
  assert.deepEqual(list({ project: "Beacon" }, "/Northwind"), ["c:team"]);
  assert.throws(() => list({ project: "Beacon" }), /no project 'Beacon' in this workspace/);
  assert.deepEqual(list({ query: "LOGIN" }), ["c:orchard"]);
  assert.deepEqual(list({ archived: "yes" }), ["c:old"]);
  assert.deepEqual(list({ limit: "1" }), ["c:orchard"]);
  for (const limit of ["0", "101", "1.5", "x"]) assert.throws(() => limitOf(limit, 100, 30), /1 to 100/);
});

test("a search finds the workspace's open and archived conversations, none about a mail and not the one that asks", () => {
  const s = state();
  const hit = (key: string) => ({ key, before: "the ", hit: "login", after: " form" });
  const all = Object.keys(s.chats).map(hit);
  const find = (args: Record<string, unknown> = {}, vault = "") => foundChats(s, snap, call(vault, args), all, t);
  assert.deepEqual(keys(find()), ["c:orchard", "c:old"]);
  assert.deepEqual(keys(find({}, "/Northwind")), ["c:team", "c:team2"]);
  assert.deepEqual(keys(find({ project: "Orchard" })), ["c:orchard"]);
  assert.deepEqual(keys(find({ project: "-" })), ["c:old"]);
  assert.deepEqual(keys(find({ limit: 1 })), ["c:orchard"]);
  assert.equal(find()[0].said, "the login form");
  assert.ok(find()[1].archived);
  // what the index is asked for is already only those
  assert.deepEqual(keys(searchable(s, snap, call(""))), ["c:orchard", "c:old"]);
  assert.deepEqual(foundChats(s, snap, call(""), [hit("c:gone")], t), []);
});

test("a key of another workspace, a coordinator or a draft reads as one that does not exist", () => {
  const s = state();
  const read = (key: unknown, vault = "") => chatFor(s, snap, call(vault, { key })).key;
  assert.equal(read("c:orchard"), "c:orchard");
  assert.equal(read("c:team", "/Northwind"), "c:team");
  for (const key of ["c:team", "c:orch", "c:orch:Orchard", "c:draft", "nope", "constructor", undefined])
    assert.throws(() => read(key), /no conversation/);
  assert.throws(() => read("c:orchard", "/Northwind"), /no conversation/);
});

test("reading gives the last messages without the steps, and what runs now", () => {
  const s = state();
  s.messages["c:orchard"] = [
    { kind: "me", text: "Fix it", at: 1000 },
    { kind: "thinking", text: "hm" },
    { kind: "tool", text: "", state: "ok", tool: { name: "Read", input: { file_path: "a.ts" } } },
    { kind: "ai", text: "x".repeat(9000) },
    { kind: "tool", text: "", state: "run", tool: { name: "Bash", input: { command: "pnpm test" } } },
  ];
  const idle = readChat(s, snap, s.chats["c:orchard"], {}, t);
  assert.equal(idle.doing, undefined);
  s.status["c:orchard"] = "busy";
  const now = readChat(s, snap, s.chats["c:orchard"], { limit: "1" }, t);
  assert.deepEqual([now.state, now.doing, now.earlier_messages], ["working", "Bash: pnpm test", 1]);
  assert.deepEqual(
    now.messages.map(m => m.from),
    ["agent"],
  );
  assert.ok(now.messages[0].text.length < 8100 && now.messages[0].text.endsWith("(9000 characters)"));
  assert.deepEqual(idle.messages[0], { from: "user", text: "Fix it", at: "1970-01-01T00:00:01.000Z" });
});

test("a change is to another conversation of the workspace, never to an orchestrator's worker", () => {
  const s = state();
  s.chats["c:orch-w-1"] = chat("c:orch-w-1", { project: "Orchard", orch: true });
  const change = (key: string, self = false, vault = "") => changing(s, snap, call(vault, { key }), self).key;
  assert.equal(change("c:orchard"), "c:orchard");
  assert.throws(() => change("c:me"), /this conversation itself/);
  assert.equal(change("c:me", true), "c:me");
  assert.throws(() => change("c:orch-w-1", true), /orchestrator/);
  assert.throws(() => change("c:team", true), /no conversation/);
  assert.equal(projectFor(snap, call("", { project: "Orchard" })), "Orchard");
  assert.equal(projectFor(snap, call("/Northwind", { project: "Beacon" })), "Beacon#1a");
  assert.equal(projectFor(snap, call("", { project: "-" })), null);
  assert.throws(() => projectFor(snap, call("/Northwind", { project: "Orchard" })), /no project/);
  assert.throws(() => textOf({ text: "  " }, "text"), /text is empty/);
});

test("a message goes to an open conversation, and mail text never to one on another machine", () => {
  const s = state();
  assert.equal(cannotSend(s, s.chats["c:orchard"], true, true), null);
  assert.equal(cannotSend(s, s.chats["c:orchard"], true, false), NO_MAIL);
  s.machines["c:orchard"] = { machine: "Server", id: "m1", cwd: "/w" };
  assert.equal(cannotSend(s, s.chats["c:orchard"], false, false), null);
  assert.match(cannotSend(s, s.chats["c:orchard"], true, true)!, /stays on this Mac/);
  assert.match(cannotSend(s, s.chats["c:old"], false, true)!, /archived/);
  s.outside["c:me"] = 0;
  assert.match(cannotSend(s, s.chats["c:me"], false, true)!, /outside Relay/);
});

test("what waits: cards, questions and turns that need the user, of this workspace only", () => {
  const s = state();
  const card = (key: string, tool_name: string, input: Pending["input"]): Pending => ({
    id: `p-${key}`,
    project: key,
    tool_name,
    input,
  });
  s.pendingList = [
    card("c:orchard", "Bash", { command: "git push" }),
    card("c:mail", "AskUserQuestion", { questions: [{ question: "Pay Sofie?" }] }),
    card("c:team", "Bash", { command: "ls" }),
  ];
  s.recap["c:me"] = { detail: "", needs: "Pick a colour" };
  s.recap["c:orchard"] = { detail: "", needs: "old" };
  const own = waitingFor(s, snap, "", t);
  assert.deepEqual(own, [
    { conversation: "c:orchard", title: "Fix the login", kind: "permission", what: ["Bash: git push"] },
    { conversation: "c:mail", title: null, mail: true, kind: "question" },
    { conversation: "c:me", title: "c:me", kind: "needs_you", what: ["Pick a colour"] },
  ]);
  assert.deepEqual(
    waitingFor(s, snap, "/Northwind", t).map(w => w.conversation),
    ["c:team"],
  );
});

test("the window does every command commands/window.json names, and no other", () => {
  const named = (JSON.parse(readFileSync("commands/window.json", "utf8")) as { ext: string; id: string }[]).map(
    c => `${c.ext}.${c.id}`,
  );
  const source = ["relay-commands", "relay-pages", "relay-today", "relay-prs", "relay-boards"]
    .map(file => readFileSync(`src/application/${file}.ts`, "utf8"))
    .join("\n");
  const done = [...source.matchAll(/^ {2}"([a-z_]+\.[a-z_]+)":/gm)].map(m => m[1]);
  assert.deepEqual(done.sort(), named.sort());
});
