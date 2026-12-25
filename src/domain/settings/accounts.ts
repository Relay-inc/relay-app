import type { Limits } from "../agents/types";
import type { AgentCfg } from "./types";

/** An extra login of an agent: its config folder (CLAUDE_CONFIG_DIR for Claude Code). */
export type Account = { name: string; dir: string };
/** `active` when each new conversation starts on whichever account has the most room then (agents.rs MOST_ROOM). */
export const MOST_ROOM = "most-room";
/** An agent's logins as settings.agents.providers.<id> keeps them: the extra folders, the one new conversations start
 *  on ("" the CLI's own folder, MOST_ROOM the one with the most room), and whether a conversation moves on when its
 *  account's limits run out. */
/** A conversation's own account (a config folder, "" the CLI's own) and limit rule (auto-switch), over Settings ›
 *  Agents; a key left out follows Settings. */
export type ConversationPin = { account?: string; auto?: boolean };
/** How a conversation answers its own questions while nobody is there: "" asks the user, `decide` hands the choice
 *  back to the agent, `recommended` and `first` pick an option. `live`: it runs, so its host can take a change. */
export type AnswerMode = "" | "decide" | "recommended" | "first";
export type ConversationAnswers = { mode: AnswerMode; live: boolean };
/** The account a conversation's next message runs on: its config folder ("" the CLI's own), the login's address when
 *  known, and the work machine's name when it is one of that machine's logins. */
export type RunsOn = {
  account: string;
  email?: string | null;
  machine?: string;
  // a work machine's logins to pick from, `account` as `@<machine>:<folder>`, its own login first
  logins?: { account: string; email?: string | null; limits?: Limits | null }[];
};
export type Accounts = { accounts: Account[]; active: string; auto: boolean };

export const accountsOf = (config: AgentCfg): Accounts => ({
  accounts: (config.accounts as Account[] | undefined) ?? [],
  active: (config.active as string | undefined) ?? "",
  auto: config.auto === true,
});

/** A picked folder as a new account, named after the folder without its dot; a folder already listed adds nothing. */
export function addAccount(now: Accounts, dir: string): Accounts | null {
  if (!dir || now.accounts.some(account => account.dir === dir)) return null;
  return { ...now, accounts: [...now.accounts, { name: dir.split("/").pop()!.replace(/^\./, ""), dir }] };
}

/** The account under a new name, trimmed; a blank name changes nothing (null). */
export function renameAccount(now: Accounts, index: number, name: string): Accounts | null {
  const trimmed = name.trim();
  if (!trimmed) return null;
  return {
    ...now,
    accounts: now.accounts.map((account, i) => (i === index ? { ...account, name: trimmed } : account)),
  };
}

/** Without the account; new conversations go back to the CLI's own folder when it was the active one. */
export const removeAccount = (now: Accounts, index: number): Accounts => ({
  ...now,
  accounts: now.accounts.filter((_, i) => i !== index),
  active: now.active === now.accounts[index]?.dir ? "" : now.active,
});
