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
