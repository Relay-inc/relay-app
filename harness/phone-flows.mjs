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
const start = (lock = "") => open(page, server.url, { path: "/mobile.html", lock });
// the phone's prompt for a fingerprint, answered: right, or with the code it fails with
const finger = async code => {
  await page.waitForFunction(c => window.__harness.finger(c), code);
};
const asked = () =>
  page.evaluate(() => window.__harness.calls.filter(c => c.cmd.startsWith("plugin:biometric")).length);
// the app in the background for so long, and back
const away = ms =>
  page.evaluate(async gone => {
    const show = state => {
      Object.defineProperty(document, "visibilityState", { value: state, configurable: true });
      document.dispatchEvent(new Event("visibilitychange"));
    };
    show("hidden");
    const now = Date.now.bind(Date);
    Date.now = () => now() + gone;
    await new Promise(done => setTimeout(done, 50));
    show("visible");
  }, ms);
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
// a finger dragged down `dy` px over the list, from its top; `letGo: false` keeps it on the screen
const pull = async (dy, { letGo = true } = {}) => {
  const cdp = await page.context().newCDPSession(page);
  const touch = (type, y) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: y ? [{ x: 195, y }] : [] });
  await touch("touchStart", 300);
  for (let i = 1; i <= 8; i++) await touch("touchMove", 300 + (dy * i) / 8);
  if (letGo) await touch("touchEnd");
  return cdp;
};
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
const moving = () => page.emulateMedia({ reducedMotion: "no-preference" });
// every movement that ends is over (a spinner goes on)
const settled = () =>
  page.waitForFunction(() =>
    document.getAnimations().every(a => a.playState !== "running" || a.effect.getTiming().iterations === Infinity),
  );
