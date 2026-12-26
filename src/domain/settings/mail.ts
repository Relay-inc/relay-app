import type { MailAcct, MailCfg } from "./types";

const same = (first: unknown, second: unknown) => JSON.stringify(first) === JSON.stringify(second);

/** The mail form after the settings changed from `was` to `now`: what the user edited in it stays, the rest follows. */
export function followMail(edit: MailCfg, was: MailCfg | undefined, now: MailCfg | undefined): MailCfg {
  const untouched = Object.fromEntries(
    Object.entries(now ?? {}).filter(([key]) => same(edit[key as keyof MailCfg], was?.[key as keyof MailCfg])),
  );
  return { ...edit, ...untouched };
}

/** The accounts that go when `next` replaces `saved` and whose app password is Relay's own (service relay-mail): the
 *  addresses to forget. One that an account in `next` still reads stays, also in other capitals (Windows' credential
 *  names ignore those). */
export function droppedPasswords(saved: MailAcct[], next: MailAcct[]) {
  const own = (list: MailAcct[]) => list.filter(account => account.keychain_service === "relay-mail");
  const used = new Set(
    own(next).flatMap(account => [account.email, account.keychain_account].map(name => name.toLowerCase())),
  );
  return own(saved)
    .map(account => account.email)
    .filter(email => !used.has(email.toLowerCase()));
}
