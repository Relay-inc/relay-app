// The phone's screens (mobile.html, fixture "phone") in WebKit at an iPhone's size, light and dark:
// node harness/phone.mjs [--label phone] [--only list,conversation] [--url http://127.0.0.1:1432]
// PNGs go to harness/screens/<label>/phone-<screen>-<light|dark>.png.
import { mkdirSync } from "node:fs";
import { HERE, arg, launch, newPage, settle, startServer } from "./lib.mjs";

const label = arg("label", "phone");
const only = arg("only", "")?.split(",").filter(Boolean);
const dir = `${HERE}screens/${label}`;
mkdirSync(dir, { recursive: true });
const server = await startServer();
const browser = await launch("webkit");
const page = await newPage(browser, { scale: 3 });
await page.setViewportSize({ width: 390, height: 844 });

const go = async (state = "") => {
  await page.goto(`${server.url}/mobile.html?fixture=phone${state ? `&phone=${state}` : ""}`);
  await page.waitForFunction(() => window.__harness, null, { timeout: 15000 });
  await page.evaluate(() => window.__harness.ready);
  await page.waitForTimeout(1200); // the first pending poll
};
const tap = async text => page.getByText(text, { exact: true }).first().click();
const SCREENS = {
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
