import { test } from "node:test";
import assert from "node:assert/strict";
import {
  invitePlan,
  ORG_SETUP_DEFAULTS,
  nameFromDomain,
  orgDisplayName,
  orgInitials,
  teamOf,
  cleanOrgName,
  nameClash,
  teamPortOk,
  workspacePlaces,
  orgInstallCommands,
  orgServerCommands,
  orgHints,
  orgTabs,
  parseServersRoute,
  serversItem,
  serversRoute,
  parseEmails,
  recogniseLine,
  refusedLogin,
  resolveItem,
  setupChecklist,
  workspacesOf,
} from "./servers.ts";
import type { TeamOverview } from "./types.ts";

const overview = (): TeamOverview => ({
  accounts: [
    { email: "a@example.com", admin: true, off: false, devices: 2 },
    { email: "b@example.com", admin: false, off: false, devices: 1 },
    { email: "c@example.com", admin: true, off: true, devices: 0 },
  ],
  workspaces: [
    { id: "w1", name: "Handbook", nohistory: false, members: { "a@example.com": "admin", "b@example.com": "admin" } },
    { id: "w2", name: "Clients", nohistory: false, members: { "a@example.com": "admin", "b@example.com": "reader" } },
    { id: "w3", name: "Old", nohistory: true, members: { "c@example.com": "admin", "b@example.com": "admin" } },
  ],
  invites: [{ id: "i1", email: "new@example.com", expires: 100 }],
  sso: null,
});

test("org name: the server's name, the host until it has one", () => {
  assert.equal(orgDisplayName({ host: "relay.example.com" }), "relay.example.com");
  assert.equal(orgDisplayName({ host: "relay.example.com", name: "  " }), "relay.example.com");
  assert.equal(orgDisplayName({ host: "relay.example.com", name: "Bluebird Studio" }), "Bluebird Studio");
});
test("org name from a server: format and control characters stripped, at most 60 characters", () => {
  assert.equal(cleanOrgName("Blue\u202Eoiduts"), "Blueoiduts", "a bidi override");
  assert.equal(cleanOrgName("\u2066Blue\u200Bbird\u2069 \uFEFF"), "Bluebird");
  assert.equal(cleanOrgName("two\nlines"), "twolines");
  assert.equal([...cleanOrgName("é".repeat(80))].length, 60);
  assert.equal(orgDisplayName({ host: "relay.example.com", name: "\u200B\u200D" }), "relay.example.com");
});
test("name clash: another organisation here shows the same name", () => {
  const teams = [
    { host: "relay.example.com", port: 47800, fp: "f1", email: "a@example.com", admin: false, name: "Northwind" },
  ];
  assert.equal(nameClash(teams, "f2", " north\u200Bwind ")?.host, "relay.example.com");
  assert.equal(nameClash(teams, "f1", "Northwind"), undefined, "the same server");
  assert.equal(nameClash(teams, "f2", "Bluebird Studio"), undefined);
  assert.equal(nameClash(teams, "f2", ""), undefined);
});
test("team link ports: 443 or 1024 and up", () => {
  for (const ok of [443, 1024, 47800, 65535]) assert.ok(teamPortOk(ok), String(ok));
  for (const bad of [0, 22, 80, 1023, 65536]) assert.ok(!teamPortOk(bad), String(bad));
});
test("org initials: the first letters of two words, none without a name", () => {
  assert.equal(orgInitials("Bluebird Studio"), "BS");
  assert.equal(orgInitials(" northwind "), "N");
  assert.equal(orgInitials("Ätna Bau und Partner"), "ÄB");
  assert.equal(orgInitials(""), "");
  assert.equal(orgInitials(undefined), "");
});
test("org of a workspace: by the server's fingerprint, else its host", () => {
  const teams = [
    { host: "relay.example.com", port: 47800, fp: "f1", email: "a@example.com", admin: false, name: "Northwind" },
  ];
  assert.equal(orgDisplayName(teamOf(teams, { fp: "f1", host: "relay.example.com" })), "Northwind");
  assert.equal(orgDisplayName(teamOf(teams, { fp: "f2", host: "other.example.com" })), "other.example.com");
});
test("name from a sign-in domain: its first label, capitalised", () => {
  assert.equal(nameFromDomain("example.com"), "Example");
  assert.equal(nameFromDomain(""), "");
});

