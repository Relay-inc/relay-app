import assert from "node:assert/strict";
import { test } from "node:test";
import { droppedPasswords, followMail } from "./mail.ts";

const own = (email: string) => ({ email, keychain_service: "relay-mail", keychain_account: email });

test("the mail form follows a save elsewhere and keeps what was edited in it", () => {
  const was = { on: true, account: "", accounts: [own("a@example.com"), own("b@example.com")] };
  const now = { ...was, on: false, account: "b@example.com" };
  assert.deepEqual(followMail(was, was, now), now);
  const edited = { ...was, accounts: [own("a@example.com")] };
  assert.deepEqual(followMail(edited, was, now), { ...now, accounts: edited.accounts });
});

test("only the passwords of the accounts removed are forgotten", () => {
  const brought = { email: "c@example.com", keychain_service: "other-imap", keychain_account: "work" };
  const saved = [own("a@example.com"), own("b@example.com"), brought];
  assert.deepEqual(droppedPasswords(saved, [own("a@example.com")]), ["b@example.com"]);
  assert.deepEqual(droppedPasswords(saved, saved), []);
  // another account still reads the entry of the one removed
  const alias = { ...own("b@example.com"), email: "alias@example.com" };
  assert.deepEqual(droppedPasswords(saved, [own("a@example.com"), alias]), []);
  assert.deepEqual(droppedPasswords(saved, [own("A@example.com"), own("b@example.com")]), []);
});
