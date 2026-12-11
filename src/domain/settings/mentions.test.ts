import { test } from "node:test";
import assert from "node:assert/strict";
import {
  channelRows,
  isMemberId,
  usernames,
  withChannel,
  withoutTrusted,
  withPolled,
  withTrusted,
} from "./mentions.ts";
import { EMPTY_SETTINGS, type Settings } from "./types.ts";

const connected: Settings = {
  ...EMPTY_SETTINGS,
  slack: { team: { id: "T1", name: "Antenna" }, bot: "B1", me: { id: "U1", name: "Sam" } },
};

test("a channel maps to a project, and back to General", () => {
  const mapped = withChannel(connected, { id: "C1", name: "portal" }, "Portal");
  assert.deepEqual(mapped.slackChannels, { C1: { name: "portal", project: "Portal" } });
  assert.deepEqual(withChannel(mapped, { id: "C1", name: "portal" }, "").slackChannels, {});
});

test("the channel rows: the bot's channels and the mapped ones it left, by name", () => {
  const s = withChannel(connected, { id: "C9", name: "old" }, "Archive");
  const rows = channelRows(s, [
    { id: "C2", name: "web" },
    { id: "C1", name: "api" },
  ]);
  assert.deepEqual(rows, [
    { id: "C1", name: "api", project: "" },
    { id: "C9", name: "old", project: "Archive" },
    { id: "C2", name: "web", project: "" },
  ]);
});

test("trusted people: added once, never you, and removed", () => {
  const one = withTrusted(connected, { id: "U2", name: "Laurent" });
  assert.deepEqual(one.slackTrusted, [{ id: "U2", name: "Laurent" }]);
  assert.equal(withTrusted(one, { id: "U2", name: "Laurent" }), one);
  assert.equal(withTrusted(one, { id: "U1", name: "Sam" }), one);
  assert.deepEqual(withoutTrusted(one, "U2").slackTrusted, []);
});

test("a member id is U or W and capitals or digits", () => {
  assert.ok(isMemberId("U012AB3CD") && isMemberId(" w0123 ") && isMemberId("u012ab3cd"));
  assert.ok(!isMemberId("C012AB3CD") && !isMemberId("U") && !isMemberId("U01 2") && !isMemberId("@sam"));
});

test("GitHub and Linear: switched on, and the trusted usernames as typed", () => {
  const on = withPolled(EMPTY_SETTINGS, "githubMentions", { on: true });
  assert.deepEqual(on.githubMentions, { on: true, trusted: [] });
  assert.deepEqual(withPolled(on, "githubMentions", { trusted: ["sam"] }).githubMentions, {
    on: true,
    trusted: ["sam"],
  });
  assert.equal(on.linearMentions, undefined);
  assert.deepEqual(usernames("@sam, ann-b  sam bad/name"), ["sam", "ann-b"]);
});
