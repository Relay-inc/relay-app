import { test } from "node:test";
import assert from "node:assert/strict";
import { attachedIn, fileName, filesOf, picturesAsked, readsAttached, splitFiles, withFiles } from "./files.ts";
import type { Item, Pending } from "./types";

test("attached paths go after the text and come back out of it", () => {
  const sent = withFiles("look at this", ["/Users/l/Downloads/a b.pdf", "/Users/l/notes"]);
  assert.deepEqual(splitFiles(sent), { text: "look at this", files: ["/Users/l/Downloads/a b.pdf", "/Users/l/notes"] });
  assert.deepEqual(splitFiles(withFiles("", ["/x.csv"])), { text: "", files: ["/x.csv"] });
  assert.equal(withFiles("hi", []), "hi");
  assert.deepEqual(splitFiles("no files here"), { text: "no files here", files: [] });
});

test("a file's name is its last part", () => {
  assert.equal(fileName("/Users/l/a.pdf"), "a.pdf");
  assert.equal(fileName("/Users/l/folder/"), "folder");
  assert.equal(fileName("/srv/vault/Attachments/Shared/1700000000000-a.pdf"), "a.pdf");
});

const card = (tool_name: string, input: Pending["input"]): Pending => ({ id: "1", project: "c:1", tool_name, input });
test("reading an attached file or inside an attached folder needs no card, anything else does", () => {
  const attached = attachedIn([
    { kind: "me", text: "", files: ["/Users/l/a.pdf", "/Users/l/docs"] },
    { kind: "ai", text: "" },
  ]);
  assert.ok(readsAttached(card("Read", { file_path: "/Users/l/a.pdf" }), attached));
  assert.ok(readsAttached(card("Read", { file_path: "/Users/l/docs/x/y.md" }), attached));
  assert.ok(readsAttached(card("Grep", { path: "/Users/l/docs" }), attached));
  assert.ok(!readsAttached(card("Read", { file_path: "/Users/l/a.pdf.bak" }), attached));
  assert.ok(!readsAttached(card("Read", { file_path: "/Users/l/docsecret" }), attached));
  assert.ok(!readsAttached(card("Read", { file_path: "/Users/l/docs/../.ssh/id_rsa" }), attached));
  assert.ok(!readsAttached(card("Edit", { file_path: "/Users/l/a.pdf" }), attached));
  assert.ok(!readsAttached(card("Glob", { pattern: "**" }), attached));
});

test("a conversation's files come grouped, newest first, once per path", () => {
  const files = filesOf([
    { kind: "me", text: "", files: ["/u/a.pdf"], at: 1 },
    { kind: "tool", text: "", sent: { files: ["/u/chart.png", "/u/a.pdf"], caption: "here" }, at: 2 },
    { kind: "tool", text: "", artifact: { url: "https://claude.ai/a/1", path: "/u/page.html" }, at: 3 },
    { kind: "tool", text: "", artifact: { url: "https://claude.ai/a/2" }, at: 4 },
    { kind: "tool", text: "", sent: { files: ["/u/b.csv"] }, at: 5 },
    { kind: "ai", text: "", files: ["/u/not-attached"] },
  ]);
  assert.deepEqual(
    files.claude.map(file => [file.path, file.at, file.caption]),
    [
      ["/u/b.csv", 5, undefined],
      ["/u/a.pdf", 2, "here"],
      ["/u/chart.png", 2, "here"],
    ],
  );
  assert.deepEqual(files.you, []);
  assert.deepEqual(
    files.artifacts.map(file => file.path),
    ["/u/page.html"],
  );
  assert.equal(files.count, 4);
  assert.equal(filesOf(undefined).count, 0);
});

test("a question's pictures: what Claude sent since the last message, else what its tools gave back", () => {
  const shot = (url: string): Item => ({ kind: "tool", text: "", imgs: [url] });
  const sent = (...files: string[]): Item => ({ kind: "tool", text: "", sent: { files } });
  const me: Item = { kind: "me", text: "make a chart", imgs: ["blob:mine"] };
  assert.deepEqual(picturesAsked(undefined), { paths: [], urls: [] });
  assert.deepEqual(
    picturesAsked([sent("/old.png"), me]),
    { paths: [], urls: [] },
    "an earlier answer's are not asked about",
  );
  assert.deepEqual(picturesAsked([me, shot("blob:a"), sent("/a.png", "/a.xlsx"), sent("/b.JPG", "/a.png")]), {
    paths: ["/a.png", "/b.JPG"],
    urls: [],
  });
  assert.deepEqual(picturesAsked([shot("blob:old"), me, shot("blob:a"), shot(""), shot("blob:b"), shot("blob:c")], 2), {
    paths: [],
    urls: ["blob:b", "blob:c"],
  });
});
