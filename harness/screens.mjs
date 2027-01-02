// Screenshots of every view against the mock backend: node harness/screens.mjs --label <name> [--browser chromium|webkit]
// [--only view,view]. PNGs go to harness/screens/<label>/<view>.png. Navigation only uses what a user sees (text, roles,
// keys) and the backend's own levers (the `sel` the window opens on, the backend's menu event).
import { mkdirSync } from "node:fs";
import { FIXED_NOW, HERE, arg, startServer, launch, newPage, open, settle, byText, PAGE_HELPERS } from "./lib.mjs";

const label = arg("label", "current");
const browserName = arg("browser", "chromium");
const only = arg("only", "")?.split(",").filter(Boolean);
const dir = `${HERE}screens/${label}`;
mkdirSync(dir, { recursive: true });

const server = await startServer();
const browser = await launch(browserName);
const page = await newPage(browser);
await page.addInitScript(PAGE_HELPERS);

// the fixture's keys and titles, from the mock itself
await open(page, server.url);
const { keys, titles, markers } = await page.evaluate(() => ({
  keys: window.__harness.keys,
  titles: window.__harness.titles,
  markers: window.__harness.markers,
}));

const waitText = (text, timeout = 10000) =>
  page
    .waitForFunction(t => window.__dom.hasText(t), text, { timeout })
    .catch(() => {
      throw new Error(`text not shown: "${text}"`);
    });
const scrollMain = to =>
  page.evaluate(to => {
    const el = window.__dom.mainScroller();
    if (el) el.scrollTop = to === "top" ? 0 : el.scrollHeight;
  }, to);
const click = async text => {
  await byText(page, text).click();
  await settle(page);
};
const button = name => page.getByRole("button", { name, exact: true }).locator("visible=true").first();
// the project panel (the drawer's tabs): opened with the title bar's Project panel button when it is closed, then a tab
// (named "Builds", or "Builds, failed" while it calls for you)
const tab = async label => {
  const name = new RegExp(`^${label}(,|$)`);
  if (!(await page.locator(".relay-drawer").count()))
    await page.getByRole("button", { name: "Project panel", exact: true }).click();
  await page.locator(".relay-drawer").getByRole("button", { name }).click();
  await settle(page, 300);
};
// the title bar's More menu, with one of its rows clicked
const more = async item => {
  await page.getByRole("button", { name: "More", exact: true }).first().click();
  if (item) await page.getByRole("menuitem", { name: item }).click();
};
const intoView = async text => {
  await byText(page, text, false).scrollIntoViewIfNeeded();
  await settle(page);
};
/** an agent of Settings › Agents, picked in the list on the left, and optionally one of its tabs */
const pickAgent = async (name, tab) => {
  await page
    .getByRole("complementary", { name: "Agents" })
    .getByRole("button", { name: new RegExp(`^${name}\\b`) })
    .click();
  if (tab) await page.getByRole("tab", { name: tab }).click();
  await settle(page);
};
// the Meeting view: a meeting's card on Today opens it
const BRIEFING = [
  "## Briefing",
  "### Goal",
  "Scope van de prijssimulatie vastleggen voor sprint 24.",
  "",
  "### People",
  "- [[Tom Willems]]: Medior dev, Acme · last met 2026-09-28",
  "- dev@acme.example · last met 2026-09-02",
  "",
  "### Since last time",
  "from [[2026-09-28 Daily standup]]",
  "- [x] Tom deelt de pricing API-docs · done 2026-09-30",
  "- [ ] Alex schat de prijssimulatie in (story points)",
  "- [ ] Tom test de pricing-sandbox met echte klantnummers",
  "",
  "### Threads",
  "- Agenda sprint meeting · 2026-09-30 · `mail:lena@example.com:4999`",
  "- Re: pricing API-docs en sandbox-toegang · 2026-09-29 · `mail:lena@example.com:4998`",
  "",
  "### My points",
  "- [x] Feedback op de sprint 23 demo",
  "- [x] Hosting migratie: planning en downtime-venster",
  "- [ ] Beveiligingsaudit: wie neemt het op?",
  "",
];
const meetingBriefing = async (fixture, title, briefed = false) => {
  await open(page, server.url, { fixture });
  await waitText(title);
  if (briefed) {
    // the standup has a briefing in its note; the clock is NOW, the meeting started 5 minutes before it
    await page.evaluate(
      ([brief]) => {
        const id = `standup@${new Date(window.__harness.now - 5 * 60000).toISOString()}`;
        window.__harness.meetingNote(
          id,
          "Calendar/2026-10-01 Daily standup.md",
          ["---", "type: Meeting", `event: "${id}"`, "---", "", "# Daily standup", "", ...brief, "## Notes", ""].join(
            "\n",
          ),
        );
      },
      [BRIEFING],
    );
  }
  await click(title);
  await waitText("Wrap-up");
  if (briefed) await waitText("Add point");
  await page.mouse.move(900, 400);
};
// a 1:1 that came in by link (as from Keel), its note typed in, recording, and the transcript coming in
const meetingLive = async fixture => {
  await open(page, server.url, { fixture });
  const start = Math.floor((await page.evaluate(() => window.__harness.now)) / 1000);
  await page.evaluate(
    ([start, BRIEFING_]) => {
      const id = `northwind@${start}`;
      window.__harness.meetingNote(
        id,
        "Calendar/2026-10-01 Northwind sync Tom.md",
        [
          "---",
          "type: Meeting",
          `event: "${id}"`,
          "with:",
          '  - "Tom Willems"',
          "created: 2026-10-01",
          "language: nl",
          "---",
          "",
          "# Northwind sync Tom",
          "[[2026-10-01|Thursday October 1st, 2026]]",
          "",
          ...BRIEFING_,
          "## Notes",
          "- [09:31] Sprint 23 demo: API-koppeling werkt op staging, geen issues",
          "- [09:33] = Pricing-simulator komt in sprint 24, niet 25",
          "- [09:35] Lena bouwt de rapport-API los van de rest",
          "- [09:38] ! Agenda in het kanaal posten zodat Sofie het weet",
          "- [09:40] ? Wie neemt de beveiligingsaudit op? Tom checkt met Sofie",
          '- [09:44] > Me: "Oké, zaterdag de vijftiende dan. Zes tot acht uur?"',
          "",
        ].join("\n"),
      );
      window.__harness.deepLink(
        `relay://meeting?do=note&uid=northwind&start=${start}&end=${start + 1800}&title=${encodeURIComponent("Northwind sync Tom")}&with=${encodeURIComponent("Tom Willems <tom@northwind.example>")}`,
      );
    },
    [start, BRIEFING],
  );
  await waitText("Start notes");
  await click("Record");
  const said = [
    [1, "Voor de migratie zou ik zaterdag vroeg doen, dan is er bijna geen verkeer op de configurator."],
    [1, "Ja, dat lukt. Ik zet het in de planning en laat het Sofie weten."],
    [0, "Oké, zaterdag de vijftiende dan. Zes tot acht uur?"],
    [0, "Top. Dan de simulator: welke velden van Pricing API hebben we echt nodig?"],
    [1, "Klantnummer, volume, uitvoering en de korting. De rest kunnen we later toevoegen."],
    [0, "Dan werk ik die vier velden uit in een ticket."],
  ].map(([track, text], i) => ({ at: 1020 + i * 14, track, text }));
  await page.evaluate(lines => window.__harness.recordingTick(1104, 0.35, 0.2, { lines, upto: 1100 }), said);
  await waitText("Dan werk ik die vier velden", 4000).catch(async e => {
    await page.screenshot({ path: `${dir}/debug.png` });
    throw e;
  });
  // the pointer on a turn offers to quote it
  await page.getByText("Klantnummer, volume").hover();
  await settle(page);
};
// the review meeting of the calendar fixture (in 4 minutes) with notes typed in, its project's note with a decisions
// section, then Wrap-up: the draft is written by the mock's ai_write in `mode`
const meetingWrapup = async (fixture, mode) => {
  await open(page, server.url, { fixture });
  // Today shows it as a block in the day strip, named only by its aria-label
  const review = page.getByLabel("Sprint review Northwind Portal", { exact: true }).first();
  await review.waitFor();
  await page.evaluate(mode => {
    const id = `review@${new Date(window.__harness.now + 4 * 60000).toISOString()}`;
    window.__harness.wrapupMode(mode);
    window.__harness.setNote(
      "Contexts/Agency/Projects/Northwind Portal/Northwind Portal.md",
      "---\ntype: Product\n---\n# Northwind Portal\n\n## Status\nBuilding.\n\n## Decisions\n- 2026-09-20: Billing per month ([[Billing Spec]])\n\n## Open\n",
    );
    window.__harness.meetingNote(
      id,
      "Calendar/2026-10-01 Sprint review Northwind Portal.md",
      [
        "---",
        "type: Meeting",
        `event: "${id}"`,
        "with:",
        '  - "Sofie Claes"',
        "created: 2026-10-01",
        "language: nl",
        "---",
        "",
        "# Sprint review Northwind Portal",
        "",
        "## Notes",
        "- [09:31] Sprint 23 demo: API-koppeling werkt op staging, geen issues",
        "- [09:33] = Pricing-simulator komt in sprint 24, niet 25",
        "- [09:38] ! Agenda in het kanaal posten zodat Sofie het weet",
        "- [09:40] ? Wie neemt de beveiligingsaudit op?",
        "",
      ].join("\n"),
    );
  }, mode);
  await review.click();
  await waitText("Wrap-up");
  await click("Wrap-up");
  await click("Write the summary");
  if (mode === "slow") await waitText("Writing the summary…");
  else if (mode === "fail") await waitText("The summary could not be written");
  else await waitText("Built from");
  await page.mouse.move(900, 700);
  await settle(page);
};
// the wrap-up accepted, then the follow-up mail asked for and taken as far as `stage`
const meetingFollowup = async (fixture, stage) => {
  await meetingWrapup(fixture, "ok");
  await click("Accept");
  await waitText("Saved to note ✓");
  await page.evaluate(mode => window.__harness.followupMode(mode), stage === "generating" ? "slow" : "ok");
  if (stage === "cta") {
    await waitText("Draft follow-up mail");
  } else {
    await page.getByRole("button", { name: /Draft follow-up mail/ }).click();
    await settle(page);
    if (stage === "generating") await waitText("Writing the mail…");
    else await waitText("Relay never sends. The draft lands in your mail drafts.");
    if (stage === "saved") {
      await click("Save as draft");
      await waitText("Follow-up draft saved");
    }
  }
  await page.mouse.move(900, 700);
  await settle(page);
};
// Today's day for a variant of the today-* fixtures: notes written for the meetings (so their stage shows), then Today
// opened again so it reads them
const todayDay = async (variant, dark) => {
  await open(page, server.url, { fixture: `today-${variant}${dark ? "-dark" : ""}` });
  if (variant !== "empty") {
    await page.evaluate(variant => {
      const id = (name, from) => `${name}@${new Date(window.__harness.now + from * 60000).toISOString()}`;
      const note = (name, from, title, body) => {
        const e = id(name, from);
        window.__harness.meetingNote(
          e,
          `Calendar/2026-10-01 ${title} (${name}).md`,
          [
            "---",
            "type: Meeting",
            `event: "${e}"`,
            ...(body.followed ? ["followed-up: true"] : []),
            "---",
            "",
            `# ${title}`,
            "",
            ...body.lines,
          ].join("\n"),
        );
      };
      const brief = [
        "## Briefing",
        "### Goal",
        "Scope van de prijssimulatie vastleggen voor sprint 24.",
        "",
        "### Since last time",
        "from [[2026-09-28 Northwind sync Tom]]",
        "- [x] Tom deelt de pricing API-docs · done 2026-09-30",
        "- [ ] Alex schat de prijssimulatie in (story points)",
        "",
        "### My points",
        "- [ ] Hosting migratie: planning en downtime-venster",
        "- [ ] Beveiligingsaudit: wie neemt het op?",
        "- [ ] Feedback op de sprint 23 demo",
        "",
      ];
      // the meeting of 08:30 is wrapped (and followed up) in the mornings, owed its summary in T3
      if (variant === "t3")
        note("done", -60, "Northwind sync Tom", {
          lines: ["## Notes", "- [08:34] Demo liep goed", "- [08:41] ! Agenda posten", ""],
        });
      else
        note("done", -60, "Northwind sync Tom", {
          followed: true,
          lines: ["## Notes", "- [08:34] Demo", "", "## Summary", "Kort.", ""],
        });
      if (variant === "t1")
        note("sync", 50, "Northwind sync Tom", {
          lines: [
            "## Briefing",
            "### Goal",
            "Scope vastleggen.",
            "",
            "### My points",
            "- [ ] Een punt",
            "",
            "## Notes",
            "",
          ],
        });
      if (variant === "t2") note("sync", 20, "Northwind sync Tom", { lines: [...brief, "## Notes", ""] });
    }, variant);
    // Today again, so it reads them
    await click("Reminders");
    await click("Today");
  }
  if (variant === "t3") {
    await page.getByRole("button", { name: "Record", exact: true }).first().click();
    await page.evaluate(() => window.__harness.recordingTick(42 * 60, 0.35, 0.25));
    await page.keyboard.press("Escape");
    await waitText("Live · 42 min");
  }
  await page.mouse.move(900, 800);
  await settle(page);
};
const settingsPage = async (tab, sub, fixture = "default", platform = "") => {
  // Projects, Agents and Integrations are a list and the picked item side by side: the window's default size
  // Voice and Shortcuts are the design's 1100 x 900, Updates 1100 x 760 (PR #577: two columns on a wide window)
  const sizes = {
    Projects: [1280, 800],
    Agents: [1280, 800],
    Integrations: [1280, 800],
    Voice: [1100, 900],
    Shortcuts: [1100, 900],
    Updates: [1100, 760],
  };
  const [width, height] = sizes[tab] ?? [900, 700];
  await page.setViewportSize({ width, height });
  await open(page, server.url, { path: "/settings.html", fixture, platform });
  await click(tab);
  if (sub) await click(sub);
};
/** Settings with `query` typed into the search; `pick` presses Return on the first result */
const settingsSearch = async (query, pick, fixture = "default") => {
  await settingsPage("General", undefined, fixture);
  await page.getByRole("searchbox", { name: "Search settings" }).fill(query);
  if (pick) await page.keyboard.press("Enter");
  await page.waitForTimeout(pick ? 400 : 100);
};
/** Orchard Health's conversation in `fixture`: the title bar's Security icon (saved as bar-attention-security), then
 *  the Security tab with the SQL injection's row unfolded */
const securityTab = async fixture => {
  await open(page, server.url, { fixture, sel: keys.orchard });
  await page.getByRole("button", { name: "Security, failed", exact: true }).first().waitFor();
  await settle(page);
  if (!fixture.endsWith("-dark")) await page.screenshot({ path: `${dir}/bar-attention-security.png` });
  await tab("Security");
  await page.getByRole("button", { name: "SQL injection in OrderRepository::search" }).click();
  await waitText("OrderRepository.php:88");
  await settle(page);
};
/** Settings › Integrations with `name` picked in the list, `height` tall */
const integration = async (name, { fixture = "default", height = 1000 } = {}) => {
  await settingsPage("Integrations", name, fixture);
  await page.setViewportSize({ width: 1280, height });
  await settle(page);
};
/** Settings › Privacy & access scrolled to the table of what agents may do with the tools, `height` tall */
const accessTable = async (height = 900) => {
  await settingsPage("Privacy & access");
  await page.setViewportSize({ width: 900, height });
  await intoView("What agents may do with your tools");
};
/** Settings › Projects on a project (`name`) and its tab (General or Pipeline), `height` tall */
const projectTab = async (tabName, { fixture = "default", name = "Northwind Portal", height = 800 } = {}) => {
  await settingsPage("Projects", undefined, fixture);
  await page.setViewportSize({ width: 1280, height });
  await page
    .getByRole("button", { name: new RegExp(`^${name}`) })
    .first()
    .click();
  await page.getByRole("tab", { name: new RegExp(`^${tabName}`) }).click();
  await settle(page);
};
/** Organisations and servers (main window) of `fixture`, `height` tall, on the list's item `name` (This Mac, a machine) */
/** Organisations and servers: its page in the settings window, as Settings opens it */
const serversWindow = async (fixture = "default") => {
  await open(page, server.url, { path: "/settings.html", fixture });
  await page.getByRole("button", { name: "Servers", exact: true }).first().click();
  await settle(page);
};
const serversItem = async (fixture, name, height = 1100) => {
  await page.setViewportSize({ width: 1440, height });
  await serversWindow(fixture);
  await page
    .getByRole("navigation", { name: "Organisations and servers" })
    .getByRole("button", { name: new RegExp(`^${name}`) })
    .first()
    .click();
  await settle(page);
};
/** the page of the fixture's machine "Server" (what Settings › Machines had for it) */
const machinePage = (fixture, height = 1100) => serversItem(fixture, "Server", height);
/** a workspace's page on Organisations and servers, `height` tall: found on This Mac or on one of the machines */
const workspacePage = async (fixture, height = 1200, name = "Northwind") => {
  await page.setViewportSize({ width: 1440, height });
  await serversWindow(fixture);
  const rows = page.getByRole("navigation", { name: "Organisations and servers" }).getByRole("button");
  const pane = page.locator(".s-palette > section");
  for (let i = 0; i < (await rows.count()); i++) {
    await rows.nth(i).click();
    await settle(page);
    const row = pane.getByRole("button", { name: new RegExp(`^${name}`) }).locator("visible=true");
    if (await row.count()) {
      await row.first().click();
      break;
    }
  }
  await waitText(`Leave ${name}`);
  await settle(page);
};

const STEPS = `The import script is on the build server, not on this Mac. Copy it over first.

**Careful:** it empties the local test database. Old settings are kept as \`*.bak\`.

1. Start Docker, then in the project's folder:

   \`\`\`sh
   scp build.example.com:scripts/import.sh ~/import.sh
   bash ~/import.sh
   \`\`\`

2. Run the app and sign in:
pnpm dev`;
// as agent-claude gives them: what stands above the question is a message, the card has the question
const askSteps = (project, lead, question) =>
  page.evaluate(
    ([key, steps, text]) => {
      window.__harness.emitAgent(window.__harness.keys[key], { type: "text", text: steps });
      window.__harness.emitAgent(window.__harness.keys[key], {
        type: "tool_call",
        id: "toolu_steps",
        name: "AskUserQuestion",
        input: {},
      });
      window.__harness.addPending({
        id: "ask-steps",
        tool_use_id: "toolu_steps",
        project: window.__harness.keys[key],
        provider: "claude",
        kind: "question",
        tool_name: "AskUserQuestion",
        at: Date.now(),
        input: {
          questions: [{ question: text, options: ["It works", "Something failed", "Later"].map(label => ({ label })) }],
        },
      });
    },
    [project, lead, question],
  );

