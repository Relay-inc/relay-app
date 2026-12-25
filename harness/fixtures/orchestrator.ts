// The orchestrator (?fixture=orch): the coordinator's conversation "c:orch" and its workers as `orch_workers` returns
// them (packages/relay-orch), their transcripts, and the live `orch` events of a worker that reports.
import { NOW, iso } from "./util";

type Ev = Record<string, unknown> & { type: string };
type Report = {
  status: string;
  summary: string;
  questions: string | null;
  diff: string | null;
  flags: string[];
  options?: string[];
  files?: [string, number, number][];
};
export type Worker = {
  key: string;
  project: string | null;
  title: string;
  task: string;
  machine?: string | null;
  pr?: string | null;
  repo: string | null;
  worktree: string | null;
  branch: string | null;
  state: string;
  at: number;
  ended: number | null;
  report: Report | null;
  model?: string;
  step?: { done: number; total: number; note: string | null } | null;
  /** its `decision` trail over its whole life, oldest first: what it chose, why, a pointer to the evidence, the result */
  decisions?: { at: number; decision: string; why: string; evidence: string | null; result: string | null }[];
  answer?: string | null;
  stalled?: string | null;
  origin?: { kind: string; ref: unknown } | null;
  destination?: string | null;
};

export const ORCH = "c:orch";
const MIN = 60000;
const user = (text: string): Ev => ({ type: "user", text, images: [] });
const ai = (text: string): Ev => ({ type: "text", text, delta: false });
const time = (ms: number): Ev => ({ type: "time", at: iso(ms) });

