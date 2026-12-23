import { test } from "node:test";
import assert from "node:assert/strict";
import {
  addressInput,
  addressKind,
  agoParts,
  conflictPath,
  excludePath,
  machineHosts,
  machinePick,
  setupCommands,
  SETUP_FOLDERS,
  newerVersion,
  repoState,
  repoWorkOf,
  bgTasksOf,
  snapshotBranch,
  vaultsByMachine,
  withAddress,
  withoutAddress,
} from "./machines.ts";

const list = [
  { id: "a", name: "LServer", online: true, default: false, runs: ["claude"] },
  { id: "b", name: "docker", online: false, default: true, runs: ["claude"] },
];
test("machine pick: the user's, else the default machine, else this Mac", () => {
  assert.equal(machinePick(list, "a", "claude"), "a");
  assert.equal(machinePick(list, "", "claude"), "");
  assert.equal(machinePick(list, undefined, "claude"), "b");
  assert.equal(machinePick(list, "a", "codex"), "", "picked before the agent was");
  assert.equal(machinePick(list, undefined, "codex"), "", "the default does not run it");
  assert.equal(machinePick([{ ...list[1], runs: ["claude", "codex"] }], undefined, "codex"), "b");
  assert.equal(machinePick(list, "gone", "claude"), "b", "a machine forgotten since reads as the default");
  assert.equal(machinePick([{ ...list[0] }], undefined, "claude"), "");
});
test("machine pick: this Mac only for another agent or a mail, nothing without machines", () => {
  assert.equal(machinePick(list, "a", null), "");
  assert.equal(machinePick([], "a", "claude"), null);
  assert.equal(machinePick(undefined, undefined, "claude"), null);
});

test("exclude: trimmed, trailing slash dropped, nested paths kept", () => {
  assert.equal(excludePath("  Contexts/Personal/ "), "Contexts/Personal");
});
test("exclude: empty, absolute and climbing paths are refused", () => {
  for (const bad of ["", "  ", "/etc", "../x", "a/../b", "a//b"]) assert.equal(excludePath(bad), null);
});
test("ago: picks the unit, never in the future", () => {
  assert.equal(agoParts(0), null);
  assert.deepEqual(agoParts(1000, 1_030_000), { value: -30, unit: "second" });
  assert.deepEqual(agoParts(1000, 1_000_000 + 600_000), { value: -10, unit: "minute" });
  assert.deepEqual(agoParts(1000, 1_000_000 + 2 * 3600_000), { value: -2, unit: "hour" });
  assert.deepEqual(agoParts(1000, 1_000_000 + 3 * 86400_000), { value: -3, unit: "day" });
  assert.deepEqual(agoParts(2000, 1_000_000), { value: -0, unit: "second" });
});
test("conflict path loses its vault/ prefix", () => {
  assert.equal(conflictPath("vault/Notes/a (conflict).md"), "Notes/a (conflict).md");
});