async function recordFromTitleBar(fixture) {
  await open(page, server.url, { fixture });
  await waitText("Daily standup");
  await page.locator('button[aria-label="Record a meeting now"]').click();
  await page.evaluate(() => window.__harness.recordingTick(754, 0.35, 0.25));
  await waitText("12:34");
}
/** the phone's conversation "Invoice export columns" with a long AskUserQuestion card, in a colour scheme */
async function phoneQuestionLong(scheme) {
  await page.emulateMedia({ colorScheme: scheme });
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page, server.url, { path: "/mobile.html" });
  await page.evaluate(() =>
    window.__harness.addPending({
      id: "ask-long",
      project: window.__harness.keys.switchTo,
      provider: "claude",
      kind: "question",
      tool_name: "AskUserQuestion",
      tool_use_id: "toolu_long",
      at: Date.now(),
      input: {
        questions: [
          {
            question:
              "The bakery's opening hours differ between the shop page, the footer and the order form, so customers see three different times on a Sunday. Which source should the other two follow from now on?",
            multiSelect: false,
            options: [
              {
                label: "Opening hours table (Recommended)",
                description:
                  "One table in the settings with a row per weekday and a holiday list. The shop page, the footer and the order form all read it, so a change in one place shows everywhere. Needs a small migration for the old footer text.",
              },
              {
                label: "Footer text per language",
                description:
                  "Keep the footer as the source and parse the times from it. Cheap to build, but a typo in one language breaks the order form's pickup slots for that language only.",
              },
              {
                label: "Order form pickup slots",
                description:
                  "Derive the hours from the pickup slots the bakery already maintains for orders. Closest to what customers can actually book, but holidays and the shop's own hours would need a second rule.",
              },
            ],
          },
        ],
      },
    }),
  );
  await page.getByText("Invoice export columns").first().click();
  await waitText("Other answer");
  await settle(page);
}
// the phone opens on Now (what needs you); the conversation list is the Chats tab of its bottom bar
const phoneChats = () => button("Chats").click();
const VIEWS = {
  // the phone's composer while dictating (PR phone-voice): the mic lit up, the words coming into the field
  "phone-voice": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    await page.getByText("Invoice export columns").first().click();
    await page.locator("textarea").waitFor();
    await page.locator('button[aria-label="Dictate"]').click();
    await page.waitForFunction(() => document.querySelector("textarea")?.value.includes("archived"));
    await settle(page);
  },
  // the phone while a turn runs: the working line with its small Stop, and two messages queued on the composer
  "phone-queue": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    await page.getByText("Invoice export columns").first().click();
    await page.locator("textarea").waitFor();
    await page.evaluate(() => {
      const h = window.__harness;
      h.autoReply = false;
      h.emitAgent(h.keys.switchTo, { type: "tool_call", id: "q1", name: "Bash", input: { command: "cargo test" } });
    });
    for (const text of ["Also check the release branch", "And bump the changelog"]) {
      await page.locator("textarea").fill(text);
      await page.getByRole("button", { name: "Send", exact: true }).click();
    }
    await waitText("2 queued · tap one to edit");
    await settle(page);
  },
  // a conversation opening on the phone (PR mobile-conversation-loading): the header says the step it is at
  "phone-opening": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.evaluate(() => window.__harness.phoneOpen("slow"));
    await phoneChats();
    await page.getByText("Invoice export columns").first().click();
    await waitText("Connecting to Claude");
    await settle(page);
  },
  // a conversation that did not open because the vault on the machine is locked: the fix, Try again, the machine's words
  "phone-open-failed": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.evaluate(() =>
      window.__harness.phoneOpen("the vault on 100.64.0.3 is locked: it opens when Relay on your laptop connects"),
    );
    await phoneChats();
    await page.getByText("Invoice export columns").first().click();
    await waitText("The vault on your machine is locked");
    await settle(page);
  },
  // connected, but the transcript took too long: new messages come in, only the earlier ones are missing
  "phone-open-unread": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.evaluate(() => window.__harness.phoneHistory("100.64.0.3:47800: no answer"));
    await phoneChats();
    await page.getByText("Invoice export columns").first().click();
    await waitText("Earlier messages didn't load");
    await page.evaluate(() => {
      const h = window.__harness;
      h.emitAgent(h.keys.switchTo, { type: "text", text: "The export has its columns now, next the test." });
    });
    await settle(page);
  },
  // the phone's conversation with a subagent and a command still running after the turn (PR phone-tasks): the list
  // above the composer, and the conversation counts as Working in the list
  "phone-tasks": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    await page.getByText("Invoice export columns").first().click();
    await page.locator("textarea").waitFor();
    await page.evaluate(() => {
      const h = window.__harness;
      h.emitAgent(h.keys.switchTo, {
        type: "tasks",
        tasks: [
          { id: "a1", kind: "local_agent", agent: "Explore", description: "Find where pushes are skipped" },
          { id: "b1", kind: "local_bash", description: "cargo test -p relay-server --lib" },
        ],
      });
      h.emitAgent(h.keys.switchTo, { type: "task_progress", id: "a1", tool_uses: 7, last_tool: "Grep" });
    });
    await waitText("Find where pushes are skipped");
    await settle(page);
  },
  // a running subagent tapped in the phone's tasks (PR phone-open-subagent): its transcript under a back bar, with stop
  "phone-agent": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    // a conversation that runs on the server: one shared from the Mac opens no agent page
    await page.getByText("Billing sync double balances").first().click();
    await page.locator("textarea").waitFor();
    await page.evaluate(() => {
      const h = window.__harness;
      h.emitAgent(h.keys.long, {
        type: "tasks",
        tasks: [{ id: "a1b2c3d4e5", kind: "local_agent", agent: "Explore", description: "Check the other sync jobs" }],
      });
    });
    await page.getByRole("button", { name: /^Check the other sync jobs/ }).click();
    await waitText("Two jobs use");
    await settle(page);
  },
  // the phone (mobile.html) at an iPhone's width: the conversation list, and one with a permission card
  "phone-list": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await waitText("Needs you"); // the card on top, with the first pending poll
  },
  // a list pulled down by a finger, far enough to refresh when let go
  "phone-pull": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await waitText("Needs you");
    const cdp = await page.context().newCDPSession(page);
    const touch = (type, y) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: [{ x: 195, y }] });
    await touch("touchStart", 300);
    for (const y of [330, 360, 420]) await touch("touchMove", y);
  },
  // the lock: its setting in the machine sheet, and the locked app after a prompt that was cancelled
  "phone-lock-setting": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html", lock: "approve" });
    await page.locator('button[aria-label="Machine and settings"]').click();
    await page.getByRole("radiogroup", { name: "Lock" }).scrollIntoViewIfNeeded();
  },
  "phone-locked": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html", lock: "app" });
    await page.waitForFunction(() => window.__harness.finger("userCancel"));
    await waitText("Unlock Relay");
  },
  // the machine sheet from the gear: two addresses (the Tailscale one in use), Pair again, Notifications
  "phone-machine": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.locator('button[aria-label="Machine and settings"]').click();
    await waitText("Turn on notifications");
  },
  "phone-machine-dark": async () => {
    await page.emulateMedia({ colorScheme: "dark" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.locator('button[aria-label="Machine and settings"]').click();
    await waitText("Turn on notifications");
  },
  // Update pressed in the machine sheet while two conversations work on the Mac
  "phone-machine-mac-busy": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html", phone: "mac" });
    await page.locator('button[aria-label="Machine and settings"]').click();
    await page.getByRole("button", { name: "Update to 0.0.16" }).click();
    await waitText("Update anyway");
  },
  // the phone's usage section in the machine sheet: the tightest limit over the server's three Claude logins, one fine,
  // one near its limits, one not signed in
  "phone-usage": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.locator('button[aria-label="Machine and settings"]').click();
    await waitText("spare@example.com");
  },
  "phone-usage-dark": async () => {
    await page.emulateMedia({ colorScheme: "dark" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.locator('button[aria-label="Machine and settings"]').click();
    await waitText("spare@example.com");
  },
  // a conversation on the server's second login: the header names it (PR 843)
  "phone-usage-login": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.getByRole("button", { name: "Chats", exact: true }).click();
    await click("Billing sync double balances");
    await page.getByText("spare@example.com").first().waitFor({ timeout: 8000 });
  },
  // the same sheet after Turn on notifications: UnifiedPush registered, the state says On
  "phone-machine-on": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.locator('button[aria-label="Machine and settings"]').click();
    await click("Turn on notifications");
    await waitText("UnifiedPush");
  },
  // a mail shared to Relay from another app (Android's share sheet): the preview, the asks, where, the composer
  "phone-share": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await waitText("Needs you");
    await page.evaluate(() =>
      window.__phone.share({
        subject: "Re: Invoice export columns",
        text: "Hi, could the export also include the due date and the VAT number? Our accountant needs both before the 15th.",
        files: [
          {
            name: "export-sample.pdf",
            mime: "application/pdf",
            size: 348160,
            path: "/cache/relay-share/1/0-export-sample.pdf",
          },
          { name: "IMG_2041.jpg", mime: "image/jpeg", size: 1572864, path: "/cache/relay-share/1/1-IMG_2041.jpg" },
          { name: "backup.zip", mime: "application/zip", size: 30000000, path: "", error: "tooBig" },
        ],
      }),
    );
    await waitText("Shared to Relay");
    await click("Summarize this");
  },
  "phone-share-dark": async () => {
    await page.emulateMedia({ colorScheme: "dark" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await waitText("Needs you");
    await page.evaluate(() =>
      window.__phone.share({
        text: "https://example.com/blog/relay-on-the-phone",
        subject: "Relay on the phone",
        files: [],
      }),
    );
    await waitText("Shared to Relay");
    await click("Estimate the change");
  },
  "phone-new": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await button("New").click();
    await page.locator("textarea").fill("Check why the export skips archived orders");
  },
  // the same on a machine where Codex starts too: its agent, and that one's models
  "phone-new-codex": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html", phone: "codex" });
    await button("New").click();
    await page.getByRole("radio", { name: "Codex" }).click();
    await page.locator("textarea").fill("Check why the export skips archived orders");
    await page.getByRole("button", { name: "Default model" }).click();
  },
  // a conversation on Codex with its permission card
  "phone-conversation-codex": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html", phone: "codex" });
    await page.getByText(titles.permission).first().click();
    await waitText("Codex wants to run");
  },
  // a conversation in the phone's list halfway a swipe: what it will do shows behind it
  "phone-swipe-archive": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    const box = await page.getByText("Pipeline chart").first().boundingBox();
    await page.mouse.move(250, box.y + 5);
    await page.mouse.down();
    await page.mouse.move(120, box.y + 5, { steps: 5 });
    await settle(page);
  },
  // and after it: archived, with undo
  "phone-swipe-archived": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    const box = await page.getByText("Pipeline chart").first().boundingBox();
    await page.mouse.move(250, box.y + 5);
    await page.mouse.down();
    await page.mouse.move(120, box.y + 5, { steps: 5 });
    await page.mouse.up();
    await waitText("Undo");
    await settle(page);
  },
  // the phone started again while its machine does not answer: the list it had, with since when
  "phone-start-offline": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.clock.setFixedTime(FIXED_NOW + 12 * 60000);
    await page.goto(`${server.url}/mobile.html?keep=1&phone=offline`);
    await phoneChats();
    await waitText("Can't reach your machine");
    await settle(page);
  },
  // scrolled up in a long conversation on the phone: the button to the latest
  "phone-latest": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    await page.getByText("Billing sync double balances").first().click();
    await settle(page, 600);
    await page.mouse.move(195, 400);
    await page.mouse.wheel(0, -3000);
    await page.getByRole("button", { name: /^Jump to the latest/ }).waitFor();
    await settle(page);
  },
  "phone-list-dark": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.emulateMedia({ colorScheme: "dark" });
    await open(page, server.url, { path: "/mobile.html" });
    await waitText("Needs you");
  },
  "phone-conversation-dark": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.emulateMedia({ colorScheme: "dark" });
    await open(page, server.url, { path: "/mobile.html" });
    await page.getByText(titles.permission).first().click(); // its card on Now
    await waitText("Always allow");
  },
  "phone-conversation": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.getByText(titles.permission).first().click(); // its card on Now
    await waitText("Always allow"); // the card, with the next pending poll
  },
  // a question with a long text and long option descriptions, docked under the conversation (the rows keep their height,
  // the options scroll inside the card)
  "phone-question-long": async () => {
    await phoneQuestionLong("light");
  },
  "phone-question-long-dark": async () => {
    await phoneQuestionLong("dark");
  },
  // steps with a question are a message above its card, on the phone (the card starts folded) and on the Mac
  "phone-question-steps": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.getByRole("button", { name: "Chats", exact: true }).first().click();
    await page.getByText("Pipeline chart").first().click();
    await page.getByPlaceholder(/^Message /).waitFor();
    await askSteps("sentFiles", STEPS, "How did it go?");
    await waitText("How did it go?");
    await settle(page);
  },
  "question-steps": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await open(page, server.url);
    await page.getByText("Pipeline chart").first().click();
    await waitText("Pipeline chart");
    await askSteps("sentFiles", STEPS, "How did it go?");
    await waitText("How did it go?");
    await page.getByText("How did it go?").last().scrollIntoViewIfNeeded();
    await settle(page);
  },
  // a question while the machine can't be reached and a command runs: the error is one line, the answers scroll and
  // Submit and the message field stay on the screen
  "phone-question-unreachable": async () => {
    await page.emulateMedia({ colorScheme: "dark" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.evaluate(() => {
      const h = window.__harness;
      h.phoneOpen("100.64.0.3:47800: no answer");
      const option = (label, description) => ({ label, description });
      h.addPending({
        id: "ask-unreachable",
        project: h.keys.sentFiles,
        provider: "claude",
        kind: "question",
        tool_name: "AskUserQuestion",
        at: Date.now(),
        input: {
          questions: [
            {
              question:
                "The pipeline chart, its legend and the export are rebuilt on their own branch (17 of 17 checks pass, pictures are in the conversation). Merge it into main and push?",
              options: [
                option("Merge and push (Recommended)", "Merge the branch into main, run the checks on main, push."),
                option("Merge, then a second round", "Merge and push, then go on with the smaller findings."),
                option("Not yet", "Leave it on the branch; tell me which charts to redo."),
              ],
            },
          ],
        },
      });
    });
    await page.evaluate(() => {
      const h = window.__harness;
      const tasks = [{ id: "b1", kind: "local_bash", description: "Watch the chart export" }];
      h.emitAgent(h.keys.sentFiles, { type: "tasks", tasks });
    });
    await page.getByText("Pipeline chart").first().click();
    await waitText("Can't reach your machine");
    await settle(page);
  },
  // the same question with its card open: the picture is on the card too
  "phone-question-pictures": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.evaluate(() =>
      window.__harness.addPending({
        id: "ask-picture",
        project: window.__harness.keys.sentFiles,
        provider: "claude",
        kind: "question",
        tool_name: "AskUserQuestion",
        at: Date.now(),
        input: {
          questions: [
            {
              question: "Is the chart clear enough to send to the client like this?",
              options: [{ label: "Send it" }, { label: "Bigger labels first" }],
            },
          ],
        },
      }),
    );
    await page.getByText("Pipeline chart").first().click();
    await page
      .getByRole("button", { name: /^Show larger/ })
      .first()
      .waitFor();
    await settle(page);
  },
  // a question about a picture Claude sent, its card folded (a tap on "Claude asks"): the picture shows above it
  "phone-question-folded": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.evaluate(() =>
      window.__harness.addPending({
        id: "ask-picture",
        project: window.__harness.keys.sentFiles,
        provider: "claude",
        kind: "question",
        tool_name: "AskUserQuestion",
        at: Date.now(),
        input: {
          questions: [
            {
              question: "Is the chart clear enough to send to the client like this?",
              options: [{ label: "Send it" }, { label: "Bigger labels first" }],
            },
          ],
        },
      }),
    );
    await page.getByText("Pipeline chart").first().click();
    await page.getByLabel("Bigger labels first").click();
    await button("Claude asks").click();
    await settle(page);
  },
  // Settings › Updates, Install and restart pressed: the download's progress
  "settings-updates-install": async () => {
    await settingsPage("Updates");
    await click("Install and restart");
    await waitText("55%");
  },
  // a machine's page on Organisations and servers, online, Add phone pressed: the QR and the line for the phone
  "settings-machines-phone": async () => {
    await machinePage("phone");
    await click("Add phone");
    await waitText("Scan this with Relay on your phone");
    await page.getByText("ntfy.sh/relay-").scrollIntoViewIfNeeded();
  },
  // Add or join › A machine of your own › Pair, for workspaces only: the line pasted and recognised, the box ticked
  "settings-machines-pair-shared": async () => {
    await page.setViewportSize({ width: 1440, height: 1000 });
    await serversWindow("nomirror");
    await button("Add or join").click();
    await button("Set up…").click();
    await button("I have the line").click();
    await page
      .locator("#own-line")
      .fill(`relay://join?server=192.168.1.3:47800&fp=${"7c2e41a09b85d3f6".padEnd(64, "0")}&code=${"c".repeat(32)}`);
    await page.locator("#own-name").fill("Team server");
    await page.getByLabel(/^Only for workspaces/).check();
    await waitText("A pairing line for a machine of your own");
    await settle(page);
  },
  // the same page further down: Team server, paired for workspaces only, says so where Server shows its mirror
  "settings-machines-shared-only": async () => {
    await serversItem("nomirror", "Team server");
    await waitText("For workspaces only.");
    // the intro says "for workspaces only." too (text matches ignore case): the row's own words
    await intoView("For workspaces only. This Mac's Personal workspace");
  },
  // a machine's page, online, whose mirror holds 9 deletes back: the first 5 listed, Restore and Delete
  "settings-machines-mirror-held": async () => {
    await machinePage("mirror");
    await waitText("9 deletions held");
    await intoView("Restore them");
  },
  // a machine's page, online, its mirror set to sync every 15 minutes: the choice and what it means (#496)
  "settings-machines-mirror-every": async () => {
    await machinePage("every");
    await waitText("How often it syncs");
    await waitText("up to 15 minutes later");
  },
  // a machine's page, Relay on a Mac a release behind: Update pressed while two conversations work there
  "settings-machines-mac-busy": async () => {
    await machinePage("macmachine");
    await page.getByRole("button", { name: "Update to 0.0.4" }).click();
    await waitText("Update anyway");
  },
  // the same Mac from before it could be updated from here: where to do it, no Docker commands
  "settings-machines-mac-old": async () => {
    await machinePage("macmachine-old");
    await waitText("This one updates on the computer itself");
  },
  // a machine's page, online, with two addresses (LAN, Tailscale): each labelled, the LAN one in use, "via LAN" in the status
  "settings-machines-addresses": async () => {
    await serversItem("addresses", "LServer", 1300);
    await waitText("via LAN");
    await button("Show").click();
    await waitText("in use");
  },
  // a machine's page, online, with a bad address typed in Add address: the message under it
  "settings-machines-addresses-add": async () => {
    await serversItem("addresses", "LServer", 1300);
    await waitText("via LAN");
    await button("Show").click();
    await button("+ Add address").click();
    await page.getByRole("textbox", { name: "Add address" }).fill("not an address");
    await page.getByRole("textbox", { name: "Add address" }).press("Enter");
    await waitText("Not an address");
  },
  // a machine's page, online, with GitHub connected and three repos: clean, 2 commits not pushed, work
  // not committed
  "settings-machines-github": async () => {
    await machinePage("github");
    await waitText("Connected as octo-demo");
    await waitText("2 commits not pushed");
    await intoView("Repos on Server");
  },
  // the same after Disconnect and Connect GitHub: the code to type on GitHub, waiting for it
  "settings-machines-github-code": async () => {
    await machinePage("github");
    await waitText("Connected as octo-demo");
    await button("Disconnect").click();
    await button("Disconnect").click();
    await waitText("Not connected");
    await button("Connect GitHub").click();
    await waitText("ABCD-1234");
    await intoView("Waiting for GitHub…");
  },
  // a new conversation about the side vault's Northwind Portal: the Runs in pick fixed on that vault (it stays there)
  "composer-vault": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.keyboard.press("Control+Digit2"); // the side vault shown
    await page.getByPlaceholder(/^Search in /).fill("northwind");
    await byText(page, "Northwind Portal (Side vault)").hover();
    await page
      .getByRole("button", { name: "New conversation about Northwind Portal (Side vault)", exact: true })
      .click();
    await settle(page);
    // before the first message the Runs in pick shows the project's vault, fixed
    await waitText("Side vault");
  },
  // a new general conversation with a side vault and a workspace next to the main one: the Runs in pick open on Your
  // vault, the side vault and the workspace, Runs on next to it
  "composer-vault-pick": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.evaluate(() => window.__harness.emit("menu", "new-general"));
    await settle(page);
    await page.getByRole("button", { name: "Runs in", exact: true }).locator("visible=true").first().click();
    await waitText("Northwind");
  },
  // the workspace Northwind picked there: no Runs on, and Claude Code and Codex are the agents to pick
  "composer-vault-picked": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.evaluate(() => window.__harness.emit("menu", "new-general"));
    await settle(page);
    await page.getByRole("button", { name: "Runs in", exact: true }).locator("visible=true").first().click();
    await click("Northwind");
    await page.getByRole("button", { name: "Agent" }).locator("visible=true").first().click();
    await settle(page);
  },
  // a new conversation about Harbor CRM with Server chosen in "Runs on" before the first message: the chip
  // "harbor-crm · on Server" next to the control (PR #217)
  "composer-repo-chip": async () => {
    await open(page, server.url, { fixture: "github" });
    await byText(page, "Harbor CRM").hover();
    await page.getByRole("button", { name: "New conversation about Harbor CRM", exact: true }).click();
    await settle(page);
    await page.getByRole("button", { name: "Runs on" }).locator("visible=true").first().click();
    await click("Server");
    await waitText("harbor-crm · on Server");
  },
  // a new general conversation with Codex picked: it runs on Team server too, with "Runs on" open
  "composer-codex-machine": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.evaluate(() => window.__harness.emit("menu", "new-general"));
    await settle(page);
    const pick = async (menu, item) => {
      await page.getByRole("button", { name: menu }).locator("visible=true").first().click();
      if (item) await page.getByRole("menuitemradio", { name: item }).click();
      await settle(page);
    };
    await pick("Agent", "Codex");
    await pick("Runs on", "Team server");
    await pick("Runs on");
  },
  // a started Harbor CRM conversation that runs on Server, moved to This Mac while harbor-crm has work there that is
  // not pushed: the bar with Push and Move anyway (PR #217)
  "conversation-repo-work": async () => {
    await open(page, server.url, { fixture: "github", sel: keys.question });
    await waitText(titles.question);
    await page.getByRole("button", { name: "Runs on" }).locator("visible=true").first().click();
    await click("This Mac");
    await waitText("has work on Server that is not pushed");
  },
  // a conversation on This Mac moved to Server while two background tasks still run: the bar with Wait and Stop and
  // move (PR move-background-tasks)
  "conversation-move-tasks": async () => {
    await open(page, server.url, { fixture: "github", sel: keys.long });
    await waitText(markers.longEnd);
    await page.getByRole("button", { name: "Runs on" }).locator("visible=true").first().click();
    await click("Server");
    await waitText("background tasks still run");
  },
  waiting: async () => {
    await open(page, server.url);
    await waitText(titles.permission);
  },
  // meetings about to start on top (one running, one in 4 minutes, one in 25) and a calendar that did not load
  "waiting-calendar": async () => {
    await open(page, server.url, { fixture: "calendar" });
    await waitText("Sprint review Northwind Portal");
    await waitText(titles.permission);
  },
  // a conversation whose transcript is still being read: a skeleton of messages, not the empty line (#780)
  "conversation-loading": async () => {
    await open(page, server.url, { fixture: "history-slow", sel: keys.long });
    await page.locator("#msgs .animate-skel").waitFor();
  },
  "conversation-long-top": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await scrollMain("top");
  },
  "conversation-long-bottom": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.liveTail());
    await settle(page);
    await scrollMain("bottom");
  },
  // a Read of a picture: its thumbnail on hover, the zoom on a click
  // Cmd-F over a conversation: every match marked, the current one stronger, Enter walked to the third (#261)
  "conversation-find": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.keyboard.press("Meta+f");
    await page.keyboard.type("balance");
    await settle(page, 400);
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await settle(page, 300);
  },
  "conversation-tool-image": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.liveTail());
    await settle(page);
    await scrollMain("bottom");
    await page.getByRole("button", { name: /invoice\.png/ }).hover();
    await settle(page);
  },
  "conversation-tool-image-zoom": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.liveTail());
    await settle(page);
    await page.getByRole("button", { name: /invoice\.png/ }).click();
    await settle(page);
  },
  // Claude's background tasks above the composer, one command's output unfolded, and the live phrase on the working line
  "conversation-tasks": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.tasksLive());
    await settle(page);
    await page.getByRole("button", { name: /Build the Northwind Portal bundle/ }).click();
    await settle(page);
    await scrollMain("bottom");
    // a subagent Claude still runs as a background task: its stop icon on hover
    await page.getByRole("button", { name: /Check the other sync jobs/ }).hover();
  },
  // a turn with no output for 3 minutes: the working line turns amber and says how long it has been quiet (#672)
  "conversation-quiet": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.working());
    await settle(page);
    await page.clock.setFixedTime(await page.evaluate(() => Date.now() + 180_000));
    await page.waitForTimeout(1500);
    await scrollMain("bottom");
  },
  // the machine the turn runs on stopped answering: the working line says so instead of "is working" (#672)
  "conversation-machine-offline": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.machineDown());
    await page.evaluate(() => window.__harness.working());
    await page.waitForTimeout(11_000); // the machine polls: 3 s for the list, 10 s for which conversation runs where
    await scrollMain("bottom");
  },
  // the same list folded away by its header line
  "conversation-tasks-folded": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.tasksLive());
    await settle(page);
    await page.getByRole("button", { name: /background tasks/ }).click();
    await settle(page);
    await scrollMain("bottom");
  },
  // a page Claude Code published as a claude.ai Artifact: its card where the call stood, the quickstart a tool line (#553)
  "conversation-artifact": async () => {
    await open(page, server.url, { sel: keys.artifact });
    await waitText("The pipeline dashboard is up");
    await settle(page);
  },
  // the files Claude sent with SendUserFile: a picture as a thumbnail, other files as chips, the caption (#672)
  "conversation-sent-files": async () => {
    await open(page, server.url, { sel: keys.sentFiles });
    await waitText("Sent: the chart and the spreadsheet");
    await settle(page);
  },
  // the conversation's Files drawer from the title bar: what Claude sent, by section (PR conversation-files)
  "conversation-files-drawer": async () => {
    await open(page, server.url, { sel: keys.sentFiles });
    await waitText("Sent: the chart and the spreadsheet");
    await page.getByRole("button", { name: /^Files \d/ }).click();
    await waitText("From Claude");
    await settle(page);
  },
  // a sent file whose machine is offline: the chip says so instead of opening (PR conversation-files)
  "conversation-file-offline": async () => {
    await open(page, server.url, { sel: keys.sentFiles });
    await page.evaluate(() => window.__harness.fileFetch("offline"));
    await waitText("Sent: the chart and the spreadsheet");
    await page.getByText("pipeline-by-stage.xlsx").first().click();
    await waitText("offline");
    await settle(page);
  },
  // the phone's + in the composer (PR phone-attach-files): a photo from the gallery or any file
  "phone-attach": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    await page.getByText("Pipeline chart").first().click();
    await page.getByRole("button", { name: "Add photo or file" }).click();
    await waitText("Gallery");
    await settle(page);
  },
  // files picked there: one waits as a chip, one is too big
  "phone-attached": async () => {
    await VIEWS["phone-attach"]();
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true });
    await page.locator("input[type=file]").setInputFiles([
      { name: "quote-2026.pdf", mimeType: "application/pdf", buffer: Buffer.from("%PDF-1.4") },
      { name: "export.zip", mimeType: "application/zip", buffer: Buffer.alloc((20 << 20) + 1) },
    ]);
    await page.evaluate(() => window.__harness.pressBack());
    await waitText("export.zip: Too big");
    await settle(page);
    await cdp.detach(); // the next view has a mouse again
  },
  // the phone's Files sheet from the folder in the conversation's header (PR conversation-files)
  "phone-files": async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await phoneChats();
    await page.getByText("Pipeline chart").first().click();
    await page.getByRole("button", { name: /^Files \d/ }).click();
    await waitText("From Claude");
    await settle(page);
  },
  // Open on the card: the Artifact drawer with the page from its file, This Mac and claude.ai to switch between (#553)
  "conversation-artifact-open": async () => {
    await open(page, server.url, { sel: keys.artifact });
    await waitText("The pipeline dashboard is up");
    await page.getByRole("button", { name: "Open", exact: true }).click();
    await page.frameLocator('iframe[title="Pipeline dashboard"]').getByText("Open deals").waitFor();
    await settle(page);
  },
  // the Artifact drawer kept per conversation: opened, another conversation opened with Cmd-K, then this one again
  "conversation-artifact-back": async () => {
    await open(page, server.url, { sel: keys.artifact });
    await waitText("The pipeline dashboard is up");
    await page.getByRole("button", { name: "Open", exact: true }).click();
    await page.frameLocator('iframe[title="Pipeline dashboard"]').getByText("Open deals").waitFor();
    for (const text of ["invoice export", "pipeline dashboard"]) {
      await page.keyboard.press("Meta+k");
      await settle(page, 200);
      await page.keyboard.type(text);
      await settle(page, 300);
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("Enter");
      await settle(page, 400);
    }
    await page.frameLocator('iframe[title="Pipeline dashboard"]').getByText("Open deals").waitFor();
    await settle(page);
  },
  // a comment sent to Claude on the artifact starts a turn by itself: a note in front of it, the reply as a tool call
  "conversation-artifact-comment": async () => {
    await open(page, server.url, { sel: keys.artifact });
    await waitText("The pipeline dashboard is up");
    await page.evaluate(key => {
      const send = event => window.__harness.emit("agent", { project: key, provider: "claude", event });
      const url = "https://claude.ai/artifact/Fx7Hb2demoPipeline";
      send({ type: "tool_call", id: "c1", name: "ArtifactComments", input: { action: "read", url } });
      send({ type: "tool_result", id: "c1", error: false });
      const text = "Added: the win rate now also shows last quarter's for comparison.";
      send({
        type: "tool_call",
        id: "c2",
        name: "ArtifactComments",
        input: { action: "reply", url, thread_id: "t1", text },
      });
      send({ type: "tool_result", id: "c2", error: false });
      send({ type: "text", text: "Answered the comment on the win rate on its thread.", delta: false });
      send({ type: "woke" });
      send({ type: "turn_end", ok: true, error: null, usage: null, duration_ms: 4200 });
    }, keys.artifact);
    await waitText("Claude started this on its own");
    await page.getByText("2 steps").last().click(); // the reply it posted on the thread
    await settle(page);
  },
  // a card whose request carries Claude's permission_suggestions: Deny, Always allow, Allow
  "conversation-permission": async () => {
    await open(page, server.url, { sel: keys.permission });
    await waitText("push origin fix/portal-redirect");
  },
  // leaving plan mode: the plan as a document over the full width, the decision under it (#233, #291)
  "conversation-plan": async () => {
    await open(page, server.url, { sel: keys.permission });
    await waitText("push origin fix/portal-redirect");
    await page.evaluate(
      key =>
        window.__harness.addPending({
          id: "plan-0001",
          project: key,
          provider: "claude",
          kind: "tool",
          tool_name: "ExitPlanMode",
          tool_use_id: "toolu_plan",
          request_id: "req-plan",
          relay: true,
          at: Date.now(),
          input: {
            plan: "# Credit notes before their invoice\n\n## Context\nThe sync writes a second balance when a credit note arrives before its invoice (`H42398`).\n\n- match credit notes by reference\n- only open dossiers\n\n## Steps\n1. **Read the invoice table** in `BalanceSync.php`\n2. Recompute the balance\n\n| Before | After |\n|---|---|\n| two balances | one balance |\n\n## Verification\n- [ ] unit tests\n- [ ] staging run\n",
          },
        }),
      keys.permission,
    );
    await waitText("Claude has a plan", 15000);
    await settle(page, 300);
  },
  "conversation-action": async () => {
    await open(page, server.url, { sel: keys.action });
    await waitText("relay productive.create_task", 10000).catch(() => waitText("Depot import script"));
  },
  // an agent that wants to message another conversation (`relay conversation.send`): the card names it by its title
  "conversation-action-send": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(project => {
      window.__harness.addPending({
        id: "act-0002",
        project,
        provider: "claude",
        kind: "tool",
        tool_name: "relay conversation.send",
        input: {
          conversation: "Contact sync strategy",
          text: "The balances are recomputed on staging. Can the contact import run against it tonight?",
        },
        relay: false,
        at: Date.now() / 1000,
      });
    }, keys.long);
    await waitText("relay conversation.send", 10000);
  },
  // the Git drawer (switched on in Settings › General): the project's two checkouts with staged, unstaged and untracked
  // files and a suggested commit message, a file's diff in a window over the app with a comment on a line, the
  // comments sent to the composer, commit blocked while the conversation works in a repo, and a refused push
  "git-drawer": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.changeSettings({ gitDrawer: true }));
    await tab("Git");
    await waitText("BalanceSync.php");
    await button("Suggest a message").click();
    await waitText("Skip a balance the sync already added");
    await settle(page);
  },
  // the agents Claude Code spawned in a conversation (PR: subagents column): the column next to the conversation, a
  // running agent's page followed from its transcript, a finished one's page
  "agents-column": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await waitText("Check the other sync jobs");
    await button("Agents").click();
    await page.locator(".relay-drawer").getByText("Scan the error logs", { exact: true }).waitFor();
    await settle(page);
  },
  "agent-page": async () => {
    await VIEWS["agents-column"]();
    await page.locator(".relay-drawer").getByText("Check the other sync jobs", { exact: true }).click();
    await waitText("The other three set the balance.");
    await settle(page);
  },
  "agent-page-done": async () => {
    await VIEWS["agents-column"]();
    await page.locator(".relay-drawer").getByText("Verify the totals", { exact: true }).click();
    await waitText("Totals match for 38 of 38 dossiers.");
    await settle(page);
  },
  "git-diff": async () => {
    await VIEWS["git-drawer"]();
    await click("BalanceSync.php");
    await click("return; // a retried job: the balance is already there");
    await page.keyboard.type("Is a retried job the only way this happens? Check the queue's retry policy too.");
    await button("Add comment").click();
    await click("$this->repository->addBalance($dossier, $balance);");
    await settle(page);
  },
  // the same diff as one column, switched in the window's header
  "git-diff-unified": async () => {
    await VIEWS["git-diff"]();
    await button("One column").click();
    await settle(page);
  },
  "git-sent": async () => {
    await VIEWS["git-diff"]();
    await page.keyboard.press("Escape");
    // the window's own button: the drawer's is under the backdrop
    await page.locator(".ticket-window").getByRole("button", { name: "Send 1 comment to the composer" }).click();
    await settle(page);
  },
  "git-busy": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => {
      window.__harness.autoReply = false;
      window.__harness.changeSettings({ gitDrawer: true });
    });
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("Run the sync tests again");
    await page.keyboard.press("Enter");
    await tab("Git");
    await waitText("BalanceSync.php");
    await page.getByRole("textbox", { name: "Commit message" }).fill("Skip a balance the sync already added");
    await settle(page);
  },
  "git-error": async () => {
    await VIEWS["git-drawer"]();
    await page.getByRole("textbox", { name: "Commit message" }).fill("Skip a balance the sync already added");
    await page.getByRole("button", { name: "Commit & Push", exact: true }).click();
    await waitText("failed to push some refs");
    await settle(page);
  },
  // a repo folded to its header: how many of its files are ticked
  "git-folded": async () => {
    await VIEWS["git-drawer"]();
    await page.getByRole("button", { name: "beacon", exact: true }).click();
    await page.getByRole("button", { name: "beacon-api", exact: true }).click();
    await settle(page);
  },
  // a group of a repo folded: beacon's unversioned files
  "git-group-folded": async () => {
    await VIEWS["git-drawer"]();
    await page.getByRole("button", { name: "Unversioned 2" }).click();
    await settle(page);
  },
  // the log under the commit box: beacon's graph with its merges, then All branches with the spike
  "git-log": async () => {
    await VIEWS["git-drawer"]();
    await page.getByRole("button", { name: "Unversioned 2" }).click();
    await waitText("Merge pull request #41 from acme/feat/credit-notes");
    await settle(page);
  },
  "git-log-all": async () => {
    await VIEWS["git-log"]();
    await button("All branches").click();
    await waitText("Try a queue per tenant");
    await settle(page);
  },
  // a commit of the log opened: its message, its files and the first one's diff
  "git-commit": async () => {
    await VIEWS["git-log"]();
    await click("Skip a balance the sync already added");
    await waitText("src/Billing/BalanceSync.php");
    await settle(page);
  },
  // the Files drawer: the project's code folder and its vault folder, a folder open, git's colours, ignored grey
  "files-drawer": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await page.evaluate(() => window.__harness.changeSettings({ gitDrawer: true }));
    await tab("Files");
    await click("beacon");
    await click("src");
    await click("Billing");
    await waitText("BalanceSync.php");
    await settle(page);
  },
  // a code file opened from it, read only with its line numbers
  "files-view": async () => {
    await VIEWS["files-drawer"]();
    await click("BalanceSync.php");
    await waitText("final class BalanceSync");
    await settle(page);
  },
  "git-discard": async () => {
    await VIEWS["git-drawer"]();
    await page.getByRole("button", { name: "Discard the changes to scripts/backfill-balances.php" }).click();
    await waitText("Discard changes?");
    await settle(page);
  },
  "conversation-code": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await scrollMain("top");
    await intoView("public function sync(Dossier $dossier): void");
  },
  // a reply streaming in (PR: Claude streams replies and thinking): the thinking folded above the text so far, then opened
  "conversation-thinking-live": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      const h = window.__harness;
      h.emitAgent(key, { type: "thinking", text: "The user asks for the open invoices. ", delta: false });
      h.emitAgent(key, {
        type: "thinking",
        text: "I should read the ledger first, then group by client.",
        delta: true,
      });
      h.emitAgent(key, { type: "text", text: "Three invoices are still open", delta: false });
      h.emitAgent(key, { type: "text", text: ": Northwind (", delta: true });
    }, keys.switchTo);
    await waitText("Three invoices are still open");
    await settle(page);
  },
  "conversation-thinking-open": async () => {
    await VIEWS["conversation-thinking-live"]();
    await page.getByRole("button", { name: "Thinking", exact: true }).locator("visible=true").last().click();
    await settle(page);
  },
  "conversation-steps": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await scrollMain("bottom");
    await byText(page, "3 steps").scrollIntoViewIfNeeded();
    await page.getByText("3 steps", { exact: true }).locator("visible=true").last().click();
    await settle(page);
  },
  "composer-slash": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("/");
    await settle(page);
  },
  // /btw: in the completion, waiting for its answer, answered, and a follow-up under the first pair (PR btw)
  "btw-completion": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("/bt");
    await settle(page);
  },
  "btw-waiting": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(() => (window.__harness.btwDelay = 600000));
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("/btw When is the Northwind Portal release?");
    await page.keyboard.press("Enter");
    await page.getByRole("button", { name: "Close", exact: true }).waitFor();
  },
  "btw-answer": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(() => (window.__harness.btwDelay = 100));
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("/btw When is the Northwind Portal release?");
    await page.keyboard.press("Enter");
    await waitText("signs it off");
  },
  "btw-followup": async () => {
    await VIEWS["btw-answer"]();
    await page.keyboard.type("/btw And who owns the checklist?");
    await page.keyboard.press("Enter");
    await waitText("release checklist");
  },
  // @ in the composer: the notes to pick from, then a picked note as a chip (issue 370)
  "composer-note-mention": async () => {
    await open(page, server.url, { fixture: "kb", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("Look at @bil");
    await settle(page);
  },
  "composer-note-chip": async () => {
    await open(page, server.url, { fixture: "kb", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("Look at @billin");
    await page.keyboard.press("Enter");
    await settle(page, 300);
  },
  "composer-note-chip-dark": async () => {
    await open(page, server.url, { fixture: "kb-dark", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("Look at @billin");
    await page.keyboard.press("Enter");
    await settle(page, 300);
  },
  // Relay's own /share-phone in the completion, next to the agent's (PR phone-share)
  "composer-share-slash": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("/share");
    await settle(page);
  },
  // /share-phone sent: the note in the conversation and the mark in the composer (PR phone-share)
  "composer-phone-shared": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("/share-phone");
    // the first Enter takes the completion, the second sends
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await waitText("Shared with phone");
    await settle(page);
  },
  // a large paste: the field stops growing at 40% of the window and scrolls, the conversation stays in view
  "composer-paste": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    const field = page.locator("textarea").locator("visible=true").last();
    await field.click();
    await field.fill(Array.from({ length: 200 }, (_, i) => `line ${i + 1} of a pasted log`).join("\n"));
    await settle(page);
  },
  // a picture and two files waiting by their path, the drop highlight off (drag-leave)
  "composer-files": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(() =>
      window.__harness.dropPaths([
        "/Users/demo/Pictures/site photo.png",
        "/Users/demo/Downloads/Q3 report.pdf",
        "/Users/demo/Downloads/Budget 2027.xlsx",
      ]),
    );
    await page.evaluate(() => window.__harness.emit("tauri://drag-leave", null));
    await settle(page, 300);
  },
  "cmd-k-file": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.evaluate(() => window.__harness.dropPaths(["/Users/demo/Downloads/Q3 report.pdf"]));
    await page.keyboard.type("Summarise this");
    await settle(page, 300);
  },
  // Cmd-K finds the day's meetings, at once (#141)
  "cmd-k-meeting": async () => {
    await open(page, server.url, { fixture: "calendar", sel: "__board:productive" });
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.keyboard.type("review");
    await settle(page, 300);
  },
  // Cmd-K shows the cards of a board already loaded before the tracker answers, the tracker's own hits below (#141)
  "cmd-k-ticket": async () => {
    await open(page, server.url, { fixture: "calendar", sel: "__board:productive" });
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.keyboard.type("export");
    await settle(page, 500);
  },
  // a sent message with its files as chips
  "conversation-files": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(() => {
      window.__harness.autoReply = false;
      return window.__harness.dropPaths([
        "/Users/demo/Downloads/Q3 report.pdf",
        "/Users/demo/Downloads/Budget 2027.xlsx",
      ]);
    });
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("Compare these with the plan");
    await page.keyboard.press("Enter");
    await waitText("Compare these with the plan");
    await settle(page, 300);
  },
  // the end of a turn says what the turn did and cost: edits, failed tools, agents, USD (PR: turn receipt)
  "conversation-receipt": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      const h = window.__harness;
      const call = (id, name, input) => h.emitAgent(key, { type: "tool_call", id, name, input });
      const done = (id, error = false) => h.emitAgent(key, { type: "tool_result", id, error });
      call("r1", "Edit", { file_path: "/Users/demo/projects/app/src/sync.ts" });
      done("r1");
      call("r2", "Write", { file_path: "/Users/demo/projects/app/src/sync.test.ts" });
      done("r2");
      call("r3", "Bash", { command: "pnpm test" });
      done("r3", true);
      call("r4", "Agent", { description: "Verify the totals", subagent_type: "verifier" });
      done("r4");
      h.emitAgent(key, { type: "text", text: "Fixed the double booking and added a test.", delta: false });
      h.emitAgent(key, {
        type: "turn_end",
        ok: true,
        usage: { input: 10, output: 900, cacheRead: 52000, cacheWrite: 4000, cost: 0.37 },
        duration_ms: 84000,
      });
    }, keys.switchTo);
    await waitText("Fixed the double booking and added a test.");
    await settle(page, 300);
  },
  // a conversation's menu starts with Pin to top (PR: pinned conversations)
  "sidebar-pin-menu": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await page.getByText("Pin to top").waitFor();
    await settle(page, 300);
  },
  // a conversation's menu › Continue in: the other agents it can go on with
  "continue-menu": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Continue in" }).hover();
    await page.getByRole("menuitem", { name: "Codex" }).waitFor();
    await settle(page, 300);
  },
  // the usage limit is reached: the bar offers the other agents next to waiting
  "continue-limit": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(
      key =>
        window.__harness.emit("retry", {
          type: "list",
          retries: [{ key, at: Date.now() + 3 * 3600e3, known: true, fresh: false }],
        }),
      keys.switchTo,
    );
    await page.getByRole("button", { name: "Continue in Codex" }).waitFor();
    await settle(page, 300);
  },
  // the new conversation, from that bar: the link back, what goes along, and the words to go on with
  "continue-new": async () => {
    await VIEWS["continue-limit"]();
    await click("Continue in Codex");
    await waitText("Codex gets the history of that conversation");
    await settle(page, 300);
  },
  // pinned: the conversation sits in Pinned above the contexts, its project after the title (PR: pinned conversations)
  "sidebar-pinned": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await click("Pin to top");
    await page.getByText("PINNED").scrollIntoViewIfNeeded();
    await settle(page, 300);
  },
  // a message sent while Claude works waits under the conversation until Claude reads it (PR: waiting messages)
  // Remote Control: the sidebar menu's Phone › Remote Control turns it on, the phone icon in the title bar shows it (#672)
  "conversation-remote": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Phone" }).hover();
    await click("Remote Control (claude.ai)");
    await page.getByRole("button", { name: "More", exact: true }).waitFor();
    await settle(page, 500);
  },
  // the same with its popover open: open on claude.ai, copy the link, stop; and a message typed on the phone in the log
  "conversation-remote-popover": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      const send = event => window.__harness.emit("agent", { project: key, provider: "claude", event });
      send({ type: "remote", on: true, url: "https://claude.ai/code/session_northwind" });
      send({ type: "remote", on: true, state: "connected" });
      send({ type: "said", text: "Can you also check the staging build?" });
      send({ type: "text", text: "Checking the staging build now.", delta: false });
      send({ type: "turn_end", ok: true, error: null, usage: null, duration_ms: 3100 });
    }, keys.switchTo);
    await more();
    await waitText("Open on claude.ai");
    await settle(page, 300);
  },
  // Share with phone (Relay's own path, /share-phone as one tap): the sidebar menu's item, and the title bar's menu
  // once shared, with Stop sharing
  "conversation-phone-share-menu": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Phone" }).hover();
    await waitText("Share with phone");
    await settle(page, 300);
  },
  "conversation-phone-shared-popover": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Phone" }).hover();
    await click("Share with phone");
    await waitText("Shared with your phone");
    await more();
    await waitText("Stop sharing");
    await settle(page, 300);
  },
  // another agent's message folded into the conversation: its own "From agent" line, opened, not the user's bubble
  "conversation-agent-message": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      const h = window.__harness;
      h.autoReply = false;
      h.emitAgent(key, {
        type: "agent_message",
        from: "a3ee1e12134d7f00f",
        text: "Review done: two findings in `sync.rs`, both fixed on the branch.\nTests green.",
      });
    }, keys.switchTo);
    await page.getByRole("button", { name: /From agent a3ee1e12134d7f00f/ }).click();
    await settle(page, 300);
    await scrollMain("bottom");
  },
  "conversation-unread": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      const h = window.__harness;
      h.autoReply = false;
      h.echo = false;
      h.emitAgent(key, { type: "tool_call", id: "u1", name: "Bash", input: { command: "git log --oneline -20" } });
    }, keys.switchTo);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("Also check the release branch");
    await page.keyboard.press("Enter");
    await waitText("Queued · sent when Claude Code finishes");
    await settle(page, 300);
  },
  // the same, then Stop: the queue stays above the field, not sent, with Send and Clear
  "conversation-stopped": async () => {
    await VIEWS["conversation-unread"]();
    await page.getByRole("button", { name: "Stop" }).click();
    await waitText("Not sent: stopped before Claude Code read these");
    await settle(page, 300);
  },
  // more than 10 models: the model pick opens on a filter field, "lla" leaves the Llama models (PR: searchable model pick)
  "composer-model-filter": async () => {
    await open(page, server.url, { fixture: "models", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("button[aria-label='Model']").click();
    await page.keyboard.type("lla");
    await settle(page);
  },
  "composer-resolved": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => window.__harness.resolved(key), keys.switchTo);
    // the label is the model pick's button
    await page.waitForFunction(
      () => window.__dom.all("button[aria-label='Model']").some(b => b.textContent.includes("Opus (default)")),
      null,
      { timeout: 5000 },
    );
  },
  // the composer's "…" on a Claude conversation with two extra logins: Side projects pinned and Stay picked, the
  // menu open over the chip (PR conversation-account)
  "conversation-account-menu": async () => {
    await open(page, server.url, { fixture: "accounts", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.getByRole("button", { name: "Conversation settings" }).click();
    await page.getByRole("menuitemradio", { name: /^Side projects/ }).click();
    await page.getByRole("menuitemradio", { name: /^Stay on this account/ }).click();
    await waitText("Side projects · stays at limit");
    await settle(page);
  },
  // the same closed: only the chip says the conversation differs from Settings
  "conversation-account-chip": async () => {
    await VIEWS["conversation-account-menu"]();
    await page.keyboard.press("Escape");
    await page.getByRole("menu").waitFor({ state: "detached" });
    await settle(page);
  },
  // the composer's "…": a conversation set to answer its own questions while nobody is there, the agent deciding; the
  // chip says so (#889)
  "conversation-answers-menu": async () => {
    await open(page, server.url, { fixture: "accounts", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.getByRole("button", { name: "Conversation settings" }).click();
    await page.getByRole("menuitemradio", { name: /^Let the agent decide/ }).click();
    await waitText("answers itself");
    await settle(page);
  },
  // the same on the phone: one sheet for the conversation's model, effort and answers; the field's bar names the
  // model and shows "Auto" while it answers itself (#889)
  "phone-conversation-settings": async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, server.url, { path: "/mobile.html" });
    await page.getByText(titles.permission).first().click();
    await waitText("Always allow");
    await page.getByRole("button", { name: "Conversation settings" }).click();
    await page.getByRole("button", { name: /^Let the agent decide/ }).click();
    await waitText("Tool permissions still ask you.");
    await settle(page);
  },
  // that sheet closed again: the chip in the field's bar
  "phone-conversation-auto": async () => {
    await VIEWS["phone-conversation-settings"]();
    await page.getByRole("button", { name: "Done" }).click();
    await waitText("Auto");
    await settle(page);
  },
  // the menu says which account the conversation runs on, above the pick (PR conversation-runs-on)
  "conversation-account-runs-on": async () => {
    await open(page, server.url, { fixture: "accounts", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.getByRole("button", { name: "Conversation settings" }).click();
    await waitText("Running on");
    await settle(page);
  },
  // a conversation on a work machine picks from that machine's logins; the chip names the pinned one
  "conversation-account-machine": async () => {
    await open(page, server.url, { fixture: "accounts-machine", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.getByRole("button", { name: "Conversation settings" }).click();
    await page.getByRole("menuitemradio", { name: /^team@acme\.dev/ }).click();
    await waitText("Server");
    await settle(page);
  },
  "conversation-question": async () => {
    await open(page, server.url, { sel: keys.question });
    await waitText("Which sync strategy should the contact import use?");
  },
  // an option picked: its preview under the options, and the note on the choice (PR question-card-preview-notes)
  "conversation-question-preview": async () => {
    await open(page, server.url, { sel: keys.question });
    await waitText("Which sync strategy should the contact import use?");
    await page.getByRole("button", { name: "Incremental" }).first().click();
    await page.getByPlaceholder("Note on your choice…").first().fill("Keep the nightly full run as a fallback");
    await settle(page);
  },
  "new-general-draft": async () => {
    await open(page, server.url);
    await page.evaluate(() => window.__harness.emit("menu", "new-general")); // the app menu's Cmd-Option-T
    await settle(page);
  },
  // a window Cmd-N opened starts on Today, whatever the main window had open (#257)
  "new-window": async () => {
    await open(page, server.url, { sel: keys.question, window: "main-2" });
  },
  terminal: async () => {
    await open(page, server.url, { sel: keys.terminal });
    await waitText("41 passed, 3 failed.");
  },
  "mail-second-account": async () => {
    await VIEWS["mail-list"]();
    await click(markers.studioMail);
    await waitText("The export should include the VAT column.");
  },
  "mail-list": async () => {
    await open(page, server.url);
    await click("Mail");
    await waitText(markers.plainMail);
  },
  "mail-plain": async () => {
    await VIEWS["mail-list"]();
    await click(markers.plainMail);
    await waitText("The export should include the VAT column.");
  },
  // the open mail's bar with "Make ticket" next to the draft buttons (a board integration is set up in the fixture)
  "mail-ticket": async () => {
    await VIEWS["mail-plain"]();
    await page.getByRole("button", { name: "Make ticket" }).hover();
    await settle(page, 400);
  },
  "mail-html": async () => {
    await VIEWS["mail-list"]();
    await click(markers.htmlMail);
    await page.waitForFunction(() => window.__dom.all("iframe").some(f => f.srcdoc.includes("Balance report")));
    await settle(page, 400);
  },
  // the experimental mail flag: Inbox/Other tabs, archive and delete in the mail's bar
  "mail-experimental": async () => {
    await open(page, server.url, { fixture: "mailexp" });
    await click("Mail");
    await click(markers.plainMail);
    await waitText("The export should include the VAT column.");
  },
  "mail-other": async () => {
    await VIEWS["mail-experimental"]();
    await page.getByRole("button", { name: /^Other\b/ }).click();
    await waitText(markers.otherMail);
    await settle(page);
  },
  // three mails ticked (Cmd-click, then Shift-click a range): the bulk bar in place of the tabs
  "mail-selection": async () => {
    await VIEWS["mail-experimental"]();
    await byText(page, markers.htmlMail).click({ modifiers: ["Meta"] });
    await byText(page, "Intake form French translation").click({ modifiers: ["Shift"] });
    await waitText("3 selected");
    await settle(page);
  },
  "prs-list": async () => {
    await open(page, server.url);
    await click("Pull requests");
    await waitText("Fix the SSO redirect loop on the portal");
  },
  // the PRs of ticket #312 reviewed together from the list, the same review as Today's item
  "prs-review-together": async () => {
    await VIEWS["prs-list"]();
    await button("Review together (2 PRs)").click();
    await settle(page, 1500);
  },
  // your own PRs of ticket #312 (green checks, so not in Today's queue) reviewed together: the review screen, not "no
  // longer waits on you"
  "prs-review-own-together": async () => {
    await VIEWS["prs-list"]();
    await page.getByRole("button", { name: "Review together (2 PRs)" }).last().click();
    await settle(page, 1500);
  },
  // your own PRs of ticket #309, which has no PRs of others: Today queues nothing under its id, the review rebuilds it
  "prs-review-own-only-together": async () => {
    await VIEWS["prs-list"]();
    await page.locator('button[title*="Audit log export"]').click();
    await settle(page, 1500);
  },
  "pr-detail": async () => {
    await VIEWS["prs-list"]();
    await click("Fix the SSO redirect loop on the portal");
    await waitText("src/auth/callback.ts");
  },
  // a review, then a second opinion on it by Codex: both listed in the PR detail, the second answering the first
  "pr-second-opinion": async () => {
    await VIEWS["pr-detail"]();
    await button("Review").click();
    await page.waitForTimeout(2500);
    await click("Pull requests");
    await click("Fix the SSO redirect loop on the portal");
    await waitText("src/auth/callback.ts");
    await button("Agent").click();
    await page.getByRole("menuitemradio", { name: "Codex" }).click();
    await settle(page);
    await page.screenshot({ path: `${dir}/pr-second-opinion-detail.png` });
    // the clock is fixed and a conversation's key is its start time: a minute later, so the two don't share one
    await page.clock.setFixedTime(await page.evaluate(() => Date.now() + 60_000));
    await button("Second opinion with Codex").click();
    await page.waitForTimeout(1500);
    await page.screenshot({ path: `${dir}/pr-second-opinion-chat.png` });
    await click("Pull requests");
    await click("Fix the SSO redirect loop on the portal");
    await waitText("src/auth/callback.ts");
  },
  "pr-review-agent": async () => {
    await VIEWS["pr-detail"]();
    await button("Agent").click();
    await settle(page);
  },
  board: async () => {
    await open(page, server.url);
    await click("Productive");
    await waitText(markers.card);
  },
  // clicking the project in the sidebar opens its linked board; the title bar has no board button (PR project-click-opens-board)
  "project-opens-board": async () => {
    await open(page, server.url);
    await waitText(titles.permission);
    await page.locator('[data-kind="proj"][data-project="Northwind Portal"]').click();
    await waitText(markers.card);
  },
  "card-detail": async () => {
    await VIEWS.board();
    await click(markers.card);
    await waitText("Amount excl. VAT");
  },
  // a ticket's subtasks under its description (one closed), and a subtask opened from there names its parent
  "card-subtasks": async () => {
    await VIEWS["card-detail"]();
    await page.locator(".ticket-window").getByText("Subtasks", { exact: false }).first().scrollIntoViewIfNeeded();
    await settle(page);
  },
  "card-subtask-parent": async () => {
    await VIEWS["card-detail"]();
    await page
      .locator(".ticket-window")
      .getByRole("button", { name: /VAT column per rate/ })
      .click();
    await waitText("Subtask of #300");
  },
  // Start conversation on a ticket with a screenshot: the picture is attached in the new conversation's composer (#251)
  "ticket-chat-pictures": async () => {
    await VIEWS["card-detail"]();
    await button("Start conversation").click();
    await page.locator(".ticket-window").waitFor({ state: "detached" });
    await settle(page);
  },
  // Start conversation on a ticket of a project with one checkout: the worktree branch and the PR rules are typed in
  "ticket-chat-branch": async () => {
    await open(page, server.url, { fixture: "ticket-branch" });
    await click("Productive");
    await waitText(markers.card);
    await click(markers.card);
    await waitText("Amount excl. VAT");
    await button("Start conversation").click();
    await page.locator(".ticket-window").waitFor({ state: "detached" });
    await settle(page);
  },
  // the ticket window of a board with a hand-picked pipeline: Build with agent under Start conversation
  "ticket-build": async () => {
    await open(page, server.url, { fixture: "pipeline-manual" });
    await click("Productive");
    await waitText(markers.card);
    await click(markers.card);
    await waitText("Build with agent");
  },
  // a Linear team's current cycle as a board, and the board picker offering the cycles (PR linear-cycles)
  "board-linear-cycle": async () => {
    await open(page, server.url, { fixture: "linear" });
    await click("Linear");
    await waitText("Export invoices as UBL");
  },
  "board-linear-picker": async () => {
    await VIEWS["board-linear-cycle"]();
    await click("Current cycle");
    await waitText("Cycle 42");
  },
  // an organization's GitHub project as a board, its Status options as columns, and its Integrations page (PR github-projects)
  "board-github-projects": async () => {
    await open(page, server.url, { fixture: "ghprojects" });
    await click("GitHub Projects");
    await waitText("GitHub Projects as board");
  },
  // the board crumb's menu: its boards and projects, and the project it is linked to, which opens Settings › Projects
  // there (PR board link)
  "board-crumb-linked": async () => {
    await VIEWS.board();
    await click("Portal v2");
    await waitText("Linked to");
  },
  "board-github-projects-picker": async () => {
    await VIEWS["board-github-projects"]();
    await click("Billing roadmap");
    await waitText("Website");
  },
  "settings-integration-github-projects": () => integration("GitHub Projects", { fixture: "ghprojects" }),
  // a project's Pipeline tab in Settings › Projects, whole: the switch, the ticket flow on one line, branches and
  // checks (one per repo found on this Mac), the build and the review side by side
  "settings-project-pipeline": async () => {
    await projectTab("Pipeline", { fixture: "pipeline-label", height: 1100 });
    await waitText("acme/northwind-api");
  },
  // the same with the pipeline off (the board linked, the switch off), and on a narrow window: the flow in two lines
  // built by Codex (PR codex-pipeline)
  "settings-project-pipeline-codex": async () => {
    await VIEWS["settings-project-pipeline"]();
    await page.getByLabel("Agent", { exact: true }).selectOption("codex");
    await page.getByLabel("Agent", { exact: true }).scrollIntoViewIfNeeded();
    await settle(page);
  },
  "settings-project-pipeline-off": async () => {
    await projectTab("Pipeline", { height: 1100 });
    await waitText("Branches & checks");
  },
  "settings-project-pipeline-dark": async () => {
    await projectTab("Pipeline", { fixture: "pipeline-label-dark", height: 1100 });
    await waitText("acme/northwind-api");
  },
  "settings-project-pipeline-narrow": async () => {
    await projectTab("Pipeline", { fixture: "pipeline-label", height: 1500 });
    await page.setViewportSize({ width: 900, height: 1500 });
    await waitText("acme/northwind-api");
    await settle(page);
  },
  // its General tab: identity, the board with its line, the repos with their checkouts on this Mac; the pipeline is on
  "settings-project-general": async () => {
    await projectTab("General", { fixture: "pipeline-label", height: 900 });
    await waitText("acme/northwind-api");
  },
  // the list's icon button: its menu with Find icons now and the daily lookup, checked
  "settings-projects-icons-menu": async () => {
    await projectTab("General", { height: 700 });
    await page.getByRole("button", { name: "Project icons" }).click();
    await page.getByRole("menuitemcheckbox", { name: "Look up website icons daily" }).click();
    await page.getByRole("button", { name: "Project icons" }).click();
    await waitText("Look up website icons daily");
    await settle(page);
  },
  // its Board section: Productive's project and board linked, Unlink, the tracker in the list's line (PR board link)
  "settings-project-board": async () => {
    await projectTab("General", { fixture: "pipeline-label", height: 900 });
    await page.waitForSelector('[id="pc-board-Northwind Portal"]:not([disabled])');
    await settle(page);
  },
  // a project without a board: the tracker's project named like it first, a board still to pick (PR board link)
  "settings-project-board-new": async () => {
    await projectTab("General", { height: 900 });
    // its emoji icon comes first in the row's name
    await page
      .getByRole("complementary", { name: "Projects" })
      .getByRole("button", { name: /Beacon/ })
      .click();
    await page.waitForSelector('[id="pc-board-Beacon Billing"]:not([disabled])');
    await settle(page);
  },
  // the list filtered on Needs setup: a repo without a checkout here, or a pipeline on that misses a column
  "settings-projects-setup": async () => {
    await projectTab("General");
    await button("Needs setup").click();
    await settle(page);
  },
  // a project's Buddy pipelines in the panel's Builds tab: failed, running and passed, each with its last run (PR buddy, PR drawer tabs)
  "buddy-menu": async () => {
    await open(page, server.url, { fixture: "buddy", sel: keys.switchTo });
    await tab("Builds");
    await waitText("Deploy production");
    await waitText("Ada Lovelace");
  },
  // Buddy's page in Integrations (region, read-only token) and its Buddy project in Settings › Projects (PR buddy)
  "settings-integration-buddy": () => integration("Buddy", { fixture: "buddy" }),
  // Notion's page in Integrations: the token, Agent access with search and read (PR notion)
  "settings-integration-notion": () => integration("Notion", { fixture: "notion" }),
  // a project's Notion picker after a search by title: only what matches (PR notion picker search)
  "settings-project-notion-search": async () => {
    await projectTab("General", { fixture: "notion" });
    const box = page.getByRole("searchbox", { name: "Find in Notion…" }).first();
    await box.scrollIntoViewIfNeeded();
    await box.fill("onboarding");
    await page.waitForFunction(() =>
      [...document.querySelectorAll("select")].some(s =>
        [...s.options].some(o => o.text.startsWith("Onboarding checklist")),
      ),
    );
    await settle(page);
  },
  // Notion's Meetings section: every meeting to the Meetings database, its date and project automatic, attendees empty
  "settings-integration-notion-meetings": async () => {
    await integration("Notion", { fixture: "notion-meetings", height: 1500 });
    await page.waitForFunction(() =>
      [...document.querySelectorAll("select")].some(s => s.selectedOptions[0]?.text === "Automatic · When"),
    );
    await settle(page);
  },
  "settings-project-buddy": async () => {
    await projectTab("General", { fixture: "buddy" });
    const field = page.getByRole("combobox", { name: "Buddy", exact: true }).first();
    await field.scrollIntoViewIfNeeded();
    await page.waitForFunction(() =>
      [...document.querySelectorAll("select")].some(s => s.selectedOptions[0]?.text === "Web shop · acme"),
    );
    await field.scrollIntoViewIfNeeded();
    await settle(page);
  }, // a project's Notion page in Settings › Projects, in its own card (PR notion project link)
  "settings-project-notion": async () => {
    await projectTab("General", { fixture: "notion" });
    const field = page.getByRole("combobox", { name: "Notion", exact: true }).first();
    await field.scrollIntoViewIfNeeded();
    await page.waitForFunction(() =>
      [...document.querySelectorAll("select")].some(
        s => s.selectedOptions[0]?.text === "Northwind Portal · Northwind Studio",
      ),
    );
    await field.scrollIntoViewIfNeeded();
    await settle(page);
  },
  // the project panel's Security tab (Aikido) on Orchard Health: two repos, five groups worst first, the SQL injection
  // unfolded with its files, how to fix it and Fix with Claude; first the title bar calling for it (a critical group
  // not seen yet), then the dark twin (PR #590)
  "drawer-security": () => securityTab("aikido"),
  "drawer-security-dark": () => securityTab("aikido-dark"),
  // reading one repo's groups fails (fixture aikido-fail): the tab still shows, with orchard-api's groups and
  // orchard-web's error (PR aikido-tab-errors)
  "drawer-security-error": async () => {
    await open(page, server.url, { fixture: "aikido-fail", sel: keys.orchard });
    await tab("Security");
    await waitText("orchard-web: Error: Aikido 500: Internal server error");
    await settle(page);
  },
  // the tab on one repo (orchard-api), nothing unfolded
  "drawer-security-repo": async () => {
    await open(page, server.url, { fixture: "aikido", sel: keys.orchard });
    await tab("Security");
    await page
      .locator(".relay-drawer")
      .getByRole("button", { name: /^orchard-api/ })
      .click();
    await waitText("Container runs as root");
    await settle(page);
  },
  // the footer's split button open: Fix critical and high, only critical, quick wins (≤ 30 min), dependency updates,
  // everything, each with its count (PR #590)
  "drawer-security-fix-menu": async () => {
    await open(page, server.url, { fixture: "aikido", sel: keys.orchard });
    await tab("Security");
    await page.getByRole("button", { name: "More ways to fix", exact: true }).click();
    await waitText("Fix quick wins");
    await settle(page);
  },
  // a new conversation in Orchard Health: its home with the Security · Aikido card, the three worst groups (PR #590)
  "project-home-security": async () => {
    await open(page, server.url, { fixture: "aikido" });
    await byText(page, "Orchard Health").first().hover();
    await page.getByRole("button", { name: "New conversation about Orchard Health", exact: true }).click();
    await waitText("Security · Aikido");
    await waitText("Prototype pollution in lodash 4.17.15");
    await settle(page);
  },
  // Aikido's page in Integrations: region, client ID and secret (PR #590)
  "settings-integration-aikido": () => integration("Aikido", { fixture: "aikido" }),
  // after Save: how many code repos, and which projects' GitHub repos matched (PR aikido-tab-errors)
  "settings-integration-aikido-saved": async () => {
    await integration("Aikido", { fixture: "aikido" });
    await button("Save").click();
    await waitText("Matched: Orchard Health (2)");
    await settle(page);
  },
  // a project's Cloud Build triggers in the panel's Builds tab: failed, running and passed, and a manual build (PR cloudbuild, PR drawer tabs)
  "cloudbuild-menu": async () => {
    await open(page, server.url, { fixture: "cloudbuild", sel: keys.switchTo });
    await tab("Builds");
    await waitText("Deploy production");
    await waitText("Manual");
  },
  // Cloud Build's page in Integrations (gcloud's login, Check) and its GCP project in Settings › Projects (PR cloudbuild)
  "settings-integration-cloudbuild": () => integration("Cloud Build", { fixture: "cloudbuild" }),
  "settings-project-cloudbuild": async () => {
    await projectTab("General", { fixture: "cloudbuild" });
    await waitText("northwind-web · global");
    await page.getByText("northwind-web · global").first().scrollIntoViewIfNeeded();
    await settle(page);
  },
  // several GCP projects linked to one vault project, and what its Terraform points at that is not linked yet (PR cloudbuild-detect)
  "settings-project-cloudbuild-multi": async () => {
    await projectTab("General", { fixture: "cloudbuild-multi" });
    await waitText("Found in Terraform");
    await page.getByText("Found in Terraform").first().scrollIntoViewIfNeeded();
    await settle(page);
  },
  // the Builds tab with triggers from two linked GCP projects, each with its place (PR cloudbuild-detect)
  "cloudbuild-multi": async () => {
    await open(page, server.url, { fixture: "cloudbuild-multi", sel: keys.switchTo });
    await tab("Builds");
    await waitText("Deploy API");
    await waitText("Deploy production");
  },
  "board-list": async () => {
    await VIEWS.board();
    await button("List").click();
    await settle(page);
  },
  ...Object.fromEntries(
    [
      ["filters", "Filters"],
      ["presets", "Presets"],
      ["group", "Task lists"],
    ].map(([name, label]) => [
      `board-${name}`,
      async () => {
        await VIEWS.board();
        await button(label).click();
        await settle(page);
      },
    ]),
  ),
  "ticket-activity": async () => {
    await VIEWS["card-detail"]();
    await page
      .getByPlaceholder(/^(Leave a comment|Comment…)/)
      .first()
      .scrollIntoViewIfNeeded();
    await settle(page);
  },
  reminders: async () => {
    await open(page, server.url);
    await click("Reminders");
    await waitText("Chase the client for the partner API keys");
  },
  "reminders-datepicker": async () => {
    await VIEWS.reminders();
    await page.getByRole("button", { name: "Pick a date" }).first().click();
    await settle(page);
  },
  "reminders-form": async () => {
    await VIEWS.reminders();
    await button("New reminder").click();
    await settle(page);
  },
  "reminders-undo": async () => {
    await VIEWS.reminders();
    await button("Done").click();
    await waitText("Done: Chase the client for the partner API keys");
    await page.mouse.move(720, 890); // off the row that moved up under the pointer
    await settle(page);
  },
  // the footer's usage button opens its summary, View details the view
  "usage-popover": async () => {
    await open(page, server.url);
    await page.getByRole("button", { name: /^Usage/ }).click();
    await waitText("View details");
    await settle(page);
  },
  usage: async () => {
    await VIEWS["usage-popover"]();
    await page.getByRole("button", { name: "View details" }).click();
    await waitText("All of Claude Code", 10000);
    await settle(page);
  },
  // Antigravity in the Usage view: its plan's name and the note that it reports no limit windows (PR #513)
  "usage-antigravity": async () => {
    await open(page, server.url, { fixture: "antigravity" });
    await page.getByRole("button", { name: /^Usage/ }).click();
    await waitText("View details");
    await page.getByRole("button", { name: "View details" }).click();
    await waitText("All of Claude Code", 10000);
    await intoView("Antigravity reports its plan");
  },
  // Settings › Agents › Antigravity: installed and on, the hint and the Ask option, auto first (PR #513)
  "settings-agents-antigravity": async () => {
    await settingsPage("Agents", undefined, "antigravity");
    await pickAgent("Antigravity");
    await intoView("Ask");
  },
  // Settings › Agents › Skills: Claude's skills in the vault, where each comes from, and Reload
  "settings-skills": async () => {
    await settingsPage("Agents");
    await pickAgent("Claude Code", "Skills");
    await waitText("northwind:triage");
    await intoView("northwind:deploy-check");
  },
  // the same page for Codex (PR codex-skills)
  "settings-skills-codex": async () => {
    await settingsPage("Agents");
    await pickAgent("Codex", "Skills");
    await waitText("northwind:triage");
  },
  // Settings › Agents › Claude Code › Plugins: installed (one off, one project, one managed), the catalogue to install
  // from with its filter and scope, the marketplaces and the add field (PR claude-plugins); acme-tools shows its MCP
  // server connected, orchard-docs one that needs a sign-in (PR plugin-mcp-status)
  "settings-claude-plugins": async () => {
    await settingsPage("Agents");
    await pickAgent("Claude Code", "Plugins");
    await page.setViewportSize({ width: 1280, height: 1400 });
    await waitText("acme-tools");
    await waitText("Sign in");
    await settle(page);
  },
  "settings-claude-plugins-dark": async () => {
    await settingsPage("Agents", undefined, "dark");
    await pickAgent("Claude Code", "Plugins");
    await page.setViewportSize({ width: 1280, height: 1400 });
    await waitText("acme-tools");
    await waitText("Sign in");
    await settle(page);
  },
  // the catalogue filtered, an install that asks for options refused with the CLI's sentence and the terminal hint, and
  // a plugin asking "Sure?" before it is removed
  "settings-claude-plugins-error": async () => {
    await settingsPage("Agents");
    await pickAgent("Claude Code", "Plugins");
    await page.setViewportSize({ width: 1280, height: 1000 });
    await waitText("tracker-sync");
    await page.getByPlaceholder("Filter by name or description").fill("tracker");
    await page.getByRole("button", { name: "Install", exact: true }).click();
    await waitText("needs options");
    await page.getByRole("button", { name: "Remove" }).first().click();
    await intoView("needs options");
  },
  // Settings › Agents › Codex › Plugins: what `codex plugin` can do, no scope pick, switch or plugin update (PR codex-plugins)
  "settings-codex-plugins": async () => {
    await settingsPage("Agents");
    await pickAgent("Codex", "Plugins");
    await page.setViewportSize({ width: 1280, height: 1100 });
    await waitText("acme-curated");
    await settle(page);
  },
  // `/plugin` completes in a Claude conversation (PR claude-plugins)
  "composer-slash-plugin": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator("textarea").locator("visible=true").last().click();
    await page.keyboard.type("/plug");
    await settle(page);
  },
  // Cmd-K in a Claude conversation offers Reload skills and plugins; the busy refusal shows as a note in the conversation
  "cmd-k-reload-skills": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => window.__harness.emitAgent(key, { type: "reload", busy: true }), keys.switchTo);
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.keyboard.type("reload");
    await settle(page, 300);
  },
  // Settings › Agents › Codex: the Approvals option, Codex's own reviewer first (PR #513)
  "settings-agents-codex-approvals": async () => {
    await settingsPage("Agents");
    await pickAgent("Codex");
    await intoView("Approvals");
  },
  // Settings › Plugins › Run by Claude Code (was Agents › MCP servers): one row per state, a failed one's error on one
  // muted line, the connectors without Import
  "settings-agents-mcp": async () => {
    await settingsPage("Plugins");
    await waitText("northwind-db", 10000);
    await intoView("claude.ai Tracker");
  },
  // the same with the example plugin set up: Run by Relay above, Import on the servers Relay can take over
  "settings-plugins-claude": async () => {
    await settingsPage("Plugins", undefined, "plugins");
    await waitText("northwind-db", 10000);
    await intoView("claude.ai Tracker");
  },
  // Settings › Plugins › Run by Codex, under Claude Code's: Codex's own config.toml servers, one row per state (#817)
  "settings-plugins-codex": async () => {
    await settingsPage("Plugins");
    await waitText("Run by Codex", 10000);
    await intoView("Run by Codex");
  },
  // two Claude accounts, the first used up: each account's limits, the one in use marked
  "usage-accounts": async () => {
    await open(page, server.url, { fixture: "accounts" });
    await page.getByRole("button", { name: /^Usage/ }).click();
    await waitText("View details");
    await page.getByRole("button", { name: "View details" }).click();
    await waitText("All of Claude Code", 10000);
    await settle(page);
  },
  // the usage redesign: Claude Code's Details folded open, per model and per conversation (#105)
  "usage-details": async () => {
    await VIEWS.usage();
    await page
      .getByRole("button", { name: /^Details/ })
      .first()
      .click();
    await waitText("By model");
    await settle(page);
  },
  // the Vault usage tab: reads, writes, edits and searches, the notes used most, per folder
  "usage-vault": async () => {
    await VIEWS.usage();
    await page.getByRole("radio", { name: "Vault usage" }).click();
    await waitText("Read most this week");
    await settle(page);
  },
  // the usage redesign in dark mode (#105)
  "dark-usage": async () => {
    await open(page, server.url, { fixture: "dark" });
    await page.getByRole("button", { name: /^Usage/ }).click();
    await page.getByRole("button", { name: "View details" }).click();
    await waitText("All of Claude Code", 10000);
    await settle(page);
  },
  "cmd-k": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await page.keyboard.press("Meta+k");
    await settle(page);
  },
  "cmd-k-project": async () => {
    await VIEWS["cmd-k"]();
    await page.keyboard.type("harb");
    await settle(page);
  },
  // a project and the tickets the trackers found for the same text, the first ticket picked
  "cmd-k-ticket": async () => {
    await VIEWS["cmd-k"]();
    await page.keyboard.type("export");
    await settle(page, 600);
    await page.keyboard.press("ArrowDown");
    await settle(page);
  },
  // the tickets still being searched: the spinner next to the hint
  "cmd-k-searching": async () => {
    await VIEWS["cmd-k"]();
    await page.keyboard.type("export");
    await settle(page, 0);
  },
  // K5, #369: ⌘K over names and content; type: and in: typed as text are pills, notes by name above the lines of content with
  // the match marked, the keys at the bottom
  "quick-switcher": async (fixture = "kb") => {
    await open(page, server.url, { fixture, sel: keys.switchTo });
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.keyboard.type("type:Document in:Agency rate limit");
    await settle(page, 500);
  },
  "quick-switcher-dark": async () => VIEWS["quick-switcher"]("kb-dark"),
  // an action matching what is typed: New <template> where the open page is, Today's note
  "quick-switcher-actions": async (fixture = "kb") => {
    await open(page, server.url, { fixture, sel: keys.switchTo });
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.keyboard.type("new");
    await settle(page, 500);
    await page.keyboard.press("ArrowDown");
    await settle(page);
  },
  // #387: ⌘K as the palette, conversations and commands next to the notes
  palette: async (fixture = "kb") => {
    await open(page, server.url, { fixture, sel: keys.switchTo });
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.keyboard.type("settings");
    await settle(page, 500);
    await page.keyboard.press("ArrowDown");
    await settle(page);
  },
  "palette-dark": async () => VIEWS.palette("kb-dark"),
  "palette-chats": async (fixture = "kb") => {
    await open(page, server.url, { fixture, sel: keys.switchTo });
    await page.keyboard.press("Meta+k");
    await settle(page);
    await page.keyboard.type("export");
    await settle(page, 500);
  },
  // K1, #369: three notes pinned from their menu stand under Favourites above Recent
  "pages-favourites": async (fixture = "kb") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Northwind Portal/Documents"]').click();
    for (const name of ["Rate limit findings", "Portal Architecture", "Rate limit test plan"]) {
      await page.locator(`[data-page$="/${name}.md"]`).first().click({ button: "right" });
      await click("Add to favourites");
    }
    await page.locator('[data-page$="/Rate limit findings.md"]').first().click();
    await settle(page, 400);
  },
  "pages-favourites-dark": async () => VIEWS["pages-favourites"]("kb-dark"),
  // K2, #366: a note's right rail: the outline (the heading in view marked), 3 backlinks with their line, 2 unlinked
  // mentions with Link, what is near it and the 2 conversations that used it; the real folder and the about: chip above
  "page-rail": async (fixture = "kb") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Northwind Portal/Documents"]').click();
    await page.locator('[data-page$="/Hosting plan.md"]').first().click();
    await waitText("Unlinked mentions");
    await settle(page, 400);
  },
  "page-rail-dark": async () => VIEWS["page-rail"]("kb-dark"),
  // K, #392: a page with every block type typed into the editor, no markdown showing; `state` is what the cursor does
  // last: "heading" (in a heading), "selection" (the toolbar over a selected word), "link" (in a link: its popover),
  // "raw" (Show markdown on)
  "page-hidden-markdown": async (fixture = "kb", state = "heading") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Northwind Portal/Documents"]').click();
    await page.locator('[data-page$="/Rate limit findings.md"]').first().click();
    const editor = page.locator(".cm-content");
    await editor.waitFor();
    await editor.click();
    await page.keyboard.press("Meta+End");
    for (const text of [
      "## Next steps",
      "Agree the **window** with Sofie Claes, see [the plan](https://example.com/plan) and [[Northwind Portal]].",
      "- Send the new key",
      "- [ ] Call the client",
      "> Keep the old key for a week",
      "",
      "> [!note] Heads up",
      "> Retry-After is in seconds.",
      "",
      "---",
    ]) {
      await page.keyboard.insertText("\n");
      if (text) await page.keyboard.type(text);
      else await page.keyboard.type(" "); // a blank line (WebKit swallows a second newline in a row)
    }
    await settle(page, 300);
    if (state === "heading") await page.locator(".cm-h2", { hasText: "Next steps" }).click();
    else if (state === "selection") {
      const word = page.locator(".cm-strong", { hasText: "window" });
      await word.dblclick();
    } else if (state === "link") {
      const link = page.locator(".cm-link", { hasText: "the plan" });
      const box = await link.boundingBox();
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
      await page.locator(".cm-link-input").waitFor();
    } else if (state === "raw") {
      await page.keyboard.press("Shift+Meta+m");
    }
    await settle(page, 400);
  },
  "page-hidden-markdown-dark": async () => VIEWS["page-hidden-markdown"]("kb-dark"),
  "page-format-toolbar": async () => VIEWS["page-hidden-markdown"]("kb", "selection"),
  "page-format-toolbar-dark": async () => VIEWS["page-hidden-markdown"]("kb-dark", "selection"),
  "page-link-popover": async () => VIEWS["page-hidden-markdown"]("kb", "link"),
  "page-link-popover-dark": async () => VIEWS["page-hidden-markdown"]("kb-dark", "link"),
  "page-show-markdown": async () => VIEWS["page-hidden-markdown"]("kb", "raw"),
  // K, tables: the Vendor overview page (fixture kb-tables) with a grid for its tables; `state` is what the pointer does:
  // "cursor" (the caret in a cell), "hover" (a cell hovered, its row grip and the column grip showing, the column menu
  // open), "wide" (the wide table scrolled to its last columns)
  "page-tables": async (fixture = "kb-tables", state = "cursor") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Northwind Portal/Documents"]').click();
    await page.locator('[data-page$="/Vendor overview.md"]').first().click();
    await page.locator(".cm-content").waitFor();
    await settle(page, 300);
    if (state === "cursor") {
      await page.locator(".cm-tcell", { hasText: "Atlas Logistics" }).first().click();
      await page.keyboard.press("End");
    } else if (state === "hover") {
      await page.locator(".cm-tcell", { hasText: "Tom Willems" }).first().hover();
      await page.locator(".cm-table-col-grip").click();
    } else if (state === "wide") {
      await page
        .locator(".cm-trow", { hasText: "Question" })
        .first()
        .evaluate(row => row.scrollTo({ left: row.scrollWidth }));
      await page.locator(".cm-tcell", { hasText: "Asked on the call" }).first().click();
    }
    await settle(page, 400);
  },
  "page-tables-dark": async () => VIEWS["page-tables"]("kb-tables-dark"),
  "page-tables-hover": async () => VIEWS["page-tables"]("kb-tables", "hover"),
  "page-tables-hover-dark": async () => VIEWS["page-tables"]("kb-tables-dark", "hover"),
  "page-tables-wide": async () => VIEWS["page-tables"]("kb-tables", "wide"),
  "page-tables-wide-dark": async () => VIEWS["page-tables"]("kb-tables-dark", "wide"),
  // K6 / K12 (issue 371): the Changes feed beside a page, the capture run open with its two diffs
  "changes-feed": async (fixture = "kb-changes") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Beacon Billing"]').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Beacon Billing/Documents"]').click();
    await page.locator('[data-page$="/Billing Spec.md"]').first().click();
    await waitText("Billing Spec");
    await page.getByRole("button", { name: /^Changes, \d+ to review/ }).click();
    await waitText("Pricing check");
    await settle(page, 400);
  },
  "changes-feed-dark": async () => VIEWS["changes-feed"]("kb-changes-dark"),
  // a run's entry taller than the panel, scrolled with the wheel to its lower notes
  "changes-feed-long": async (fixture = "kb-changes-long") => {
    await VIEWS["changes-feed"](fixture);
    const box = await page.locator('aside[aria-label="Changes"] [data-file]').first().boundingBox();
    await page.mouse.move(box.x + 40, box.y + 40);
    await page.mouse.wheel(0, 2600);
    await settle(page, 400);
  },
  "changes-feed-long-dark": async () => VIEWS["changes-feed-long"]("kb-changes-long-dark"),
  // K1 / K7 (issue 372): the Inbox row with its count in the Pages tab, the Inbox view, Claude's proposals, a row's
  // destination picker, and the quick capture window
  "inbox-row": async (fixture = "kb-changes-inbox") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await waitText("Inbox");
    await settle(page);
  },
  "inbox-row-dark": async () => VIEWS["inbox-row"]("kb-changes-inbox-dark"),
  inbox: async (fixture = "kb-changes-inbox") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator("[data-inbox]").click();
    await waitText("4 notes");
    await settle(page);
  },
  "inbox-dark": async () => VIEWS.inbox("kb-changes-inbox-dark"),
  "inbox-filing": async (fixture = "kb-changes-inbox") => {
    await VIEWS.inbox(fixture);
    await page.getByRole("button", { name: "File with Claude" }).click();
    await waitText("Claude proposed a home for each");
    await settle(page);
  },
  "inbox-filing-dark": async () => VIEWS["inbox-filing"]("kb-changes-inbox-dark"),
  "inbox-edit": async (fixture = "kb-changes-inbox") => {
    await VIEWS["inbox-filing"](fixture);
    await page.locator('[data-inbox-note="Inbox/2026-10-01 0830.md"]').getByRole("button", { name: "Edit" }).click();
    await page.getByRole("combobox", { name: "Destination" }).waitFor();
    await settle(page);
  },
  "inbox-edit-dark": async () => VIEWS["inbox-edit"]("kb-changes-inbox-dark"),
  "quick-capture": async (fixture = "kb-changes-inbox") => {
    await page.setViewportSize({ width: 440, height: 200 });
    await open(page, server.url, { path: "/capture.html", fixture });
    await page
      .getByRole("textbox", { name: "Quick capture" })
      .fill("Sofie confirms the tax rule Friday → then take the portal live, tell Tom");
    await settle(page);
  },
  "quick-capture-dark": async () => VIEWS["quick-capture"]("kb-changes-inbox-dark"),
  // Ask Claude as a menu: the page actions
  "page-actions-menu": async (fixture = "kb-changes") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Beacon Billing"]').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Beacon Billing/Documents"]').click();
    await page.locator('[data-page$="/Billing Spec.md"]').first().click();
    await waitText("Billing Spec");
    await page.getByRole("button", { name: "Ask Claude" }).click();
    await settle(page, 300);
  },
  // New ▸ from template on a project: the templates of the vault under the folder's own items
  "pages-new-from-template": async (fixture = "kb") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await page.locator('[data-project="Northwind Portal"]').click({ button: "right" });
    await settle(page);
  },
  "deep-link-ask": async () => {
    await open(page, server.url, { sel: keys.switchTo, link: "relay://ask" }); // the link the app was launched with
    await settle(page, 300);
  },
  "deep-link-open": async () => {
    await open(page, server.url);
    await page.evaluate(() => window.__harness.deepLink("relay://open?q=harbor"));
    await settle(page, 300);
  },
  "sidebar-menu": async () => {
    await open(page, server.url);
    await click("GENERAL"); // folded, so the project sits high enough for its whole menu
    await page
      .getByRole("navigation")
      .first()
      .getByText("Northwind Portal", { exact: true })
      .first()
      .click({ button: "right" });
    await settle(page);
  },
  // a conversation's menu: the other workspaces it can move to
  "chat-migrate-menu": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page
      .getByRole("navigation")
      .first()
      .getByText("Billing sync double balances", { exact: true })
      .first()
      .click({ button: "right" });
    // Move to workspace is a submenu: this workspace ticked, the others to pick
    await page.getByRole("menuitem", { name: "Move to workspace" }).hover();
    await waitText("Side vault");
    await settle(page);
  },
  // a conversation's menu offers Mark as unread (PR #510)
  "chat-unread-menu": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page
      .getByRole("navigation")
      .first()
      .getByText("Billing sync double balances", { exact: true })
      .first()
      .click({ button: "right" });
    await waitText("Mark as unread");
    await settle(page);
  },
  // picked: the conversation is bold again in the sidebar until it is opened (PR #510)
  "chat-marked-unread": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page
      .getByRole("navigation")
      .first()
      .getByText("Billing sync double balances", { exact: true })
      .first()
      .click({ button: "right" });
    await click("Mark as unread");
    await settle(page);
  },
  // a project moved to another workspace: what goes and what stays (PR workspace-migrate)
  "migrate-personal": async () => {
    await open(page, server.url, { fixture: "shared" });
    await click("GENERAL"); // folded, so the project's menu fits
    await page.getByRole("navigation").first().getByText("Beacon", { exact: true }).first().click({ button: "right" });
    await page.getByRole("button", { name: "Side vault" }).first().click();
    await waitText("1 linked repo");
    await settle(page);
  },
  // into a team workspace: the files are listed and Move waits for the tick
  "migrate-team": async () => {
    await open(page, server.url, { fixture: "shared" });
    await click("GENERAL"); // folded, so the project's menu fits
    await page.getByRole("navigation").first().getByText("Beacon", { exact: true }).first().click({ button: "right" });
    await page.getByRole("button", { name: "Northwind", exact: true }).first().click();
    await waitText("team workspace");
    await page.getByText(/^\d+ files go$/).click();
    await settle(page);
  },
  // a project of that name in the target: nothing is written
  "migrate-conflict": async () => {
    await open(page, server.url, { fixture: "shared" });
    await click("GENERAL");
    await page
      .getByRole("navigation")
      .first()
      .getByText("Northwind Portal", { exact: true })
      .first()
      .click({ button: "right" });
    await page.getByRole("button", { name: "Side vault" }).first().click();
    await waitText("nothing is written");
    await settle(page);
  },
  "closed-toast": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(() => window.__harness.emit("menu", "close-chat"));
    await waitText(`Archived: ${titles.switchTo}`, 10000).catch(() => waitText("Archived:", 1000));
    await settle(page);
  },
  // Pipelines (PR #789): the pipeline as a chip on its project's row (running, 0 of 2 agents), no row of its own
  "pipeline-chip": async () => {
    await open(page, server.url, { fixture: "pipeline-strip" });
    await page.locator('[data-kind="proj"][data-project="Northwind Portal"]').waitFor();
    await settle(page);
  },
  // the same pipeline paused: the chip says Paused while the project shows for its other conversations
  "pipeline-chip-paused": async () => {
    await open(page, server.url, { fixture: "pipeline-strip-paused" });
    await settle(page);
  },
  // the project's right-click menu with its Pipeline submenu open
  "pipeline-menu": async () => {
    await open(page, server.url, { fixture: "pipeline-strip" });
    await page.locator('[data-kind="proj"][data-project="Northwind Portal"]').click({ button: "right" });
    await page.getByText("Pipeline", { exact: true }).last().hover();
    await waitText("Pipeline settings…");
    await settle(page, 300);
  },
  // the Pipelines view: every pipeline, its state, agents and its own pause
  pipelines: async () => {
    await open(page, server.url, { fixture: "pipeline-strip" });
    await page.locator('[data-view="__pipes"]').click();
    await waitText("Run pipelines");
    await settle(page);
  },
  // Automations (PR #714): the list per project, Triage new issues opened with its runs
  automations: async () => {
    await open(page, server.url, { fixture: "automations" });
    await click("Automations");
    await page.getByRole("button", { name: "Triage new issues" }).first().click();
    await waitText("Precheck: no new issues.");
    await settle(page);
  },
  "automations-dark": async () => {
    await open(page, server.url, { fixture: "automations-dark" });
    await click("Automations");
    await page.getByRole("button", { name: "Triage new issues" }).first().click();
    await waitText("Precheck: no new issues.");
    await settle(page);
  },
  // the new/edit sheet: Triage new issues opened with Edit (its precheck, Weekdays at 09:00, Ask)
  "automations-sheet": async () => {
    await VIEWS.automations();
    await button("Edit").click();
    await waitText("Exit 0 runs the agent");
    await settle(page);
  },
  // the same run by Codex, its models in the list (PR codex-orch)
  "automations-sheet-codex": async () => {
    await VIEWS["automations-sheet"]();
    await page.getByLabel("Agent", { exact: true }).selectOption("codex");
    await page.getByLabel("Model", { exact: true }).selectOption("gpt-5.3-codex");
    await settle(page);
  },
  // an automation on the server, started by GitHub: its row, its runs and its sheet, with a prompt that needs mail
  "automations-server": async () => {
    await open(page, server.url, { fixture: "automations" });
    await click("Automations");
    await page.getByRole("button", { name: "Red workflow" }).first().click();
    await waitText("A test used today's date");
    await settle(page);
  },
  "automations-sheet-server": async () => {
    await VIEWS["automations-server"]();
    await button("Edit").click();
    await page.getByLabel("Prompt").fill("Find out why the workflow failed and put it in my inbox.");
    await waitText("The prompt seems to need");
    await settle(page);
  },
  // the sheet for a new automation: weekly, so the day pick shows; nothing filled in yet
  "automations-new": async () => {
    await open(page, server.url, { fixture: "automations" });
    await click("Automations");
    await button("New automation").click();
    await page.getByRole("radio", { name: "Weekly" }).click();
    await waitText("Next:");
    await settle(page);
  },
  // the conversation menu, grouped: header, pin and unread, project and workspace, phone and ID, Archive and Delete;
  // its Phone submenu open (PR: grouped conversation menu)
  "conversation-menu": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Phone" }).hover();
    await waitText("Share with phone");
    await settle(page, 300);
  },
  // a conversation's menu ends with Archive and a red Delete (PR: archive and delete instead of close)
  "conversation-menu-delete": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.locator(`[data-key="${keys.switchTo}"]`).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Delete", exact: true }).hover();
    await settle(page, 300);
  },
  // Delete from the sidebar: the conversation goes, the toast says its transcript goes to the Trash, with Undo
  "deleted-toast": async () => {
    await VIEWS["conversation-menu-delete"]();
    await page.getByRole("menuitem", { name: "Delete", exact: true }).click();
    await waitText("transcript to the Trash");
    await settle(page);
  },
  // the archive: a conversation archived, then right-click a project › All archived in …, filtered on that project
  archive: async () => {
    await VIEWS["closed-toast"]();
    await page.locator('[data-project="Northwind Portal"]').first().click({ button: "right" });
    await page.getByText("All archived in Northwind Portal…").click();
    await waitText("Reopen");
    await settle(page);
  },
  // the archive with every project, a row ticked: the bar with Reopen and Delete for the ticked rows
  "archive-selection": async () => {
    await VIEWS.archive();
    await page
      .getByRole("button", { name: "All", exact: true })
      .click()
      .catch(() => {});
    await page.getByRole("checkbox").first().check();
    await waitText("1 selected");
    await settle(page);
  },
  // the archive's search: a word that matches nothing
  "archive-search": async () => {
    await VIEWS.archive();
    await page.getByPlaceholder("Search archived conversations").fill("zzz");
    await waitText("No archived conversation matches");
    await settle(page);
  },
  // the sidebar's search over what was said, and the archive opened from it
  "chat-search": async () => {
    await page
      .getByPlaceholder(/^Search in/)
      .first()
      .fill("northwind");
    await page.locator("[data-found] mark").first().waitFor();
    await settle(page);
  },
  "chat-search-archive": async () => {
    await VIEWS["closed-toast"]();
    await page
      .getByPlaceholder(/^Search in/)
      .first()
      .fill("northwind");
    await page.locator("[data-found]").getByText("in the archive").click();
    await page.locator("li mark").first().waitFor();
    await settle(page);
  },
  // a project conversation: its tools in the title bar; the drawer with the terminal, with notes; the board and the PRs
  // opened from the bar as the project's own
  "project-tools": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
  },
  "drawer-terminal": async () => {
    await VIEWS["project-tools"]();
    await tab("Terminal");
    await page.waitForSelector(".xterm-screen");
    await page.keyboard.type("git status");
    await settle(page, 500);
    await page.waitForFunction(() => document.querySelector(".xterm-rows")?.textContent?.includes("git status"));
  },
  // the project panel (PR drawer tabs): a quiet title bar (the menu and the panel button only), the panel on its tabs,
  // and the title bar while things need you: a failed build and a review that waits (red, blue), then a build that
  // only runs (orange, spinner)
  "bar-quiet": async () => {
    await open(page, server.url, { sel: keys.action });
    await page.getByRole("button", { name: "Project panel", exact: true }).waitFor();
  },
  "drawer-prs": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await tab("Pull requests");
    await waitText("Waiting for your review");
  },
  // a new, empty conversation in a project: its home above the composer, a card each for what waits on you, your
  // tickets, and the failed build and open PRs (Northwind Portal, fixture builds)
  "project-home": async () => {
    await open(page, server.url, { fixture: "builds" });
    await byText(page, "Northwind Portal").first().hover();
    await page.getByRole("button", { name: "New conversation about Northwind Portal", exact: true }).click();
    await settle(page);
    await waitText("Builds and PRs");
  },
  // the same with a single card: Atlas Logistics has only the agent action waiting
  "project-home-one": async () => {
    await open(page, server.url);
    await byText(page, "Atlas Logistics").first().hover();
    await page.getByRole("button", { name: "New conversation about Atlas Logistics", exact: true }).click();
    await settle(page);
    await waitText("Waiting for you");
  },
  "drawer-builds": async () => {
    await open(page, server.url, { fixture: "builds", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page
      .getByRole("button", { name: /^Builds, failed/ })
      .first()
      .waitFor();
    await page.screenshot({ path: `${dir}/bar-attention-failed.png` });
    await tab("Builds");
    await waitText("Manual");
  },
  // a build's steps: the list collapsed with a bar per row, a running Cloud Build opened (parallel steps, one waiting on
  // others), a failed Buddy pipeline opened (its failed step boxed, the rest not run)
  "drawer-builds-steps-collapsed": async () => {
    await VIEWS["drawer-builds"]();
    await page.getByText("Step 3 of 6").first().waitFor();
  },
  "drawer-builds-steps-running": async () => {
    await VIEWS["drawer-builds"]();
    await page.getByRole("button", { name: /c0ffee1/ }).click();
    await page.getByText("waits for test, lint").waitFor();
  },
  "drawer-builds-steps-failed": async () => {
    await VIEWS["drawer-builds"]();
    await page
      .getByRole("button", { name: /Deploy production/ })
      .first()
      .click();
    await page.getByText("This step failed. The output is in Buddy.").waitFor();
  },
  // once the Builds tab was seen, its failed builds stop calling: the bar goes on with the review that waits and the build
  // that runs (the panel closed again)
  "bar-attention-seen": async () => {
    await VIEWS["drawer-builds"]();
    await page.getByRole("button", { name: "Project panel", exact: true }).click();
    await page
      .getByRole("button", { name: /^Builds, running/ })
      .first()
      .waitFor();
  },
  "bar-attention": async () => {
    await open(page, server.url, { fixture: "builds-running", sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page
      .getByRole("button", { name: /^Builds, running/ })
      .first()
      .waitFor();
  },
  "bar-menu": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await more();
  },
  // the More menu's resume in terminal resumes the conversation in a drawer tab named after it, next to a shell whose
  // close button is hovered: it fills the tab's right end (#230)
  "drawer-terminal-chat": async () => {
    await VIEWS["project-tools"]();
    await more("Resume in terminal (⌥-click: external terminal)");
    await page.waitForSelector(".xterm-screen");
    await page.getByRole("button", { name: "New terminal" }).click();
    await page.waitForFunction(
      () => document.querySelectorAll(".relay-drawer button[title='Close terminal']").length === 2,
    );
    await page.locator(".relay-drawer button[title='Close terminal']").last().hover();
    await settle(page, 500);
  },
  // a [[link]] in a conversation opens the note as a page: "← <conversation>" in its bar goes back (⌘[, Esc)
  "page-from-chat": async () => {
    await open(page, server.url, { sel: keys.long });
    await page.locator("a.vlink", { hasText: "Billing Spec" }).last().click();
    await page.locator("[data-page-back]").waitFor();
    await waitText("Archive: old repo");
    await settle(page, 300);
  },
  // Back: the conversation again, scrolled where it was when the link was clicked
  "page-back": async () => {
    await open(page, server.url, { sel: keys.long });
    const link = page.locator("a.vlink", { hasText: "Billing Spec" }).nth(3);
    await link.scrollIntoViewIfNeeded();
    await settle(page, 200);
    await link.click();
    await page.locator("[data-page-back]").click();
    await page.locator("#log").waitFor();
    await settle(page, 400);
  },
  // a note of the team vault, linked from a conversation, as a page of that workspace (the sidebar stays on its own)
  "page-from-chat-shared": async () => {
    await open(page, server.url, { fixture: "shared", sel: keys.long });
    await page.evaluate(key => {
      window.__harness.emitAgent(key, { type: "text", text: "The handbook is in [[Team Handbook]].", delta: true });
      window.__harness.emitAgent(key, { type: "turn_end" });
    }, keys.long);
    await waitText("The handbook is in");
    await page.locator("a.vlink", { hasText: "Team Handbook" }).last().click();
    await page.locator("[data-page-back]").waitFor();
    await waitText("Archive: old repo");
    await settle(page, 300);
  },
  // Experimental › Files off: no Pages tab, the note still opens as a page that can be edited
  "page-from-chat-files-off": async () => {
    await open(page, server.url, { fixture: "files-off", sel: keys.long });
    await page.locator("a.vlink", { hasText: "Billing Spec" }).last().click();
    await page.locator("[data-page-back]").waitFor();
    await waitText("Archive: old repo");
    await settle(page, 300);
  },
  // the page's More menu: Open in default app, which the side panel had
  "page-more-menu": async () => {
    await VIEWS["page-from-chat"]();
    await page.getByRole("button", { name: "More", exact: true }).click();
    await waitText("Open in default app");
    await settle(page);
  },
  // a [[link]] to a note that does not exist: a toast, not an empty page
  "page-link-missing": async () => {
    await open(page, server.url, { sel: keys.long });
    await page.evaluate(() => {
      const a = Object.assign(document.createElement("a"), { className: "vlink", textContent: "Nowhere" });
      a.dataset.note = "Nowhere Note";
      document.querySelector("#msgs")?.append(a);
      a.click();
    });
    await waitText("No note named");
    await settle(page, 200);
  },
  "tool-board": async () => {
    await VIEWS["project-tools"]();
    await page.getByRole("button", { name: "Productive", exact: true, pressed: false }).last().click(); // the sidebar row comes first
    await waitText(markers.card);
  },
  "tool-prs": async () => {
    await VIEWS["project-tools"]();
    await tab("Pull requests");
    await click("Fix the SSO redirect loop on the portal");
    await settle(page, 400);
  },
  // Start over asked in the orchestrator's title bar, then its new conversation on Codex (PR codex-coordinator)
  "orchestrator-start-over": async () => {
    await VIEWS.orchestrator();
    await button("Start over").click();
    await page.getByRole("button", { name: "Cancel", exact: true }).waitFor();
  },
  "orchestrator-codex": async () => {
    await VIEWS["orchestrator-start-over"]();
    await button("Start over").click();
    await waitText("Give it a task across projects");
    await page.getByRole("button", { name: "Agent" }).first().click();
    await settle(page);
  },
  // the orchestrator: the coordinator with a folded [Relay] report and the worker board in the drawer (running, done
  // with a diff, silent); the report and a worker's details unfolded; live `orch` events; a worker under its project
  orchestrator: async () => {
    await open(page, server.url, { fixture: "orch", sel: keys.orch });
    await waitText(markers.orchReport, 10000).catch(() => waitText("From Relay"));
  },
  // where new workers run, picked in its composer (PR orch-server)
  "orchestrator-workers-on": async () => {
    await VIEWS.orchestrator();
    await page.getByRole("button", { name: "Workers run on" }).first().click();
    await settle(page);
  },
  // the page of a worker that ran on a machine: the pull request the server opened (PR orch-server)
  "orchestrator-worker-pr": async () => {
    await VIEWS.orchestrator();
    await page.getByText("Open worker").first().click();
    await waitText("Pull request");
  },
  "orchestrator-open": async () => {
    await VIEWS.orchestrator();
    await click("From Relay");
    await click("Details");
  },
  // a board pipeline's worker on the board: its ticket and the PR Relay opened
  "orchestrator-pipeline": async () => {
    await VIEWS.orchestrator();
    await intoView("Export invoices as CSV");
  },
  // its page: a ticket over two repos, a pull request in each
  "orchestrator-pipeline-worker": async () => {
    await VIEWS.orchestrator();
    await page.locator(".relay-drawer").getByText("Export invoices as CSV", { exact: true }).click();
    await waitText("Pull request in northwind-api");
  },
  "orchestrator-live": async () => {
    await VIEWS.orchestrator();
    await page.evaluate(() => window.__harness.orchLive());
    await waitText("Draft the depot import ticket");
    await settle(page, 300);
  },
  // Turn 8: a worker's page next to the column (done, with its question, changes and flags), answered from there
  "orchestrator-worker-page": async () => {
    await VIEWS.orchestrator();
    await page.locator(".relay-drawer").getByText("Patch the balance sync", { exact: true }).click();
    await waitText("read from git by Relay");
  },
  // a running worker's page with its decision trail
  "orchestrator-worker-decisions": async () => {
    await VIEWS.orchestrator();
    await page.locator(".relay-drawer").getByText("Fix the login redirect", { exact: true }).click();
    await waitText("Reverted the shared-config change");
  },
  "orchestrator-answered": async () => {
    await VIEWS["orchestrator-worker-page"]();
    await click("Deploy tonight");
    await waitText("sent to the orchestrator");
    await settle(page, 300);
  },
  // a blocked worker's page after the live events, with the options it offered
  "orchestrator-blocked-page": async () => {
    await VIEWS["orchestrator-live"]();
    await page.locator(".relay-drawer").getByText("Fix the login redirect", { exact: true }).click();
    await waitText("Ask the client");
  },
  // a running worker the backend marks stalled (a card nobody answered): "Looks stuck" in the column and on its page
  "orchestrator-stuck": async () => {
    await VIEWS.orchestrator();
    await page.evaluate(() => window.__harness.orchStuck());
    await page.locator(".relay-drawer").getByText("Fix the login redirect", { exact: true }).click();
    await waitText("waits on a permission card for Bash");
  },
  // the orchestrator before its first task
  "orchestrator-empty": async () => {
    await open(page, server.url, { fixture: "orch-empty", sel: keys.orch });
    // the starter, not the title: the bare line it replaces also says "Give it a task across projects"
    await waitText("Draft this week's status mail");
  },
  // every worker closed, so the column lists none: still the empty state, not the bare line
  "orchestrator-closed-empty": async () => {
    await open(page, server.url, { fixture: "orch-closed", sel: keys.orch });
    await page.waitForFunction(() => window.__harness.workersRead);
    await page.waitForTimeout(500);
    await waitText("Draft this week's status mail", 2000);
  },
  // Settings › General › Git in project conversations, switched on (off by default)
  "settings-git": async () => {
    await settingsPage("General");
    await click("Git button in project conversations");
    await intoView("Git button in project conversations");
  },
  // the workers without their crabs (Settings › General › Crabs for the orchestrator's workers off)
  "orchestrator-plain": async () => {
    await open(page, server.url, { fixture: "orch-plain", sel: keys.orch });
    await waitText("Open worker");
  },
  // Settings › Automation › Write vault updates when a conversation closes or goes quiet (PR capture-on-idle)
  "settings-capture": async () => {
    await settingsPage("Automation");
    await intoView("Write vault updates when a conversation closes or goes quiet");
  },
  // Settings › Automation › Keep those changes without asking, switched on (off by default)
  "settings-autokeep": async () => {
    await settingsPage("Automation");
    await click("Keep those changes without asking");
    await intoView("Keep those changes without asking");
  },
  "settings-crabs": async () => {
    await settingsPage("General");
    await intoView("Crabs for the orchestrator's workers");
  },
  "orchestrator-worker": async () => {
    await open(page, server.url, { fixture: "orch", sel: keys.orchWorker });
    await waitText("From Relay");
  },
  ...Object.fromEntries(
    [
      "General",
      "Vault",
      "Projects",
      "Agents",
      "Integrations",
      "Plugins",
      "Automation",
      "Voice",
      "Shortcuts",
      "Updates",
      "Labs",
    ].map(tab => [`settings-${tab.toLowerCase()}`, () => settingsPage(tab)]),
  ),
  // Settings › Privacy & access (PR settings-pages): what macOS lets Relay do, then what agents may do with tools
  "settings-access": () => settingsPage("Privacy & access"),
  "settings-automation-dark": () => settingsPage("Automation", undefined, "dark"),
  // Settings › Mentions (#710): a Slack workspace connected over Socket Mode with its channels and who can ask (fixture
  // slack), the same dark, the page before a workspace, and Add workspace with the manifest and the token fields
  "settings-mentions": () => settingsPage("Mentions", undefined, "slack"),
  "settings-mentions-dark": () => settingsPage("Mentions", undefined, "slack-dark"),
  "settings-mentions-empty": () => settingsPage("Mentions"),
  // team bot mode (#732): the team server's shared bot chosen, its state, the plaintext note, the channels seen
  "settings-mentions-team": () => settingsPage("Mentions", undefined, "slack-team"),
  // nothing connected yet and the team server has a bot: Use the team bot first (PR slack-bot-admin)
  "settings-mentions-team-offer": () => settingsPage("Mentions", undefined, "team-slack"),
  // nothing connected, no bot on the team server, and you are its organisation admin: Set up a bot for …
  "settings-mentions-team-admin": () => settingsPage("Mentions", undefined, "team"),
  // a Slack thread's conversation (#711): Jan's messages shown as his, "Asked by" with the link back and the post toggle
  "slack-thread": async () => {
    await open(page, server.url, { fixture: "slack", sel: "c:orch-w-s1" });
    await page.locator("[data-slack-bar]").waitFor();
    await settle(page);
  },
  "slack-thread-dark": async () => {
    await open(page, server.url, { fixture: "slack-dark", sel: "c:orch-w-s1" });
    await page.locator("[data-slack-bar]").waitFor();
    await settle(page);
  },
  "settings-mentions-add": () => settingsPage("Mentions", "Add workspace"),
  // the GitHub and Linear card under the Slack sections (#713), scrolled to
  "settings-mentions-polled": async () => {
    await settingsPage("Mentions", undefined, "slack");
    await page.getByText("GitHub and Linear", { exact: true }).scrollIntoViewIfNeeded();
  },
  "settings-agent-claude-dark": async () => {
    await settingsPage("Agents", undefined, "dark");
    await pickAgent("Claude Code");
    await intoView("Add account…");
  },
  "settings-plugins-claude-dark": async () => {
    await settingsPage("Plugins", undefined, "plugins-dark");
    await waitText("northwind-db", 10000);
    await intoView("claude.ai Tracker");
  },
  // Settings search (PR settings-search): "keep" typed with the results showing, then the first one picked
  "settings-search": () => settingsSearch("keep", false),
  "settings-search-picked": () => settingsSearch("keep", true),
  "settings-search-dark": () => settingsSearch("keep", true, "dark"),
  "settings-general-dark": () => settingsPage("General", undefined, "dark"),
  // the keys that work in a conversation, Find among them
  // ⌃1 to ⌃9 for the workspaces, changeable like the others (PR #294)
  // Workspaces folded to its first and last key, then Edit each: the nine rows
  "settings-shortcuts-workspaces": async () => {
    await settingsPage("Shortcuts");
    await click("Edit each");
    await intoView("Workspace 9 in the footer's menu");
  },
  // the filter on top narrows the rows across the sections, the folded ones too (PR #577)
  "settings-shortcuts-filter": async () => {
    await settingsPage("Shortcuts");
    await page.getByRole("searchbox", { name: "Filter shortcuts" }).fill("reply");
    await settle(page);
  },
  // Today's folded rows opened, and a key changed: tinted, with its reset (PR #577)
  "settings-shortcuts-today": async () => {
    await settingsPage("Shortcuts");
    await page.getByRole("button", { name: /^\d+ more: / }).click();
    await page.getByRole("button", { name: "⌘K" }).click();
    await page.keyboard.press("Control+Alt+j");
    await settle(page);
  },
  // a narrow window: one column (PR #577)
  "settings-shortcuts-narrow": async () => {
    await settingsPage("Shortcuts");
    await page.setViewportSize({ width: 900, height: 900 });
    await settle(page);
  },
  // Updates with two agents behind (Update all) and one not installed (Set up in Agents) (PR #577)
  "settings-updates-all": async () => {
    await settingsPage("Updates", undefined, "updates-all");
  },
  // Update all pressed: an agent that is done says so with a check
  "settings-updates-done": async () => {
    await settingsPage("Updates", undefined, "updates-all");
    await page.getByRole("button", { name: /^Update all/ }).click();
    await page.getByRole("button", { name: "Updated" }).first().waitFor();
  },
  // Language and Meetings side by side on a wide window (PR #577)
  "settings-voice-meetings": async () => {
    await settingsPage("Voice");
    await intoView("Write the summary");
  },
  // Settings › Shortcuts in the dark theme (PR #577)
  "settings-shortcuts-dark": async () => {
    await settingsPage("Shortcuts", undefined, "dark");
    await page.getByRole("button", { name: "Edit each" }).click();
    await settle(page);
  },
  // Voice on a narrow window: the Dictation and Meetings cards stacked (PR #577, laid out again in PR #704)
  "settings-voice-narrow": async () => {
    await settingsPage("Voice");
    await page.setViewportSize({ width: 900, height: 900 });
    await settle(page);
  },
  "settings-shortcuts-chat": async () => {
    await settingsPage("Shortcuts");
    await intoView("Find in the conversation");
  },
  // the speech models, Whisper among them
  "settings-voice-models": async () => {
    await settingsPage("Voice");
    await intoView("Whisper Large v3 Turbo");
  },
  // a workspace's page on Organisations and servers for its admin (was Settings › Workspaces): Northwind on Team
  // server, its last round (a conflict copy, two deletes held), its people (this Mac, an admin, a member, an open
  // invite), a new invite link made and the recovery key shown again
  // a member left: the workspace's key changes once the remaining members' Relay can receive it (PR key rotation)
  "settings-shared-rekey": async () => {
    await workspacePage("shared-rekey", 1000);
    await waitText("the key has not changed since");
    await page.getByText("the key has not changed since").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // an admin trusts a member's new key, after a confirm (PR key rotation)
  "settings-shared-trust": async () => {
    await VIEWS["settings-shared-rekey"]();
    await button("Trust Studio Mac's new key…").click();
    await waitText("Only if Studio Mac told you");
    await page.getByText("Only if Studio Mac told you").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // an admin turns making the notes documents on (ticket 8b, opt-in per workspace)
  "settings-shared-docs": async () => {
    await workspacePage("shared", 1000);
    await waitText("Notes as shared documents");
    await page.getByRole("switch").first().click();
    await page.getByText("Notes as shared documents").first().scrollIntoViewIfNeeded();
    await settle(page);
  },
  // the member list's roles in Members, with Make admin / Make member for a list admin (PR member roles)
  "settings-shared-members": async () => {
    await workspacePage("shared");
    await waitText("Design laptop");
    await page.getByText("Design laptop").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // after Make admin on Design laptop: its pill says Admin, its button Make member
  "settings-shared-promote": async () => {
    await VIEWS["settings-shared-members"]();
    await button("Make admin").first().click();
    await waitText("Make member");
    await page.getByText("Design laptop").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // a member the server has and the list lacks: Not on the list, Add to list and why, no Make admin or Remove
  "settings-shared-unlisted": async () => {
    await workspacePage("shared-unlisted");
    await waitText("Not on the list");
    await page.getByText("Design laptop").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // after Add to list: Design laptop is a member with Make admin and Remove
  "settings-shared-added": async () => {
    await VIEWS["settings-shared-unlisted"]();
    await button("Add to list").first().click();
    await waitText("Make admin");
    await page.getByText("Design laptop").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // a round on Windows left out files Windows cannot name, and a case clash: listed under the workspace (PR W4)
  "settings-shared-names": async () => {
    await workspacePage("shared-windows", 1000);
    await waitText("not synced here");
    await page.getByText("not synced here").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // Organisations and servers (PR servers-page), fixture team: an organisation admin of relay.example.com. The
  // organisation's page opens on People, with what still needs doing on top (PR org-settings-redesign)
  "servers-overview": async () => {
    await serversWindow("team");
    await waitText("Waiting to join");
    await settle(page);
  },
  // the workspace menu grouped by place: On this Mac, then the organisation by its name with who can read on its head
  // and your role per row (PR menu-by-place)
  "workspace-menu-places": async () => {
    await open(page, server.url, { fixture: "team" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await waitText("On this Mac");
    await settle(page);
  },
  // the same with a machine of your own keeping encrypted workspaces (fixture shared)
  "workspace-menu-machine": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await waitText("On this Mac");
    await settle(page);
  },
  // the team's shared Slack bot set up from Relay (PR slack-bot-admin): an admin's Slack bot tab with no bot yet, then
  // one that is connected
  "servers-org-slack": async () => {
    await serversWindow("team");
    await page.getByRole("radio", { name: "Settings" }).click();
    await button("Set up…").click();
    await waitText("Create the app in Slack");
    await settle(page);
  },
  "servers-org-slack-set": async () => {
    await serversWindow("team-slack");
    await page.getByRole("radio", { name: "Settings" }).click();
    await waitText("Team bot connected");
    await settle(page);
  },
  // an organisation admin's Server tab with the server one release behind: its version and Update to (PR org-update)
  "servers-org-update": async () => {
    await serversWindow("team");
    await page.getByRole("radio", { name: "Settings" }).click();
    await waitText("Update to 0.0.4");
    await intoView("Update to 0.0.4");
    await settle(page);
  },
  // the organisation's name edited in place by an organisation admin (PR org-name)
  "servers-org-name-edit": async () => {
    await VIEWS["servers-overview"]();
    await button("Edit").first().click();
    await page.getByLabel("Organisation name").fill("Bluebird Studio Gent");
    await settle(page);
  },
  // an organisation without a name yet (an older server, or nobody named it): the host, the building, Add a name
  "servers-org-unnamed": async () => {
    await serversWindow("team-unnamed");
    await waitText("Add a name");
    await settle(page);
  },
  // the footer's workspace menu, with Organisations and servers… and Add a server… at the bottom
  "servers-menu": async () => {
    await open(page, server.url, { fixture: "team" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await waitText("Add a server…");
    await settle(page);
  },
  // People: one row per account (one turned off) with Add a device, the open invite under Waiting to join
  "servers-people": async () => {
    await VIEWS["servers-overview"]();
    await waitText("kim@example.com");
    await settle(page);
  },
  // New link on the open invite: withdrawn and made again for the same address, the new link to copy on its row
  "servers-people-new-link": async () => {
    await VIEWS["servers-people"]();
    await button("New link").first().click();
    await button("Copy link").first().waitFor();
    await settle(page);
  },
  // Add a device on an account that is there (PR device-link, sheet in org-settings-redesign): the link to send, how
  // to open it, and that whoever opens it signs in as that person
  "servers-people-device-link": async () => {
    await VIEWS["servers-people"]();
    const row = page.getByRole("listitem").filter({ hasText: "sam@example.com" });
    await row.getByRole("button", { name: "Add a device" }).click();
    await page.getByRole("dialog").getByText("relay://join?server=relay.example.com").waitFor();
    await settle(page);
  },
  // Invite people: a new address and an existing account, two workspaces
  "servers-invite": async () => {
    await VIEWS["servers-people"]();
    await button("Invite people").click();
    await page.getByLabel("Email addresses").fill("nina@example.com, sam@example.com");
    await page.getByRole("checkbox", { name: "Handbook", exact: true }).check();
    await page.getByRole("checkbox", { name: "Research", exact: true }).check();
    await waitText("What they get");
    await settle(page);
  },
  // and created: the link for the new address, the existing account added
  "servers-invited": async () => {
    await VIEWS["servers-invite"]();
    await button("Create 1 invite link").click();
    await waitText("Existing account: added");
    await settle(page);
  },
  // Workspaces: one row per workspace with who is in it, its only admin, your role and whether it syncs here
  "servers-org-workspaces": async () => {
    await VIEWS["servers-overview"]();
    await page.getByRole("radio", { name: "Workspaces" }).click();
    await waitText("you're not in it");
    await settle(page);
  },
  // and New workspace… open
  "servers-workspaces": async () => {
    await VIEWS["servers-overview"]();
    await page.getByRole("radio", { name: "Workspaces" }).click();
    await button("New workspace…").click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Proposals");
    await page.getByRole("radio", { name: /Without history/ }).click();
    await intoView("Create workspace");
  },
  // a workspace synced here: its page (members, history, sync, leave)
  "servers-workspace": async () => {
    await VIEWS["servers-overview"]();
    await page.getByRole("radio", { name: "Workspaces" }).click();
    await button("Open Handbook").click();
    await waitText("sam@example.com");
    await settle(page);
  },
  // a workspace the organisation admin is not in: its members, add an address
  "servers-org-workspace": async () => {
    await VIEWS["servers-overview"]();
    await page.getByRole("radio", { name: "Workspaces" }).click();
    await button("Open Finance").click();
    await waitText("you manage it as organisation admin");
    await settle(page);
  },
  // Settings: how people add a new device, Slack, the server with its folded rows, signing out (PR org-settings-redesign)
  "servers-org-settings": async () => {
    await page.setViewportSize({ width: 1440, height: 1100 });
    await serversWindow("team");
    await page.getByRole("radio", { name: "Settings" }).click();
    await waitText("How people add a new device");
    await settle(page);
  },
  // Sign in with Microsoft picked: the steps in the admin center, the fields, what the server needs
  "servers-signin": async () => {
    await page.setViewportSize({ width: 1440, height: 1100 });
    await serversWindow("team");
    await page.getByRole("radio", { name: "Settings" }).click();
    await page.getByRole("radio", { name: /Sign in with Microsoft/ }).click();
    await page.getByLabel("Tenant ID").fill("11111111-2222-3333-4444-555555555555");
    await waitText("the account is tied to that Entra user");
    await settle(page);
  },
  // Server: the version, then Backups and Technical details folded open (what whoever runs the box does there)
  "servers-server": async () => {
    await page.setViewportSize({ width: 1440, height: 1600 });
    await serversWindow("team");
    await page.getByRole("radio", { name: "Settings" }).click();
    await button("How").click();
    await button("Show").click();
    await waitText("What the server keeps");
    await settle(page);
  },
  // fixture team-member: a member's page without tabs, this Mac and how to add a device, their workspaces
  "servers-member": async () => {
    await serversWindow("team-member");
    await waitText("Your workspaces");
    await settle(page);
  },
  // Add or join: a link pasted first, then a machine of your own or a server for a team, with the trade-offs
  "servers-add": async () => {
    await page.setViewportSize({ width: 1440, height: 1100 });
    await serversWindow();
    await button("Add or join").click();
    await waitText("Got a link?");
    await settle(page);
  },
  // A machine of your own, step 2: what it needs and the setup commands, compose as for an organisation server
  "servers-add-own": async () => {
    await VIEWS["servers-add"]();
    await button("Set up…").click();
    await waitText("Kind of machine");
    await settle(page);
  },
  // step 3: a pairing line pasted and recognised, what happens after pairing
  "servers-add-pair": async () => {
    await VIEWS["servers-add-own"]();
    await button("I have the line").click();
    await page
      .locator("#own-line")
      .fill(`relay://join?server=192.168.1.3:47800&fp=${"7c2e41a09b85d3f6".padEnd(64, "0")}&code=${"c".repeat(32)}`);
    await page.locator("#own-name").fill("Office box");
    await waitText("A pairing line for a machine of your own");
    await settle(page);
  },
  // A server for a team, on one page: about your team filled in, Copy instructions, the link step below. It stays
  // in the list as being set up
  "servers-add-org": async () => {
    await VIEWS["servers-add"]();
    await page.getByRole("button", { name: "Set up…", exact: true }).last().click();
    await page.getByLabel("Server address").fill("relay.example.com");
    await page.getByLabel("Your email").fill("alex@example.com");
    await waitText("Copy instructions");
    await settle(page);
  },
  // Show the commands: where the Macs are, then the commands for the box, filled in
  "servers-add-org-install": async () => {
    await page.setViewportSize({ width: 1440, height: 1500 });
    await VIEWS["servers-add-org"]();
    await button("Show the commands").click();
    await page.getByLabel("Where the Macs are").fill("192.168.1.0/24");
    await waitText("Make it a team server");
    await settle(page);
  },
  // step 3: the link it printed, and when it does not connect unfolded
  "servers-add-org-connect": async () => {
    await VIEWS["servers-add-org"]();
    await page
      .getByLabel("Link to the team server")
      .fill(
        `relay://join?server=relay.example.com:47800&team&fp=${"7ea3".padEnd(64, "b")}&invite=${"1".repeat(16)}&code=${"c".repeat(64)}`,
      );
    await page.getByText("When it does not connect").click();
    await waitText("Certificate does not match");
    await button("Check this server").click();
    await page.getByLabel("Organisation name").and(page.locator('[value="Bluebird Studio"]')).waitFor();
    await settle(page);
  },
  // Join: an organisation's invite pasted under Got a link?, what it is and who can read before Log in
  "servers-join": async () => {
    await VIEWS["servers-add"]();
    await page
      .locator("#join-line")
      .fill(
        `relay://join?server=relay.example.com:47800&team&fp=${"7ea3".padEnd(64, "b")}&invite=${"1".repeat(16)}&code=${"c".repeat(64)}`,
      );
    await waitText("Invite to an organisation");
    await settle(page);
  },
  // Join after Check this server: the address and certificate first, the name the server gives itself second
  "servers-join-checked": async () => {
    await VIEWS["servers-join"]();
    await button("Check this server").click();
    await waitText("calls itself Bluebird Studio");
    await settle(page);
  },
  // a server that calls itself like an organisation this Mac is in (another certificate): said before Log in
  "servers-join-clash": async () => {
    await page.setViewportSize({ width: 1440, height: 1100 });
    await serversWindow("team");
    await button("Add or join").last().click();
    await page
      .locator("#join-line")
      .fill(
        `relay://join?server=relay.example.net:47800&team&fp=${"9c1d".padEnd(64, "e")}&invite=${"1".repeat(16)}&code=${"c".repeat(64)}`,
      );
    await button("Check this server").click();
    await waitText("is also called Bluebird Studio");
    await settle(page);
  },
  // This Mac: the shared workspaces it joined with a link, and the one switch to use it from elsewhere
  "servers-mac": async () => {
    await serversItem("shared-member", "This Mac");
    await waitText("Use this Mac from elsewhere");
  },
  // a machine of your own: online, its mirror, GitHub and repos, the workspaces it keeps
  "servers-machine": async () => {
    await machinePage("github", 1300);
    await waitText("Connected as octo-demo");
  },
  // Claude Code on a machine of your own: its version under Keep it up to date, Update Claude Code, then what it did
  "servers-machine-claude": async () => {
    await machinePage("github", 1300);
    await waitText("Claude Code 2.1.3");
    await button("Update Claude Code").click();
    await waitText("Claude Code updated to 2.1.4");
    await settle(page);
  },
  // the Claude login on a machine: signed out, then Sign in… shows the link and the field for the code (PR claude-login)
  "servers-machine-claude-login": async () => {
    await machinePage("github", 1300);
    await waitText("Not signed in");
    await button("Sign in…").click();
    await waitText("Open in browser");
    await page.getByLabel("Code from the sign-in page").fill("good-code");
    await settle(page);
  },
  // Codex on the same machine: installed from here, without its sandbox there, then Sign in… shows the code to enter
  "servers-machine-codex-login": async () => {
    await machinePage("github", 1500);
    await waitText("Codex is not installed there");
    await button("Install Codex").click();
    await waitText("Codex 0.179.0 installed");
    await waitText("ChatGPT login");
    await page.getByRole("button", { name: "Sign in…", exact: true }).locator("visible=true").last().click();
    await waitText("HRNS-12345");
    await settle(page, 0);
  },
  // and once the code was entered on ChatGPT's page
  "servers-machine-codex-signed-in": async () => {
    await VIEWS["servers-machine-codex-login"]();
    await waitText("Signed in", 10000);
    await settle(page);
  },
  // and once the code went back: signed in as whom
  "servers-machine-claude-signed-in": async () => {
    await VIEWS["servers-machine-claude-login"]();
    await button("Finish sign-in").click();
    await waitText("Signed in as alex@example.com");
    await settle(page);
  },
  // the same on an organisation admin's Settings tab, in the Server card
  "servers-org-claude": async () => {
    await serversWindow("team");
    await page.setViewportSize({ width: 1440, height: 1100 });
    await page.getByRole("radio", { name: "Settings" }).click();
    await button("Update Claude Code").click();
    await waitText("Claude Code updated to 2.1.4");
    await settle(page);
  },
  // the same page with Technical details unfolded: the addresses, port and full fingerprint (PR servers-redesign)
  "servers-machine-technical": async () => {
    await machinePage("github", 1700);
    await button("Show").click();
    await page.getByText(/^Port \d+/).scrollIntoViewIfNeeded();
    await settle(page);
  },
  // a machine of your own that speaks an older protocol: the compose update for its folder (PR add-server, one route)
  "servers-machine-outdated": async () => {
    await machinePage("machines");
    await waitText("docker compose pull");
  },
  // A machine of your own on Unraid: the compose commands with Unraid's folder
  "servers-add-own-unraid": async () => {
    await VIEWS["servers-add-own"]();
    await page.getByRole("radio", { name: "Unraid", exact: true }).click();
    await waitText("/mnt/user/appdata/relay-server");
    await settle(page);
  },
  // Settings: Servers is the last page, Agents points there for machines
  "settings-servers-row": async () => {
    await settingsPage("Agents", undefined, "machines");
    await waitText("Machines are managed under Servers.");
  },
  "settings-shared-vaults": async () => {
    await workspacePage("shared", 1600);
    await waitText("Put them back");
    await waitText("Design laptop");
    await button("Invite…").click();
    await button("Create link").click();
    await waitText("Single use, valid until");
    await button("Show recovery key").click();
    await waitText("Keep this key in your password manager");
    await intoView("Folder");
  },
  // New workspace on this machine… under Team server, filled in and created: the form closes, the new workspace's page
  // opens on its recovery key
  "settings-shared-new": async () => {
    await serversItem("shared", "Team server");
    await page.evaluate(() => (window.__harness.pickFolder = "/Users/me/Shared/Launch"));
    await button("New workspace on this machine…").click();
    await page.locator("#shared-name").fill("Launch");
    await page
      .locator("div.justify-between", { has: page.getByText("Folder", { exact: true }) })
      .getByTitle("Choose…")
      .click();
    await button("Create").click();
    await waitText("Keep this key in your password manager");
    await intoView("Keep this key in your password manager");
  },
  // a member's This Mac on Organisations and servers: no machine, the workspace they joined with a link
  "settings-shared-member": async () => {
    await serversItem("shared-member", "This Mac");
    await waitText("Join a workspace with a link…");
    await settle(page);
  },
  // fixture shared-keeper: that member, made admin on the server, opens the workspace's page: the server shows under
  // Machines, for workspaces only, with an Update button and no Forget, and on Workspaces with no New workspace
  "settings-shared-keeper": async () => {
    await workspacePage("shared-keeper", 1300);
    await waitText("Put them back");
    await page
      .getByRole("navigation", { name: "Organisations and servers" })
      .getByRole("button", { name: /^192\.168\.1\.2/ })
      .click();
    await waitText("You keep this server");
    await waitText("Update to");
    await intoView("You keep this server");
  },
  // a workspaces-only server this Mac is a workspace admin of, made an organisation in place (PR org-convert): the
  // offer on its page, then the form with the other devices' addresses
  "servers-machine-convert": async () => {
    await serversItem("shared-convert", "192.168.1.2", 1300);
    await waitText("Make it an organisation…");
    await intoView("Make it an organisation…");
  },
  "servers-machine-convert-form": async () => {
    await VIEWS["servers-machine-convert"]();
    await button("Make it an organisation…").click();
    await waitText("The other devices on this server");
    await page.getByLabel("Organisation name").fill("Northwind Studio");
    await page.getByLabel("Your email address (organisation admin)").fill("ann@northwind.example");
    await page.getByLabel("Email address for Studio Mac").fill("sam@northwind.example");
    await page.getByLabel("Email address for Design laptop").fill("dee@northwind.example");
    await page.getByLabel("The server keeps the workspaces' keys from now on").check();
    await intoView("The other devices on this server");
  },
  // Relay opened by an invite link: Organisations and servers › Join in the settings window, the link in it and recognised
  "settings-shared-join": async () => {
    await page.setViewportSize({ width: 1440, height: 1000 });
    // the main window saw the link and opened the settings window on Organisations and servers › Join
    await open(page, server.url, { path: "/settings.html", fixture: "shared-invite", tab: "servers:join" });
    await waitText("Invite to an encrypted workspace");
    await settle(page);
  },
  // the other vault folders under General: a path, Remove, and the project shown under another name (the main vault
  // has one)
  "settings-other-vaults": async () => {
    await settingsPage("Vault", undefined, "shared");
    await intoView("Other folders");
  },
  // the side vault's and the workspace's projects in the sidebar, in their own context (found by the search)
  "sidebar-shared": async () => {
    await open(page, server.url, { fixture: "shared" });
    // the side vault shown (Ctrl-2); a project shows once it has conversations, the search finds both of its own
    await page.keyboard.press("Control+Digit2");
    await page.getByPlaceholder("Search in Side vault").fill("h");
    await waitText("Team Handbook");
    await page.getByText("Hiring 2027", { exact: true }).scrollIntoViewIfNeeded();
  },
  // the footer's workspace menu: Personal, the side vault and the workspace Northwind, with the three actions (PR workspace-switcher)
  // the menu says which shared workspace's live channel is connected: Northwind "team · live"
  "workspace-menu-live": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await waitText("team · live");
  },
  "workspace-menu": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await waitText("Open a folder as workspace…");
  },
  // Northwind picked there: the footer, the search and a new general conversation follow it (PR workspace-switcher)
  "workspace-switched": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await page.getByRole("menuitemradio", { name: /Northwind/ }).click();
    await page.evaluate(() => window.__harness.emit("menu", "new-general"));
    await settle(page);
  },
  // the sidebar's Chats tab, next to Pages, with the conversations of the workspace counted (PR workspace-pages)
  "chats-tab": async () => {
    await open(page, server.url);
    await page.getByRole("tab", { name: /^Chats/ }).waitFor();
  },
  // the Pages tab: Recent from the conversations' reads, the contexts with their projects, the folders (PR workspace-pages)
  // Files off (the app's default): the sidebar is Chats only, no tab row (experimental switch)
  "sidebar-files-off": async () => {
    await open(page, server.url, { fixture: "files-off" });
    await waitText("GENERAL");
    await settle(page);
  },
  // Files on: the Chats and Pages tabs under the search
  "sidebar-files-on": async () => {
    await open(page, server.url);
    await page.getByRole("tab", { name: /^Chats/ }).waitFor();
    await settle(page);
  },
  // Settings › General, the Experimental section at the bottom with the Files switch off
  "settings-experimental": async () => {
    await settingsPage("Labs", undefined, "files-off");
  },
  "pages-tab": async () => {
    await open(page, server.url);
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await waitText("Folders");
    await settle(page);
  },
  // the admin's Pages tab: the notes the vault runs on (CLAUDE.md, rules, templates) under System, unfolded
  "pages-system": async () => {
    await VIEWS["pages-tab"]();
    await page.locator('[data-section="pages:system"] [role="button"]').first().click();
    await page.locator('[data-folder="Resources"]').last().click();
    await page.locator('[data-page="CLAUDE.md"]').scrollIntoViewIfNeeded();
    await settle(page);
  },
  // a member's Pages tab of the shared workspace: no System section, its CLAUDE.md nowhere; the tree by type, without
  // Show files, which is an admin's (issue 420)
  "pages-system-member": async () => {
    await open(page, server.url, { fixture: "shared-member" });
    await page.keyboard.press("Control+Digit3");
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await waitText("Today's note");
    if (await page.locator("[data-show-files]").count()) throw new Error("a member sees Show files");
    await settle(page);
  },
  // a page open in Personal, its bar naming Personal (fixture shared, workspaces kept apart)
  "workspace-page": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').first().click();
    await page.locator(".cm-content").waitFor();
    await settle(page);
  },
  // ⌃2 from there: the side vault shows Today, Personal's page is put away until ⌃1
  "workspace-switched": async () => {
    await VIEWS["workspace-page"]();
    await page.keyboard.press("Control+Digit2");
    await page.getByRole("button", { name: "Switch workspace: Side vault" }).waitFor();
    await settle(page);
  },
  // the Pages tab's right-click menu on a page: rename, move, duplicate, reveal, copy path, delete (ticket 5)
  "pages-context-menu": async () => {
    await VIEWS["pages-expanded"]();
    await page
      .locator('[data-page="Contexts/Agency/Projects/Beacon Billing/Documents/Billing Spec.md"]')
      .click({ button: "right" });
    await waitText("Move to…");
    await settle(page);
  },
  // the Pages tab's right-click menu on a project: move or copy it to another workspace, as on the Chats tab
  "pages-project-menu": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Beacon Billing"]').first().click({ button: "right" });
    await waitText("Move to workspace");
    await settle(page);
  },
  // and from there the same dialog as on the Chats tab
  "pages-project-migrate": async () => {
    await VIEWS["pages-project-menu"]();
    await page.getByRole("button", { name: "Side vault" }).first().click();
    await waitText("1 linked repo");
    await settle(page);
  },
  // New page from the Folders heading: the name field with Untitled selected
  "pages-new-page": async () => {
    await open(page, server.url);
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.getByText("Folders", { exact: true }).click({ button: "right" });
    await page.getByRole("button", { name: "New page" }).click();
    await waitText("Name");
    await settle(page);
  },
  // a rename that would change links says how many before it goes
  "pages-rename-confirm": async () => {
    await VIEWS["pages-expanded"]();
    await page
      .locator('[data-page="Contexts/Agency/Projects/Beacon Billing/Documents/Billing Spec.md"]')
      .click({ button: "right" });
    await page.getByRole("button", { name: "Rename…" }).click();
    await page.getByRole("dialog").locator("input").fill("Billing Rules");
    await waitText("Update 3 links in 2 notes");
    await settle(page);
  },
  // Delete in a shared workspace asks first and says it deletes for every member (review of #304)
  "pages-delete-confirm-shared": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await page.getByRole("menuitemradio", { name: /Northwind/ }).click();
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-folder="Clients"]').click({ button: "right" });
    await page.getByRole("button", { name: "Delete" }).click();
    await waitText("deletes it for every member");
    await settle(page);
  },
  // a page put in the trash: gone from the tree, Undo in the bar
  "pages-trash-undo": async () => {
    await VIEWS["pages-expanded"]();
    await page
      .locator('[data-page="Contexts/Agency/Projects/Beacon Billing/Documents/Billing Spec.md"]')
      .click({ button: "right" });
    await page.getByRole("button", { name: "Delete" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
    await waitText("Billing Spec is in the trash");
    await settle(page);
  },
  // contexts and projects from the Pages tab: New context on the Folders heading
  "pages-top-menu": async () => {
    await VIEWS["pages-tab"]();
    await page.getByText("Folders", { exact: true }).click({ button: "right" });
    await waitText("New context");
    await settle(page);
  },
  // a new context shows at once, without projects, with New project under it
  "pages-new-context": async () => {
    await VIEWS["pages-top-menu"]();
    await page.getByRole("button", { name: "New context" }).click();
    await page.getByRole("dialog").locator("input").fill("Home");
    await page.getByRole("dialog").getByRole("button", { name: "Create" }).click();
    await page.getByRole("dialog").waitFor({ state: "detached" });
    await waitText("New project");
    await settle(page);
  },
  // the right-click menu on a context heading: New project, a page or folder in its folder, reveal, copy path
  "pages-context-head-menu": async () => {
    await VIEWS["pages-tab"]();
    await page
      .locator('[role="button"]', { hasText: /^Agency$/ })
      .first()
      .click({ button: "right" });
    await waitText("New project");
    await settle(page);
  },
  // New project: name, the types the workspace has templates for, and the state
  "pages-new-project": async () => {
    await VIEWS["pages-context-head-menu"]();
    await page.getByRole("button", { name: "New project" }).click();
    await page.getByRole("dialog").locator("input").fill("Harbor App");
    await page.waitForFunction(() => document.querySelector("[role=dialog] select")?.value === "Product");
    await settle(page);
  },
  // the right-click menu on a project with one workspace: a page or folder in it, open, chat, its state, delete
  "pages-project-state-menu": async () => {
    await VIEWS["pages-tab"]();
    await page.locator('[data-project="Beacon Billing"]').first().click({ button: "right" });
    await waitText("Delete project…");
    await settle(page);
  },
  // Delete project asks first, with how many pages go
  "pages-delete-project": async () => {
    await VIEWS["pages-project-state-menu"]();
    await page.getByRole("button", { name: "Delete project…" }).click();
    await waitText("its conversations stay");
    await settle(page);
  },
  // the Chats tab's context heading: New project and New context, also with Files off
  "chats-context-menu": async () => {
    await open(page, server.url, { fixture: "files-off" });
    await page
      .locator('[role="button"]', { hasText: /^AGENCY/ })
      .first()
      .click({ button: "right" });
    await waitText("New context");
    await settle(page);
  },
  // the vault check from the workspace menu (issue 425): one list grouped by kind, health first, each group with its
  // count, its action and its first three entries; Repair per row and Repair all
  "vault-check": async () => {
    await open(page, server.url);
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await page.getByRole("button", { name: "Check workspace…" }).click();
    await waitText("Repair all (8)");
    await page.locator("[data-kind=context_mismatch] summary").click();
    await settle(page);
  },
  // on Windows without Git Bash, jq and Python: the check lists them under Missing on this computer (PR W4)
  "vault-check-windows": async () => {
    await open(page, server.url, { fixture: "windows" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await page.getByRole("button", { name: "Check workspace…" }).click();
    await waitText("Missing on this computer");
    await page.locator("[data-kind=missing_tool]").scrollIntoViewIfNeeded();
    await settle(page);
  },
  "vault-check-dark": async () => {
    await open(page, server.url, { fixture: "dark" });
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await page.getByRole("button", { name: "Check workspace…" }).click();
    await waitText("Repair all (8)");
    await settle(page);
  },
  // Tidy structure (PR 365): the notes outside their home, and the dry run sheet over the check
  "vault-check-tidy": async () => {
    await VIEWS["vault-check"]();
    await page.getByRole("button", { name: "Tidy structure" }).click();
    await waitText("Dry run");
    await waitText("one Undo");
    await settle(page);
  },
  "vault-check-tidy-dark": async () => {
    await VIEWS["vault-check-dark"]();
    await page.getByRole("button", { name: "Tidy structure" }).click();
    await waitText("one Undo");
    await settle(page);
  },
  // after Apply: the finding is gone, one Undo on offer
  "vault-check-tidy-applied": async () => {
    await VIEWS["vault-check-tidy"]();
    await page.getByRole("button", { name: /^Apply \d+ moves$/ }).click();
    await waitText("moved to their home");
    if (await page.locator("[data-kind=outside_home]").count()) throw new Error("the finding stays after Apply");
    await settle(page);
  },
  // the garden's groups further down the same list (PR 374, K10): Review expands broken links in place
  "vault-check-garden": async () => {
    await VIEWS["vault-check"]();
    await page.locator("[data-kind=broken_link]").getByRole("button", { name: "Review" }).click();
    await page.locator("[data-kind=no_type]").scrollIntoViewIfNeeded();
    await waitText("Unlinked notes");
    await settle(page);
  },
  "vault-check-garden-dark": async () => {
    await VIEWS["vault-check-dark"]();
    await page.locator("[data-kind=no_type]").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // Ask Claude to fix properties: the same dry run sheet, one filled button
  "vault-check-garden-ask": async () => {
    await VIEWS["vault-check"]();
    await page.getByRole("button", { name: "Ask Claude to fix properties" }).click();
    await waitText("Dry run");
    await settle(page);
  },
  // Move to trash: the dry run of the unused attachments
  "vault-check-garden-trash": async () => {
    await VIEWS["vault-check"]();
    await page.getByRole("button", { name: "Move to trash" }).click();
    await waitText("one Undo");
    await settle(page);
  },
  // Repair all: every change with its old and new value, nothing written yet
  "vault-check-repair": async () => {
    await VIEWS["vault-check"]();
    await page.getByRole("button", { name: "Repair all (8)" }).click();
    await waitText("context: ");
    await settle(page);
  },
  // after it is applied: what needs a person stays, one Undo on offer
  "vault-check-repaired": async () => {
    await VIEWS["vault-check-repair"]();
    await page.getByRole("button", { name: "Apply repair" }).click();
    await waitText("Repaired 8 findings");
    await settle(page);
  },
  // a member of a shared workspace sees the findings, not Repair, Tidy structure or Move to trash
  "vault-check-member": async (fixture = "shared-member") => {
    await open(page, server.url, { fixture });
    await page.keyboard.press("Control+Digit3");
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.getByText("Folders", { exact: true }).click({ button: "right" });
    await page.getByRole("button", { name: "Check workspace…" }).click();
    await waitText("Only an admin of this workspace can repair it.");
    await waitText("Only an admin can tidy the structure");
    await waitText("Only an admin can move files to the trash");
    for (const name of ["Tidy structure", "Repair", /^Repair all/])
      if (await page.getByRole("button", { name, exact: true }).count()) throw new Error(`a member sees ${name}`);
    await settle(page);
  },
  "vault-check-member-dark": () => VIEWS["vault-check-member"]("shared-member-dark"),
  // a project unfolded to its folder, its note open in the drawer, and a top folder unfolded (PR workspace-pages)
  "pages-expanded": async () => {
    await open(page, server.url);
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Beacon Billing"]').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Beacon Billing/Documents"]').click();
    await page.locator('[data-folder="Resources"]').click();
    await waitText("Billing Spec");
    await settle(page);
  },
  // the side vault's Pages: its notes, opened by their absolute path (PR workspace-pages)
  "pages-shared": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.keyboard.press("Control+Digit2");
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-folder="Contexts"]').click();
    await page.locator('[data-folder="Contexts/Team"]').click();
    await page.locator('[data-folder="Contexts/Team/Projects"]').click();
    await page.locator('[data-page="Contexts/Team/Projects/Team Handbook.md"]').click();
    await settle(page);
  },
  // a shared document's page with two other members on it: their cursors with their names, their avatars in the bar,
  // a line one of them typed, and a line typed here (ticket 9)
  "page-co-editing": async (fixture = "shared-live") => {
    await open(page, server.url, { fixture });
    await page.keyboard.press("Control+Digit2");
    await page.getByRole("tab", { name: /^Pages/ }).click();
    for (const folder of ["Contexts", "Contexts/Team", "Contexts/Team/Projects"])
      await page.locator(`[data-folder="${folder}"]`).click();
    await page.locator('[data-page="Contexts/Team/Projects/Team Handbook.md"]').click();
    await waitText("Stand van zaken");
    await page.waitForFunction(() => window.__harness.liveText().length > 0, null, { timeout: 4000 });
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("Typed on this Mac.");
    await page.evaluate(() => {
      window.__harness.peerType("- [ ] Second open loop", "\n- [ ] A third loop, typed by Jonas");
      window.__harness.peerCursor("a1b2c3d4e5f6a7b8", "Jonas Peeters", "typed by Jonas");
      window.__harness.peerCursor("f0e1d2c3b4a59687", "Jeppe", "It links to", 11);
    });
    await waitText("Jonas Peeters");
    await settle(page);
  },
  "page-co-editing-dark": async () => VIEWS["page-co-editing"]("shared-live-dark"),
  // a project's note as a page in the middle column: properties, its conversations, the body (PR page-view)
  "page-view": async () => {
    await open(page, server.url);
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("Ask Claude");
    await waitText("Stand van zaken");
    await settle(page);
  },
  "page-view-dark": async () => {
    await open(page, server.url, { fixture: "dark" });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("Stand van zaken");
    await settle(page);
  },
  // the Pages tab under a project: its folder, then its Collections folder with the notes that point at it (about:,
  // context:, with:) as Meetings, Threads and People that unfold to the newest four, the same notes nowhere else (K1)
  "pages-virtual-groups": async (fixture = "linked") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    const folder = page.locator('[data-collections^="Contexts/Agency/Projects/Northwind Portal"]');
    await folder.locator("[aria-expanded]").first().click();
    await folder.locator('[data-linked-group="meetings"]').click();
    await waitText("Show all 6");
    await page.getByText("Show all 6").scrollIntoViewIfNeeded();
    await settle(page);
  },
  // a context's Collections folder open: Meetings, Documents, People, Projects, Threads with their counts, one unfolded
  "pages-collections-context": async (fixture = "linked") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    const folder = page.locator('[data-collections="ctx:Agency"]');
    await folder.locator("[aria-expanded]").first().click();
    await folder.locator('[data-linked-group="projects"]').click();
    await folder.scrollIntoViewIfNeeded();
    await settle(page);
  },
  "pages-collections-context-dark": async () => VIEWS["pages-collections-context"]("linked-dark"),
  // Recent with the × showing on the hovered row and Clear on the header
  "pages-recent-close": async (fixture = "default") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    const recent = page.locator('[data-section="pages:recent"]');
    await recent.locator("[data-page]").nth(1).hover();
    await settle(page);
  },
  "pages-recent-close-dark": async () => VIEWS["pages-recent-close"]("dark"),
  "pages-virtual-groups-dark": async () => VIEWS["pages-virtual-groups"]("linked-dark"),
  // the Pages tab of a fresh vault (issue 420): no Folders, a project unfolded to its notes by type, one type group
  // open, the typed notes of no context, and Unsorted (no type:) with its Tidy on hover, capped with Show all
  "pages-by-type": async (fixture = "kb-unsorted") => {
    await open(page, server.url, { fixture, typed: true });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Beacon Billing"]').click();
    await page.locator('[data-type-group="Document"]').first().click();
    await page.locator('[data-section="pages:unsorted"] [role="button"]').first().click();
    if (await page.getByText("Folders", { exact: true }).count()) throw new Error("Folders shown by default");
    await page.locator('[data-section="pages:unsorted"] [role="button"]').first().hover();
    await waitText("Show all 13");
    await settle(page);
  },
  "pages-by-type-dark": async () => VIEWS["pages-by-type"]("kb-unsorted-dark"),
  // New page on a project with the files hidden: it asks for a type (the registry's, with a template)
  "pages-by-type-new": async () => {
    await open(page, server.url, { fixture: "kb", typed: true });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Beacon Billing"]').click({ button: "right" });
    await waitText("Meeting");
    await settle(page);
  },
  // Show files brings the Folders back, and the choice holds over a restart (a reload that keeps the UI state)
  "pages-show-files": async () => {
    await open(page, server.url, { fixture: "kb", typed: true, keep: true });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator("[data-show-files]").click();
    await waitText("Folders");
    await settle(page, 400);
    await open(page, server.url, { fixture: "kb", typed: true, keep: true });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await waitText("Folders");
    await page.getByText("Folders", { exact: true }).scrollIntoViewIfNeeded();
    await settle(page);
  },
  // a note's icon: on its row in a type group too (issue 427): Launch checklist's 🚀 under Northwind Portal's Document,
  // and the project row keeps its config picture (its note has no icon:)
  "pages-by-type-icons": async () => {
    await open(page, server.url, { fixture: "kb", typed: true });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"] img').click();
    await page.locator('[data-type-group="Document"]').first().click();
    const launch = page.locator('[data-page$="/Launch checklist.md"]', { hasText: "🚀" }).first();
    await launch.waitFor({ timeout: 4000 });
    if (await page.locator('[data-page$="/Brand notes.md"]', { hasText: "🚀" }).count())
      throw new Error("an icon on a page without");
    await launch.scrollIntoViewIfNeeded();
    await settle(page, 300);
  },
  // Unsorted's Tidy opens the vault check
  "pages-unsorted-tidy": async () => {
    await VIEWS["pages-by-type"]();
    await page.locator('[data-section="pages:unsorted"]').getByRole("button", { name: "Tidy", exact: true }).click();
    await page.getByRole("dialog").first().waitFor();
    await settle(page, 600);
  },
  // a collection (K8, K9): the Meetings of a context as a table with the filter chip, the about: cell open on its
  // listbox; as a board by stage; the Projects board with a card in the air over the lane it sets
  "collection-table": async (fixture = "linked-collections") => {
    await VIEWS["collection-open"](fixture, "meetings");
    await page.getByRole("button", { name: "+ Filter", exact: true }).click();
    await page.getByRole("option", { name: "about" }).click();
    await page.getByRole("combobox", { name: "about" }).fill("Northwind Portal");
    await page.keyboard.press("Enter");
    await waitText("5 match this view");
    await page
      .locator('[role="row"]', { hasText: "2026-10-08 Northwind Portal sync" })
      .locator('[data-cell="about"] div')
      .first()
      .click();
    await waitText("Writes about: in 2026-10-08 Northwind Portal sync.md");
    await settle(page);
  },
  "collection-table-dark": async () => VIEWS["collection-table"]("linked-collections-dark"),
  "collection-board": async (fixture = "linked-collections") => {
    await VIEWS["collection-open"](fixture, "meetings");
    await page.getByRole("tab", { name: "Board" }).click();
    await waitText("Stage is worked out from each note");
    await settle(page);
  },
  "collection-board-dark": async () => VIEWS["collection-board"]("linked-collections-dark"),
  "collection-board-drag": async (fixture = "linked-collections") => {
    await VIEWS["collection-open"](fixture, "projects");
    await page.getByRole("tab", { name: "Board" }).click();
    const card = await page.locator('[data-card$="Atlas Logistics/Atlas Logistics.md"]').boundingBox();
    const lane = await page.locator('[data-lane="Paused"]').boundingBox();
    await page.mouse.move(card.x + 20, card.y + 20);
    await page.mouse.down();
    await page.mouse.move(card.x + 60, card.y + 40, { steps: 3 });
    await page.mouse.move(lane.x + lane.width / 2, lane.y + 40, { steps: 8 });
    await waitText("Drop to set status: Paused");
    await settle(page);
  },
  "collection-board-drag-dark": async () => VIEWS["collection-board-drag"]("linked-collections-dark"),
  // the Meetings as a calendar (issue 423): the month it opens on, today ringed, the undated meeting under the grid; the
  // month before; the week of today, Monday to Sunday
  "collection-calendar": async (fixture = "linked-collections") => {
    await VIEWS["collection-open"](fixture, "meetings");
    await page.getByRole("tab", { name: "Calendar" }).click();
    await waitText("No date (1)");
    await settle(page);
  },
  "collection-calendar-dark": async () => VIEWS["collection-calendar"]("linked-collections-dark"),
  "collection-calendar-prev": async (fixture = "linked-collections") => {
    await VIEWS["collection-calendar"](fixture);
    await page.getByRole("button", { name: "Previous month" }).click();
    await waitText("September 2026");
    await settle(page);
  },
  "collection-calendar-week": async (fixture = "linked-collections") => {
    await VIEWS["collection-calendar"](fixture);
    await page.getByRole("tab", { name: "Week" }).click();
    await page.locator(`section[data-day="2026-09-28"]`).waitFor();
    await settle(page);
  },
  "collection-calendar-week-dark": async () => VIEWS["collection-calendar-week"]("linked-collections-dark"),
  // a meeting clicked in the collection opens its meeting view, and its "…" menu has Open note (PR: collection meeting view)
  "collection-meeting-view": async (fixture = "linked-collections") => {
    await VIEWS["collection-open"](fixture, "meetings");
    await page.getByRole("button", { name: "2026-09-03 Northwind Portal kickoff" }).click();
    await page.getByRole("button", { name: "More" }).click();
    await waitText("Open note");
    await settle(page);
  },
  // a meeting published to Notion: its meeting view's "…" menu has Open in Notion above Open note
  "collection-meeting-notion-menu": async (fixture = "linked-collections") => {
    await VIEWS["collection-open"](fixture, "meetings");
    await page.evaluate(() =>
      window.__harness.setNote(
        "Calendar/Meetings/2026/2026-09-03 Northwind Portal kickoff.md",
        '---\ntype: Meeting\ndate: 2026-09-03\nnotion: "https://www.notion.so/example/Northwind-Portal-kickoff-0123456789abcdef"\n---\n# Northwind Portal kickoff\n\n## Summary\nAgreed the next steps.\n',
      ),
    );
    await page.getByRole("button", { name: "2026-09-03 Northwind Portal kickoff" }).click();
    await page.getByRole("button", { name: "More" }).click();
    await waitText("Open in Notion");
    await settle(page);
  },
  // Open note on a meeting published to Notion: its page shows Open in Notion under the title
  "collection-meeting-notion": async (fixture = "linked-collections") => {
    await VIEWS["collection-meeting-view"](fixture);
    await page.evaluate(() =>
      window.__harness.setNote(
        "Calendar/Meetings/2026/2026-09-03 Northwind Portal kickoff.md",
        '---\ntype: Meeting\ndate: 2026-09-03\nnotion: "https://www.notion.so/example/Northwind-Portal-kickoff-0123456789abcdef"\n---\n# Northwind Portal kickoff\n\n## Summary\nAgreed the next steps.\n',
      ),
    );
    await page.getByRole("button", { name: "Open note" }).click();
    await waitText("Open in Notion");
    await settle(page);
  },
  "collection-open": async (fixture, collection) => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    const folder = page.locator('[data-collections="ctx:Agency"]');
    await folder.locator("[aria-expanded]").first().click();
    const group = folder.locator(`[data-linked-group="${collection}"]`);
    await group.click();
    await group
      .locator("xpath=..")
      .getByText(/^Show all \d+$/)
      .click();
    await waitText("match this view");
    await settle(page);
  },
  // a project's page with "From links" under its body: meetings, documents, people, open reminders, conversations (K3)
  "project-auto-sections": async (fixture = "linked") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("From links");
    await page.locator("[data-from-links]").scrollIntoViewIfNeeded();
    await settle(page);
  },
  "project-auto-sections-dark": async () => VIEWS["project-auto-sections"]("linked-dark"),
  // views inside a page (issue 421): Obsidian bases as tables, a fenced block of the page's meetings (`this`), an
  // embedded .base file grouped by status, and a block outside the subset that offers Obsidian instead
  "page-views": async (fixture = "linked-views") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("Every meeting about this project");
    await page.locator(".cm-base").first().waitFor();
    await page.locator(".cm-base-unsupported").waitFor();
    await page.locator(".cm-base").first().scrollIntoViewIfNeeded();
    await settle(page);
  },
  "page-views-dark": async () => VIEWS["page-views"]("linked-views-dark"),
  // the rest of that page: the embedded .base grouped by status is a board, the formula block offers Obsidian
  "page-views-board": async (fixture = "linked-views") => {
    await VIEWS["page-views"](fixture);
    await page
      .locator(".cm-base")
      .nth(1)
      .evaluate(el => el.scrollIntoView({ block: "start" }));
    await settle(page);
  },
  // a cell edited in the page's table: the date of a meeting, written into that note; the table re-sorts, the block's
  // text stays as it was
  "page-views-edit": async (fixture = "linked-views") => {
    await VIEWS["page-views"](fixture);
    const cell = page.locator('.cm-base [data-cell="date"]').nth(2);
    await cell.locator("div").first().click();
    await cell.locator("input").fill("2026-10-15");
    await cell.locator("input").press("Enter");
    await waitText("15 Oct");
    await settle(page);
  },
  // / → View on an empty line of the page: a block of the page's meetings, drawn as their table at once
  "page-views-slash": async (fixture = "linked-views") => {
    await VIEWS["page-views"](fixture);
    await page.getByText("Next: confirm the migration window").click();
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await page.keyboard.type("/view");
    await page.waitForFunction(() => document.querySelector(".cm-tooltip-autocomplete li"));
    await settle(page);
    await page.locator(".cm-tooltip-autocomplete li").first().click();
    await page.locator(".cm-base").nth(2).waitFor();
    await page.locator(".cm-base").nth(2).scrollIntoViewIfNeeded();
    await settle(page);
  },
  // files inside a page (K4): a picture with its caption, a PDF card, an audio player and a section of another note, in
  // place of their markdown
  "page-embeds": async (fixture = "embeds") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("Next: confirm the window");
    await page.locator('.cm-embed[data-kind="image"] img').waitFor();
    await page.locator('.cm-embed[data-kind="note"]').waitFor();
    await page.locator(".cm-embed-card img").waitFor();
    await page.locator(".cm-embed").first().scrollIntoViewIfNeeded();
    await settle(page);
  },
  "page-embeds-dark": async () => VIEWS["page-embeds"]("embeds-dark"),
  // the picture selected: its ring, both width handles and the caption with its place and width
  "page-embeds-selected": async (fixture = "embeds") => {
    await VIEWS["page-embeds"](fixture);
    await page.locator('.cm-embed[data-kind="image"] img').click();
    await settle(page);
  },
  "page-embeds-selected-dark": async () => VIEWS["page-embeds-selected"]("embeds-dark"),
  // files from Finder hovering over a line of the page: the insertion line and what dropping does
  "page-embeds-drop": async (fixture = "embeds") => {
    await VIEWS["page-embeds"](fixture);
    const card = await page.locator('.cm-embed[data-kind="pdf"]').boundingBox();
    await page.evaluate(
      ([x, y]) => window.__harness.dropHover(["/Users/me/Downloads/dealer-portal-error.png"], { x, y }),
      [card.x + 40, card.y + 2],
    );
    await settle(page);
  },
  "page-embeds-drop-dark": async () => VIEWS["page-embeds-drop"]("embeds-dark"),
  // a file over 25 MB dropped: refused, the toast says so
  "page-embeds-toolarge": async (fixture = "embeds") => {
    await VIEWS["page-embeds"](fixture);
    await page.evaluate(() => window.__harness.dropPaths(["/Users/me/Downloads/configurator-db-dump.sql.gz"]));
    await waitText("Too large: 25 MB max per file");
    await settle(page);
  },
  "page-embeds-toolarge-dark": async () => VIEWS["page-embeds-toolarge"]("embeds-dark"),
  // a page's history beside it (ticket 10): three sessions, who and when, what made them, lines added and removed
  "page-history": async () => {
    await VIEWS["page-view"]();
    await page.getByRole("button", { name: "History", exact: true }).click();
    await waitText("Ben Lauwers");
    await settle(page);
  },
  // a page's comments beside it (ticket 11): an open thread with a reply, its text marked in the page
  "page-comments": async () => {
    await VIEWS["page-view"]();
    await page.getByRole("button", { name: "Comments", exact: true }).click();
    await waitText("Is this still the first thing to do?");
    await page.getByText("“First open loop”").click();
    await settle(page);
  },
  // ticket 12, in dark: a comment on a team workspace's page, @ listing the members whose name starts with what is typed
  "comment-mention": async () => {
    await open(page, server.url, { fixture: "dark" });
    await page.evaluate(() => window.__harness.teamComments());
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("Stand van zaken");
    await page.getByRole("button", { name: "Comments", exact: true }).click();
    await waitText("Is this still the first thing to do?");
    await page.locator(".cm-content").getByText("Second open loop").dblclick();
    await page.getByRole("button", { name: "Comment", exact: true }).click();
    await page.getByPlaceholder("Add a comment… @ names a member").pressSequentially("Can you check this, @");
    await waitText("@Ben Lauwers");
    await settle(page);
  },
  // ticket 12: the team workspace's Inbox in its menu, a thread that mentions you on top
  "workspace-inbox": async () => {
    await open(page, server.url, { fixture: "shared" });
    await page.evaluate(() => window.__harness.teamComments());
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').first().click();
    await page.getByRole("button", { name: "Comments", exact: true }).click();
    await waitText("Is this still the first thing to do?");
    await page.keyboard.press("Control+Digit3");
    await page.getByRole("button", { name: /^Switch workspace/ }).click();
    await page.getByRole("button", { name: /^Inbox/ }).click();
    await waitText("Ana Vos");
    await settle(page);
  },
  // in dark, the resolved threads unfolded under the open ones
  "page-comments-resolved": async () => {
    await open(page, server.url, { fixture: "dark" });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("Stand van zaken");
    await page.getByRole("button", { name: "Comments", exact: true }).click();
    await page.getByRole("button", { name: "Resolved (1)" }).click();
    await waitText("Which repo is the old one?");
    await settle(page);
  },
  // the oldest version picked: what changed since, green and red, with Restore
  "page-history-diff": async () => {
    await open(page, server.url, { fixture: "dark" });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"]').click();
    await waitText("Stand van zaken");
    await page.getByRole("button", { name: "History", exact: true }).click();
    await page.getByRole("button", { name: /^Ana Vos.*disk/ }).click();
    await waitText("Restore this version");
    await settle(page);
  },
  // the page as an editor (ticket 2): a to-do ticked, a line typed at the end, saved a second later; the cursor's line
  // shows its markdown, the others the live preview
  "page-editor": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-task").first().click();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\n- [ ] Third loop, typed in the page [[Billing Spec]]");
    await page.waitForFunction(() => /Third loop/.test(window.__harness.written() ?? ""), null, { timeout: 4000 });
    await settle(page);
  },
  "page-editor-dark": async () => {
    await VIEWS["page-view-dark"]();
    await settle(page);
  },
  // the page's properties as editable rows (ticket 4), in dark: text, a [[link]], a date, a list, a checkbox
  "page-properties": async () => {
    await VIEWS["page-view-dark"]();
    await page.getByLabel("status", { exact: true }).hover();
    await settle(page);
  },
  // status changed from the header: only that line of the file changes, saved with the body's text
  "page-properties-edit": async () => {
    await VIEWS["page-view"]();
    const status = page.getByLabel("status", { exact: true });
    await status.fill("Blocked");
    await status.press("Enter");
    await page.waitForFunction(() => /\nstatus: Blocked\n/.test(window.__harness.written() ?? ""), null, {
      timeout: 4000,
    });
    await page.getByRole("button", { name: "Remove: laatst" }).click();
    await page.waitForFunction(() => !/laatst:/.test(window.__harness.written() ?? "laatst:"), null, {
      timeout: 4000,
    });
    await settle(page);
  },
  // a property added: a link to a note, written as key: "[[Note]]"
  "page-properties-add": async () => {
    await VIEWS["page-view"]();
    // a Document: its missing fields first (issue 419), any other key under Other…
    await page.getByRole("button", { name: "Add property" }).click();
    await page.getByRole("button", { name: "Other…" }).click();
    await page.getByRole("textbox", { name: "Property name" }).fill("reviewer");
    await page.getByRole("combobox", { name: "Type", exact: true }).selectOption("link");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    const reviewer = page.getByLabel("reviewer", { exact: true });
    await reviewer.fill("Billing Spec");
    await reviewer.press("Enter");
    await page.waitForFunction(() => /reviewer: "\[\[Billing Spec\]\]"/.test(window.__harness.written() ?? ""), null, {
      timeout: 4000,
    });
    await page.getByRole("button", { name: "Add property" }).click();
    await settle(page);
  },
  // the note's type gives its keys their editors (issue 418): as a Project, status is a select of the registry's
  // values, and a value outside them shows as invalid instead of being dropped
  "page-properties-select": async () => {
    await VIEWS["page-view"]();
    const status = page.getByLabel("status", { exact: true });
    await status.fill("Someday");
    await status.press("Enter");
    await page.waitForFunction(() => /\nstatus: Someday\n/.test(window.__harness.written() ?? ""), null, {
      timeout: 4000,
    });
    await page.getByRole("combobox", { name: "Note type" }).selectOption("Project");
    await page.waitForFunction(() => /type: Project\n/.test(window.__harness.written() ?? ""), null, { timeout: 4000 });
    await page.getByRole("combobox", { name: "status", exact: true }).hover();
    await settle(page);
  },
  // typed pages (issue 419): a Meeting's header with its type chip, the breadcrumb Agency › Northwind Portal and the
  // registry's fields, each with its editor; `note` another typed (or untyped) note of fixture kb
  "typed-meeting": async (fixture = "kb", note = "Calendar/Meetings/2026/2026-10-01 Portal kickoff.md") => {
    await open(page, server.url, { fixture, sel: `page:${note}` });
    await page.locator("h1").first().waitFor();
    await settle(page, 400);
  },
  "typed-meeting-dark": async () => VIEWS["typed-meeting"]("kb-dark"),
  // a Meeting without about: shows it as an empty, highlighted slot
  "typed-meeting-missing": async () => {
    await VIEWS["typed-meeting"]("kb", "Calendar/Meetings/2026/2026-09-25 Intro call.md");
    await page.locator('[data-slot="about"][data-missing]').waitFor();
    await settle(page);
  },
  // the with: picker lists only Person notes and ends with Create Person 'Jane Doe'
  "typed-with-picker": async (fixture = "kb") => {
    await VIEWS["typed-meeting"](fixture);
    await page.getByRole("button", { name: "Add: with" }).click();
    await page.getByRole("textbox", { name: "Search" }).fill("Jane Doe");
    await waitText("Create Person ‘Jane Doe’");
    await settle(page);
  },
  "typed-with-picker-dark": async () => VIEWS["typed-with-picker"]("kb-dark"),
  // the picker's Create makes the person beside the context and links it
  "typed-person-created": async () => {
    await VIEWS["typed-with-picker"]();
    await page.getByText("Create Person ‘Jane Doe’").click();
    await page.waitForFunction(() => /- "\[\[Jane Doe\]\]"/.test(window.__harness.written() ?? ""), null, {
      timeout: 4000,
    });
    const made = await page.evaluate(() => window.__harness.calls.find(c => c.cmd === "new_from_template")?.args);
    if (made?.folder !== "Contexts/Agency/People" || made?.title !== "Jane Doe" || made?.context !== "Agency")
      throw new Error(`Jane Doe made with ${JSON.stringify(made)}`);
    await settle(page, 300);
  },
  "typed-person": async (fixture = "kb") => VIEWS["typed-meeting"](fixture, "Contexts/Agency/People/Tom Willems.md"),
  "typed-person-dark": async () => VIEWS["typed-person"]("kb-dark"),
  // a Project's rail groups the meetings that link to it through about:
  "typed-project": async (fixture = "kb") => {
    await VIEWS["typed-meeting"](fixture, "Contexts/Agency/Projects/Northwind Portal/Northwind Portal.md");
    await waitText("Meetings about this project");
    await settle(page);
  },
  "typed-project-dark": async () => VIEWS["typed-project"]("kb-dark"),
  // a note without type: keeps the plain properties list
  "typed-untyped": async (fixture = "kb-sketch") =>
    VIEWS["typed-meeting"](fixture, "Contexts/Agency/Projects/Northwind Portal/Documents/Pricing sketch.md"),
  "typed-untyped-dark": async () => VIEWS["typed-untyped"]("kb-sketch-dark"),
  // page icons and covers (issue 424): a page with its own icon and a cover banner; `note` another page of fixture kb
  "page-icon-cover": async (
    fixture = "kb",
    note = "Contexts/Agency/Projects/Northwind Portal/Documents/Launch checklist.md",
  ) => {
    await VIEWS["typed-meeting"](fixture, note);
    await page.locator("[data-page-cover] img").waitFor();
    await settle(page, 300);
  },
  "page-icon-cover-dark": async () => VIEWS["page-icon-cover"]("kb-dark"),
  // cover: names a missing file: no banner, no error; hovering the header offers Add icon and Add cover (whose Remove drops
  // the key)
  "page-cover-missing": async (fixture = "kb") => {
    await VIEWS["typed-meeting"](fixture, "Contexts/Agency/Projects/Northwind Portal/Documents/Brand notes.md");
    await page.locator("h1").hover();
    await waitText("Add cover");
    if (await page.locator("[data-page-cover]").count()) throw new Error("a banner for a missing cover");
    await settle(page);
  },
  "page-cover-missing-dark": async () => VIEWS["page-cover-missing"]("kb-dark"),
  // a project page without icon: keeps the project's icon; the icon field refuses "ab"
  "page-icon-project": async (fixture = "kb") => {
    await VIEWS["typed-meeting"](fixture, "Contexts/Agency/Projects/Northwind Portal/Northwind Portal.md");
    await page.getByRole("button", { name: "Page icon" }).click();
    await page.getByRole("textbox", { name: "Page icon" }).fill("ab");
    await page.keyboard.press("Enter");
    await waitText("Only one emoji");
    if (/\nicon:/.test((await page.evaluate(() => window.__harness.written())) ?? ""))
      throw new Error("ab was written");
    await settle(page);
  },
  "page-icon-project-dark": async () => VIEWS["page-icon-project"]("kb-dark"),
  // one emoji is written as icon: and wins over the project's icon
  "page-icon-project-set": async () => {
    await VIEWS["page-icon-project"]();
    await page.getByRole("textbox", { name: "Page icon" }).fill("🚀");
    await page.keyboard.press("Enter");
    await page.waitForFunction(() => /\nicon: 🚀\n/.test(window.__harness.written() ?? ""), null, { timeout: 4000 });
    await page.locator("[data-page-icon]", { hasText: "🚀" }).waitFor();
    await settle(page);
  },
  // Remove drops icon: and the file glyph is back
  "page-icon-removed": async () => {
    await VIEWS["page-icon-cover"]();
    await page.getByRole("button", { name: "Page icon" }).click();
    await page.locator("[data-icon-popover]").getByRole("button", { name: "Remove" }).click();
    await page.waitForFunction(() => !/\nicon:/.test(window.__harness.written() ?? "icon:"), null, { timeout: 4000 });
    await page.locator("[data-page-icon] svg").waitFor();
    await settle(page);
  },
  // page icons in the Pages tree (issue 427): Launch checklist's icon: 🚀 in place of the file glyph, the other pages
  // keep it; the Northwind Portal row keeps its config picture (its note has no icon:)
  "pages-tree-icons": async (fixture = "kb") => {
    await open(page, server.url, { fixture });
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"] img').click();
    await page.locator('[data-folder="Contexts/Agency/Projects/Northwind Portal/Documents"]').click();
    const launch = page.locator('[data-page$="/Launch checklist.md"]', { hasText: "🚀" }).first();
    await launch.click();
    if (await page.locator('[data-page$="/Brand notes.md"]', { hasText: "🚀" }).count())
      throw new Error("an icon on a page without");
    await settle(page, 300);
  },
  "pages-tree-icons-dark": async () => VIEWS["pages-tree-icons"]("kb-dark"),
  // an icon set in the project note's header shows on its project row, no restart
  "pages-tree-icon-set": async () => {
    await VIEWS["typed-meeting"]("kb", "Contexts/Agency/Projects/Northwind Portal/Northwind Portal.md");
    await page.getByRole("tab", { name: /^Pages/ }).click();
    await page.locator('[data-project="Northwind Portal"] img').waitFor();
    await page.getByRole("button", { name: "Page icon" }).click();
    await page.getByRole("textbox", { name: "Page icon" }).fill("🧭");
    await page.keyboard.press("Enter");
    await page.locator('[data-project="Northwind Portal"]', { hasText: "🧭" }).waitFor({ timeout: 4000 });
    if (await page.locator('[data-project="Northwind Portal"] img').count())
      throw new Error("the config picture stayed");
    await settle(page, 300);
  },
  // Add cover from a file: copied into the attachments folder, cover: written, the banner above the title
  "page-cover-added": async () => {
    await VIEWS["typed-meeting"]("kb", "Contexts/Agency/People/Tom Willems.md");
    await page.evaluate(() => (window.__harness.pickFiles = ["/Users/sofie/Desktop/Kickoff banner.png"]));
    await page.locator("h1").hover();
    await page.getByRole("button", { name: "Add cover" }).click();
    await page.getByRole("button", { name: "Choose image…" }).click();
    await page.waitForFunction(
      () => /\ncover: "\[\[Kickoff banner\.png\]\]"\n/.test(window.__harness.written() ?? ""),
      null,
      {
        timeout: 4000,
      },
    );
    await page.locator("[data-page-cover] img").waitFor();
    await settle(page);
  },
  // the file changed on disk since the page read it: the save is refused, the bar offers Reload and Keep mine
  "page-editor-changed-on-disk": async () => {
    await VIEWS["page-view"]();
    await page.evaluate(() => window.__harness.changeOnDisk());
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\nMy line");
    await waitText("Keep mine", 4000);
    await settle(page);
  },
  // typing at the end of a page while Claude changes a line above: both land, Claude's line marked for a moment (ticket 6)
  "page-merged-outside": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\nMy line");
    await page.evaluate(() =>
      window.__harness.editOutside("- [ ] Second open loop", "- [ ] Second open loop, moved to Friday"),
    );
    await page.locator(".cm-outside").first().waitFor();
    await settle(page);
  },
  // both sides changed the same line: the bar, nothing merged (ticket 6)
  "page-merge-conflict": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-line", { hasText: "Second open loop" }).click();
    await page.keyboard.press("End");
    await page.keyboard.type(" today");
    await page.evaluate(() =>
      window.__harness.editOutside("- [ ] Second open loop", "- [ ] Second open loop, moved to Friday"),
    );
    await waitText("Keep mine", 4000);
    await settle(page);
  },
  // the / menu on a new line of a page, filtered by "/to" (ticket 3)
  "editor-slash-menu": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\n/");
    await page.waitForFunction(() => document.querySelector(".cm-tooltip-autocomplete li"));
    await settle(page); // past the menu's interactionDelay, when Enter picks instead of breaking the line
  },
  "editor-slash-menu-dark": async () => {
    await VIEWS["page-view-dark"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\n/to");
    await page.waitForFunction(() => document.querySelector(".cm-tooltip-autocomplete li"));
    await settle(page); // past the menu's interactionDelay, when Enter picks instead of breaking the line
  },
  // /me: the registry's typed items (a type with a home and a template) next to the blocks
  "editor-slash-typed": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\n/me");
    await page.locator(".cm-tooltip-autocomplete").waitFor();
    await settle(page);
  },
  // `/meeting Kickoff`: the title typed inline, the one item says what Enter does
  "editor-slash-title": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\n/meeting Kickoff");
    await page.locator(".cm-tooltip-autocomplete").waitFor();
    await settle(page);
  },
  // [[ completes the workspace's notes
  "editor-wikilink-complete": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\nSee [[Nor");
    await page.waitForFunction(() => document.querySelector(".cm-tooltip-autocomplete li"));
    await settle(page); // past the menu's interactionDelay, when Enter picks instead of breaking the line
  },
  // a table from the / menu, filled with Tab; Tab in the last cell adds a row
  "editor-table": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\n\n/table");
    await page.waitForFunction(() => document.querySelector(".cm-tooltip-autocomplete li"));
    // CodeMirror takes Enter as a pick only 75 ms after the list opened, by Date.now, which the harness pins: move it on
    await page.clock.setFixedTime(await page.evaluate(() => Date.now() + 1000));
    await page.keyboard.press("Enter");
    for (const cell of ["Alex", "Build", "Lena", "Review"]) {
      await page.keyboard.type(cell);
      await page.keyboard.press("Tab");
    }
    await page.keyboard.type("Jeppe");
    await settle(page);
  },
  // a block's handle clicked: Turn into, Duplicate, Delete
  "editor-block-handle": async () => {
    await VIEWS["page-view"]();
    await page.locator(".cm-content").click();
    await page.keyboard.press("Meta+End");
    await page.keyboard.type("\n\n## Next steps\nCall the client on Thursday");
    const line = await page.locator(".cm-line", { hasText: "Next steps" }).boundingBox();
    await page.mouse.click(line.x + line.width - 4, line.y - 40); // the cursor off the heading: it shows formatted
    await page.mouse.move(line.x + 20, line.y + line.height / 2);
    await page.locator(".cm-block-handle").click();
    await page.locator(".cm-block-menu").waitFor();
    await settle(page);
  },
  // Ask Claude on the side vault's page: a new conversation in that workspace with the note's path typed in
  "page-ask": async () => {
    await VIEWS["pages-shared"]();
    await waitText("Stand van zaken");
    await page.getByRole("button", { name: "Ask Claude" }).click();
    await page.getByRole("button", { name: "Ask about this page" }).click(); // Ask Claude is a menu since issue 371
    await waitText("New conversation about Team Handbook");
    await settle(page);
  },
  "settings-interface": async () => {
    await settingsPage("General");
    await intoView("Accent");
  },
  "settings-time": async () => {
    await settingsPage("Automation");
    await intoView("Propose the day's time from conversations");
  },
  // Windows (W10): dictation from any app switched on, its keys with Ctrl, no Accessibility to allow
  "settings-voice-windows": async () => {
    await settingsPage("Voice", undefined, "default", "windows");
    for (const id of ["#voicechat", "#voicepaste"]) await page.locator(id).click();
    await settle(page);
  },
  // the same keys in Settings › Shortcuts, with quick capture's Ctrl+Alt+N (W10)
  "settings-shortcuts-windows": async () => {
    await settingsPage("Voice", undefined, "default", "windows");
    for (const id of ["#voicechat", "#voicepaste"]) await page.locator(id).click();
    await click("Shortcuts");
    await intoView("Paste in any app");
  },
  "settings-shortcuts-capture-windows": async () => {
    await settingsPage("Shortcuts", undefined, "default", "windows");
    await intoView("Quick capture");
  },
  // Settings › General › Permissions on Windows: the microphone only, no Accessibility (W7, W10)
  "settings-permissions-windows": async () => {
    await settingsPage("Privacy & access", undefined, "default", "windows");
  },
  // Settings › General › Permissions: the mock has Full Disk Access missing (PR permissions-check)
  "settings-permissions": async () => {
    await settingsPage("Privacy & access");
  },
  "settings-sidebar": async () => {
    await settingsPage("General");
    await intoView("Top items");
    await scrollMain("bottom");
    await settle(page);
  },
  // Settings › Integrations as list + detail (PR #582): the list in four groups with a status line each, the picked one's
  // page on the right: its connection, Agent access (one summary row, a link to Privacy & access), Disconnect
  ...Object.fromEntries(
    ["Productive", "GitHub", "Mail"].map(name => [
      `settings-integration-${name.toLowerCase()}`,
      () => integration(name),
    ]),
  ),
  "settings-integration-mail-experimental": () => integration("Mail", { fixture: "mailexp" }),
  "settings-integration-calendar": () => integration("Calendar", { fixture: "calendar" }),
  // Mail disconnected: it stays in the list as Not connected, its page offers Connect where Disconnect was
  "settings-integration-disconnected": async () => {
    await integration("Mail");
    await button("Disconnect").click();
    await waitText("Connect Mail");
    await settle(page);
  },
  // Privacy & access: one table, a row per tool with a summary and its switch; Trello is not connected
  "settings-access-table": () => accessTable(),
  // the same in dark: Mail's page
  "settings-integration-mail-dark": async () => {
    await integration("Mail", { fixture: "dark" });
    await waitText("Claude Code, Codex only"); // who can read mail, from the agents switched on
  },
  // a tool's row unfolded to its actions, reached from the link on its integration's page
  "settings-access-open": async () => {
    await integration("Productive");
    await click("Change in Privacy & access →");
    await waitText("productive.create_task");
    await page.setViewportSize({ width: 900, height: 1000 });
    await intoView("What agents may do with your tools");
  },
  // Settings › Agents as it opens: the bar with the default agent, the agents on the left (on, then off), the default one picked
  "settings-agents": async () => {
    await settingsPage("Agents");
    await waitText("New conversations use");
  },
  // the same with a machine of your own (and one for workspaces only, left out): "on [This Mac]" in the bar
  "settings-agents-runs-on": async () => {
    await settingsPage("Agents", undefined, "nomirror");
    await waitText("Machines are managed under");
    await page.getByLabel("New conversations run on").selectOption({ label: "Server" });
    await settle(page);
  },
  // Settings › Agents › Claude Code, General tab: no extra accounts yet (the next view has two, the work one active)
  "settings-agent-claude": async () => {
    await settingsPage("Agents");
    await pickAgent("Claude Code");
    await intoView("Add account…");
  },
  // an agent that is off (OpenCode): General is only the card that switches it on
  "settings-agent-off": async () => {
    await settingsPage("Agents");
    await pickAgent("OpenCode");
  },
  "settings-agent-accounts": async () => {
    await settingsPage("Agents", undefined, "accounts");
    await pickAgent("Claude Code");
    await intoView("Switch accounts automatically");
  },
  // Codex's: a conversation stays on its login, so no auto-switch (PR codex-logins)
  "settings-agent-accounts-codex": async () => {
    await settingsPage("Agents", undefined, "accounts");
    await pickAgent("Codex");
    await intoView("A conversation stays on the account");
  },
  // the same, new conversations on the account with the most room: the choice and its hint
  "settings-agent-most-room": async () => {
    await settingsPage("Agents", undefined, "accounts");
    await pickAgent("Claude Code");
    await page.getByLabel("New conversations use").selectOption("most-room");
    await settle(page);
    await intoView("Switch accounts automatically");
  },
  // the board pipeline of a project with a linked board, its Pipeline tab in Settings › Projects
  "settings-pipeline": async () => {
    await projectTab("Pipeline");
    await intoView("Agents at once");
  },
  // the same, its top: the switch, how it picks up, the ticket flow
  "settings-pipeline-top": async () => {
    await projectTab("Pipeline");
    await intoView("Ticket flow");
  },
  // the same: the skill the agent follows per ticket, above plan first
  "settings-pipeline-skill": async () => {
    await projectTab("Pipeline");
    await intoView("Plan first");
  },
  // the same with a skill filled in: Plan first is gone, the skill decides that per ticket
  "settings-pipeline-skill-set": async () => {
    await projectTab("Pipeline");
    await intoView("Skill");
    const field = page.getByPlaceholder("ticket-flow:develop");
    await field.fill("ticket-flow:develop");
    await field.press("Enter");
    await intoView("Checks");
  },
  // the same: the validation before a PR (checks, review, rounds)
  "settings-pipeline-validation": async () => {
    await projectTab("Pipeline");
    await intoView("Rounds");
  },
  // Settings › Plugins with the example plugin (its view found, one tool allowed), and its own page: how the server starts,
  // the secrets (one stored in the keychain) and the tools
  "settings-plugins-list": () => settingsPage("Plugins", undefined, "plugins"),
  "settings-plugin": async () => {
    await settingsPage("Plugins", "Dice", "plugins");
  },
  // the same, scrolled to the tools: the allowed one is listed by name until a test lists them all
  "settings-plugin-tools": async () => {
    await settingsPage("Plugins", "Dice", "plugins");
    await intoView("Switch on the tools");
  },
  // the example plugin's view in the middle column: the frame is up (ui/initialize done) and a roll went through the
  // bridge to the server's tool
  "plugin-view": async () => {
    await open(page, server.url, { fixture: "plugins", sel: "__plugin:example" });
    const view = page.frameLocator("iframe[title=Dice]");
    await view.getByText(/^Ready/).waitFor();
    await view.getByRole("button", { name: "Roll" }).click();
    await view.getByText("Rolled 4 on a d6").waitFor();
    await settle(page);
  },
  "plugin-view-dark": async () => {
    await open(page, server.url, { fixture: "plugins-dark", sel: "__plugin:example" });
    const view = page.frameLocator("iframe[title=Dice]");
    await view.getByText(/^Ready/).waitFor();
    await view.getByRole("button", { name: "Roll" }).click();
    await view.getByText("Rolled 4 on a d6").waitFor();
    await settle(page);
  },
  // a plugin with two views shows a tab per view; picking the second one loads that view in the frame (#189)
  "plugin-view-tabs": async () => {
    await open(page, server.url, { fixture: "plugins", sel: "__plugin:example" });
    await page.getByRole("radio", { name: "History" }).click();
    await page
      .frameLocator("iframe[title=History]")
      .getByText(/^Ready/)
      .waitFor();
    await settle(page);
  },
  // Settings › General › Reminders' agent access: add, done and push default to Runs (#672)
  "settings-reminders-access": async () => {
    await accessTable(1000);
    await click("Reminders");
    await intoView("reminders.push");
  },
  // Privacy & access with Conversations unfolded: what agents may do with the app's own conversations
  "settings-access-conversations": async () => {
    await accessTable(1000);
    await click("Conversations");
    await intoView("conversation.waiting");
  },
  // Privacy & access with Projects unfolded: what agents may do with the workspace's projects
  "settings-access-projects": async () => {
    await accessTable(1000);
    // the row, not the settings page of that name
    await page.locator("button[aria-expanded]").filter({ hasText: "Projects" }).click();
    await intoView("project.set_repos");
  },
  // Privacy & access with Pages unfolded: what agents may do with the workspace's pages
  "settings-access-pages": async () => {
    await accessTable(1500);
    await page.locator("button[aria-expanded]").filter({ hasText: "Pages" }).click();
    await intoView("page.open");
  },
  // Privacy & access with Today unfolded: what agents may do with the user's day
  "settings-access-today": async () => {
    await accessTable(1500);
    await page.locator("button[aria-expanded]").filter({ hasText: "Today" }).click();
    await intoView("today.plan");
  },
  // the same for Meetings
  "settings-access-meetings": async () => {
    await accessTable(1500);
    await page.locator("button[aria-expanded]").filter({ hasText: "Meetings" }).click();
    await intoView("meeting.cancel_recording");
  },
  // the same for Pull requests
  "settings-access-prs": async () => {
    await accessTable(1500);
    await page.locator("button[aria-expanded]").filter({ hasText: "Pull requests" }).click();
    await intoView("pr.merge");
  },
  // the same for Boards and tickets
  "settings-access-boards": async () => {
    await accessTable(1900);
    await page.locator("button[aria-expanded]").filter({ hasText: "Boards and tickets" }).click();
    await intoView("board.start");
  },
  // the vault's git backup under General, after a round that pushed
  "settings-vault-sync": async () => {
    await settingsPage("Vault");
    await intoView("Last sync");
  },
  // the same after a round the remote refused
  "settings-vault-sync-failed": async () => {
    await settingsPage("Vault");
    await page.evaluate(() =>
      window.__harness.emit("vault-sync", {
        at: Math.floor(Date.now() / 1000) - 60,
        ok: false,
        error: "the remote is public, a vault only syncs to a private repository",
        commit: null,
      }),
    );
    await intoView("Last sync");
  },
  "settings-agent-access": async () => {
    await integration("Productive");
    await intoView("Agent access");
  },
  onboarding: async () => {
    await open(page, server.url, { fixture: "onboarding" });
  },
  "onboarding-own": async () => {
    await open(page, server.url, { fixture: "onboarding" });
    await button("I have a vault").click();
  },
  // Start offers the setup interview (Set up with Claude) or Skip
  "onboarding-setup": async () => {
    await open(page, server.url, { fixture: "onboarding" });
    await button("Start").click();
    await waitText("Set up with Claude");
  },
  // Set up with Claude: the starter vault is saved and a general conversation runs the setup skill
  "onboarding-setup-started": async () => {
    await open(page, server.url, { fixture: "onboarding" });
    await button("Start").click();
    await button("Set up with Claude").click();
    await waitText("Run the setup skill.");
  },
  "dark-waiting": async () => {
    await open(page, server.url, { fixture: "dark" });
    await waitText(titles.permission);
  },
  "dark-conversation": async () => {
    await open(page, server.url, { fixture: "dark", sel: keys.long });
    await waitText(markers.longEnd);
  },
  "graphite-waiting": async () => {
    await open(page, server.url, { fixture: "graphite" });
    await waitText(titles.permission);
  },
  "sidebar-icons": async () => {
    await open(page, server.url, { fixture: "icons" });
    await waitText(titles.permission);
  },
  "dark-board": async () => {
    await open(page, server.url, { fixture: "dark" });
    await click("Productive");
    await waitText(markers.card);
  },
  // a meeting being recorded: the bar in Waiting for you, the row above the sidebar's footer (#103)
  "recording-meeting": async () => {
    await open(page, server.url, { fixture: "calendar" });
    await waitText("Daily standup");
    // the Now card's Record (Today's cards are no <section> since the redesign)
    await page.getByRole("button", { name: "Record", exact: true }).first().click();
    await page.evaluate(() => window.__harness.recordingTick(754, 0.35, 0.25));
    await waitText("12:34");
  },
  // the title bar's record button: idle, while it records (red dot, opens the meeting), and the title being renamed
  "titlebar-record": async () => {
    await open(page, server.url, { fixture: "calendar" });
    await waitText("Daily standup");
  },
  "titlebar-record-dark": async () => {
    await open(page, server.url, { fixture: "calendar-dark" });
    await waitText("Daily standup");
  },
  "titlebar-recording": async () => recordFromTitleBar("calendar"),
  "titlebar-recording-dark": async () => recordFromTitleBar("calendar-dark"),
  "recording-rename": async () => {
    await recordFromTitleBar("calendar");
    await page.getByLabel("Rename the meeting").fill("Northwind sync");
  },
  "recording-rename-dark": async () => {
    await recordFromTitleBar("calendar-dark");
    await page.getByLabel("Rename the meeting").fill("Northwind sync");
  },
  // the Meeting view (#363): a meeting from Today with its briefing, one without, and a 1:1 recorded with notes (an
  // action, a decision, a question, a quote) next to the live transcript, in light and dark
  "meeting-briefing": async () => meetingBriefing("calendar", "Daily standup", true),
  // an older, free-form briefing stays plain markdown
  "meeting-briefing-freeform": async () => meetingBriefing("calendar", "Lunch with the accountant"),
  "meeting-briefing-freeform-dark": async () => meetingBriefing("calendar-dark", "Lunch with the accountant"),
  "meeting-briefing-empty": async () => meetingBriefing("calendar", "Sprint review Northwind Portal"),
  "meeting-briefing-empty-dark": async () => meetingBriefing("calendar-dark", "Sprint review Northwind Portal"),
  // the Wrap-up step (#376): the draft summary with next steps and decisions, while it is written, accepted, and failed
  "meeting-wrapup-draft": async () => meetingWrapup("calendar", "ok"),
  "meeting-wrapup-draft-dark": async () => meetingWrapup("calendar-dark", "ok"),
  "meeting-wrapup-generating": async () => meetingWrapup("calendar", "slow"),
  "meeting-wrapup-generating-dark": async () => meetingWrapup("calendar-dark", "slow"),
  "meeting-wrapup-error": async () => meetingWrapup("calendar", "fail"),
  "meeting-wrapup-saved": async () => {
    await meetingWrapup("calendar", "ok");
    await click("Accept");
    await waitText("Saved to note ✓");
    // one decision added to the project's note: it reads "Added ✓", the other is still a click
    await page.getByRole("button", { name: "Add to Northwind Portal note" }).first().click();
    await waitText("Added ✓");
    await page.mouse.move(900, 600);
    await settle(page);
  },
  // the accepted wrap-up of a project linked to a Notion page: Publish to Notion, then Open in Notion (PR notion publish)
  "meeting-wrapup-notion": async () => {
    await meetingWrapup("calendar-notion", "ok");
    await click("Accept");
    await waitText("Saved to note ✓");
    await waitText("Publish to Notion");
    await page.mouse.move(900, 600);
    await settle(page);
    await page.screenshot({ path: `${dir}/meeting-wrapup-notion-before.png` });
    await click("Publish to Notion");
    await waitText("Open in Notion");
    await settle(page);
  },
  // the same wrap-up published, then Update in Notion after an edit (PR notion update page)
  "meeting-wrapup-notion-update": async () => {
    await meetingWrapup("calendar-notion", "ok");
    await click("Accept");
    await waitText("Saved to note ✓");
    await click("Publish to Notion");
    await waitText("Update in Notion");
    await click("Update in Notion");
    await waitText("Updated in Notion");
    await page.mouse.move(900, 600);
    await settle(page);
  },
  "meeting-wrapup-saved-dark": async () => {
    await meetingWrapup("calendar-dark", "ok");
    await click("Accept");
    await waitText("Saved to note ✓");
    // one decision added to the project's note: it reads "Added ✓", the other is still a click
    await page.getByRole("button", { name: "Add to Northwind Portal note" }).first().click();
    await waitText("Added ✓");
    await page.mouse.move(900, 600);
    await settle(page);
  },
  // the follow-up mail (#377): the button once the summary is saved, the mail while it is written, to edit, and saved
  "meeting-followup-cta": async () => meetingFollowup("calendar", "cta"),
  "meeting-followup-cta-dark": async () => meetingFollowup("calendar-dark", "cta"),
  "meeting-followup-generating": async () => meetingFollowup("calendar", "generating"),
  "meeting-followup-composer": async () => meetingFollowup("calendar", "composer"),
  "meeting-followup-composer-dark": async () => meetingFollowup("calendar-dark", "composer"),
  "meeting-followup-saved": async () => meetingFollowup("calendar", "saved"),
  "meeting-followup-saved-dark": async () => meetingFollowup("calendar-dark", "saved"),
  // Today around the meetings (#379): the morning (T1), a meeting within 30 minutes (T2), one being recorded with a
  // wrap-up owed (T3) and a day without meetings, in light and dark
  "today-t1": async () => todayDay("t1", false),
  "today-t1-dark": async () => todayDay("t1", true),
  "today-t2": async () => todayDay("t2", false),
  "today-t2-dark": async () => todayDay("t2", true),
  "today-t3": async () => todayDay("t3", false),
  "today-t3-dark": async () => todayDay("t3", true),
  "today-empty": async () => todayDay("empty", false),
  "today-empty-dark": async () => todayDay("empty", true),
  // Upload recording on a meeting: an audio file picked (the mock's `pickFiles`), then the bar shows it transcribing
  "meeting-upload": async () => {
    await meetingBriefing("calendar", "Daily standup", true);
    await page.evaluate(() => window.__harness.pickFiles.push("/Users/me/Downloads/standup-call.m4a"));
    await click("Upload recording");
    await waitText("transcribing 0%");
  },
  "meeting-live": async () => meetingLive("calendar"),
  // a screenshot pasted into the notes: saved into Attachments/2026, on a line of its own with the time, drawn (PR #687)
  "meeting-live-screenshot": async () => {
    await meetingLive("calendar");
    await page.locator(".notes-editor .cm-line").filter({ hasText: "Wie neemt" }).click();
    await page.keyboard.press("End");
    await page.evaluate(() => {
      const png = Uint8Array.from(
        atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="),
        c => c.charCodeAt(0),
      );
      const data = new DataTransfer();
      data.items.add(new File([png], "image.png", { type: "image/png" }));
      document
        .querySelector(".notes-editor .cm-content")
        .dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    });
    await page.locator('.notes-editor .cm-embed[data-kind="image"]').waitFor({ timeout: 4000 });
    await page.mouse.move(5, 5);
    await settle(page);
  },
  "meeting-briefing-dark": async () => meetingBriefing("calendar-dark", "Daily standup", true),
  "meeting-live-dark": async () => meetingLive("calendar-dark"),
  // the cursor on the first line of the notes: its time stays out of the text
  "meeting-live-cursor": async () => {
    await meetingLive("calendar");
    await page
      .locator(".notes-editor .cm-line")
      .first()
      .click({ position: { x: 400, y: 8 } });
    await page.keyboard.press("Home");
    await page.mouse.move(10, 10);
    await settle(page);
  },
  // a recording an earlier failure kept, offered again after a restart; Transcribe, then the hint while it runs
  "recording-kept-offer": async () => {
    await open(page, server.url, { fixture: "kept-recording" });
    await waitText("was never transcribed");
  },
  "recording-kept": async () => {
    await open(page, server.url, { fixture: "kept-recording" });
    await waitText("was never transcribed");
    await click("Transcribe");
    await waitText("Keep the laptop open");
  },
  // a kept recording transcribed again with a final model set (PR meeting final model): the model and its windows
  "recording-final-pass": async () => {
    await open(page, server.url, { fixture: "kept-recording" });
    await waitText("was never transcribed");
    await click("Transcribe");
    await waitText("Keep the laptop open");
    await page.evaluate(() => window.__harness.saveProgress({ share: 0.4, done: 12, total: 30, model: "cohere-2" }));
    await waitText("Final transcript with Cohere Transcribe 2");
    await settle(page);
  },
  // the bar's close button asks once before it throws the kept recording away; then the bar is gone for good
  "recording-kept-discard": async () => {
    await open(page, server.url, { fixture: "kept-recording" });
    await waitText("was never transcribed");
    await page.getByRole("button", { name: "Throw this recording away" }).click();
    await waitText("Discard");
  },
  "recording-kept-discarded": async () => {
    await open(page, server.url, { fixture: "kept-recording" });
    await waitText("was never transcribed");
    await page.getByRole("button", { name: "Throw this recording away" }).click();
    await click("Discard");
    await page.getByText("was never transcribed").waitFor({ state: "detached" });
    await settle(page);
  },
  // the meeting view's "…": Delete meeting, for one recorded by mistake
  "meeting-delete-menu": async () => {
    await meetingBriefing("calendar", "Daily standup", true);
    await page.getByRole("button", { name: "More", exact: true }).click();
    await waitText("Delete meeting");
  },
  // Delete meeting: the note goes to the workspace's .trash/ and the view goes back to Today
  "meeting-deleted": async () => {
    await meetingBriefing("calendar", "Daily standup", true);
    await page.getByRole("button", { name: "More", exact: true }).click();
    await click("Delete meeting");
    await waitText("Thursday 1 October");
    const trashed = await page.evaluate(() => window.__harness.calls.filter(c => c.cmd === "trash_path").length);
    if (!trashed) throw new Error("no trash_path call");
    await settle(page);
  },
  // a picture and a file attached in one conversation, then on to another: its composer is empty (#626)
  "attached-other-conversation": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(() =>
      window.__harness.dropPaths(["/Users/demo/Pictures/site photo.png", "/Users/demo/Downloads/Q3 report.pdf"]),
    );
    await waitText("Q3 report.pdf");
    await click("Push the portal fix");
    await settle(page, 300);
  },
  // dictation started in a conversation, then on to Reminders: the sidebar's row links back to it (#103)
  // Settings › Voice with Nemotron Unified ASR picked and Live text on (fixture live-text), and the meetings' Tell
  // speakers apart further down (PR #702)
  "settings-voice-live": async () => {
    await settingsPage("Voice", undefined, "live-text");
  },
  "settings-voice-diarize": async () => {
    await settingsPage("Voice", undefined, "live-text");
    await intoView("Tell speakers apart");
  },
  // Settings › Voice redesigned (PR #704), fixture voice-models (a Mac in Dutch): the ways to dictate, Dictation and
  // Meetings side by side, the models on this Mac filtered on Dutch with the English-only ones folded under the table;
  // a window tall enough for the whole page
  "settings-voice-page": async () => {
    await settingsPage("Voice", undefined, "voice-models");
    await page.setViewportSize({ width: 1100, height: 1640 });
    await settle(page);
  },
  "settings-voice-page-dark": async () => {
    await settingsPage("Voice", undefined, "voice-models-dark");
    await page.setViewportSize({ width: 1100, height: 1640 });
    await settle(page);
  },
  // the Dictation card with a model that can't stream: Live text off and disabled, the link to Nemotron Unified ASR
  "settings-voice-live-off": async () => {
    await settingsPage("Voice", undefined, "voice-models");
    await intoView("Switch to Nemotron Unified ASR");
  },
  // the Meetings card with a final model (fixture voice-final): live on Parakeet V3, the final transcript on Cohere
  // Transcribe 2 with its chips and the hint, and the models table marking it
  "settings-voice-final": async () => {
    await settingsPage("Voice", undefined, "voice-final");
    await page.setViewportSize({ width: 1100, height: 1640 });
    await settle(page);
  },
  // a narrow window: the two cards stacked, the table scrolls sideways when it must
  "settings-voice-page-narrow": async () => {
    await settingsPage("Voice", undefined, "voice-models");
    await page.setViewportSize({ width: 820, height: 2100 });
    await settle(page);
  },
  // the composer while it records with live text: the words so far in the field (fixture live-text)
  "composer-live-text": async () => {
    await open(page, server.url, { sel: keys.switchTo, fixture: "live-text" });
    await waitText(markers.switchEnd);
    await page.getByRole("button", { name: /^Dictate/ }).click();
    await page.evaluate(() => window.__harness.dictationLevel(0.4));
    await page.evaluate(() => window.__harness.dictationText("Can you check why the export skips"));
    await settle(page);
  },
  "recording-dictation": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.getByRole("button", { name: /^Dictate/ }).click();
    await page.evaluate(() => window.__harness.dictationLevel(0.4));
    await click("Reminders");
    await waitText("Dictating ·");
  },
  // a folder under a project, made from the project's menu, with a general conversation dragged into it (#254)
  "sidebar-folder": async () => {
    await open(page, server.url);
    const nav = page.locator(".relay-sidebar");
    await nav.locator('[data-kind="proj"]').first().click({ button: "right" });
    await click("New folder");
    await page.getByRole("textbox", { name: "Folder name" }).fill("Quotes");
    await page.keyboard.press("Enter");
    const from = await nav.locator('[data-kind="conv"][data-project=""]').nth(1).boundingBox();
    const to = await nav.locator('[data-kind="folder"]').boundingBox();
    await page.mouse.move(from.x + 20, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(to.x + 40, to.y + to.height / 2, { steps: 10 });
    await page.mouse.up();
    await settle(page);
  },
  // Today after 16:00 with activity in the day's conversations: the "Book today's time" item (Time from sessions)
  "today-time": async () => {
    await page.clock.setFixedTime(Date.parse("2026-10-01T14:30:00Z"));
    await open(page, server.url);
    await waitText("Book today's time");
    await click("Book today's time");
  },
  // switched off in Settings › General: the item goes, and the transcripts are not read for it
  "today-time-off": async () => {
    await page.clock.setFixedTime(Date.parse("2026-10-01T14:30:00Z"));
    await open(page, server.url);
    await waitText("Book today's time");
    await page.evaluate(() => window.__harness.changeSettings({ timeFromSessions: false }));
    await page.waitForFunction(() => !document.body.innerText.includes("Book today's time"));
  },
  // Claude compacting the conversation (the quiet "42% context" under the field, a pulsing line in the conversation),
  // then the line once it is done: the history stays, the context shrinks (#115)
  "conversation-compacting": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      window.__harness.emitAgent(key, { type: "context", used: 168_000 });
      window.__harness.emitAgent(key, { type: "working" });
      window.__harness.emitAgent(key, { type: "compacting" });
    }, keys.switchTo);
    await waitText("Compacting conversation");
    await scrollMain("bottom");
  },
  "conversation-compacted": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      window.__harness.emitAgent(key, { type: "context", used: 168_000 });
      window.__harness.emitAgent(key, { type: "working" });
      window.__harness.emitAgent(key, { type: "compacting" });
      window.__harness.emitAgent(key, { type: "compacted", trigger: "auto", pre_tokens: 168_000, post_tokens: 9_000 });
    }, keys.switchTo);
    await waitText("Conversation compacted automatically");
    await scrollMain("bottom");
  },
  // Claude Code's one-line status after each turn as the subtitle of its conversation in the sidebar; one that asks
  // the user something also gets the "needs you" dot
  "sidebar-turn-summary": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(
      ([done, ask, long]) => {
        const h = window.__harness;
        h.emitAgent(done, {
          type: "turn_summary",
          category: "completed",
          detail: "Fixed the invoice rounding and added a test",
          needs_action: "",
        });
        h.emitAgent(ask, {
          type: "turn_summary",
          category: "blocked",
          detail: "Waiting on which sync strategy to use",
          needs_action: "Pick one-way or two-way sync",
        });
        h.emitAgent(long, {
          type: "turn_summary",
          category: "failed",
          detail: "The balance export failed twice on the staging database, so nothing was changed",
          needs_action: "",
        });
      },
      [keys.switchTo, keys.question, keys.long],
    );
    await waitText("Waiting on which sync strategy to use");
    await page.evaluate(
      key => document.querySelector(`[data-key="${key}"]`)?.scrollIntoView({ block: "center" }),
      keys.question,
    );
  },
  // Claude's guess at the next message after a turn: the empty field's placeholder; Tab takes it into the field
  "conversation-suggestion": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      window.__harness.emitAgent(key, { type: "suggestion", text: "run the tests" });
    }, keys.switchTo);
    await page.waitForSelector('textarea[placeholder="run the tests"]');
    await scrollMain("bottom");
  },
  "conversation-suggestion-taken": async () => {
    await VIEWS["conversation-suggestion"]();
    await page.focus("textarea");
    await page.keyboard.press("Tab");
    await page.waitForFunction(() => document.querySelector("textarea")?.value === "run the tests");
  },
  // a turn with a to-do list (TodoWrite): the checklist above the composer, the timeline line counting the done ones
  "conversation-todos": async () => {
    await open(page, server.url, { sel: keys.switchTo });
    await waitText(markers.switchEnd);
    await page.evaluate(key => {
      const h = window.__harness;
      const todos = [
        { content: "Read the invoice export", status: "completed", activeForm: "Reading the invoice export" },
        { content: "Group the open invoices by client", status: "completed", activeForm: "Grouping the open invoices" },
        { content: "Draft the reminder mails", status: "in_progress", activeForm: "Drafting the reminder mails" },
        { content: "Check the VAT codes", status: "pending", activeForm: "Checking the VAT codes" },
        { content: "Send the summary to Sofie", status: "pending", activeForm: "Sending the summary" },
      ];
      h.emitAgent(key, { type: "working" });
      h.emitAgent(key, { type: "tool_call", id: "toolu_todo", name: "TodoWrite", input: { todos } });
      h.emitAgent(key, { type: "tool_result", id: "toolu_todo", error: false });
    }, keys.switchTo);
    await waitText("Drafting the reminder mails");
    await scrollMain("bottom");
  },
  // the Pages graph, opened from the Pages tab: the workspace's notes coloured by kind
  "pages-graph": async () => {
    await VIEWS["pages-tab"]();
    await page.locator("[data-graph]").click();
    await page.waitForTimeout(5000); // the layout settles
  },
  // conversation glow: the notes conversations read and wrote, lit
  "pages-graph-glow": async () => {
    await VIEWS["pages-graph"]();
    await page.getByRole("button", { name: "Conversation glow" }).click();
    await page.waitForTimeout(3000);
  },
  // a conversation's graph button opens the graph with only its notes lit
  "graph-show-conversation": async () => {
    await open(page, server.url, { sel: keys.long });
    await waitText(markers.longEnd);
    await more("Show in graph");
    await page.waitForTimeout(4000);
  },
  // the pipeline's conversation with its stage strip: the collapsed bar (the default), the strip open with a question, a
  // plan and a failed run as cards in the conversation, paused with a stuck agent and a ticket a person moved on, and
  // after Needs you in the bar: scrolled to the oldest card with its ring (held at its first frame, as a screenshot
  // fast-forwards animations), each also in dark mode
  "pipeline-strip": async (fixture = "pipeline-strip", dark = false) => {
    await open(page, server.url, { fixture: dark ? `${fixture}-dark` : fixture, sel: "c:orch:Northwind Portal" });
    await waitText("Up next");
  },
  "pipeline-strip-open": async (fixture = "pipeline-strip", dark = false) => {
    await VIEWS["pipeline-strip"](fixture, dark);
    await button("Show tickets in flight").click();
    await waitText("Tickets in flight");
    await waitText("CI passed");
    await settle(page, 400);
  },
  "pipeline-strip-paused": async (dark = false) => {
    await VIEWS["pipeline-strip-open"]("pipeline-strip-paused", dark);
  },
  // many tickets that need you: the lane is taller than the strip, its rows keep their height and the strip scrolls
  "pipeline-strip-many": async () => {
    await VIEWS["pipeline-strip-open"]();
    await page.evaluate(() => {
      const lane = document.querySelector('[aria-label="Needs you"]');
      const row = lane.querySelector("button");
      for (let i = 0; i < 10; i++) lane.append(row.cloneNode(true));
    });
  },
  "pipeline-strip-jump": async () => {
    await VIEWS["pipeline-strip"]();
    await button("Needs you: 3. Jump to the oldest open question").click();
    await page.waitForTimeout(700);
    await page.evaluate(() => {
      const card = document.querySelector("[id^=pipe-need-]");
      card.classList.remove("need-ring");
      card.style.boxShadow = "0 0 0 5px color-mix(in srgb, var(--accent) 22%, transparent)";
    });
  },
  // the strip open with two ignored tickets: their lane after Up next, each with Unignore
  "pipeline-strip-ignored": async (dark = false) => {
    await VIEWS["pipeline-strip-open"]("pipeline-strip-ignored", dark);
    await waitText("Ignored");
  },
  "pipeline-strip-ignored-dark": async () => VIEWS["pipeline-strip-ignored"](true),
  "pipeline-strip-dark": async () => VIEWS["pipeline-strip"]("pipeline-strip", true),
  "pipeline-strip-open-dark": async () => VIEWS["pipeline-strip-open"]("pipeline-strip", true),
  "pipeline-strip-paused-dark": async () => VIEWS["pipeline-strip-paused"](true),
  "dark-mail": async () => {
    await open(page, server.url, { fixture: "dark" });
    await click("Mail");
    await click(markers.htmlMail);
    await settle(page, 400);
  },
};

const failed = [];
const unmockedAll = new Set();
for (const [name, go] of Object.entries(VIEWS)) {
  if (only?.length && !only.includes(name)) continue;
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await go();
    await settle(page);
    await page.screenshot({ path: `${dir}/${name}.png`, animations: "disabled", caret: "hide" });
    for (const c of await page.evaluate(() => [...window.__harness.unmocked])) unmockedAll.add(c);
    console.log(`ok    ${name}`);
  } catch (e) {
    failed.push(name);
    console.log(`FAIL  ${name}: ${e.message.split("\n")[0]}`);
  }
}
const unmocked = [...unmockedAll];
if (unmocked.length) console.log(`unmocked commands: ${unmocked.join(", ")}`);
console.log(
  `${Object.keys(VIEWS).length - failed.length} views in ${dir}${failed.length ? `, failed: ${failed.join(", ")}` : ""}`,
);
await browser.close();
await server.close();
process.exit(failed.length ? 1 : 0);