test("checklist: a turned-off admin does not count as the second one", () => {
  const items = setupChecklist(overview());
  assert.deepEqual(items[0], { kind: "admins", done: false, admins: ["a@example.com"] });
  assert.deepEqual(items[1], { kind: "signin", done: false });
});
test("checklist: workspaces with one admin that is on, then the open invites", () => {
  const items = setupChecklist(overview()).slice(2);
  assert.deepEqual(items, [
    {
      kind: "alone",
      done: false,
      workspaces: [
        { id: "w2", name: "Clients", admin: "a@example.com" },
        { id: "w3", name: "Old", admin: "b@example.com" },
      ],
    },
    { kind: "invite", done: false, id: "i1", email: "new@example.com", expires: 100 },
  ]);
});
test("checklist: sign-in and a second admin done", () => {
  const o = overview();
  o.sso = { issuer: "https://accounts.google.com", client: "x", domains: ["example.com"] };
  o.accounts[1].admin = true;
  const items = setupChecklist(o);
  assert.equal(items[0].done, true);
  assert.equal(items[1].done, true);
});

test("workspaces of an account, with its role", () => {
  assert.deepEqual(workspacesOf(overview(), "b@example.com"), [
    { id: "w1", name: "Handbook", role: "admin" },
    { id: "w2", name: "Clients", role: "reader" },
    { id: "w3", name: "Old", role: "admin" },
  ]);
});

test("emails: split on commas, spaces and lines, lower case, each once", () => {
  assert.deepEqual(parseEmails(" Nina@Example.com, jo@example.com\njo@example.com; <lee@example.com>"), {
    good: ["nina@example.com", "jo@example.com", "lee@example.com"],
    bad: [],
  });
});
test("emails: what the server refuses is set apart", () => {
  assert.deepEqual(parseEmails("plain, @example.com, a@b@c, x@"), {
    good: [],
    bad: ["plain", "@example.com", "a@b@c", "x@"],
  });
  assert.deepEqual(parseEmails("  \n "), { good: [], bad: [] });
});

test("invite plan: a new address gets a link, then its workspaces", () => {
  assert.deepEqual(invitePlan(overview(), ["new2@example.com"], false, { w1: "reader", w2: "member" }), [
    { op: "invite", email: "new2@example.com", admin: false },
    { op: "member", email: "new2@example.com", vault: "w1", role: "reader" },
    { op: "member", email: "new2@example.com", vault: "w2", role: "member" },
  ]);
});
test("invite plan: an existing account gets no link, keeps a role it has, and is made admin only when asked", () => {
  assert.deepEqual(invitePlan(overview(), ["b@example.com"], true, { w2: "member", w3: "reader" }), [
    { op: "admin", email: "b@example.com" },
  ]);
  assert.deepEqual(invitePlan(overview(), ["a@example.com"], true, { w3: "member" }), [
    { op: "member", email: "a@example.com", vault: "w3", role: "member" },
  ]);
});
test("invite plan: an organisation admin by invite", () => {
  assert.deepEqual(invitePlan(overview(), ["z@example.com"], true, {}), [
    { op: "invite", email: "z@example.com", admin: true },
  ]);
});

test("picked item: kept while there, else the first organisation, else Add a server", () => {
  const teams = [{ fp: "f1" }, { fp: "f2" }];
  assert.equal(resolveItem("org:f2", teams), "org:f2");
  assert.equal(resolveItem("org:gone", teams), "org:f1");
  assert.equal(resolveItem("", []), "add");
  assert.equal(resolveItem("add", teams), "add");
  const machines = [{ id: "m1" }];
  assert.equal(resolveItem("machine:m1", teams, machines), "machine:m1");
  assert.equal(resolveItem("machine:gone", [], machines), "machine:m1");
  assert.equal(resolveItem("mac", [], []), "mac");
  assert.equal(resolveItem("setup", [], [], true), "setup");
  assert.equal(resolveItem("setup", [], [], false), "add");
});
test("an item from another window: the organisation and a tab, when it is one", () => {
  assert.deepEqual(serversItem("org:ab#people"), ["org:ab", "people"]);
  // the tabs before the regroup land where they live now
  assert.deepEqual(serversItem("org:ab#slack"), ["org:ab", "settings"]);
  assert.deepEqual(serversItem("org:ab#signin"), ["org:ab", "settings"]);
  assert.deepEqual(serversItem("org:ab#overview"), ["org:ab", "people"]);
  assert.deepEqual(serversItem("org:ab#nope"), ["org:ab", undefined]);
  assert.deepEqual(serversItem("mac"), ["mac", undefined]);
});
test("tabs: an organisation admin has People, Workspaces and Settings, a member none", () => {
  assert.deepEqual(orgTabs(true), ["people", "workspaces", "settings"]);
  assert.deepEqual(orgTabs(false), []);
});
test("the hints at the top: what is still open, an invite only in its last day", () => {
  const now = 1_000_000;
  const o = overview();
  o.invites = [
    { id: "soon", email: "a@x.be", expires: now + 3600 },
    { id: "later", email: "b@x.be", expires: now + 5 * 86400 },
  ];
  const kinds = orgHints(o, now).map(i => (i.kind === "invite" ? `invite:${i.id}` : i.kind));
  assert.ok(kinds.includes("invite:soon"));
  assert.ok(!kinds.includes("invite:later"));
  assert.ok(orgHints(o, now).every(i => !i.done));
});