const running: Worker = {
  key: "c:orch-w-a1",
  project: "Northwind Portal",
  title: "Fix the login redirect",
  task: "Find why SSO logins loop back to /login on staging and fix it on a branch, with a test.",
  repo: "/Users/demo/code/northwind",
  worktree: "/Users/demo/code/northwind-relay-a1",
  branch: "relay/fix-the-login-redirect-a1",
  state: "running",
  at: NOW - 100 * MIN,
  ended: null,
  report: null,
  model: "opus",
  step: { done: 2, total: 5, note: "Writing the redirect test" },
  decisions: [
    {
      at: NOW - 92 * MIN,
      decision: "Fix the cookie domain, not the redirect loop guard",
      why: "The loop only happens when the session cookie is set for the wrong host; a guard would hide it",
      evidence: "src/auth/session.ts:41",
      result: "open",
    },
    {
      at: NOW - 70 * MIN,
      decision: "Reproduce with a failing test first",
      why: "No test covers the SSO callback, so the fix needs one to stay fixed",
      evidence: "tests/auth/redirect.test.ts",
      result: "fails as expected",
    },
    {
      at: NOW - 41 * MIN,
      decision: "Set the cookie domain from the request host",
      why: "A fixed domain breaks the staging host; the config value is only a fallback",
      evidence: "a1b2c3d",
      result: "tests green",
    },
    {
      at: NOW - 18 * MIN,
      decision: "Reverted the shared-config change",
      why: "It moved the default for every environment, more than the ticket asks",
      evidence: "e4f5a6b",
      result: "reverted",
    },
  ],
};
const done: Worker = {
  key: "c:orch-w-b2",
  project: "Beacon Billing",
  title: "Patch the balance sync",
  // on the work machine: its branch went to GitHub from there
  machine: "a1b2c3d4e5f6",
  pr: "https://github.com/northwind/api/pull/58",
  task: "Replace add() with replace() in the balance sync, cover both orders of arrival with a test.",
  repo: "/Users/demo/code/beacon",
  worktree: "/Users/demo/code/beacon-relay-b2",
  branch: "relay/patch-the-balance-sync-b2",
  state: "done",
  model: "sonnet",
  at: NOW - 100 * MIN,
  ended: NOW - 21 * MIN,
  report: {
    status: "done",
    summary:
      "Balances now use `replace()`. The new test covers a credit note arriving before and after its invoice, 38 of 38 dossiers match on the dump.",
    questions: "- Deploy to staging tonight, or wait for the client's go?",
    diff: " src/Billing/BalanceSync.php       |  3 ++-\n tests/Billing/BalanceSyncTest.php | 14 +++++++++++---\n 2 files changed, 13 insertions(+), 4 deletions(-)",
    flags: ["branch main moved"],
    options: ["Deploy tonight", "Wait for the client"],
    files: [
      ["src/Billing/BalanceSync.php", 2, 1],
      ["tests/Billing/BalanceSyncTest.php", 11, 3],
    ],
  },
};
const silent: Worker = {
  key: "c:orch-w-c3",
  project: "Harbor CRM",
  title: "Summarise the contact sync options",
  task: "Compare full resync, incremental and webhooks for the contact import, one paragraph each.",
  repo: null,
  worktree: null,
  branch: null,
  state: "silent",
  model: "haiku",
  at: NOW - 100 * MIN,
  ended: NOW - 80 * MIN,
  report: null,
};
// a board pipeline's worker: picked from the board, a ticket over the project's two repos, a PR opened by Relay in each
const ticketed: Worker = {
  key: "c:orch-w-d4",
  project: "Northwind Portal",
  title: "Export invoices as CSV",
  task: 'Ticket #412 "Export invoices as CSV"',
  repo: "/Users/demo/code/northwind",
  worktree: "/Users/demo/code/northwind-relay-d4",
  branch: "relay/export-invoices-as-csv-d4",
  state: "done",
  at: NOW - 130 * MIN,
  ended: NOW - 35 * MIN,
  report: {
    status: "done",
    summary:
      "Invoices export as CSV from the list's menu, one row per invoice line. Tests for the empty list and for amounts in another currency.",
    questions: null,
    diff: "northwind-api:\n src/Invoice/CsvExport.php | 61 ++++++++++\n tests/Invoice/CsvExportTest.php | 48 +++++++++\n 2 files changed, 109 insertions(+)\n\nnorthwind:\n src/invoices/ExportMenu.tsx | 14 ++++\n 1 file changed, 14 insertions(+)",
    flags: [],
    files: [
      ["northwind-api/src/Invoice/CsvExport.php", 61, 0],
      ["northwind-api/tests/Invoice/CsvExportTest.php", 48, 0],
      ["northwind/src/invoices/ExportMenu.tsx", 14, 0],
    ],
  },
  ticket: {
    pipeline: "Northwind Portal",
    provider: "productive",
    project: "p1",
    board: "f1",
    card: "900103",
    number: "412",
    title: "Export invoices as CSV",
    url: "https://app.productive.io/40001/tasks/900103",
  },
  base_branch: "develop",
  pr: "https://github.com/acme/northwind/pull/88",
  board: `done:${NOW - 35 * MIN}`,
  trees: [
    {
      repo: "/Users/demo/code/northwind",
      worktree: "/Users/demo/code/northwind-relay-d4",
      start: "a1b2c3d",
      base: "develop",
      checks: "pnpm install && pnpm test",
      pr: "https://github.com/acme/northwind/pull/88",
      pr_error: null,
    },
    {
      repo: "/Users/demo/code/northwind-api",
      worktree: "/Users/demo/code/northwind-api-relay-d4",
      start: "e4f5a6b",
      base: "develop",
      checks: "composer install -q && vendor/bin/phpunit",
      pr: "https://github.com/acme/northwind-api/pull/31",
      pr_error: null,
    },
  ],
};
export const workers: Worker[] = [running, done, silent, ticketed];