test("setup: compose in the folder given, .env pins the image of this version", () => {
  const c = setupCommands("ghcr.io/x/relay-server", "0.3.0", "/srv/relay/", "unraid");
  const lines = c.install.split("\n");
  assert.equal(lines[0], "mkdir -p /srv/relay && cd /srv/relay");
  assert.ok(lines.includes('curl -fsSLO "$base/compose.yml" -O "$base/backup.sh"'));
  assert.ok(lines.includes('echo "RELAY_SERVER_IMAGE=ghcr.io/x/relay-server:0.3.0" > .env'));
  assert.ok(
    lines.includes('echo "RELAY_HOST=$(hostname)" >> .env'),
    "the machine's name, as docker run's --hostname was",
  );
  assert.equal(lines.at(-1), "docker compose up -d --wait");
  assert.ok(!c.install.includes("docker run") && !c.install.includes("chown -R 1000"), "the volume is compose's own");
});
test("setup: update goes to this version in the same folder and keeps the volume", () => {
  const c = setupCommands("ghcr.io/x/relay-server", "0.3.1", "/srv/relay", "linux");
  assert.equal(
    c.update,
    [
      "cd /srv/relay",
      "sed -i.bak '/^RELAY_SERVER_IMAGE=/d' .env && echo \"RELAY_SERVER_IMAGE=ghcr.io/x/relay-server:0.3.1\" >> .env",
      "docker compose pull && docker compose up -d --wait",
    ].join("\n"),
  );
  assert.ok(!/down|volume|rm /.test(c.update), "nothing that would drop the pairing");
});
test("setup: an empty folder is the default, one with a space is quoted", () => {
  assert.ok(setupCommands("i", "1", " ", "linux").install.includes(`cd ${SETUP_FOLDERS.linux}`));
  assert.match(
    setupCommands("i", "1", "/mnt/my disk", "unraid").install,
    /^mkdir -p "\/mnt\/my disk" && cd "\/mnt\/my disk"/,
  );
});
test("setup: a Mac keeps ~ outside the quotes, Linux makes the folder with sudo and then owns it", () => {
  assert.match(setupCommands("i", "1", "~/my relay", "mac").install, /^mkdir -p ~\/"my relay" && cd ~\/"my relay"\n/);
  assert.match(setupCommands("i", "1", "", "mac").update, /^cd ~\/relay-server\n/);
  assert.match(
    setupCommands("i", "1", "", "linux").install,
    /^sudo mkdir -p \/opt\/relay-server && sudo chown "\$USER" \/opt\/relay-server && cd \/opt\/relay-server\n/,
  );
});
test("setup: Claude's login and pairing run through compose", () => {
  const c = setupCommands("i", "1", "", "linux");
  assert.equal(c.claude, "docker compose exec -it relay-server claude");
  assert.match(c.pair, /^docker compose exec relay-server relay-server pair --host "/);
});
test("setup: the pairing line looks up the machine's own LAN address", () => {
  assert.match(setupCommands("i", "1", "", "mac").pair, /--host "\$\(ipconfig getifaddr en0/);
  assert.match(setupCommands("i", "1", "", "unraid").pair, /--host "\$\(ip route get 1 /);
});

test("versions compare by number, not as text", () => {
  assert.ok(newerVersion("0.0.10", "0.0.9"));
  assert.ok(newerVersion("0.0.5", "0.0.4"));
  assert.ok(!newerVersion("0.0.4", "0.0.4"));
  assert.ok(!newerVersion("0.0.4", "0.1.0"));
});

test("a repo's state: commits not pushed, work not committed, or clean", () => {
  assert.deepEqual(repoState({ dirty: false, unpushed: 0 }), [{ key: "mc.repoClean" }]);
  assert.deepEqual(repoState({ dirty: false, unpushed: 2 }), [{ key: "mc.repoUnpushed", n: 2 }]);
  assert.deepEqual(repoState({ dirty: true, unpushed: 1 }), [
    { key: "mc.repoUnpushed", n: 1 },
    { key: "mc.repoDirty" },
  ]);
});
test("a machine's snapshot branch is its name as a slug, as the backend makes it", () => {
  assert.equal(snapshotBranch("Server", "a1b2"), "relay/server");
  assert.equal(snapshotBranch("  My Server 2 ", "a1b2"), "relay/my-server-2");
  assert.equal(snapshotBranch("NAS / Büro", "a1b2"), "relay/nas-b-ro");
  assert.equal(snapshotBranch("--", "a1b2"), "relay/a1b2");
});
test("a refused move names the repo work it would leave behind", () => {
  const work = { repo: "acme/shop", name: "shop", branch: "relay/server", machine: "Server" };
  assert.deepEqual(repoWorkOf(`repo-work:${JSON.stringify(work)}`), work);
  assert.equal(repoWorkOf("Work machine unreachable: timeout"), null);
  assert.equal(repoWorkOf("repo-work:{broken"), null);
});
test("a refused move names the background tasks it would cut off", () => {
  const bg = { count: 2, tasks: ["Review the PR", "Fix the tests"] };
  assert.deepEqual(bgTasksOf(`bg-tasks:${JSON.stringify(bg)}`), bg);
  assert.equal(bgTasksOf(`repo-work:${JSON.stringify({ repo: "a/b", branch: "x" })}`), null);
  assert.equal(bgTasksOf("bg-tasks:{broken"), null);
  assert.equal(bgTasksOf(`bg-tasks:${JSON.stringify({ count: 1 })}`), null);
});

test("shared vaults go under the machine whose fingerprint pins their server, the rest to the members' section", () => {
  const fp = (c: string) => c.repeat(64);
  const studio = { id: "m1", name: "Studio Mac", host: "192.168.1.2", port: 47800, fp: fp("a"), sharedOnly: true };
  const server = { id: "m2", name: "Server", host: "192.168.1.3", port: 47800, fp: fp("b") };
  const vault = (id: string, fp: string, host = "192.168.1.2") => ({
    id,
    name: `Team vault ${id}`,
    host,
    port: 47800,
    fp,
    folder: `/Users/me/${id}`,
    role: "admin" as const,
  });
  const made = vault("v1", fp("a"));
  const second = vault("v2", fp("A")); // the same fingerprint in capitals
  const joined = vault("v3", fp("c"));
  // the same address as Studio Mac but another server: the fingerprint decides, not the host
  const moved = vault("v4", fp("d"));
  const { on, elsewhere } = vaultsByMachine([studio, server], [made, joined, second, moved]);
  assert.deepEqual(on, { m1: [made, second], m2: [] });
  assert.deepEqual(elsewhere, [joined, moved]);
  // a member with no machines sees every vault in the section, and an empty fingerprint never matches
  assert.deepEqual(vaultsByMachine([], [made]), { on: {}, elsewhere: [made] });
  assert.equal(vaultsByMachine([{ ...server, fp: "" }], [vault("v5", "")]).elsewhere.length, 1);
});

test("an address is labelled from the address itself", () => {
  for (const host of ["100.84.12.7", "100.64.0.1", "100.127.255.254", "lserver.tail1234.ts.net", "LServer.TS.NET."]) {
    assert.equal(addressKind(host), "tailscale", host);
  }
  for (const host of [
    "192.168.1.20",
    "10.0.0.5",
    "172.16.0.1",
    "172.31.255.1",
    "169.254.1.1",
    "lserver.local",
    "fe80::1",
  ]) {
    assert.equal(addressKind(host), "lan", host);
  }
  // the edges of the ranges, and anything else
  for (const host of [
    "100.63.0.1",
    "100.128.0.1",
    "172.15.0.1",
    "172.32.0.1",
    "8.8.8.8",
    "example.com",
    "lserver",
    "2001:db8::1",
  ]) {
    assert.equal(addressKind(host), "internet", host);
  }
});

test("a machine's addresses come from hosts, else from host", () => {
  assert.deepEqual(machineHosts({ host: "192.168.1.20" }), ["192.168.1.20"]);
  assert.deepEqual(machineHosts({ host: "192.168.1.20", hosts: [] }), ["192.168.1.20"]);
  assert.deepEqual(machineHosts({ host: "100.84.12.7", hosts: ["100.84.12.7", "192.168.1.20"] }), [
    "100.84.12.7",
    "192.168.1.20",
  ]);
});

test("Add address takes what pairing takes, and says why not", () => {
  assert.equal(addressInput("  192.168.1.20 "), "192.168.1.20");
  assert.equal(addressInput("[fe80::1]"), "fe80::1");
  assert.equal(addressInput("lserver.tail1234.ts.net"), "lserver.tail1234.ts.net");
  for (const bad of ["", "   ", "a b", "192.168.1.20:47800", "exa_mple.com", "http://example.com", "a".repeat(254)]) {
    assert.equal(addressInput(bad), null, bad);
  }
  assert.deepEqual(withAddress(["192.168.1.20"], "100.84.12.7"), { hosts: ["192.168.1.20", "100.84.12.7"] });
  assert.deepEqual(withAddress(["192.168.1.20"], "a b"), { error: "invalid" });
  assert.deepEqual(withAddress(["Example.com"], " example.COM "), { error: "duplicate" });
});

test("an address can be removed unless it is the last one", () => {
  assert.deepEqual(withoutAddress(["192.168.1.20", "100.84.12.7"], "192.168.1.20"), ["100.84.12.7"]);
  assert.deepEqual(withoutAddress(["192.168.1.20"], "192.168.1.20"), ["192.168.1.20"]);
});
