// The phone's screens (mobile.html, fixture "phone") in WebKit at an iPhone's size, light and dark:
// node harness/phone.mjs [--label phone] [--only list,conversation] [--url http://127.0.0.1:1432] [--browser chromium]
// PNGs go to harness/screens/<label>/phone-<screen>-<light|dark>.png.
import { mkdirSync } from "node:fs";
import { HERE, arg, launch, newPage, settle, startServer } from "./lib.mjs";

const label = arg("label", "phone");
const only = arg("only", "")?.split(",").filter(Boolean);
const dir = `${HERE}screens/${label}`;
mkdirSync(dir, { recursive: true });
const server = await startServer();
const browser = await launch(arg("browser", "webkit"));
const page = await newPage(browser, { scale: 3 });
await page.setViewportSize({ width: 390, height: 844 });

const go = async (state = "") => {
  await page.goto(`${server.url}/mobile.html?fixture=phone${state ? `&phone=${state}` : ""}`);
  await page.waitForFunction(() => window.__harness, null, { timeout: 15000 });
  await page.evaluate(() => window.__harness.ready);
  await page.waitForTimeout(1200); // the first pending poll
};
const tap = async text => page.getByText(text, { exact: true }).first().click();
// a card the next pending poll brings, on the Mac-shared conversation
const card = (id, tool_name, input, kind = "tool") =>
  page.evaluate(
    ([id, tool_name, input, kind]) =>
      window.__harness.addPending({
        id,
        project: window.__harness.keys.switchTo,
        provider: "claude",
        kind,
        tool_name,
        input,
        relay: true,
        at: Date.now() - 9 * 60000,
      }),
    [id, tool_name, input, kind],
  );