// ?fixture=pipeline-orch: the board pipeline of Northwind Portal with its tickets: one building, one whose agent asks a
// question (in the input column), a failed run and a done without a PR. Each card is a task of the Productive board
// (fixtures/integrations.ts)
const pipelineTicket = (card: string, number: string, title: string) => ({
  pipeline: "Northwind Portal",
  provider: "productive",
  project: "p1",
  board: "f1",
  card,
  number,
  title,
  url: `https://app.productive.io/40001/tasks/${card}`,
});
const building = {
  ...running,
  key: "c:orch-w-p1",
  project: "Northwind Portal",
  title: "Plant the apple trees",
  task: 'Ticket #415 "Plant the apple trees"',
  branch: "relay/plant-the-apple-trees-p1",
  model: undefined,
  at: NOW - 12 * MIN,
  step: { done: 2, total: 5, note: "Rows in the north field" },
  decisions: [],
  ticket: pipelineTicket("900102", "415", "Plant the apple trees"),
  base_branch: "develop",
  pr: null,
  pr_error: null,
  board: null,
};
const asking = {
  ...building,
  key: "c:orch-w-p2",
  title: "Import the orchard map",
  task: 'Ticket #414 "Import the orchard map"',
  branch: "relay/import-the-orchard-map-p2",
  state: "blocked",
  step: null,
  at: NOW - 70 * MIN,
  ended: NOW - 25 * MIN,
  report: {
    status: "blocked",
    summary: "The map importer reads both layers, nothing is written yet.",
    questions: "The map has two layers for the north field. Import the newest one, or merge both?",
    diff: null,
    flags: [],
    options: ["The newest one", "Merge both"],
  },
  ticket: pipelineTicket("900100", "414", "Import the orchard map"),
  board: `blocked:${NOW - 25 * MIN}`,
};
const failing = {
  ...asking,
  key: "c:orch-w-p4",
  title: "Water the seedlings",
  task: 'Ticket #417 "Water the seedlings"',
  branch: "relay/water-the-seedlings-p4",
  state: "failed",
  at: NOW - 90 * MIN,
  ended: NOW - 60 * MIN,
  report: {
    status: "failed",
    summary: "The irrigation tests fail on a missing fixture file.",
    questions: null,
    diff: null,
    flags: [],
  },
  ticket: pipelineTicket("900108", "417", "Water the seedlings"),
  board: `failed:${NOW - 60 * MIN}`,
};
const nopr = {
  ...asking,
  key: "c:orch-w-p5",
  title: "Label the crates",
  task: 'Ticket #418 "Label the crates"',
  branch: "relay/label-the-crates-p5",
  state: "done",
  at: NOW - 110 * MIN,
  ended: NOW - 95 * MIN,
  report: {
    status: "done",
    summary: "The crate labels already print the harvest date, nothing to change.",
    questions: null,
    diff: null,
    flags: [],
  },
  ticket: pipelineTicket("900113", "418", "Label the crates"),
  pr: null,
  pr_error: "nothing to push",
  board: `done:${NOW - 95 * MIN}`,
};
export const pipeOrchWorkers = [building, asking, failing, nopr];

// ?fixture=pipeline-orch: the pipeline's own conversation (orch.rs pipe_key) as it reads after a pass: Relay's facts
// (one ticket waiting with a question and options, one stuck, one a person took to review), the user's answer, the
// coordinator's reply. The ticket rows' workers are pipeOrchWorkers above
export const PIPE = "c:orch:Northwind Portal";
const t = (n: string) => `https://app.productive.io/40001/tasks/${n}`;
const DIGEST = `[Relay] Pipeline Northwind Portal: 1 waiting on you, 1 stuck, 1 done by Relay, 1 running.

Waiting on you:
- #414, in Input: the agent asks. [ticket](${t("900100")}) · [agent](relay://worker?key=${asking.key})
<ticket>
Import the orchard map
Column on the board: Input
Question: ${asking.report.questions}
Options: ${asking.report.options.join(" | ")}
</ticket>

Stuck:
- #417, in Input: the run failed. [ticket](${t("900108")}) · [agent](relay://worker?key=${failing.key})
<ticket>
Water the seedlings
Column on the board: Input
The agent's summary: ${failing.report.summary}
</ticket>

Done by Relay:
- #418: a person moved it to Review, Relay follows its PR now

Running:
- #415, in Busy: its agent builds (step 2 of 5). [ticket](${t("900102")}) · [agent](relay://worker?key=${building.key})
<ticket>
Plant the apple trees
Column on the board: Busy
The agent's step: Rows in the north field
</ticket>`;
export const PIPE_MARKER = "Next step is yours";
export function pipeHistory(key: string): Ev[] | null {
  if (key !== PIPE) return null;
  return [
    time(NOW - 24 * MIN),
    user(DIGEST),
    ai(
      `**Waiting on you**\n- [#414 Import the orchard map](${t("900100")}): the map has two layers for the north field. Import the newest one, or merge both? ([agent](relay://worker?key=${asking.key}))\n\n**Stuck**\n- [#417 Water the seedlings](${t("900108")}): the irrigation tests fail on a missing fixture file. ([agent](relay://worker?key=${failing.key}))\n\n**Relay did**\n- #418 Label the crates: someone moved it to Review, Relay follows its PR now.\n\n**Running**\n- [#415 Plant the apple trees](${t("900102")}), step 2 of 5.`,
    ),
    time(NOW - 6 * MIN),
    user("414: merge both layers, the newest wins where they overlap"),
    ai(
      `Done on #414 Import the orchard map: posted on the ticket as a comment: "merge both layers, the newest wins where they overlap". Its agent picks the ticket up again. ${PIPE_MARKER} on #417: try it again, or take it over?`,
    ),
  ];
}