test("organisation server: the image tag of this Relay, the cron line as the docs have it", () => {
  const c = orgServerCommands("ghcr.io/relay-inc/relay-server", "0.0.52");
  assert.equal(c.env, "RELAY_SERVER_IMAGE=ghcr.io/relay-inc/relay-server:0.0.52");
  assert.equal(c.update, "docker compose pull && docker compose up -d --wait");
  assert.equal(c.cron, "30 3 * * * cd /opt/relay-server && ./backup.sh backup /mnt/backup/relay-$(date +\\%u).tar.gz");
  assert.match(orgServerCommands("i", "1", "/srv/relay/").cron, /cd \/srv\/relay &&/);
});

const FP = "ab".repeat(32);
test("pasted line: an organisation's invite, its sign-in link, a workspace invite, a pairing line", () => {
  const at = { host: "relay.example.com", port: 47800, fp: FP };
  assert.deepEqual(
    recogniseLine(
      ` relay://join?server=relay.example.com:47800&team&fp=${FP}&invite=${"1".repeat(16)}&code=${"c".repeat(64)} `,
    ),
    { kind: "team-invite", ...at },
  );
  assert.deepEqual(recogniseLine(`relay://join?server=relay.example.com:47800&team&fp=${FP}`), {
    kind: "team-signin",
    ...at,
  });
  assert.deepEqual(
    recogniseLine(
      `relay://join?server=relay.example.com:47800&fp=${FP}&code=${"d".repeat(32)}&vault=${"2".repeat(16)}&invite=${"3".repeat(16)}&secret=${"e".repeat(64)}`,
    ),
    { kind: "workspace", ...at },
  );
  assert.deepEqual(recogniseLine(`relay://join?server=192.168.1.2:47800&fp=${FP}&code=${"d".repeat(32)}`), {
    kind: "pairing",
    host: "192.168.1.2",
    port: 47800,
    fp: FP,
  });
  assert.deepEqual(
    recogniseLine(`relay://join?server=[fd00::2]:47800&fp=${FP}&code=${"d".repeat(32)}`)?.host,
    "fd00::2",
  );
  // a browser may escape the brackets
  assert.deepEqual(
    recogniseLine(`relay://join?server=%5Bfd00::2%5D:47800&fp=${FP}&code=${"d".repeat(32)}`)?.host,
    "fd00::2",
  );
});
test("pasted line: anything else is not recognised", () => {
  for (const bad of [
    "",
    "https://example.com",
    `relay://join?server=relay.example.com&team&fp=${FP}`, // no port
    `relay://join?server=relay.example.com:47800&team&fp=short`,
    `relay://join?server=relay.example.com:47800&team&fp=${FP}&invite=${"1".repeat(16)}`, // an invite without its code
    `relay://join?server=relay.example.com:47800&fp=${FP}&code=${"d".repeat(31)}`,
    `relay://join?server=relay.example.com:47800&fp=${FP}&code=${"d".repeat(32)}&key=${"e".repeat(64)}&link=${"f".repeat(64)}`, // a phone's
    `relay://join?server=bad host:47800&fp=${FP}&code=${"d".repeat(32)}`,
    `relay://join?server=relay.example.com:0&team&fp=${FP}`, // no port
    `relay://join?server=relay.example.com:22&team&fp=${FP}`, // a privileged port: a team link names 443 or 1024 and up
    `relay://join?server=relay.example.com:1023&team&fp=${FP}&invite=${"1".repeat(16)}&code=${"c".repeat(64)}`,
    `relay://relay.example.com:47800#team&fp=${FP}`, // the old form
  ])
    assert.equal(recogniseLine(bad), null, bad);
});

