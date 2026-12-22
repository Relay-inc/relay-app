// Taps through the phone app (mobile.html) as a user does and fails when something it did is lost or back goes to the
// wrong place. In CI on every PR: node harness/phone-flows.mjs [--url http://127.0.0.1:1432] [--only back,answer]
import assert from "node:assert/strict";
import { arg, launch, newPage, open, startServer } from "./lib.mjs";

const only = arg("only", "")?.split(",").filter(Boolean);
// a build, not the dev server: that one bundles its dependencies during the first page on a machine without its cache
const server = await startServer({ prod: true });
const browser = await launch();
const page = await newPage(browser);
await page.setViewportSize({ width: 390, height: 844 });
page.setDefaultTimeout(10_000);
// with --url a dev server that compiles the app on the first load
page.setDefaultNavigationTimeout(60_000);

const button = name => page.getByRole("button", { name, exact: true }).first();
const start = () => open(page, server.url, { path: "/mobile.html" });
const back = () => page.evaluate(() => window.__harness.pressBack());
const openChart = async () => {
  await button("Chats").click();
  await page.getByText("Pipeline chart").first().click();
};
const inConversation = () => page.getByPlaceholder(/^Message /).waitFor();
const ask = () =>
  page.evaluate(() =>
    window.__harness.addPending({
      id: "flow-question",
      project: window.__harness.keys.sentFiles,
      provider: "claude",
      kind: "question",
      tool_name: "AskUserQuestion",
      at: Date.now(),
      input: { questions: [{ question: "Is the chart clear?", options: [{ label: "Yes" }, { label: "No" }] }] },
    }),
  );
// a finger dragged sideways over a conversation in the list, `dx` px, over `ms`
const swipe = async (title, dx, ms = 0) => {
  const box = await page.getByText(title).first().boundingBox();
  const y = box.y + box.height / 2;
  await page.mouse.move(180, y);
  await page.mouse.down();
  await page.mouse.move(180 + dx / 2, y, { steps: 4 });
  await page.mouse.move(180 + dx, y, { steps: 4 });
  if (ms) await page.waitForTimeout(ms);
  await page.mouse.up();
};
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);

const flows = {
  "back closes a large picture, then the conversation": async () => {
    await start();
    await openChart();
    await inConversation();
    await page.locator("input[type=file]").setInputFiles({ name: "a.png", mimeType: "image/png", buffer: PNG });
    await button("Show larger").click();
    const large = page.locator(".cursor-zoom-out");
    await large.waitFor();
    assert.equal(await back(), true);
    await large.waitFor({ state: "detached" });
    await inConversation();
    assert.equal(await back(), true);
    await button("Chats").waitFor();
    assert.equal(await back(), false, "on the list back is the system's");
  },
  "back closes the files sheet and stays in the conversation": async () => {
    await start();
    await openChart();
    await button("Files 2").click();
    await button("Done").waitFor();
    assert.equal(await back(), true);
    await button("Done").waitFor({ state: "detached" });
    await inConversation();
  },
  "back closes a sheet on the list instead of the app": async () => {
    await start();
    await button("Machine and settings").click();
    await button("Done").waitFor();
    assert.equal(await back(), true);
    await button("Done").waitFor({ state: "detached" });
    assert.equal(await back(), false);
  },
  "a half answered question is still there after leaving the conversation": async () => {
    await start();
    await ask();
    await openChart();
    await page.getByLabel("Other answer").click();
    await page.keyboard.type("Bigger labels");
    await back();
    await openChart();
    const field = page.getByPlaceholder("Other answer");
    await field.waitFor();
    assert.equal(await field.inputValue(), "Bigger labels");
    await button("Submit").click();
    await field.waitFor({ state: "detached" });
  },
  "a capture put away keeps its words, Cancel drops them": async () => {
    await start();
    const words = page.locator("textarea");
    await button("Capture").click();
    await button("Stop dictating").click(); // the mic listens from the start: its words would go on coming in
    await button("Dictate").waitFor();
    await words.fill("Call the printer");
    await page.mouse.click(195, 20); // beside the sheet
    await words.waitFor({ state: "detached" });
    await button("Capture").click();
    assert.match(await words.inputValue(), /^Call the printer/);
    await back();
    await words.waitFor({ state: "detached" });
    await button("Capture").click();
    assert.match(await words.inputValue(), /^Call the printer/);
    await button("Cancel").click();
    await words.waitFor({ state: "detached" });
    await button("Capture").click();
    assert.doesNotMatch(await words.inputValue(), /printer/);
  },
  "a swipe archives a conversation, undo brings it back": async () => {
    await start();
    await button("Chats").click();
    const row = page.getByRole("button", { name: /^Pipeline chart/ });
    await swipe("Pipeline chart", -60);
    assert.equal(await row.count(), 1, "a short swipe does nothing");
    // held out longer than a long press: still a swipe, its menu stays away
    await swipe("Pipeline chart", -130, 700);
    await row.waitFor({ state: "detached" });
    assert.equal(await button("Cancel").count(), 0);
    await button("Undo").click();
    await row.waitFor();
    await swipe("Pipeline chart", 130);
    await row.waitFor({ state: "detached" });
    await button("Undo").click();
    await row.click();
    await inConversation();
  },
  "a swipe on a working conversation asks first": async () => {
    await start();
    await button("Chats").click();
    await swipe("Billing sync double balances", -130);
    await button("Archive").waitFor();
    await button("Cancel").click();
    await page.getByText("Billing sync double balances").first().waitFor();
  },
  "a second start shows the list before the machine answers": async () => {
    const restart = async state => {
      await page.goto(`${server.url}/mobile.html?keep=1&phone=${state}`);
      await button("Chats").click();
      await page.getByText("Pipeline chart").first().waitFor();
    };
    await start();
    await restart("slow");
    assert.equal(await page.getByText("Working").count(), 0, "what worked then is not said to work now");
    assert.equal(await page.getByText("vault open").count(), 0, "nor that the machine is there");
    await restart("offline");
    await page.getByText("Can't reach your machine").first().waitFor();
  },
  "scrolled up in a long conversation, one tap goes to the latest": async () => {
    await start();
    await button("Chats").click();
    await page.getByText("Billing sync double balances").first().click();
    await inConversation();
    const latest = page.getByRole("button", { name: /^Jump to the latest/ });
    await page.waitForTimeout(500);
    assert.equal(await latest.count(), 0, "at the end there is nothing to jump to");
    const log = page.locator("div.overflow-y-auto", { has: page.locator(".md-note, p") }).first();
    await log.evaluate(el => (el.scrollTop = 0));
    await latest.click();
    await latest.waitFor({ state: "detached" });
    assert.ok(await log.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight < 80));
  },
};

let failed = 0;
for (const [name, flow] of Object.entries(flows)) {
  if (only.length && !only.some(word => name.includes(word))) continue;
  try {
    await flow();
    console.log(`ok    ${name}`);
  } catch (error) {
    failed++;
    console.log(`FAIL  ${name}\n${error.message}`);
  }
}
await browser.close();
await server.close();
process.exit(failed ? 1 : 0);