const REPORT = `[Relay] Report from worker ${done.key} (Beacon Billing, "Patch the balance sync"): done

${done.report!.summary}

Questions for the user:
${done.report!.questions}

Branch ${done.branch} in ${done.worktree}

Diff (read by Relay):
${done.report!.diff}

Flags:
- branch main moved`;
export const REPORT_MARKER = "Beacon is done on its branch";

export function history(key: string): Ev[] | null {
  if (key === ORCH)
    return [
      time(NOW - 100 * MIN),
      user(
        "Fix the Northwind login redirect, patch the Beacon balance sync and summarise the Harbor contact sync options.",
      ),
      ai("Three workers started, one per project. Their reports come back here."),
      time(NOW - 21 * MIN),
      user(REPORT),
      ai(
        `${REPORT_MARKER}. One question for you: deploy to staging tonight, or wait for the client's go? Northwind still runs.`,
      ),
    ];
  const worker = workers.find(w => w.key === key);
  if (!worker) return null;
  return [
    time(worker.at),
    user(`[Relay] ${worker.task}\n\nWork in ${worker.worktree ?? "the vault"}. End with report.`),
    ai(worker.report ? worker.report.summary : "Reading the project note first."),
  ];
}

/** The live `orch` events: a new worker starts, the running one reports into the coordinator. */
export function live(): Ev[] {
  const started: Worker = {
    key: "c:orch-w-d4",
    project: "Atlas Logistics",
    title: "Draft the depot import ticket",
    task: "Write the ticket for the depot import script, acceptance criteria included.",
    repo: null,
    worktree: null,
    branch: null,
    state: "running",
    at: NOW - MIN,
    ended: null,
    report: null,
  };
  const report: Report = {
    status: "blocked",
    summary: "The loop comes from the SSO callback URL on staging, it still points at the old domain.",
    questions: "Can I change the callback URL in the staging IdP, or does the client do that?",
    diff: null,
    flags: [],
    options: ["Change it yourself", "Ask the client", "I'll do it"],
  };
  return [
    { type: "worker", worker: started },
    { type: "worker", worker: { ...running, state: "blocked", ended: NOW, report } },
    {
      type: "sent",
      key: ORCH,
      text: `[Relay] Report from worker ${running.key} (Northwind Portal, "${running.title}"): blocked\n\n${report.summary}\n\nQuestions for the user:\n${report.questions}`,
    },
  ];
}