test("a login refused in the handshake: no sign-in set up, or the invite used or expired", () => {
  const signin = `relay://join?server=relay.example.com:47800&team&fp=${FP}`;
  const invite = `${signin}&invite=${"1".repeat(16)}&code=${"c".repeat(64)}`;
  const alert = "relay.example.com:47800: received fatal alert: CertificateUnknown";
  assert.equal(refusedLogin(alert, signin), "srv.refusedNoSignIn");
  assert.equal(refusedLogin(alert, invite), "srv.refusedInvite");
  assert.equal(refusedLogin("connection refused", signin), null);
});

test("organisation install: the docs' commands with the address, admin, folder and network filled in", () => {
  const c = orgInstallCommands({
    host: "relay.example.com",
    admin: "alex@example.com",
    folder: "/opt/relay-server/",
    network: "192.168.1.0/24",
  });
  assert.match(
    c.install,
    /^sudo mkdir -p \/opt\/relay-server && sudo chown "\$USER" \/opt\/relay-server && cd \/opt\/relay-server\n/,
  );
  assert.match(c.install, /docker compose up -d --wait$/);
  assert.equal(c.port, "ufw allow from 192.168.1.0/24 to any port 47800 proto tcp");
  assert.equal(c.team, "docker compose exec relay-server relay-server team alex@example.com --host relay.example.com");
  assert.match(c.cron, /cd \/opt\/relay-server &&/);
});
test("organisation install: odd values are quoted, empty ones fall back to examples", () => {
  const c = orgInstallCommands({ host: "", admin: "a b@example.com", folder: "/srv/my relay", network: "" });
  assert.match(c.install, /cd "\/srv\/my relay"/);
  assert.equal(c.team, 'docker compose exec relay-server relay-server team "a b@example.com" --host relay.example.com');
  assert.match(c.port, /^ufw allow from 192\.168\.1\.0\/24 /);
  assert.match(orgInstallCommands({ ...ORG_SETUP_DEFAULTS, folder: "/x/$(rm)" }).install, /"\/x\/\\\$\(rm\)"/);
});

test("workspace places: this Mac, machines, other servers' hosts, organisations, each in its own order", () => {
  const shared = (folder: string, fp: string, host: string, team = false) => ({
    id: folder,
    name: folder,
    host,
    port: 47800,
    fp,
    folder,
    role: "member" as const,
    team,
  });
  const places = workspacePlaces(["/main", "/org1", "/home1", "/extra", "/other", "/home2", "/org2"], {
    sharedVaults: [
      shared("/org1", "F1", "relay.example.com", true),
      shared("/home1", "AA", "192.168.1.2"),
      shared("/other", "BB", "friend.example.com"),
      shared("/home2", "aa", "192.168.1.2"),
      shared("/org2", "F1", "relay.example.com", true),
    ],
    machines: [{ id: "m1", name: "Home server", host: "192.168.1.2", port: 47800, fp: "aa" }],
    teams: [
      { host: "relay.example.com", port: 47800, fp: "F1", email: "a@example.com", admin: false, name: "Northwind" },
    ],
  });
  assert.deepEqual(
    places.map(p => [p.kind, p.name, p.folders]),
    [
      ["mac", "", ["/main", "/extra"]],
      ["machine", "Home server", ["/home1", "/home2"]],
      ["host", "friend.example.com", ["/other"]],
      ["org", "Northwind", ["/org1", "/org2"]],
    ],
  );
});

test("a route to Organisations and servers survives the trip to the settings window", () => {
  const route = serversRoute("org:ab12", "workspaces", "0123456789abcdef");
  assert.equal(route, "org:ab12#workspaces@0123456789abcdef");
  // only what the backend lets through to that window (lib.rs open_settings)
  assert.match(`servers:${route}`, /^[a-z0-9:#@-]+$/);
  assert.deepEqual(parseServersRoute(route), { item: "org:ab12", tab: "workspaces", workspace: "0123456789abcdef" });
  assert.deepEqual(parseServersRoute("machine:a1b2c3"), { item: "machine:a1b2c3", tab: undefined, workspace: "" });
  assert.equal(serversRoute(), "");
});