// leave the long conversation, let it do two steps meanwhile, and open it two hours later
const away = async detail => {
  await go();
  await page.evaluate(() => (window.__real = Date.now));
  await tap("Billing sync double balances");
  await page.waitForTimeout(1500);
  await page.getByRole("button", { name: "Back" }).click();
  await page.evaluate(detail => {
    const h = window.__harness;
    h.emitAgent(h.keys.long, {
      type: "tool_call",
      id: "away1",
      name: "Read",
      input: { file_path: "src/BalanceSync.php" },
    });
    h.emitAgent(h.keys.long, {
      type: "tool_call",
      id: "away2",
      name: "Edit",
      input: { file_path: "src/BalanceSync.php", old_string: "a", new_string: "b" },
    });
    h.emitAgent(h.keys.long, {
      type: "text",
      text: "Matched credit notes by reference before the sync writes a balance, so a credit note that arrives first no longer creates a second one. Tests pass.",
    });
    if (detail) h.emitAgent(h.keys.long, { type: "turn_summary", category: "completed", detail, needs_action: "" });
    const real = window.__real;
    Date.now = () => real() + 2 * 3600e3;
  }, detail);
  await tap("Chats");
  await tap("Billing sync double balances");
  await page.getByText("While you were away").waitFor();
};
// the Capture sheet: dictation already running (the mock's words come in one per poll), a photo from the gallery
const capture = async choice => {
  await go();
  await page.getByRole("button", { name: "Capture", exact: true }).click();
  await page.waitForTimeout(2500);
  const jpeg = await page.evaluate(() => {
    const c = Object.assign(document.createElement("canvas"), { width: 480, height: 320 });
    const g = c.getContext("2d");
    const fill = g.createLinearGradient(0, 0, 480, 320);
    fill.addColorStop(0, "#d9a05b");
    fill.addColorStop(1, "#3b6ea5");
    g.fillStyle = fill;
    g.fillRect(0, 0, 480, 320);
    return c.toDataURL("image/jpeg").split(",")[1];
  });
  await page.locator('input[type="file"]:not([capture])').setInputFiles({
    name: "whiteboard.jpg",
    mimeType: "image/jpeg",
    buffer: Buffer.from(jpeg, "base64"),
  });
  await page.getByRole("button", { name: "Stop dictating" }).click(); // stop the words from running on
  if (choice) await page.getByRole("radio", { name: choice }).click();
};
// the recording screen: a labelled mark, a typed line, a mark without a label
const record = async () => {
  await go();
  await page.getByText("Record a meeting", { exact: true }).first().click();
  await page.getByRole("timer").waitFor();
  const field = page.getByPlaceholder("Label a mark, or type a note");
  await field.fill("budget decision");
  await page.getByRole("button", { name: "Mark", exact: true }).click();
  await field.fill("Ask Laurent about the quota");
  await page.getByRole("button", { name: "Note", exact: true }).click();
  await page.getByRole("button", { name: "Mark", exact: true }).click();
};
const SCREENS = {
  record,
  // stopped while the Mac's vault is locked: the recording waits on the phone
  "record-waiting": async () => {
    await go("waiting");
    await page.getByText("Record a meeting", { exact: true }).first().click();
    await page.getByRole("timer").waitFor();
    await page.getByRole("button", { name: "Stop", exact: true }).click();
    await page.getByText("Will transcribe when your Mac is online").waitFor();
  },
  capture: () => capture(""),
  // voice mode (beta): the Labs switch in the phone's settings, then hands-free in a conversation while it listens
  "voice-labs": async () => {
    await go();
    await page.getByRole("button", { name: "Machine and settings", exact: true }).first().click();
    const labs = page.getByRole("switch", { name: /Voice mode/ });
    await labs.scrollIntoViewIfNeeded();
    await labs.check();
  },
  // the Desk: "what's waiting?" answered by voice mode itself, from the cards on Now
  "voice-desk": async () => {
    await go();
    await page.evaluate(() => window.__harness.hear("what's waiting?"));
    await page.getByRole("button", { name: "Machine and settings", exact: true }).first().click();
    await page.getByRole("switch", { name: /Voice mode/ }).check();
    await tap("Done");
    await tap("Chats");
    await tap("Billing sync double balances");
    await page.getByRole("button", { name: "Voice mode", exact: true }).click();
    await page.getByText("what's waiting?", { exact: true }).waitFor();
    // the harness's clock stands still: move it past voice mode's quiet stretch, so the question counts as said
    const now = await page.evaluate(() => Date.now());
    await page.clock.setFixedTime(now + 2000);
    await page.getByText(/things need you/).waitFor({ timeout: 8000 });
  },
  // the Desk: "switch to …" moves voice mode to another conversation, which opens under it
  "voice-switch": async () => {
    await go();
    await page.evaluate(() => window.__harness.hear("switch to contact sync"));
    await page.getByRole("button", { name: "Machine and settings", exact: true }).first().click();
    await page.getByRole("switch", { name: /Voice mode/ }).check();
    await tap("Done");
    await tap("Chats");
    await tap("Billing sync double balances");
    await page.getByRole("button", { name: "Voice mode", exact: true }).click();
    await page.getByText("switch to contact sync", { exact: true }).waitFor();
    const now = await page.evaluate(() => Date.now());
    await page.clock.setFixedTime(now + 2000);
    await page.getByText(/^Now talking to/).waitFor({ timeout: 8000 });
  },
  // the Desk agent: "hey relay, …" goes to a hidden conversation on the machine, whose SWITCH line moves voice mode
  "voice-agent": async () => {
    await go();
    // the Desk's answer is the one below, not the mock's made-up reply
    await page.evaluate(() => {
      window.__harness.autoReply = false;
      window.__harness.hear("hey relay which one waits on a plan");
    });
    await page.getByRole("button", { name: "Machine and settings", exact: true }).first().click();
    await page.getByRole("switch", { name: /Voice mode/ }).check();
    await tap("Done");
    await tap("Chats");
    await tap("Billing sync double balances");
    await page.getByRole("button", { name: "Voice mode", exact: true }).click();
    await page.getByText("hey relay which one waits on a plan", { exact: true }).waitFor();
    const now = await page.evaluate(() => Date.now());
    await page.clock.setFixedTime(now + 2000);
    await page.waitForFunction(() => window.__harness.lastSend()?.project.startsWith("c:desk-"));
    const sent = await page.evaluate(() => window.__harness.lastSend());
    if (sent.model !== "haiku" || !sent.text.includes("The user said: which one waits on a plan"))
      throw new Error(`the Desk got ${JSON.stringify(sent)}`);
    const n = sent.text
      .split("\n")
      .find(l => /^\d+\. Contact sync/.test(l))
      ?.split(".")[0];
    await page.evaluate(
      ([key, n]) => {
        window.__harness.emitAgent(key, {
          type: "text",
          text: `Contact sync strategy has a question for you.\nSWITCH ${n}`,
          delta: true,
        });
        window.__harness.emitAgent(key, { type: "turn_end", ok: true, error: null, usage: null, duration_ms: 900 });
      },
      [sent.project, n],
    );
    await page.getByText("Contact sync strategy has a question for you.", { exact: true }).waitFor({ timeout: 8000 });
  },
  "voice-mode": async () => {
    await go();
    // the mock clears localStorage on load: switch it on in Labs, as a user does
    await page.getByRole("button", { name: "Machine and settings", exact: true }).first().click();
    await page.getByRole("switch", { name: /Voice mode/ }).check();
    await tap("Done");
    await tap("Chats");
    await tap("Billing sync double balances");
    await page.getByRole("button", { name: "Voice mode", exact: true }).click();
    await page.waitForTimeout(1200); // a few of the mock's words come in
  },
  "capture-reminder": () => capture("Reminder"),
  // Now, the default: what needs you (a permission with Deny/Allow, a question with its options as chips, how long each
  // waited), then what runs
  now: async () => {
    await go();
    await card(
      "ask-chips",
      "AskUserQuestion",
      { questions: [{ question: "Keep the old export columns?", options: [{ label: "Keep" }, { label: "Drop" }] }] },
      "question",
    );
    await page.waitForTimeout(1500);
  },
  // a permission card dragged part of the way right (PR phone-v3-gaps): Allow shows behind it, the buttons stay
  "now-swipe": async () => {
    await go();
    const box = await page.getByRole("button", { name: "Allow", exact: true }).first().boundingBox();
    await page.mouse.move(box.x + 20, box.y - 30);
    await page.mouse.down();
    await page.mouse.move(box.x + 70, box.y - 30, { steps: 5 });
    await page.mouse.move(box.x + 130, box.y - 30, { steps: 5 });
  },
  // Claude Code's guess at the next message as a chip above the composer; it fills, it does not send
  chips: async () => {
    await go();
    await tap("Chats");
    await tap("Billing sync double balances");
    await page.waitForTimeout(1200);
    await page.evaluate(() => {
      const h = window.__harness;
      h.emitAgent(h.keys.long, { type: "turn_done" });
      h.emitAgent(h.keys.long, { type: "suggestion", text: "Run the billing sync tests again" });
    });
    await page.getByText("Run the billing sync tests again").waitFor();
  },
  // opened from the share sheet's direct target "Billing sync double balances": Where is set
  "share-direct": async () => {
    await go();
    await page.evaluate(() =>
      window.__phone.share({
        text: "https://example.com/invoice-export-spec",
        where: window.__harness.keys.long,
      }),
    );
    await page.getByText("Shared to Relay").waitFor();
  },
  "now-empty": async () => go("empty"),
  // Today: the Mac's day (an ended meeting with its note, the next one with its briefing and Prep, reminders, time), and
  // the same with the Mac offline; the Now screen's next-meeting card sits on top of "now" above
  today: async () => {
    await go();
    await tap("Today");
    await page.getByText("Prep with Claude").waitFor();
  },
  "today-offline": async () => {
    await go();
    await page.evaluate(() => window.__phone.todayOffline(true));
    await page.waitForTimeout(5500); // the next poll
    await tap("Today");
    await page.getByText(/Mac offline · updated/).waitFor();
  },
  // Wrap-up of the ended meeting: a reminder for the first step, a ticket for the second, the mail draft; then Do
  wrapup: async () => {
    await go();
    await tap("Today");
    await page.getByText("note ready · 3 next steps").first().click();
    await page.getByText("Your next steps").waitFor();
    await page
      .getByRole("button", { name: /^Reminder/ })
      .first()
      .click();
    await page.getByRole("button", { name: "Ticket" }).nth(1).click();
    await page.getByRole("switch").click();
    await page.getByRole("button", { name: "Do 3 actions" }).waitFor();
  },
  "wrapup-done": async () => {
    await SCREENS.wrapup();
    await page.getByRole("button", { name: "Do 3 actions" }).click();
    await page.getByText("Done on the Mac").waitFor({ timeout: 10000 });
  },
  chats: async () => {
    await go();
    await tap("Chats");
  },
  plan: async () => {
    await go();
    await card("plan-1", "ExitPlanMode", {
      plan: "# Credit notes before their invoice\n\n1. **Read the invoice table** in `BalanceSync.php`\n2. Match credit notes by reference\n3. Recompute the balance\n4. Add a test for the credit note that comes first\n",
    });
    await page.getByText("Review plan").waitFor({ timeout: 8000 });
    await page.getByText("Review plan").click();
    await page.getByText("Approve plan").waitFor();
  },
  catchup: async () => {
    await away("");
    await tap("Show all 2 steps");
  },
  "catchup-summary": async () => away("Fixed the double balance when a credit note arrives first"),
  list: async () => go(),
  conversation: async () => {
    await go();
    await tap("Push the portal fix");
    await page.getByText("Always allow").waitFor();
    await page.waitForTimeout(600);
  },
  running: async () => {
    await go();
    await tap("Billing sync double balances");
    await page.waitForTimeout(1200);
  },
  question: async () => {
    await go();
    await page.getByText("Asks: Which sync strategy should the contact import use?").click();
    await page.getByText("Claude asks · 1 of 2").waitFor();
    await page.getByText("Incremental").click();
  },
  // Work: the Mac's pipeline, a question to answer, a plan, two agents, PRs to review, up next, Pause
  work: async () => {
    await go();
    await page.getByRole("button", { name: /^Work/ }).click();
    await page.getByText("Needs a person · 2").waitFor();
  },
  "work-answer": async () => {
    await go();
    await page.getByRole("button", { name: /^Work/ }).click();
    await page.getByRole("button", { name: "Answer", exact: true }).click();
    await page.getByRole("button", { name: "Per key" }).waitFor();
  },
  "work-paused": async () => {
    await go();
    await page.getByRole("button", { name: /^Work/ }).click();
    await page.getByRole("tab", { name: "Beacon Billing" }).click();
    await page.getByText("Paused: no new tickets are picked up.").waitFor();
  },
  "work-empty": async () => {
    await go("nowork");
    await page.getByRole("button", { name: /^Work/ }).click();
    await page.getByText("No pipeline yet").waitFor();
  },
  // PR review: the summary, the checks, one file's diff, Claude's notes, the two buttons
  review: async () => {
    await go();
    await page.getByRole("button", { name: /^Work/ }).click();
    await page.getByText("#203 Skip archived orders in the export").click();
    await page.getByText("What changed").waitFor();
  },
  "review-file": async () => {
    await SCREENS.review();
    await page.getByRole("tab", { name: "OrderExporterTest.php" }).click();
  },
  // a check is red: no merge, the button opens the PR on GitHub
  "review-github": async () => {
    await go();
    await page.getByRole("button", { name: /^Work/ }).click();
    await page.getByText("#205 Add a health endpoint").click();
    await page.getByText("Open on GitHub").waitFor();
  },
  "review-change": async () => {
    await SCREENS.review();
    await page.getByRole("button", { name: "Ask for a change", exact: true }).click();
    await page.locator("textarea").fill("Name the flag includeArchived and cover the CSV header too.");
  },
  "review-merge": async () => {
    await SCREENS.review();
    await page.getByRole("button", { name: "Approve and merge", exact: true }).click();
    await page.getByText("This ships the change.").waitFor();
  },
  new: async () => {
    await go();
    await page.getByRole("button", { name: "New", exact: true }).click();
    await page.locator("textarea").fill("Check why the export skips archived orders");
  },
  offline: async () => {
    await go();
    await page.evaluate(() => window.__phone.offline(true));
    await page.getByText("Can't reach your machine").waitFor({ timeout: 8000 });
  },
  asleep: async () => {
    await go("asleep");
    const rows = page.locator("button", { hasText: "On your Mac" });
    await rows.first().click();
    await page.getByText("Mac is offline.").waitFor();
  },
  empty: async () => go("empty"),
};
for (const scheme of ["light", "dark"]) {
  await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
  for (const [name, run] of Object.entries(SCREENS)) {
    if (only?.length && !only.includes(name)) continue;
    await run();
    await settle(page);
    await page.screenshot({ path: `${dir}/phone-${name}-${scheme}.png` });
  }
}
await browser.close();
await server.close();