// ?fixture=pipeline-strip: the pipeline's stage strip and its cards. Two agents build (one on a step, one in Relay's
// review), one ticket waits for review (a PR in each repo, one CI passed and one running, two new comments), and three
// wait on the user: a question with options, a plan, a failed run. The pick column's three tickets are up next
// (fixtures/integrations.ts: the cards of the To do list). ?fixture=pipeline-strip-paused: the pipeline paused, one agent
// looks stuck and one ticket a person moved on the board
const API = "/Users/demo/code/northwind-api";
const PORTAL = "/Users/demo/code/northwind";
const tree = (repo: string, pr: string | null) => ({
  repo,
  worktree: `${repo}-relay`,
  start: "abc123",
  base: "develop",
  checks: "",
  pr,
  pr_error: null,
});
const base = {
  ...building,
  base_branch: "develop",
  decisions: [],
  report: null,
  trees: [] as ReturnType<typeof tree>[],
};
const PR_API = "https://github.com/acme/northwind-api/pull/187";
const PR_PORTAL = "https://github.com/acme/northwind-portal/pull/221";
const stripBuilding = (paused: boolean) => ({
  ...base,
  key: "c:orch-w-s1",
  title: "Export orders as CSV",
  task: 'Ticket #412 "Export orders as CSV"',
  branch: "relay/412-export-orders-csv",
  model: "opus",
  at: NOW - (paused ? 41 : 14) * MIN,
  step: { done: paused ? 4 : 3, total: 7, note: paused ? "running the export test" : "writing the migration" },
  ticket: pipelineTicket("900102", "412", "Export orders as CSV"),
  trees: [tree(API, null)],
  stalled: paused ? "No output for 23 min. A permission card in its conversation is unanswered." : null,
});
const stripReviewing = {
  ...base,
  key: "c:orch-w-s2",
  title: "Bulk edit product prices",
  task: 'Ticket #409 "Bulk edit product prices"',
  branch: "relay/409-bulk-edit-prices",
  model: "sonnet",
  at: NOW - 38 * MIN,
  step: null,
  phase: "review",
  rounds: 0,
  ticket: pipelineTicket("900107", "409", "Bulk edit product prices"),
  trees: [tree(API, null), tree(PORTAL, null)],
};
const stripInReview = {
  ...base,
  key: "c:orch-w-s3",
  title: "Guest checkout keeps the cart",
  task: 'Ticket #398 "Guest checkout keeps the cart"',
  branch: "relay/398-guest-checkout-cart",
  model: "sonnet",
  state: "done",
  at: NOW - 80 * MIN,
  ended: NOW - 60 * MIN,
  step: null,
  board: `done:${NOW - 60 * MIN}`,
  pr: PR_PORTAL,
  ticket: pipelineTicket("900103", "398", "Guest checkout keeps the cart"),
  trees: [tree(PORTAL, PR_PORTAL), tree(API, PR_API)],
  report: { status: "done", summary: "Done.", questions: null, diff: null, flags: [] },
};
const stripAsking = {
  ...asking,
  key: "c:orch-w-s4",
  title: "Discount codes on one order",
  task: 'Ticket #405 "Discount codes on one order"',
  branch: "relay/405-discount-codes",
  model: "opus",
  at: NOW - 70 * MIN,
  ended: NOW - 6 * MIN,
  board: `blocked:${NOW - 6 * MIN}`,
  ticket: pipelineTicket("900100", "405", "Discount codes on one order"),
  report: {
    status: "blocked",
    summary: "",
    questions: "A customer can enter two codes. Should the second code replace the first, or should they stack?",
    diff: null,
    flags: [],
    options: ["Replace the first code", "Let them stack", "Stack, at most two codes"],
  },
};
const stripPlan = {
  ...asking,
  key: "c:orch-w-s5",
  title: "Gift wrap option at checkout",
  task: 'Ticket #419 "Gift wrap option at checkout"',
  branch: "relay/419-gift-wrap",
  model: "sonnet",
  at: NOW - 50 * MIN,
  ended: NOW - 11 * MIN,
  board: `blocked:${NOW - 11 * MIN}`,
  ticket: pipelineTicket("900105", "419", "Gift wrap option at checkout"),
  report: {
    status: "blocked",
    summary: "",
    questions:
      "Plan for approval:\n\n1. Add a gift wrap line item with its own price in northwind-api\n2. Show a gift wrap checkbox and note field in the checkout\n3. Print the gift note on the packing slip, not on the invoice",
    diff: null,
    flags: [],
  },
};
const stripFailed = {
  ...failing,
  key: "c:orch-w-s6",
  title: "Fix rounding on VAT totals",
  task: 'Ticket #416 "Fix rounding on VAT totals"',
  branch: "relay/416-vat-rounding",
  model: "opus",
  at: NOW - 90 * MIN,
  ended: NOW - 30 * MIN,
  board: `failed:${NOW - 30 * MIN}`,
  ticket: pipelineTicket("900110", "416", "Fix rounding on VAT totals"),
  report: {
    status: "failed",
    summary:
      "The run ended without a PR: the totals test in northwind-api still fails by one cent on orders with three or more lines.",
    questions: null,
    diff: null,
    flags: [],
  },
};
// moved on by a person: it is done with a PR in review, its card now sits in another list
const stripMoved = {
  ...stripInReview,
  key: "c:orch-w-s7",
  title: "Search by SKU",
  ticket: pipelineTicket("900105", "391", "Search by SKU"),
  trees: [tree(PORTAL, "https://github.com/acme/northwind-portal/pull/219")],
  pr: "https://github.com/acme/northwind-portal/pull/219",
};
export const pipeStripWorkers = [
  stripBuilding(false),
  stripReviewing,
  stripInReview,
  stripAsking,
  stripPlan,
  stripFailed,
];
export const pipeStripPausedWorkers = [stripBuilding(true), stripReviewing, stripInReview, stripMoved];
/** What gh says about the strip fixture's PRs: the checks of each, and what reviewers wrote on the first */
export const pipeStripPrs = (paused: boolean): Record<string, Record<string, unknown>> => ({
  [PR_PORTAL]: {
    checks: [{ status: "COMPLETED", conclusion: "SUCCESS" }],
    // the new comments only where the pipeline is paused: running, it sends them to the agent at once
    comments: paused
      ? [
          { author: { login: "sam" }, body: "Could the cart key move to a constant?", createdAt: iso(NOW - 20 * MIN) },
          { author: { login: "alex" }, body: "Same for the guest id.", createdAt: iso(NOW - 15 * MIN) },
        ]
      : [],
  },
  [PR_API]: { checks: [{ status: "IN_PROGRESS", conclusion: "" }] },
});
export function pipeStripHistory(key: string, paused: boolean): Ev[] | null {
  if (key !== PIPE) return null;
  return paused
    ? [
        time(NOW - 20 * MIN),
        ai(
          "Pass at 10:02:\n\n- #412: no output for 23 min; a permission card waits in its conversation.\n- #398: moved on to QA by a person, details below.",
        ),
        time(NOW - 18 * MIN),
        user("Pause for now, I want to look at #412 first."),
        ai("Paused. #409 finishes its checks; I won't pick up anything new until you resume."),
      ]
    : [
        time(NOW - 40 * MIN),
        ai("Picked #412 and #409. #398 has open pull requests in northwind-portal and northwind-api."),
        time(NOW - 30 * MIN),
        user("Keep #417 for after Friday's release, it touches checkout."),
        ai("Noted. #417 stays in Up next until you say go."),
        time(NOW - 7 * MIN),
        ai(
          "Pass at 09:41:\n\n- #405: waits on you, should discount codes stack or replace each other?\n- #409: the agent is done, review round 1/3 is running.\n- #398: 2 new review comments; CI still running in northwind-api.",
        ),
      ];
}

