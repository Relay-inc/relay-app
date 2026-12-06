import { test } from "node:test";
import assert from "node:assert/strict";
import {
  asksFor,
  kindOf,
  MAX_SHARED_BYTES,
  messageOf,
  parseShare,
  sizeOf,
  usable,
  whereOf,
  type Share,
} from "./share.ts";

const file = (name: string, mime: string, size = 10) => ({ name, mime, size, path: `/c/${name}` });

test("nothing shared is no share, a share with no stream is its text", () => {
  assert.equal(parseShare(null), null);
  assert.equal(parseShare("x"), null);
  assert.equal(parseShare({ subject: " ", text: "", files: [] }), null);
  assert.equal(parseShare({ subject: 3, text: ["a"], files: [null, 4] }), null);
  assert.deepEqual(parseShare({ text: " https://example.com " }), {
    subject: "",
    text: "https://example.com",
    files: [],
    where: "",
  });
});

test("a file the plugin could not copy, or that is too big, is kept with its error and left out of the send", () => {
  const share = parseShare({
    files: [
      { name: "a.pdf", mime: "application/pdf", size: 5, path: "/c/a.pdf" },
      { name: "big.zip", mime: "application/zip", size: MAX_SHARED_BYTES + 1, path: "/c/big.zip" },
      { name: "b.png", mime: "image/png", size: 0, path: "", error: "unreadable" },
      { size: 3, path: "/c/x" },
    ],
  })!;
  assert.deepEqual(
    share.files.map(f => f.error),
    [undefined, "tooBig", "unreadable", undefined],
  );
  assert.equal(share.files[3].name, "file");
  assert.equal(share.files[3].mime, "application/octet-stream");
  assert.deepEqual(
    usable(share).map(f => f.path),
    ["/c/a.pdf", "/c/x"],
  );
});

test("the kind decides the asks: mail and text get the four, pictures describe, other files summarize", () => {
  const share = (...files: ReturnType<typeof file>[]): Share => ({ subject: "", text: "", files });
  assert.equal(kindOf(share()), "text");
  assert.equal(kindOf(share(file("m.eml", "application/octet-stream"))), "mail");
  assert.equal(kindOf(share(file("m", "message/rfc822"), file("a.png", "image/png"))), "mail");
  assert.equal(kindOf(share(file("a.png", "image/png"), file("b.jpg", "image/jpeg"))), "image");
  assert.equal(kindOf(share(file("a.png", "image/png"), file("a.pdf", "application/pdf"))), "file");
  assert.deepEqual(asksFor(share()), ["estimate", "reply", "ticket", "thread"]);
  assert.deepEqual(asksFor(share(file("a.png", "image/png"))), ["describe", "context"]);
  assert.deepEqual(asksFor(share(file("a.pdf", "application/pdf"))), ["summarize", "context"]);
});

test("the message: own words first, then the shared text, then the paths of the files that went", () => {
  const share = parseShare({
    subject: "Re: invoice",
    text: "Can you check the totals?",
    files: [
      { name: "a.pdf", mime: "application/pdf", size: 5, path: "/c/a.pdf" },
      { name: "gone.pdf", mime: "application/pdf", size: 5, path: "", error: "unreadable" },
    ],
  })!;
  assert.equal(
    messageOf(share, " Draft a reply ", ["/vault/Attachments/Shared/1-a.pdf"]),
    [
      "Draft a reply",
      "Shared to Relay from my phone:\n\nSubject: Re: invoice\n\nCan you check the totals?",
      "Files shared from my phone, in the vault; read them with your tools:\n- /vault/Attachments/Shared/1-a.pdf (a.pdf, application/pdf)",
    ].join("\n\n"),
  );
  assert.equal(messageOf({ subject: "", text: "link", files: [] }, "", []), "Shared to Relay from my phone:\n\nlink");
});

test("sizes read as the chips show them", () => {
  assert.equal(sizeOf(900), "900 B");
  assert.equal(sizeOf(340 * 1024), "340 KB");
  assert.equal(sizeOf(1.5 * 1024 * 1024), "1.5 MB");
});

test("a direct share target presets the conversation it names, a new one otherwise", () => {
  const share = (where: string) => parseShare({ text: "hi", where })!;
  assert.equal(whereOf(share("c:1"), ["c:0", "c:1"]), "c:1");
  assert.equal(whereOf(share("c:9"), ["c:0", "c:1"]), null);
  assert.equal(whereOf(share("new"), ["c:0", "c:1"]), null);
  assert.equal(whereOf(share(""), ["c:0"]), null);
});