// a finger dragged down from the top of `box`, `dy` px in `ms`: real touches, what the web view turns into a scroll
const drag = async (box, dy, ms = 80) => {
  const cdp = await page.context().newCDPSession(page);
  const [x, y] = [box.x + box.width / 2, box.y + 12];
  const touch = (type, at) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: at === null ? [] : [{ x, y: at }] });
  await touch("touchStart", y);
  for (let i = 1; i <= 8; i++) {
    await touch("touchMove", y + (dy * i) / 8);
    await page.waitForTimeout(ms / 8);
  }
  await touch("touchEnd", null);
  await cdp.detach();
};
// a command that does not get through from now on, "" when it does again
const fails = (cmd, why) => page.evaluate(([c, w]) => window.__harness.phoneFails(c, w), [cmd, why]);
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
  "a PDF goes along with a message, and can be taken out first": async () => {
    await start();
    await openChart();
    await inConversation();
    const pdf = name => ({ name, mimeType: "application/pdf", buffer: Buffer.from("%PDF-1.4") });
    await button("Add photo or file").click();
    const chooser = page.waitForEvent("filechooser");
    await page.locator(".phone-sheet").getByRole("button", { name: "Files", exact: true }).click();
    await (await chooser).setFiles([pdf("a.pdf"), pdf("b.pdf")]);
    await button("b.pdf").waitFor();
    // a finger, no mouse: the × shows without hovering
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true });
    await button("Remove file").click();
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await button("a.pdf").waitFor({ state: "detached" });
    await button("Send").click();
    const sent = await page.waitForFunction(() => window.__harness.calls.find(c => c.cmd === "send")?.args.text);
    assert.match(await sent.jsonValue(), /Attachments\/Shared\/\d+-b\.pdf\n/);
    // one that is too big says so, and is not sent
    await page
      .locator("input[type=file]")
      .setInputFiles({ name: "big.zip", mimeType: "application/zip", buffer: Buffer.alloc((20 << 20) + 1) });
    await page.getByText("big.zip: Too big, 20 MB at most").waitFor();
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
  "updating a Mac asks before it stops what works there": async () => {
    await open(page, server.url, { path: "/mobile.html", phone: "mac" });
    await button("Machine and settings").click();
    await button("Update to 0.0.16").click();
    await page.getByText("2 conversations are working on that Mac").waitFor();
    await button("Wait").click();
    await button("Update to 0.0.16").click();
    await button("Update anyway").click();
    await page.getByText("Updated to 0.0.16").waitFor();
    const forced = await page.evaluate(() =>
      window.__harness.calls.filter(c => c.cmd === "server_update").map(c => c.args.force),
    );
    assert.deepEqual(forced, [false, false, true]);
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
  "a locked app shows nothing until the fingerprint, and again after a minute away": async () => {
    await start("app");
    const unlock = button("Unlock Relay");
    await finger("systemCancel"); // the phone took the prompt away: it comes again by itself
    await finger("userCancel");
    await unlock.waitFor();
    assert.equal(await page.getByRole("heading", { name: "Now" }).count(), 0, "covered, for a screen reader too");
    assert.equal(await back(), false, "back leaves the app");
    await away(5_000);
    await finger(); // back in the app it asks again, no button needed
    await button("Chats").waitFor();
    await away(61_000);
    await finger("userCancel");
    await unlock.click();
    await finger();
    await openChart();
    const field = page.getByPlaceholder(/^Message /);
    await field.fill("Half a thought");
    await away(20_000);
    await field.waitFor();
    const before = await asked();
    await away(61_000);
    await field.waitFor({ state: "hidden" });
    await finger();
    await field.waitFor();
    assert.equal(await asked(), before + 1);
    assert.equal(await field.inputValue(), "Half a thought");
  },
  "with the lock on approving, Allow asks and the card stays when it fails": async () => {
    await start("approve");
    const allow = button("Allow");
    await allow.click();
    await finger("userCancel");
    await page.waitForFunction(() => !document.querySelector("button[disabled]"));
    await allow.waitFor();
    assert.equal(await page.evaluate(() => window.__harness.calls.some(c => c.cmd === "answer")), false);
    await allow.click();
    await finger();
    await page.waitForFunction(() => window.__harness.calls.some(c => c.cmd === "answer"));
    assert.equal(await asked(), 2);
  },
  "the lock changes only after the fingerprint": async () => {
    await start("approve");
    await button("Machine and settings").click();
    const mode = name => page.getByRole("radio", { name });
    await mode("Off").click();
    await finger("userCancel");
    await page.waitForTimeout(100);
    assert.equal(await mode("Approvals").getAttribute("aria-checked"), "true");
    await mode("Whole app").click();
    await finger("passcodeNotSet");
    await page.getByText("This phone has no screen lock.").waitFor();
    await mode("Whole app").click();
    await finger();
    await page.getByText("Relay asks for your fingerprint").waitFor();
    assert.equal(await mode("Whole app").getAttribute("aria-checked"), "true");
  },
  "a list pulled down asks the machine again, a short pull or a held row does not": async () => {
    await start();
    await button("Chats").click();
    await page.getByText("Pipeline chart").first().waitFor();
    const refreshing = page.getByText("Refreshing…");
    const asked = () => page.evaluate(() => window.__harness.calls.filter(c => c.cmd === "conversations").length);
    await pull(60);
    assert.equal(await refreshing.count(), 0);
    const before = await asked();
    const finger = await pull(200, { letGo: false });
    await page.waitForTimeout(600); // longer than a hold: the row under the finger must not open its menu
    assert.equal(await page.locator(".phone-sheet").count(), 0);
    // it shows for under half a second: watched for from before, a busy machine would look too late
    const said = page.evaluate(
      () =>
        new Promise(done =>
          new MutationObserver((_, watch) => {
            if (!document.body.textContent.includes("Refreshing…")) return;
            watch.disconnect();
            done(true);
          }).observe(document.body, { childList: true, subtree: true }),
        ),
    );
    await finger.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await said;
    assert.ok((await asked()) > before);
    await refreshing.waitFor({ state: "detached" });
    await button("Chats").waitFor(); // and nothing opened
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
  "the pictures a question is about are on its card": async () => {
    await start();
    await ask();
    await openChart();
    const card = page.locator("[data-card]", { hasText: "Is the chart clear?" });
    await card
      .getByRole("button", { name: /^Show larger/ })
      .first()
      .click();
    const large = page.locator(".cursor-zoom-out");
    await large.waitFor();
    assert.equal(await back(), true);
    await large.waitFor({ state: "detached" });
    await card.getByLabel("Yes").click();
    await button("Submit").click();
    await card.waitFor({ state: "detached" });
  },
  "a question with steps reads as steps, its command can be copied": async () => {
    await start();
    await page.evaluate(() => {
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: { writeText: async text => void (window.copied = text) },
      });
      const question =
        "Two steps first.\n\n1. Start Docker\n2. Run this:\n\n```sh\nbash ~/import.sh\n```\n\nHow did it go?";
      window.__harness.addPending({
        id: "flow-steps",
        project: window.__harness.keys.sentFiles,
        provider: "claude",
        kind: "question",
        tool_name: "AskUserQuestion",
        at: Date.now(),
        input: { questions: [{ question, options: [{ label: "It works" }] }] },
      });
    });
    await openChart();
    const card = page.locator("[data-card]");
    await card.getByText("How did it go?").last().waitFor();
    assert.equal(await card.getByRole("listitem").count(), 2);
    await card.getByRole("button", { name: "Copy" }).click();
    await page.waitForFunction(() => window.copied?.trim() === "bash ~/import.sh");
  },
  "a question's answers stay on the screen when the machine can't be reached": async () => {
    await start();
    await page.evaluate(() => {
      const h = window.__harness;
      h.phoneOpen("100.64.0.3:47800: no answer");
      const options = ["Merge and push", "Merge, then a second round", "Not yet"].map(label => ({
        label,
        description: "Merge the branch into main, run the checks on main, then go on with the smaller findings.",
      }));
      h.addPending({
        id: "flow-tall",
        project: h.keys.sentFiles,
        provider: "claude",
        kind: "question",
        tool_name: "AskUserQuestion",
        at: Date.now(),
        input: { questions: [{ question: "The charts are rebuilt on their branch. ".repeat(4), options }] },
      });
    });
    // the task from before the connection went: what comes after it says the machine is there
    await page.evaluate(() => {
      const h = window.__harness;
      const tasks = [{ id: "b1", kind: "local_bash", description: "Heartbeat" }];
      h.emitAgent(h.keys.sentFiles, { type: "tasks", tasks });
    });
    await openChart();
    await page.getByText("Can't reach your machine").waitFor();
    // a tall screen, a short one, and what the keyboard leaves
    for (const height of [844, 640, 440]) {
      await page.setViewportSize({ width: 390, height });
      const card = page.locator("[data-card]");
      const other = card.getByRole("radio").last();
      await other.scrollIntoViewIfNeeded();
      const at = {
        other: await other.boundingBox(),
        submit: await button("Submit").boundingBox(),
        message: await page.getByPlaceholder(/^Message /).boundingBox(),
      };
      assert.equal(await page.evaluate(() => document.scrollingElement.scrollTop), 0);
      for (const [what, box] of Object.entries(at))
        assert.ok(box.y >= 0 && box.y + box.height <= height, `${what} is off a screen of ${height}: ${box.y}`);
      assert.ok(at.other.y + at.other.height <= at.submit.y, `the last answer is under Submit at ${height}`);
      await other.click();
    }
    await page.setViewportSize({ width: 390, height: 844 });
    // the running task made room, and is there again while the card is folded
    assert.equal(await page.getByText("Heartbeat").isVisible(), false);
    await page.getByRole("button", { name: /^Claude asks/ }).click();
    await page.getByText("Heartbeat").waitFor();
    await page.getByRole("button", { name: /^Claude asks/ }).click();
    await page.locator("[data-card]").getByPlaceholder("Other answer").fill("Merge tomorrow");
    await button("Submit").click();
    await page.locator("[data-card]").waitFor({ state: "detached" });
  },
  "not connected goes away when the conversation goes on": async () => {
    await start();
    await page.evaluate(() => window.__harness.phoneOpen("100.64.0.3:47800: no answer"));
    await openChart();
    await page.getByText("Not connected").waitFor();
    await page.evaluate(() => {
      const h = window.__harness;
      h.emitAgent(h.keys.sentFiles, { type: "text", text: "The legend is done." });
    });
    await page.getByText("Not connected").waitFor({ state: "detached" });
    await page.getByText("Can't reach your machine").waitFor({ state: "detached" });
  },
  "not connected goes away when the machine answers again": async () => {
    await start();
    await page.evaluate(() => window.__harness.phoneOpen("100.64.0.3:47800: no answer"));
    await openChart();
    await page.getByText("Not connected").waitFor();
    await page.evaluate(() => window.__harness.phoneOpen(""));
    // no tap: the list is asked again every 5 seconds
    await page.getByText("Not connected").waitFor({ state: "detached" });
  },
  "a transcript that does not come is not a lost connection": async () => {
    await start();
    await page.evaluate(() => window.__harness.phoneHistory("100.64.0.3:47800: no answer"));
    await openChart();
    await page.getByText("Earlier messages didn't load").waitFor();
    assert.equal(await page.getByText("Not connected").count(), 0);
    assert.equal(await page.evaluate(() => window.__harness.calls.filter(c => c.cmd === "open").length), 1);
    await page.evaluate(() => window.__harness.phoneHistory(""));
    await button("Try again").click();
    await page.getByText("Earlier messages didn't load").waitFor({ state: "detached" });
    // or without a tap, when Relay reads it again itself
    await page.evaluate(() => window.__harness.phoneHistory("100.64.0.3:47800: no answer"));
    await button("Back").click();
    await openChart();
    await page.getByText("Earlier messages didn't load").waitFor();
    await page.evaluate(() => {
      const h = window.__harness;
      h.phoneHistory("");
      h.emitAgent(h.keys.sentFiles, { type: "resync", busy: true });
    });
    await page.getByText("Earlier messages didn't load").waitFor({ state: "detached" });
  },
  "what comes while a long transcript loads stays": async () => {
    await start();
    await page.evaluate(() => window.__harness.phoneHistory("slow"));
    await openChart();
    const say = text =>
      page.evaluate(said => {
        const h = window.__harness;
        h.emitAgent(h.keys.sentFiles, { type: "text", text: said });
      }, text);
    await page.getByText("Loading").first().waitFor();
    await say("The legend is done.");
    await page.getByText("The legend is done.").waitFor();
    // the server's whole backlog went by: the transcript is read once more, after the one on its way
    await page.evaluate(() => {
      const h = window.__harness;
      h.emitAgent(h.keys.sentFiles, { type: "resync", busy: true });
    });
    const reads = () => page.evaluate(() => window.__harness.calls.filter(c => c.cmd === "history").length);
    const first = await reads();
    await page.waitForFunction(n => window.__harness.calls.filter(c => c.cmd === "history").length > n, first);
    // the first one landed under it
    assert.equal(await page.getByText("The legend is done.").count(), 1);
    await say("Next the axis.");
    await page.waitForTimeout(1800);
    assert.equal(await page.getByText("Next the axis.").count(), 1);
    assert.equal(await reads(), first + 1);
  },
  "a message that does not go is back in the field, or waits when something new is typed": async () => {
    await start();
    await openChart();
    await fails("send", "100.64.0.3:47800: no answer");
    const field = page.getByPlaceholder(/^Message /);
    await page.locator("input[type=file]").setInputFiles({ name: "a.png", mimeType: "image/png", buffer: PNG });
    await button("Show larger").waitFor();
    await field.fill("Make the legend bigger");
    await button("Send").click();
    await page.getByText("no answer").first().waitFor();
    assert.equal(await field.inputValue(), "Make the legend bigger");
    await button("Show larger").waitFor();
    assert.equal(await page.getByText("Make the legend bigger").count(), 1, "in the field only");
    // read again: still there
    await away(5_000);
    await page.waitForTimeout(300);
    assert.equal(await field.inputValue(), "Make the legend bigger");
    await button("Send").click();
    await field.fill("And the axis");
    await page.getByText("Not sent: send, edit or clear these").waitFor();
    assert.equal(await field.inputValue(), "And the axis");
    await page.evaluate(() => {
      const h = window.__harness;
      h.phoneFails("send", "");
      // the end of a turn does not send it: it may have arrived
      h.emitAgent(h.keys.sentFiles, { type: "text", text: "Working on it." });
      h.emitAgent(h.keys.sentFiles, { type: "turn_end", ok: true, error: null });
      h.emitAgent(h.keys.sentFiles, { type: "resync", busy: false });
    });
    await button("Make the legend bigger").click();
    assert.equal(await field.inputValue(), "Make the legend bigger\n\nAnd the axis");
    assert.equal(await page.evaluate(() => window.__harness.lastSend()), null);
  },
  "a draft and a held message are there after a restart, the held one waits": async () => {
    await start();
    await openChart();
    await page.evaluate(() => window.__harness.working(window.__harness.keys.sentFiles));
    const field = page.getByPlaceholder(/^Message /);
    await field.fill("Then the axis");
    await button("Send").click();
    await page.getByText("1 queued").waitFor();
    await field.fill("Half a thought");
    await page.goto(`${server.url}/mobile.html?keep=1`);
    await openChart();
    await page.getByText("Not sent: send, edit or clear these").waitFor();
    assert.equal(await field.inputValue(), "Half a thought");
    assert.equal(await page.evaluate(() => window.__harness.lastSend()), null);
    await page.getByRole("button", { name: "Send", exact: true }).first().click();
    await page.waitForFunction(() => window.__harness.lastSend()?.text === "Then the axis");
    assert.equal(await page.evaluate(() => localStorage.getItem("phone-held")), "{}");
  },
  "a capture that does not go stays open with why": async () => {
    await start();
    await fails("send", "100.64.0.3:47800: no answer");
    await button("Capture").click();
    await button("Stop dictating").click();
    await button("Dictate").waitFor();
    await page.locator("textarea").fill("Call the printer");
    await button("Start agent").click();
    await page.getByText("no answer").waitFor();
    assert.match(await page.locator("textarea").inputValue(), /^Call the printer/);
    await fails("send", "");
    await button("Start agent").click();
    await inConversation();
    assert.match(await page.evaluate(() => window.__harness.lastSend().text), /Call the printer/);
  },
  "a share leaves what is typed and attached in its conversation": async () => {
    await start();
    await openChart();
    const field = page.getByPlaceholder(/^Message /);
    await page.locator("input[type=file]").setInputFiles({ name: "a.png", mimeType: "image/png", buffer: PNG });
    await button("Show larger").waitFor();
    await field.fill("Half a thought");
    await fails("send", "100.64.0.3:47800: no answer");
    await page.evaluate(() => window.__phone.share({ subject: "", text: "https://example.com/legend", files: [] }));
    await page.getByRole("radio", { name: /Pipeline chart/ }).click();
    await button("Send").click();
    await page.getByText("no answer").waitFor();
    await fails("send", "");
    await button("Send").click();
    await field.waitFor();
    assert.equal(await field.inputValue(), "Half a thought");
    await button("Show larger").waitFor();
    const sent = await page.evaluate(() => window.__harness.calls.filter(c => c.cmd === "send").pop().args);
    assert.match(sent.text, /example.com\/legend/);
    assert.deepEqual(sent.images, []);
  },
  "a first message that does not go is there to start again": async () => {
    await start();
    await fails("send", "100.64.0.3:47800: no answer");
    await button("New").click();
    await page.locator("textarea").fill("Check the export");
    await button("Start").click();
    const field = page.getByPlaceholder(/^Message /);
    await page.getByText("no answer").first().waitFor();
    assert.equal(await field.inputValue(), "Check the export");
    await back();
    await button("New").click();
    assert.equal(await page.locator("textarea").inputValue(), "Check the export");
  },
  "a stop that does not get through says so, and the turn goes on": async () => {
    await start();
    await openChart();
    await page.evaluate(() => window.__harness.working(window.__harness.keys.sentFiles));
    await fails("stop", "100.64.0.3:47800: no answer");
    await button("Stop").click();
    await page.getByText("Not stopped, it works on").waitFor();
    await button("Stop").waitFor();
    assert.equal(await page.getByText("Stopped.").count(), 0);
    // nor does Send now send while it goes on
    await page.getByPlaceholder(/^Message /).fill("Then the axis");
    await button("Send").click();
    await button("Send now").click();
    await page.waitForTimeout(200);
    assert.equal(await page.evaluate(() => window.__harness.lastSend()), null);
    await fails("stop", "");
    await button("Send now").click();
    await page.getByText("Stopped.").waitFor();
    await page.waitForFunction(() => window.__harness.lastSend()?.text === "Then the axis");
  },
  "an answer that waits for the connection says so on its card": async () => {
    await start();
    await fails("answer", "your answer will be sent when the connection is back");
    await button("Allow").click();
    await page.getByText("your answer will be sent").waitFor();
    await button("Deny").waitFor();
  },
  "typing pauses the mic instead of being overwritten": async () => {
    await start();
    await openChart();
    await button("Dictate").click();
    const field = page.getByPlaceholder(/^Message /);
    await page.waitForFunction(() => document.querySelector("textarea").value);
    await field.fill("My own words");
    await page.waitForTimeout(700);
    assert.equal(await field.inputValue(), "My own words");
    await button("Dictate").waitFor();
  },
  "back in the app, a followed conversation is read once, after what it missed": async () => {
    await start();
    await openChart();
    await inConversation();
    const reads = () => page.evaluate(() => window.__harness.calls.filter(c => c.cmd === "history").length);
    const before = await reads();
    await away(5_000);
    await page.waitForTimeout(200);
    assert.equal(await reads(), before, "its connection tells when");
    await page.evaluate(() => window.__harness.phoneHosted(false));
    await away(5_000);
    await page.waitForTimeout(200);
    assert.equal(await reads(), before + 1);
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
  // the flows above run with Reduce motion on: from here everything moves
  "moving: a conversation slides in and back out": async () => {
    await moving();
    await start();
    const slid = () =>
      page.evaluate(() => {
        window.__slides = [];
        const start = document.startViewTransition.bind(document);
        document.startViewTransition = change => {
          const { slide } = document.documentElement.dataset;
          const transition = start(change);
          // what plays, not only what was asked for: the build once dropped the movement
          void transition.ready.then(() =>
            requestAnimationFrame(() => {
              const names = document.getAnimations().map(a => a.animationName);
              window.__slides.push(`${slide} ${names.includes("phone-over") && names.includes("phone-under")}`);
            }),
          );
          return transition;
        };
      });
    await slid();
    const still = () => page.waitForFunction(() => !document.documentElement.dataset.slide);
    await openChart();
    await inConversation();
    await still();
    await button("Back").click();
    await button("Chats").waitFor();
    await still();
    await openChart();
    await inConversation();
    await still();
    assert.equal(await back(), true);
    await button("Chats").waitFor();
    await still();
    assert.deepEqual(await page.evaluate(() => window.__slides), ["in true", "back true", "in true", "back true"]);
  },
  "moving: a sheet dragged down closes, a small drag and a scroll do not": async () => {
    await moving();
    await start();
    await button("Machine and settings").click();
    await button("Done").waitFor();
    const sheet = page.locator(".phone-sheet:not([inert] *)");
    await settled();
    await drag(await sheet.boundingBox(), 40, 400);
    await settled();
    assert.equal(await sheet.count(), 1, "a small slow drag springs back");
    assert.equal(await sheet.evaluate(el => el.style.transform), "");
    await sheet.evaluate(el => (el.scrollTop = 200));
    if (await sheet.evaluate(el => el.scrollTop)) {
      await drag(await sheet.boundingBox(), 200);
      assert.equal(await sheet.count(), 1, "a drag in what is scrolled scrolls");
      await sheet.evaluate(el => (el.scrollTop = 0));
      await settled();
    }
    await drag(await sheet.boundingBox(), 200);
    await sheet.waitFor({ state: "detached" });
    await settled();
    assert.equal(await page.locator(".phone-dim").count(), 0, "nothing of it stays behind");
  },
  "a new conversation starts on the agent picked, with its models": async () => {
    await open(page, server.url, { path: "/mobile.html", phone: "codex" });
    await button("New").click();
    await page.getByRole("radio", { name: "Codex" }).click();
    await page.getByText("What should Codex do?").waitFor();
    await button("Default model").click();
    await page.getByRole("option", { name: "GPT-6 Luna" }).click();
    await page.locator("textarea").fill("Check the export");
    await button("Start").click();
    await page.getByPlaceholder("Message Codex").waitFor();
    await page.waitForFunction(() => window.__harness.lastSend());
    const sent = await page.evaluate(() => window.__harness.lastSend());
    assert.deepEqual([sent.provider, sent.model, sent.text], ["codex", "gpt-6-luna", "Check the export"]);
    // the others keep theirs
    await back();
    await openChart();
    await page.getByPlaceholder("Message Claude Code").waitFor();
  },
  "polling: nobody looks, nothing is asked, and coming back asks at once": async () => {
    await start();
    await button("Chats").click();
    const show = state =>
      page.evaluate(to => {
        Object.defineProperty(document, "visibilityState", { value: to, configurable: true });
        document.dispatchEvent(new Event("visibilitychange"));
      }, state);
    const asks = () => page.evaluate(() => window.__harness.calls.filter(c => c.cmd === "conversations").length);
    await page.getByText("Pipeline chart").first().waitFor();
    await show("hidden");
    const before = await asks();
    await page.waitForTimeout(6_000);
    assert.equal(await asks(), before);
    await show("visible");
    await page.waitForFunction(n => window.__harness.calls.filter(c => c.cmd === "conversations").length > n, before, {
      timeout: 2_000,
    });
  },
  "moving: an archived row leaves, undo and the hold menu too": async () => {
    await moving();
    await start();
    await button("Chats").click();
    const row = page.getByRole("button", { name: /^Pipeline chart/ });
    await swipe("Pipeline chart", -130);
    await row.waitFor({ state: "detached" });
    await button("Undo").click();
    await row.waitFor();
    await settled();
    assert.ok((await row.boundingBox()).height > 40, "back at its full height");
    await row.click({ button: "right" });
    await button("Archive").click();
    await row.waitFor({ state: "detached" });
    await button("Undo").waitFor();
  },
  "a question after steps starts folded, and a tap opens it": async () => {
    await start();
    await openChart();
    await inConversation();
    await page.evaluate(() => {
      const { emitAgent, addPending, keys } = window.__harness;
      emitAgent(keys.sentFiles, { type: "text", text: "1. Open the portal\n2. Save the key" });
      emitAgent(keys.sentFiles, { type: "tool_call", id: "toolu_s", name: "AskUserQuestion", input: {} });
      addPending({
        id: "flow-steps",
        project: keys.sentFiles,
        provider: "claude",
        kind: "question",
        tool_name: "AskUserQuestion",
        tool_use_id: "toolu_s",
        at: Date.now(),
        input: { questions: [{ question: "Key saved?", options: [{ label: "Saved" }] }] },
      });
    });
    const title = page.getByRole("button", { name: /^Claude asks/ });
    await title.waitFor();
    assert.equal(await title.getAttribute("aria-expanded"), "false");
    await page.getByText("Save the key").waitFor();
    await title.click();
    await page.getByText("Saved", { exact: true }).waitFor();
  },
  "moving: a question card folds and unfolds": async () => {
    await moving();
    await start();
    await ask();
    await openChart();
    const card = page.locator("[data-card]");
    await card.waitFor();
    await settled();
    const height = async () => (await card.boundingBox()).height;
    const open = await height();
    await page.getByRole("button", { name: /^Claude asks/ }).click();
    await settled();
    assert.ok((await height()) < open / 2);
    await page.getByRole("button", { name: /^Claude asks/ }).click();
    await settled();
    assert.equal(await height(), open);
  },
};

// what the page threw, and commands without an answer in the mock, break nothing a flow looks at
const errors = [];
page.on("pageerror", error => errors.push(`page error: ${error.message}`));
// the harness's clock catches what a timer throws and only logs it
page.on("console", message => {
  const { url } = message.location();
  // the system Chrome (CI) asks for an icon, which the phone app's page does not have
  if (message.type() === "error" && !url.endsWith("/favicon.ico")) errors.push(`console error: ${message.text()} ${url}`);
});
const broken = async () => {
  const unmocked = await page.evaluate(() => [...(window.__harness?.unmocked ?? [])]);
  return [...errors.splice(0), ...unmocked.map(cmd => `${cmd} has no answer in mock-backend.ts`)];
};

let failed = 0;
for (const [name, flow] of Object.entries(flows)) {
  if (only.length && !only.some(word => name.includes(word))) continue;
  try {
    errors.length = 0;
    await flow();
    assert.deepEqual(await broken(), []);
    console.log(`ok    ${name}`);
  } catch (error) {
    failed++;
    console.log(`FAIL  ${name}\n${error.message}`);
  }
}
await browser.close();
await server.close();
process.exit(failed ? 1 : 0);