// ?fixture=slack: a trusted person tagged Relay in #northwind-portal (#711): the thread's conversation, answered and
// posted in the thread, then a follow-up Relay is working on
export const MENTION = "c:orch-w-s1";
export const mention: Worker = {
  key: MENTION,
  project: "Northwind Portal",
  title: "Is the invoice export live on staging?",
  task: "Is the invoice export live on staging?",
  repo: null,
  worktree: null,
  branch: null,
  state: "running",
  at: NOW - 12 * MIN,
  ended: null,
  report: null,
  origin: {
    kind: "thread",
    ref: {
      channel: "C01NWPORTAL",
      channelName: "northwind-portal",
      dm: false,
      thread: "1790000000.000100",
      user: "U0JAN",
      name: "Jan Claes",
      me: false,
      link: "https://northwind.slack.com/archives/C01NWPORTAL/p1790000000000100",
      post: true,
    },
  },
  destination: "thread",
};
const slackTurn = (name: string, text: string, rest = "") =>
  `[Relay] Slack · ${name}\n\n<slack>\n${text}\n</slack>${rest}`;
export function mentionHistory(key: string): Ev[] | null {
  if (key !== MENTION) return null;
  return [
    time(NOW - 12 * MIN),
    user(
      slackTurn(
        "Jan Claes",
        "Is the invoice export live on staging?",
        '\n\nProject: "Northwind Portal". Read its project note first.',
      ),
    ),
    ai(
      "Yes. The CSV export from PR #88 was deployed to staging yesterday at 16:40; the menu item is under Invoices › Export. Production is still on the previous release.",
    ),
    time(NOW - 3 * MIN),
    user(slackTurn("Jan Claes", "Can it also export credit notes?")),
  ];
}
