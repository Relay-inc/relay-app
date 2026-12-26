// Mail (60 mails over two pages), GitHub PRs, a Productive board (JSON:API as integration_call returns it), usage and agents.
import windowActions from "../../commands/window.json";
import { NOW, HOUR, DAY, iso, rng } from "./util";
import { MAIL_ACCOUNT, MAIL_ACCOUNT_2 } from "./vault";
import { LONG_KEY, sidOf, conversations } from "./conversations";

// ---------- mail
const SENDERS = [
  ["Sofie Claes", "sofie@northwind.example"],
  ["Billing team", "billing@beacon.example"],
  ["GitHub", "noreply@github.com"],
  ["Jonas Peeters", "jonas@atlas-logistics.example"],
  [null, "alerts@monitoring.example"],
  ["Marie Dubois", "marie@orchard-health.example"],
  ["Accountant", "office@accounting.example"],
  ["Harbor CRM", "support@harbor.example"],
  ["Tom Willems", "tom@acme.example"],
] as const;
const SUBJECTS = [
  "Acceptance checklist portal v2",
  "Double balances on dossier D-1042",
  "[acme/northwind-portal] PR #412 review requested",
  "Depot coordinates",
  "Alert: staging CPU above 90%",
  "Intake form French translation",
  "Invoice September",
  "API deprecation notice",
  "Lunch Thursday?",
  "Re: Planner demo",
  "Your weekly report",
  "Contract renewal",
];
export const mails = Array.from({ length: 60 }, (_, i) => {
  const [name, email] = SENDERS[i % SENDERS.length];
  return {
    id: String(5000 - i),
    account: MAIL_ACCOUNT,
    subject: SUBJECTS[i % SUBJECTS.length] + (i >= SUBJECTS.length ? ` (${Math.floor(i / SUBJECTS.length) + 1})` : ""),
    date: iso(NOW - i * 3.3 * HOUR - 11 * 60000),
    unread: i % 3 === 0 || i < 4,
    from: [{ name, email }],
    to: [{ name: "Lena", email: MAIL_ACCOUNT }],
    attachments: i % 5 === 1,
  };
});
// the second account (a generic IMAP server): 8 mails over the last week, merged into the one inbox by date
const STUDIO = [
  ["Lead form: custom planning tool", "Tom Willems", "tom@willems-bouw.example"],
  ["Quote request intranet", "Eva Maes", "eva@maes-advocaten.example"],
  ["Your domain renews in 30 days", null, "noreply@registrar.example"],
  ["Re: Wedding photos selection", "Lotte & Bram", "lotte@example.net"],
  ["Invoice 2026-031 paid", "Bookkeeping", "noreply@books.example"],
  ["Coffee next week?", "Kim De Smet", "kim@example.net"],
  ["New login on your account", null, "security@registrar.example"],
  ["Portfolio site feedback", "Eva Maes", "eva@maes-advocaten.example"],
] as const;
export const studioMails = STUDIO.map(([subject, name, email], i) => ({
  id: String(700 - i),
  account: MAIL_ACCOUNT_2,
  subject,
  date: iso(NOW - (i * 21 + 2) * HOUR - 7 * 60000),
  unread: i < 2,
  from: [{ name, email }],
  to: [{ name: "Lena", email: MAIL_ACCOUNT_2 }],
  attachments: false,
}));
export const STUDIO_MAIL = studioMails[0];
// the machine-sent senders the backend puts under Other with the experimental split (bulk headers, noreply-style, never written to)
const OTHER = new Set([
  "noreply@github.com",
  "alerts@monitoring.example",
  "noreply@registrar.example",
  "noreply@books.example",
  "security@registrar.example",
]);
/** mail_list: one account's page of 50, newest first, without the mails archived or deleted (`gone`, "account:id"). Every
 *  row says `other`, true only with the split on (the experimental mail flag). */
export const mailPage = (account: string, page: number, gone = new Set<string>(), split = false) =>
  (account === MAIL_ACCOUNT_2 ? studioMails : mails)
    .filter(m => !gone.has(`${m.account}:${m.id}`))
    .slice((page - 1) * 50, page * 50)
    .map(m => ({ ...m, other: split && OTHER.has(m.from[0].email) }));
export const OTHER_MAIL = mails[2]; // GitHub, under Other with the split
export const PLAIN_MAIL = mails[0]; // plain text with a quoted reply
export const HTML_MAIL = mails[1]; // html
export function mailBody(id: string) {
  const index = mails.findIndex(m => m.id === id);
  const message = mails[index] ?? studioMails.find(m => m.id === id) ?? mails[0];
  const isHtml = index % 3 === 1;
  const text = `Hi Lena,\n\nThanks for the update on "${message.subject}". Two things before we sign off:\n\n1. The export should include the VAT column.\n2. Can the viewer role see the invoices?\n\nSee https://northwind.example/acceptance for the list.\n\nKind regards,\n${message.from[0].name ?? message.from[0].email}\n\nOn Wed 30 Sep 2026 at 16:02, Lena <${MAIL_ACCOUNT}> wrote:\n> Hi,\n> The portal is on staging, the checklist is attached.\n> > Earlier: can we have it before October?\n> Lena`;
  const html = isHtml
    ? // with the backend's own CSP (src-tauri/src/mail/render.rs), and a signature with a remote logo: blocked until "Load images"
      `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:"></head><body style="font-family:Helvetica,Arial,sans-serif;color:#222;margin:0"><table width="100%" cellpadding="0" cellspacing="0" style="background:#f4f5f7"><tr><td align="center" style="padding:24px"><table width="560" style="background:#fff;border-radius:8px;padding:24px"><tr><td><h1 style="font-size:20px;margin:0 0 12px;color:#1f3a8a">Balance report</h1><p>Dossier <b>D-1042</b> shows two balances since 28 September.</p><table width="100%" style="border-collapse:collapse;font-size:14px"><tr style="background:#eef2ff"><th align="left" style="padding:6px">Date</th><th align="right" style="padding:6px">Amount</th></tr><tr><td style="padding:6px">28/09</td><td align="right" style="padding:6px">€1.240,00</td></tr><tr><td style="padding:6px">29/09</td><td align="right" style="padding:6px">€1.000,00</td></tr></table><p style="margin-top:16px"><a href="https://beacon.example/dossiers/D-1042" style="background:#1f3a8a;color:#fff;padding:8px 14px;border-radius:6px;text-decoration:none">Open dossier</a></p><p style="color:#888;font-size:12px">You receive this because you are on the billing list.</p></td></tr></table></td></tr></table><table style="margin:16px 24px;font-size:13px;color:#444"><tr><td><img src="https://beacon.example/logo.png" width="96" height="24" alt="Beacon"></td></tr><tr><td style="padding-top:8px"><b>Beacon Billing</b><br>Account team<br>+32 9 000 00 00 — Kompasplein 19, 9000 Gent</td></tr></table></body></html>`
    : null;
  return {
    text,
    html,
    attachments: message.attachments
      ? [{ index: 0, name: "checklist.pdf", size: 182_400, mime: "application/pdf" }]
      : [],
  };
}

// ---------- GitHub
const pr = (number: number, title: string, repo: string, extra: Record<string, unknown>) => ({
  number,
  title,
  url: `https://github.com/${repo}/pull/${number}`,
  repo,
  draft: false,
  created: iso(NOW - number * 3 * HOUR),
  updated: iso(NOW - number * HOUR),
  author: "lena",
  review: null,
  ci: "SUCCESS",
  project: null,
  ...extra,
});
export const prs = {
  review: [
    pr(412, "Fix the SSO redirect loop on the portal", "acme/northwind-portal", {
      author: "sofie-dev",
      review: "REVIEW_REQUIRED",
      ci: "FAILURE",
      project: "Northwind Portal",
    }),
    // two PRs on ticket #312: reviewed together
    pr(418, "312 Two-factor: QR enrolment screen", "acme/northwind-portal", {
      author: "sofie-dev",
      review: "REVIEW_REQUIRED",
      project: "Northwind Portal",
    }),
    pr(419, "312 Two-factor: enforce on login", "acme/northwind-portal", {
      author: "sofie-dev",
      review: "REVIEW_REQUIRED",
      project: "Northwind Portal",
    }),
    pr(88, "Replace balance instead of adding it", "acme/beacon-billing", {
      author: "tom-w",
      review: "REVIEW_REQUIRED",
      ci: "PENDING",
      project: "Beacon Billing",
    }),
    pr(57, "Contact sync: incremental cursor", "acme/harbor-crm", {
      author: "jonas-p",
      review: "CHANGES_REQUESTED",
      ci: "SUCCESS",
      project: "Harbor CRM",
    }),
  ],
  mine: [
    pr(415, "Invoice export with VAT column", "acme/northwind-portal", {
      review: "APPROVED",
      project: "Northwind Portal",
    }),
    pr(21, "Upgrade to PHP 8.5", "acme/kestrel-api", { draft: true, ci: null, project: "Kestrel API" }),
    pr(9, "Holiday banner", "acme/delmas-shop", { review: "APPROVED", ci: "SUCCESS", project: "Delmas Bakery" }),
    // yours on ticket #312, in two repos: grouped under the ticket
    pr(420, "312 Two-factor: recovery codes", "acme/northwind-portal", { draft: true, project: "Northwind Portal" }),
    pr(77, "312 Two-factor: recovery codes API", "acme/northwind-api", { draft: true, project: "Northwind Portal" }),
    // yours on ticket #309, nobody else's PRs on it: only reviewable through the PR list
    pr(421, "309 Audit log export: query", "acme/northwind-portal", {
      review: "REVIEW_REQUIRED",
      ci: "SUCCESS",
      project: "Northwind Portal",
    }),
    pr(422, "309 Audit log export: download", "acme/northwind-portal", {
      review: "REVIEW_REQUIRED",
      ci: "SUCCESS",
      project: "Northwind Portal",
    }),
  ],
};
const actor = (login: string) => ({ login, name: login });
export function prDetail(repo: string, number: number) {
  const row = [...prs.review, ...prs.mine].find(p => p.repo === repo && p.number === number) ?? prs.review[0];
  return {
    number: row.number,
    title: row.title,
    url: row.url,
    state: "OPEN",
    isDraft: row.draft,
    author: actor(String(row.author)),
    createdAt: row.created,
    headRefName: "fix/sso-redirect",
    headRefOid: "4f1c2d3e5a6b7c8d9e0f1a2b3c4d5e6f7a8b9c0d",
    baseRefName: "main",
    additions: 148,
    deletions: 37,
    changedFiles: 6,
    mergeable: "MERGEABLE",
    reviewDecision: row.review,
    body: "## What\n\nThe SSO callback stored the return URL **after** the redirect, so a second login looped.\n\n- Store the return URL before redirecting\n- Add a regression test\n\n```ts\nsession.set('returnTo', url);\nreturn redirect(ssoUrl);\n```\n\nCloses #398.",
    commits: {
      nodes: [
        {
          commit: {
            statusCheckRollup: {
              state: row.ci ?? "PENDING",
              contexts: {
                nodes: [
                  {
                    name: "test (8.5)",
                    conclusion: "SUCCESS",
                    status: "COMPLETED",
                    detailsUrl: "https://github.com/acme/x/actions/runs/1",
                  },
                  {
                    name: "lint",
                    conclusion: "SUCCESS",
                    status: "COMPLETED",
                    detailsUrl: "https://github.com/acme/x/actions/runs/2",
                  },
                  {
                    name: "e2e (staging)",
                    conclusion: "FAILURE",
                    status: "COMPLETED",
                    detailsUrl: "https://github.com/acme/x/actions/runs/3",
                  },
                  { context: "deploy/preview", state: "PENDING", targetUrl: "https://preview.example" },
                ],
              },
            },
          },
        },
      ],
    },
    reviewRequests: { nodes: [{ requestedReviewer: actor("lena") }] },
    comments: {
      nodes: [
        {
          author: actor("sofie-dev"),
          createdAt: iso(NOW - 20 * HOUR),
          body: "Tested on staging, the loop is gone for me.",
        },
        { author: null, createdAt: iso(NOW - 18 * HOUR), body: "Deploy preview ready." },
      ],
    },
    reviews: {
      nodes: [
        {
          author: actor("tom-w"),
          createdAt: iso(NOW - 10 * HOUR),
          state: "COMMENTED",
          body: "One question on the session key.",
        },
      ],
    },
    reviewThreads: {
      nodes: [
        {
          path: "src/auth/callback.ts",
          line: 42,
          isResolved: false,
          isOutdated: false,
          comments: {
            nodes: [
              {
                author: actor("tom-w"),
                createdAt: iso(NOW - 10 * HOUR),
                body: "Should this key be namespaced per tenant?",
              },
            ],
          },
        },
        {
          path: "tests/auth.spec.ts",
          line: 12,
          isResolved: true,
          isOutdated: false,
          comments: { nodes: [{ author: actor("sofie-dev"), createdAt: iso(NOW - 9 * HOUR), body: "Done." }] },
        },
      ],
    },
    files: {
      nodes: [
        { path: "src/auth/callback.ts", additions: 22, deletions: 9 },
        { path: "src/auth/session.ts", additions: 8, deletions: 2 },
        { path: "tests/auth.spec.ts", additions: 96, deletions: 0 },
        { path: "README.md", additions: 4, deletions: 1 },
        { path: "src/routes/login.tsx", additions: 15, deletions: 23 },
        { path: "package.json", additions: 3, deletions: 2 },
      ],
    },
  };
}

// ---------- Productive, as JSON:API answers to integration_call
const person = (id: string, first: string, last: string) => ({
  id,
  type: "people",
  attributes: { first_name: first, last_name: last },
});
const PEOPLE = [
  person("70001", "Lena", "M."),
  person("70002", "Sofie", "Claes"),
  person("70003", "Tom", "Willems"),
  person("70004", "Jonas", "Peeters"),
];
const LISTS = ["Backlog", "To do", "In progress", "Review", "Done"].map((name, i) => ({
  id: `tl${i + 1}`,
  type: "task_lists",
  attributes: { name, placement: i + 1 },
}));
// categories as Productive has them: 1 not started, 2 started, 3 closed
const STATUSES = ["Not started", "In progress", "In review", "Closed"].map((name, i) => ({
  id: `ws${i + 1}`,
  type: "workflow_statuses",
  attributes: { name, position: i + 1, category_id: [1, 2, 2, 3][i] },
}));
const TASK_TITLES = [
  "Invoice export CSV",
  "SSO redirect loop",
  "Viewer role sees invoices",
  "Avatar upload timeout",
  "French translation intake",
  "Rate limit docs",
  "Holiday banner copy",
  "Dashboard empty state",
  "Password reset mail",
  "Audit log export",
  "Search by dossier number",
  "Bulk archive",
  "Two-factor setup",
  "Session timeout warning",
  "PDF invoice footer",
  "Accessibility pass forms",
  "Dark mode logo",
  "Webhook retries",
  "Import contacts CSV",
  "Onboarding checklist",
];
const r = rng(42);
const TASKS = TASK_TITLES.map((title, i) => ({
  id: String(900100 + i),
  type: "tasks",
  attributes: {
    title,
    number: 300 + i,
    placement: i + 1,
    closed: false,
    due_date: i % 4 === 0 ? new Date(NOW + (i - 6) * DAY).toISOString().slice(0, 10) : null,
    due_time: null,
    created_at: iso(NOW - (20 - i) * DAY),
    start_date: null,
    initial_estimate: i % 3 ? 240 : null,
    worked_time: i % 3 ? 90 : 0,
    remaining_time: i % 3 ? 150 : null,
    tag_list: i % 5 === 0 ? ["portal", "client"] : [],
    custom_fields: {},
    description:
      i === 0
        ? '<p>The client wants the invoice list as <b>CSV</b>, with these columns:</p><ul><li>Invoice number</li><li>Date</li><li>Amount excl. VAT</li><li>VAT</li></ul><p>See <a href="https://northwind.example/spec">the spec</a>.</p><script>alert(1)</script>'
        : `<p>${title}: details in the project note.</p>`,
  },
  relationships: {
    task_list: { data: { type: "task_lists", id: LISTS[i % 5].id } },
    workflow_status: { data: { type: "workflow_statuses", id: STATUSES[Math.min(3, Math.floor((i % 5) * 0.8))].id } },
    assignee: { data: i % 6 === 5 ? null : { type: "people", id: PEOPLE[r.int(0, 3)].id } },
    creator: { data: { type: "people", id: "70002" } },
  },
}));
// the first card has three subtasks, one of them closed: the count on its card, the list in its ticket window
Object.assign(TASKS[0].attributes, { subtask_count: 3, open_subtask_count: 2 });
const SUBTASKS = ["CSV column order", "VAT column per rate", "Export button in the list"].map((title, i) => ({
  ...TASKS[0],
  id: String(900200 + i),
  attributes: {
    ...TASKS[0].attributes,
    title,
    number: 320 + i,
    closed: i === 0,
    subtask_placement: i + 1,
    subtask_count: 0,
    open_subtask_count: 0,
    description: `<p>${title}.</p>`,
    tag_list: [],
  },
  relationships: {
    ...TASKS[0].relationships,
    parent_task: { data: { type: "tasks", id: TASKS[0].id } },
    workflow_status: { data: { type: "workflow_statuses", id: STATUSES[[3, 1, 0][i]].id } },
    assignee: { data: i === 2 ? null : { type: "people", id: PEOPLE[i].id } },
  },
}));
const BEACON_TASKS = ["Dunning letter template", "Payment reminder schedule"].map((title, i) => ({
  ...TASKS[i],
  id: String(900400 + i),
  attributes: { ...TASKS[i].attributes, title, number: 40 + i, subtask_count: 0, open_subtask_count: 0 },
}));
export const CARD_TITLE = TASK_TITLES[0];
/** The public 100x100 thumb of the picture attachment; integration_thumb turns it into a data URL. */
export const THUMB_URL = "https://files.example/thumb/invoice-list.png";
const page = (data: unknown[], included: unknown[] = []) => ({ data, included, meta: { total_pages: 1 } });
const one = (data: unknown, included: unknown[] = []) => ({ data, included });

/** Answers integration_call("productive", method, path, body) with what the provider package reads. */
export function productive(method: string, path: string, body: unknown): unknown {
  const url = new URL(path, "https://api.productive.io");
  const p = url.pathname;
  const f = (k: string) => url.searchParams.get(`filter[${k}]`);
  const data = (
    body as { data?: { attributes?: Record<string, unknown>; relationships?: Record<string, unknown> } } | null
  )?.data;
  // a new task from the board: at the end of its task list, in the first status unless it asks for one
  if (method === "POST" && p === "/tasks") {
    const n = TASKS.length;
    const task = {
      id: String(900100 + n),
      type: "tasks",
      attributes: {
        ...TASKS[0].attributes,
        title: String(data?.attributes?.title ?? ""),
        description: String(data?.attributes?.description ?? ""),
        number: 300 + n,
        placement: n + 1,
        due_date: null,
        tag_list: [],
        initial_estimate: null,
        worked_time: 0,
        remaining_time: null,
        created_at: iso(NOW),
      },
      relationships: {
        ...TASKS[0].relationships,
        workflow_status: { data: { type: "workflow_statuses", id: STATUSES[0].id } },
        assignee: { data: null },
        ...(data?.relationships as object),
      },
    } as (typeof TASKS)[number];
    TASKS.push(task);
    return one(task);
  }
  if (method !== "GET") {
    const id = p.split("/")[2];
    const task = TASKS.find(x => x.id === id);
    if (task && data) {
      Object.assign(task.relationships, data.relationships || {});
      Object.assign(task.attributes, data.attributes || {});
    }
    return p.startsWith("/comments") ? one({ id: "c-new", type: "comments", attributes: {} }) : one(task ?? TASKS[0]);
  }
  if (p === "/projects")
    return page([
      { id: "p1", type: "projects", attributes: { name: "Northwind Portal" } },
      { id: "p2", type: "projects", attributes: { name: "Beacon Billing" } },
      { id: "p3", type: "projects", attributes: { name: "Internal" } },
    ]);
  if (p === "/folders")
    return page(
      f("project_id") === "p1"
        ? [
            { id: "f1", type: "folders", attributes: { name: "Portal v2", placement: 1 } },
            { id: "f2", type: "folders", attributes: { name: "Maintenance", placement: 2 } },
          ]
        : [{ id: `f-${f("project_id")}`, type: "folders", attributes: { name: "Board", placement: 1 } }],
    );
  if (p === "/task_lists") return page(LISTS);
  // Cmd-K's search: the first five open ones whose title has the text, in the first project
  if (p === "/tasks" && f("query") !== null) {
    const q = f("query")!.toLowerCase();
    const hits = TASKS.filter(
      x => x.attributes.title.toLowerCase().includes(q) && (f("status") !== "1" || !x.attributes.closed),
    ).slice(0, 5);
    return page(
      hits.map(x => ({
        ...x,
        relationships: { ...x.relationships, project: { data: { type: "projects", id: "p1" } } },
      })),
      [...LISTS, { id: "p1", type: "projects", attributes: { name: "Northwind Portal" } }],
    );
  }
  if (p === "/tasks" && f("parent_task_id") !== null)
    return page(f("parent_task_id") === TASKS[0].id ? SUBTASKS : [], [...PEOPLE, ...STATUSES]);
  // Beacon Billing's board has its own tasks; every other board the shared ones
  if (p === "/tasks" && f("folder_id") === "f-p2") return page(BEACON_TASKS, [...LISTS, ...PEOPLE, ...STATUSES]);
  if (p === "/tasks") return page(TASKS, [...LISTS, ...PEOPLE, ...STATUSES]);
  if (p.startsWith("/tasks/"))
    return one([...TASKS, ...SUBTASKS].find(x => x.id === p.split("/")[2]) ?? TASKS[0], [
      ...LISTS,
      ...PEOPLE,
      ...STATUSES,
      TASKS[0],
    ]);
  if (p === "/comments") {
    const ids = (f("task_id") || "").split(",");
    return page(
      ids.slice(0, 40).flatMap((id, i) =>
        [0, 1].map(k => ({
          id: `cm${id}${k}`,
          type: "comments",
          attributes: {
            created_at: iso(NOW - (k + 1 + i) * 5 * HOUR),
            body: k
              ? "<p>Client confirmed the <b>VAT</b> column.</p>"
              : "<p>Started on this, first export on staging.</p><ul><li>CSV</li><li>XLSX later</li></ul>",
          },
          relationships: {
            creator: { data: { type: "people", id: k ? "70002" : "70001" } },
            task: { data: { type: "tasks", id } },
            attachments: { data: [] },
          },
        })),
      ),
      PEOPLE,
    );
  }
  if (p === "/activities") {
    const ids = (f("task_id") || "").split(",");
    return page(
      ids.slice(0, 40).map(id => ({
        id: `ac${id}`,
        type: "activities",
        attributes: {
          item_type: "task",
          task_id: Number(id),
          event: "update",
          created_at: iso(NOW - 30 * HOUR),
          changeset: [{ task_list: [{ value: "To do" }, { value: "In progress" }] }],
        },
        relationships: { creator: { data: { type: "people", id: "70003" } } },
      })),
      PEOPLE,
    );
  }
  if (p === "/attachments")
    return page([
      {
        id: "at1",
        type: "attachments",
        attributes: {
          name: "export-sample.csv",
          size: 12_800,
          url: "https://files.example/export-sample.csv",
          content_type: "text/csv",
          resized: false,
          attachable_type: "task",
          deleted_at: null,
        },
        relationships: {},
      },
      {
        id: "at2",
        type: "attachments",
        attributes: {
          name: "invoice-list.png",
          size: 48_200,
          url: "https://files.example/invoice-list.png",
          content_type: "image/png",
          resized: true,
          thumb: THUMB_URL,
          attachable_type: "task",
          deleted_at: null,
        },
        relationships: {},
      },
    ]);
  // the project's saved task views, as the Presets menu lists them: two it can apply, one with a date filter it cannot
  if (p === "/filters")
    return page([
      {
        id: "v1",
        type: "filters",
        attributes: {
          name: "My open tasks",
          filterable_collection: "tasks",
          hidden: false,
          params: { $op: "and", assignee_id: { eq: ["{me}"] }, status: { eq: ["1"] } },
          group_by: "task-list,task",
          layout_id: 101,
        },
      },
      {
        id: "v2",
        type: "filters",
        attributes: {
          name: "In review",
          filterable_collection: "tasks",
          hidden: false,
          params: { $op: "and", workflow_status_id: { eq: ["ws3"] } },
          group_by: null,
          layout_id: 100,
        },
      },
      {
        id: "v3",
        type: "filters",
        attributes: {
          name: "Due this week",
          filterable_collection: "tasks",
          hidden: false,
          params: { $op: "and", due_date: { lt_eq: "2026-10-04" } },
          group_by: null,
          layout_id: 101,
        },
      },
      {
        id: "v4",
        type: "filters",
        attributes: {
          name: "Old hidden view",
          filterable_collection: "tasks",
          hidden: true,
          params: {},
          group_by: null,
          layout_id: 101,
        },
      },
    ]);
  if (p === "/custom_fields") return page([]);
  if (p.startsWith("/organizations/"))
    return one({ id: "40001", type: "organizations", attributes: { name: "Acme Agency" } });
  if (p.startsWith("/projects/"))
    return one({
      id: p.split("/")[2],
      type: "projects",
      attributes: {
        name: "Northwind Portal",
        project_type_id: p.split("/")[2] === "p3" ? 1 : 2,
        preferences: { navigation_order: ["v2", "v1", "v3"] },
      },
      relationships: { workflow: { data: { type: "workflows", id: "wf1" } } },
    });
  if (p === "/workflow_statuses") return page(STATUSES);
  if (p === "/people" || p.startsWith("/people/")) return p === "/people" ? page(PEOPLE) : one(PEOPLE[0]);
  return page([]);
}

// ---------- usage
const tally = (input: number, output: number, cacheRead: number, cacheWrite: number, cost: number) => ({
  input,
  output,
  cacheRead,
  cacheWrite,
  total: input + output + cacheRead + cacheWrite,
  cost,
  unpriced: 0,
});
export const usageLimits = [
  {
    provider: "claude",
    limits: {
      ok: true,
      plan: "Max",
      windows: [
        { id: "five_hour", label: "limit.session", name: null, pct: 42, resets: iso(NOW + 2 * HOUR + 10 * 60000) },
        { id: "seven_day", label: "limit.weekly", name: null, pct: 81, resets: iso(NOW + 3 * DAY) },
        { id: "seven_day_opus", label: "limit.weeklyModel", name: "Opus", pct: 96, resets: iso(NOW + 3 * DAY) },
      ],
    },
    accounts: null,
  },
  { provider: "codex", limits: { ok: false, reason: "unavailable" }, accounts: null },
];
// fixture accounts: Claude Code with a second account, the first one used up and auto-switch on the second
const fullFirst = {
  ok: true,
  plan: "Max",
  windows: [
    { id: "five_hour", label: "limit.session", name: null, pct: 100, resets: iso(NOW + 3 * HOUR) },
    { id: "seven_day", label: "limit.weekly", name: null, pct: 64, resets: iso(NOW + 3 * DAY) },
  ],
};
const roomySecond = {
  ok: true,
  plan: "Max",
  windows: [
    { id: "five_hour", label: "limit.session", name: null, pct: 17, resets: iso(NOW + 5 * HOUR) },
    { id: "seven_day", label: "limit.weekly", name: null, pct: 15, resets: iso(NOW + 5 * DAY) },
  ],
};
const codexLeft = (pct: number) => ({
  ok: true,
  plan: "plus",
  windows: [{ id: "primary", label: "limit.week", name: null, pct, resets: iso(NOW + 4 * DAY) }],
});
export const usageLimitsAccounts = [
  {
    provider: "claude",
    limits: roomySecond,
    active: "/Users/demo/.claude-work",
    accounts: [
      { dir: "", name: null, limits: fullFirst },
      { dir: "/Users/demo/.claude-work", name: "Work", limits: roomySecond },
    ],
  },
  {
    provider: "codex",
    limits: codexLeft(64),
    active: "",
    accounts: [
      { dir: "", name: null, limits: codexLeft(64) },
      { dir: "/Users/demo/.codex-work", name: "Work", limits: codexLeft(12) },
    ],
  },
];
export const usageLimitsAntigravity = [
  ...usageLimits,
  { provider: "antigravity", limits: { ok: true, plan: "Antigravity Starter Quota", windows: [] }, accounts: null },
];
export function usageTokens() {
  const today = tally(182_000, 64_000, 4_100_000, 310_000, 18.4);
  const week = tally(1_240_000, 402_000, 31_800_000, 2_050_000, 131.7);
  const sessions = conversations.slice(0, 8).map((c, i) => ({
    sid: sidOf(c.key),
    key: c.key,
    today: tally(9000 * (8 - i), 3000 * (8 - i), 200_000 * (8 - i), 20_000, 1.2 * (8 - i)),
    week: tally(40_000 * (8 - i), 9000 * (8 - i), 900_000 * (8 - i), 60_000, 6.1 * (8 - i)),
    last: NOW - i * HOUR,
  }));
  sessions.unshift({
    sid: sidOf(LONG_KEY),
    key: LONG_KEY,
    today: tally(52_000, 21_000, 1_900_000, 120_000, 7.9),
    week: tally(52_000, 21_000, 1_900_000, 120_000, 7.9),
    last: NOW - 3 * 60000,
  });
  const claude = {
    provider: "claude",
    today,
    week,
    vaultToday: tally(150_000, 50_000, 3_600_000, 280_000, 15.2),
    vaultWeek: tally(1_000_000, 330_000, 27_000_000, 1_800_000, 110.3),
    models: [
      {
        model: "claude-opus-5-5",
        today: tally(120_000, 40_000, 3_000_000, 200_000, 14.1),
        week: tally(900_000, 300_000, 24_000_000, 1_500_000, 104.2),
      },
      {
        model: "claude-sonnet-5-5",
        today: tally(62_000, 24_000, 1_100_000, 110_000, 4.3),
        week: tally(340_000, 102_000, 7_800_000, 550_000, 27.5),
      },
    ],
    sessions,
  };
  const codex = {
    provider: "codex",
    today: tally(12_000, 4_000, 90_000, 0, 0.6),
    week: tally(80_000, 22_000, 600_000, 0, 3.9),
    vaultToday: tally(0, 0, 0, 0, 0),
    vaultWeek: tally(0, 0, 0, 0, 0),
    models: [
      {
        model: "gpt-5.3-codex",
        today: tally(12_000, 4_000, 90_000, 0, 0.6),
        week: tally(80_000, 22_000, 600_000, 0, 3.9),
      },
    ],
    sessions: [],
  };
  // what the agents' tool calls did in the vault: the Vault tab
  const vault = {
    today: { read: 46, write: 3, edit: 12, search: 9, notes: 21 },
    week: { read: 412, write: 27, edit: 96, search: 74, notes: 138 },
    topRead: [
      ["Contexts/Personal/State/work-state.md", 31],
      ["Contexts/Acme/Portfolio/Webshop/Webshop.md", 18],
      ["Resources/Templates/Meeting.md", 14],
      ["Contexts/Personal/State/memory.md", 12],
      ["Calendar/2026-10-26.md", 9],
      ["Contexts/Acme/People/Jamie Peeters.md", 7],
    ].map(([path, n]) => ({ path, n })),
    topChanged: [
      ["Contexts/Personal/State/work-state.md", 14],
      ["Calendar/2026-10-26.md", 8],
      ["Contexts/Acme/Portfolio/Webshop/Documents/Session Log.md", 6],
      ["Calendar/Meetings/2026-10-23 Acme weekly.md", 3],
    ].map(([path, n]) => ({ path, n })),
    folders: [
      { folder: "Contexts/Personal", read: 148, changed: 41 },
      { folder: "Contexts/Acme", read: 121, changed: 38 },
      { folder: "Calendar", read: 64, changed: 29 },
      { folder: "Resources/Templates", read: 47, changed: 0 },
      { folder: "", read: 32, changed: 15 },
    ],
  };
  return {
    providers: [claude, codex],
    today: tally(194_000, 68_000, 4_190_000, 310_000, 19.0),
    week: tally(1_320_000, 424_000, 32_400_000, 2_050_000, 135.6),
    vault,
  };
}

// ---------- agents
const caps = (all: boolean) => ({
  persistent: true,
  images: all,
  thinking: !all,
  permissions: all,
  questions: all,
  subagents: all,
  fork: all,
  terminal: all,
  background: all,
  effort: true,
  limits: all,
  title: true,
  write: true,
  accounts: all,
  switches: all,
  liveModel: all,
  control: all,
  orch: all,
  picked: all,
  remote: all,
  bridge: all,
  brain: all,
  mcp: all,
  plugins: all,
  skills: all,
  reload: all,
  aside: all,
  jobs: all,
  files: all,
  fence: all ? "own" : "none",
});
const choices = (pairs: [string, string][]) => pairs.map(([id, label]) => ({ id, label }));
export const agentsStatus = {
  default: "claude",
  providers: [
    {
      id: "claude",
      name: "Claude Code",
      on: true,
      caps: caps(true),
      textOnly: [],
      detect: { installed: true, bin: "/Users/demo/.local/bin/claude", version: "2.4.1", loggedIn: true, note: null },
      models: choices([
        ["fable", "Fable"],
        ["opus", "Opus"],
        ["sonnet", "Sonnet"],
        ["haiku", "Haiku"],
      ]),
      efforts: choices([
        ["low", "Low"],
        ["medium", "Medium"],
        ["high", "High"],
        ["xhigh", "Extra high"],
        ["max", "Max"],
      ]),
      bin: "/Users/demo/.local/bin/claude",
      defaultBin: "/Users/demo/.local/bin/claude",
    },
    {
      id: "codex",
      name: "Codex",
      on: true,
      caps: {
        ...caps(false),
        accounts: true,
        remote: true,
        subagents: true,
        control: true,
        orch: true,
        skills: true,
        picked: true,
        mcp: true,
        plugins: true,
        reload: true,
        aside: true,
        jobs: true,
        files: true,
        fence: "app",
      },
      textOnly: ["compact", "review"],
      detect: { installed: true, bin: "/opt/homebrew/bin/codex", version: "0.61.0", loggedIn: true, note: null },
      models: choices([["gpt-5.3-codex", "GPT-5.3 Codex"]]),
      efforts: choices([
        ["low", "Low"],
        ["medium", "Medium"],
        ["high", "High"],
      ]),
      bin: "/opt/homebrew/bin/codex",
      defaultBin: "/opt/homebrew/bin/codex",
    },
    {
      id: "opencode",
      name: "OpenCode",
      on: false,
      caps: caps(false),
      textOnly: [],
      detect: { installed: false, bin: "/opt/homebrew/bin/opencode", version: null, loggedIn: null, note: null },
      models: [],
      efforts: [],
      bin: "",
      defaultBin: "/opt/homebrew/bin/opencode",
    },
    {
      id: "pi",
      name: "Pi",
      on: false,
      caps: caps(false),
      textOnly: ["compact"],
      detect: { installed: false, bin: "/opt/homebrew/bin/pi", version: null, loggedIn: null, note: null },
      models: [],
      efforts: [],
      bin: "",
      defaultBin: "/opt/homebrew/bin/pi",
    },
    {
      id: "antigravity",
      name: "Antigravity",
      on: false,
      caps: caps(false),
      textOnly: [],
      detect: { installed: false, bin: "/Users/me/.local/bin/agy", version: null, loggedIn: null, note: null },
      models: [],
      efforts: [],
      bin: "",
      defaultBin: "/Users/me/.local/bin/agy",
    },
  ],
};
/** agents_status of fixture `models`: Claude with 40 models, so the composer's model pick gets its filter field. */
// fixture antigravity: Antigravity installed and switched on, its plan known and no limit windows (PR #513)
export const agentsStatusAntigravity = {
  ...agentsStatus,
  providers: agentsStatus.providers.map(p =>
    p.id === "antigravity"
      ? {
          ...p,
          on: true,
          caps: { ...caps(false), permissions: true, terminal: true, limits: true, effort: false },
          detect: { installed: true, bin: "/Users/me/.local/bin/agy", version: "1.5.13", loggedIn: null, note: null },
          models: choices([
            ["gemini-3.8-flash-high", "Gemini 3.8 Flash (High)"],
            ["gemini-3.8-flash-low", "Gemini 3.8 Flash (Low)"],
          ]),
        }
      : p,
  ),
};
export const agentsStatusManyModels = {
  ...agentsStatus,
  providers: agentsStatus.providers.map(p =>
    p.id !== "claude"
      ? p
      : {
          ...p,
          models: [
            ...p.models,
            ...choices(
              Array.from({ length: 36 }, (_, i): [string, string] => [
                `openrouter/model-${i}`,
                `${["Qwen", "Llama", "Mistral", "GLM"][i % 4]} ${i} · openrouter`,
              ]),
            ),
          ],
        },
  ),
};
/** agent_mcp: the MCP servers Claude has in the vault, one per state. */
export const mcpServers = () => [
  { name: "acme-docs", status: "connected", error: null, connector: false },
  { name: "linear", status: "needs-auth", error: null, connector: false },
  {
    name: "northwind-db",
    status: "failed",
    error: "Error POSTing to endpoint: connect ECONNREFUSED 127.0.0.1:5432 (is the Northwind Portal database running?)",
    connector: false,
  },
  { name: "notion", status: "pending", error: null, connector: false },
  { name: "plugin:acme-tools:acme-tools", status: "connected", error: null, connector: false },
  { name: "plugin:orchard-docs:orchard-docs", status: "needs-auth", error: null, connector: false },
  { name: "scratch", status: "disabled", error: null, connector: false },
  { name: "claude.ai Calendar", status: "connected", error: null, connector: true },
  { name: "claude.ai Tracker", status: "needs-auth", error: null, connector: true },
];
/** agent_mcp for Codex: the servers in its config.toml, one per state it reports. */
export const codexMcpServers = () => [
  { name: "acme-docs", status: "connected", error: null, connector: false },
  { name: "linear", status: "needs-auth", error: null, connector: false },
  {
    name: "northwind-db",
    status: "failed",
    error: "MCP startup failed: handshaking with MCP server failed: connection closed: initialize response",
    connector: false,
  },
  { name: "scratch", status: "disabled", error: null, connector: false },
];
/** agent_plugins: Claude Code's plugins and marketplaces (fictional): two installed (one off, one in the project), a
 *  catalogue to install from. */
export const claudePlugins = () => ({
  installed: [
    {
      id: "acme-tools@acme-marketplace",
      name: "acme-tools",
      marketplace: "acme-marketplace",
      version: "1.4.2",
      scope: "user",
      enabled: true,
      description: "Shell helpers for the Acme build: lint, format and release tags",
    },
    {
      id: "northwind-review@acme-marketplace",
      name: "northwind-review",
      marketplace: "acme-marketplace",
      version: "0.9.0",
      scope: "project",
      enabled: false,
      description: "Review checklist and a pull request template for Northwind Portal",
    },
    {
      id: "orchard-docs@orchard-plugins",
      name: "orchard-docs",
      marketplace: "orchard-plugins",
      version: "2.0.1",
      scope: "managed",
      enabled: true,
      description: null,
    },
  ],
  available: [
    ["deploy-kit", "acme-marketplace", "Ship a branch to staging and check the health endpoint afterwards", 1240],
    ["lint-kit", "acme-marketplace", "Lint hooks that run before every commit", 880],
    ["meeting-recap", "orchard-plugins", "Turn rough meeting notes into a recap with decisions and next steps", 310],
    ["release-notes", "orchard-plugins", "Draft release notes from the merged pull requests of a sprint", 95],
    ["tracker-sync", "orchard-plugins", null, null],
  ].map(([name, marketplace, description, installs]) => ({
    id: `${name}@${marketplace}`,
    name,
    marketplace,
    description,
    installs,
  })),
  marketplaces: [
    { name: "acme-marketplace", from: "acme/marketplace" },
    { name: "orchard-plugins", from: "https://git.example.com/orchard/plugins.git" },
  ],
});
/** agent_plugins for Codex: what `codex plugin` can do (no scopes, no switch, no plugin update), one installed. */
export const codexPlugins = () => ({
  installed: [
    {
      id: "acme-tools@acme-curated",
      name: "acme-tools",
      marketplace: "acme-curated",
      version: "0.1.3",
      scope: "user",
      enabled: true,
      description: null,
    },
  ],
  available: ["deploy-kit", "lint-kit", "meeting-recap"].map(name => ({
    id: `${name}@acme-curated`,
    name,
    marketplace: "acme-curated",
    description: null,
    installs: null,
  })),
  marketplaces: [{ name: "acme-curated", from: "/Users/demo/.codex/.tmp/plugins" }],
  can: ["install", "uninstall", "marketplace_add", "marketplace_remove", "marketplace_update"],
});
/** agent_skills: an agent's skills in the vault, where each comes from. */
export const agentSkills = (provider: string) =>
  provider === "claude"
    ? [
        {
          name: "release-notes",
          description: "Draft release notes from the merged pull requests of a sprint",
          source: "project",
          state: "on",
        },
        {
          name: "meeting-recap",
          description: "Turn rough meeting notes into a short recap with decisions and next steps",
          source: "user",
          state: "on",
        },
        {
          name: "northwind:triage",
          description: "Sort incoming tickets for Northwind Portal by urgency and owner",
          source: "plugin",
          state: "on",
        },
        {
          name: "northwind:deploy-check",
          description: "Check the staging deploy before it goes to production",
          source: "plugin",
          state: "user-invocable-only",
        },
      ]
    : provider === "codex"
      ? [
          {
            name: "release-notes",
            description: "Draft release notes from the merged pull requests of a sprint",
            source: "project",
            state: "on",
          },
          { name: "imagegen", description: "Make or edit an image", source: "Codex", state: "on" },
          {
            name: "northwind:triage",
            description: "Sort incoming tickets for Northwind Portal by urgency and owner",
            source: "plugin",
            state: "off",
          },
        ]
      : [];
/** agent_commands: per provider, what the composer completes after a slash. */
export const agentCommands = (provider: string) =>
  provider === "claude"
    ? slashCommands
    : provider === "codex"
      ? [
          { name: "review", description: "Review the working tree" },
          { name: "init", description: "Write an AGENTS.md" },
        ]
      : [];
const slashCommands = [
  { name: "review", description: "Review a pull request", argumentHint: "<pr>" },
  { name: "today", description: "Morning briefing" },
  { name: "mail-draft", description: "Draft a mail in my voice" },
  { name: "compact", description: "Compact the conversation" },
];

// ---------- agent actions (the `relay` command): every action, and the vault's .relay/config.json `actions`
const act = (ext: string, id: string, about: string, write: boolean, def: string) => ({
  ext,
  id,
  about,
  write,
  default: def,
});
export const actions = [
  act("notion", "read", "Read a page as Markdown.", false, "auto"),
  act("newtool", "list", "An integration the page has no name for.", false, "auto"),
  act(
    "productive",
    "search",
    "Search tasks by text (title or number), up to 20. Closed tasks are included, see 'closed'.",
    false,
    "auto",
  ),
  act("productive", "task", "Read one task by id, or by number with the project id.", false, "auto"),
  act("productive", "statuses", "The workflow statuses a task of a project can move to.", false, "auto"),
  act("productive", "create_task", "Create a task in a project's task list.", true, "ask"),
  act("productive", "move", "Set a task's workflow status, and/or move it to another task list.", true, "ask"),
  act("productive", "comment", "Comment on a task. Hidden from the client by default on client projects.", true, "ask"),
  act("productive", "add_time", "Book time on a service for you.", true, "ask"),
  act(
    "mail",
    "search",
    "Search Gmail (All Mail) with Gmail search syntax, newest first: ids, senders, subjects, dates.",
    false,
    "auto",
  ),
  act("mail", "read", "Read one mail: headers, attachment list, text body. Does not mark it read.", false, "auto"),
  act("mail", "thread", "The whole conversation of a mail, oldest first.", false, "auto"),
  act("mail", "attachment", "Save one attachment into ~/Downloads/Relay-mail, returns its path.", false, "auto"),
  act("mail", "save_draft", "Save a full RFC 5322 message as a Gmail draft. Never sent.", true, "auto"),
  act("reminders", "list", "The vault's open reminders, with their ids.", false, "auto"),
  act("reminders", "add", "Add a reminder to the vault.", true, "auto"),
  act("reminders", "done", "Mark a reminder done (a repeating one moves on).", true, "auto"),
  act("reminders", "push", "Move a reminder to another date.", true, "auto"),
  act(
    "knowledge",
    "search",
    "Search the knowledge workspaces (team workspaces without history) for passages, read-only: path, workspace, the matching line, score.",
    false,
    "auto",
  ),
  act(
    "notion",
    "search",
    "Search the Notion pages and databases shared with Relay by title, most recently edited first: id, kind, title, url.",
    false,
    "auto",
  ),
  act(
    "notion",
    "read",
    "A Notion page's content as Notion-flavored markdown. Give a page id or link; a truncated page lists the ids of the parts left out, read those the same way.",
    false,
    "auto",
  ),
  act(
    "notion",
    "meetings",
    "The team's meetings about a vault project in the Notion Meetings database (Settings › Integrations › Notion › Meetings), newest first: id, title, url, created. Read one with notion.read page=<id>.",
    false,
    "auto",
  ),
];
// the real backend has these too: Calendar's meetings and Trello's cards (a board provider that is not connected here)
actions.push(
  act("calendar", "meetings", "Meetings on the user's calendars from an hour ago to 12 hours ahead.", false, "auto"),
  act("trello", "search", "Search cards by text, up to 20.", false, "auto"),
  act("trello", "create_card", "Create a card in a list.", true, "ask"),
);
actions.push(
  act("conversation", "send_file", "Send a file to the user: it shows in this conversation.", false, "auto"),
  ...windowActions.map(a => ({ ...act(a.ext, a.id, a.about, a.write, a.default), always_asks: a.always_asks })),
);
export const actionConfig = (): Record<string, unknown> => ({ productive: { "*": "ask", add_time: "auto" } });

// ---------- calendar (calendar_meetings, src-tauri/src/calendar.rs): the meetings from an hour ago to 12 hours ahead.
// Waiting shows the ones from 30 minutes before their start until 10 after: one running, one in 4 minutes (its banner
// is due), one in 25; the one in 90 minutes and the one an hour ago are not shown yet or any more.
const MIN = 60_000;
const meeting = (
  id: string,
  title: string,
  from: number,
  minutes: number,
  extra: Partial<{ location: string; join: string; organizer: string; people: { name: string; email: string }[] }> = {},
) => ({
  id: `${id}@${iso(NOW + from * MIN)}`,
  feed: MAIL_ACCOUNT,
  title,
  start: iso(NOW + from * MIN),
  end: iso(NOW + (from + minutes) * MIN),
  location: "",
  join: "",
  organizer: "",
  people: [],
  ...extra,
});
export const CALENDAR_URL =
  "https://calendar.google.com/calendar/ical/lena%40example.com/private-0123456789abcdef/basic.ics";
export const meetings = [
  meeting("retro", "Retro Atlas Logistics", -60, 45, {
    people: [{ name: "Jonas Peeters", email: "jonas@atlas-logistics.example" }],
  }),
  meeting("standup", "Daily standup", -5, 15, {
    join: "https://zoom.us/j/1234567890",
    people: [
      { name: "Tom Willems", email: "tom@acme.example" },
      { name: "", email: "dev@acme.example" },
    ],
  }),
  meeting("review", "Sprint review Northwind Portal", 4, 30, {
    location: "Room Atlas, 2nd floor",
    join: "https://meet.google.com/abc-defg-hij",
    organizer: "sofie@northwind.example",
    people: [
      { name: "Sofie Claes", email: "sofie@northwind.example" },
      { name: "Tom Willems", email: "tom@acme.example" },
      { name: "", email: "qa@northwind.example" },
    ],
  }),
  // a link that names a meeting host but goes elsewhere: no Join (the backend already drops it, the frontend checks again)
  meeting("kickoff", "Harbor CRM kick-off", 25, 60, {
    join: "https://evil.example/?u=meet.google.com/x",
    people: [{ name: "", email: "support@harbor.example" }],
  }),
  meeting("lunch", "Lunch with the accountant", 90, 60, {
    location: "Café Central",
    people: [{ name: "Accountant", email: "office@accounting.example" }],
  }),
];
/** The day of the today-t1 / t2 / t3 / empty fixtures (Today's day strip), around NOW (09:30): a meeting 08:30–09:00 first,
 *  then what the variant is about. The people and the join link make the card's buttons. */
export const todayMeetings = (variant: string) => {
  const northwind = (id: string, from: number, minutes: number, extra = {}) =>
    meeting(id, "Northwind sync Tom", from, minutes, {
      join: "https://meet.google.com/abc-defg-hij",
      people: [{ name: "Tom Willems", email: "tom@northwind.example" }],
      ...extra,
    });
  const day = [
    meeting("squad", "Platform squad refinement", 90, 60, {
      people: [{ name: "Lena Maes", email: "lena@northwind.example" }],
    }),
    meeting("sprint", "Northwind – Platform sprint meeting", 270, 90, {
      people: [
        { name: "Tom Willems", email: "tom@northwind.example" },
        { name: "Noor Dewit", email: "noor@northwind.example" },
        { name: "Lena Maes", email: "lena@northwind.example" },
        { name: "Kim Peeters", email: "kim@northwind.example" },
      ],
    }),
    meeting("vendor", "Vendor follow-up call", 420, 30, {
      people: [{ name: "Vendor Co", email: "info@vendor.example" }],
    }),
  ];
  if (variant === "empty") return [];
  if (variant === "t1") return [northwind("done", -60, 30), northwind("sync", 50, 30), ...day];
  if (variant === "t2") return [northwind("done", -60, 30), northwind("sync", 20, 30), ...day];
  // t3: this one is being recorded, the earlier one ended without its summary
  return [
    northwind("done", -60, 30),
    meeting("live", "Northwind – Platform sprint meeting", -42, 90, { people: day[1].people }),
    ...day.filter(m => !m.id.startsWith("sprint")),
  ];
};
/** The second calendar of the calendar fixture does not load, so Waiting says so. */
export const calendarErrors = (feeds: string[]) =>
  feeds.includes(MAIL_ACCOUNT_2)
    ? [`${MAIL_ACCOUNT_2}: Calendar unreachable: curl: (22) The requested URL returned error: 404`]
    : [];

// ---------- Linear (fixture "linear"): one team with cycles, its workflow states and the issues of its active cycle.
// `linear` answers the GraphQL body the provider sends, by the query's operation name.
export const LINEAR_TEAM = "b0000000-0000-4000-8000-000000000001";
const LINEAR_STATES = [
  ["Backlog", "backlog"],
  ["Todo", "unstarted"],
  ["In Progress", "started"],
  ["In Review", "started"],
  ["Done", "completed"],
].map(([name, type], i) => ({ id: `e0000000-0000-4000-8000-00000000000${i + 1}`, name, type, position: i }));
const LINEAR_ISSUES = [
  ["Export invoices as UBL", 2, "In Progress", "Jana Vos"],
  ["Retry failed Peppol deliveries", 1, "Todo", "Tom Peeters"],
  ["Show the VAT number on the credit note", 3, "Todo", null],
  ["Payment reminder after 14 days", 2, "In Review", "Jana Vos"],
  ["Match bank transfers on the structured reference", 3, "Backlog", "Tom Peeters"],
  ["Archive paid invoices after a year", 4, "Backlog", null],
].map(([title, priority, state, who], i) => {
  const s = LINEAR_STATES.find(x => x.name === state)!;
  return {
    id: `f0000000-0000-4000-8000-00000000000${i + 1}`,
    identifier: `BEA-${41 + i}`,
    title,
    priority,
    sortOrder: i,
    url: `https://linear.app/example/issue/BEA-${41 + i}`,
    dueDate: null,
    updatedAt: "2026-10-27T09:00:00Z",
    state: { id: s.id, name: s.name, type: s.type },
    labels: { nodes: [] },
    assignee: who ? { name: who, displayName: String(who).split(" ")[0].toLowerCase() } : null,
  };
});
export function linear(body: unknown): unknown {
  const q = String((body as { query?: string })?.query ?? "");
  const op = q.match(/^\s*(?:query|mutation)\s+(\w+)/)?.[1];
  if (op === "Teams")
    return {
      data: {
        teams: {
          nodes: [
            {
              id: LINEAR_TEAM,
              name: "Beacon",
              key: "BEA",
              cyclesEnabled: true,
              cycles: {
                nodes: [
                  { id: "c0000000-0000-4000-8000-000000000042", number: 42, name: null },
                  { id: "c0000000-0000-4000-8000-000000000041", number: 41, name: null },
                ],
              },
              projects: {
                nodes: [
                  { id: "d0000000-0000-4000-8000-000000000001", name: "Billing API" },
                  { id: "d0000000-0000-4000-8000-000000000002", name: "Onboarding" },
                ],
              },
            },
          ],
        },
      },
    };
  if (op === "States") return { data: { team: { states: { nodes: LINEAR_STATES } } } };
  if (op === "Issues")
    return { data: { issues: { nodes: LINEAR_ISSUES, pageInfo: { hasNextPage: false, endCursor: null } } } };
  if (op === "Viewer") return { data: { viewer: { id: "v1", name: "Demo User", displayName: "demo" } } };
  throw new Error(`Linear query ${op} is not set up in the harness`);
}

// ---------- GitHub Projects (fixture "ghprojects"): the user and one organization, its roadmap project with a Status
// field, and the items on it (issues, a pull request, a draft). `githubProjects` answers by the query's operation name.
export const GH_PROJECT = "PVT_kwDOBeacon01";
const GH_OPTIONS = ["Todo", "In Progress", "In Review", "Done"].map((name, i) => ({ id: `0a0b0c0${i + 1}`, name }));
const GH_ITEMS = [
  ["Issue", 482, "GitHub Projects as board", "In Progress", "Jana Vos", ["enhancement"]],
  ["Issue", 471, "Export invoices as UBL", "Todo", "Tom Peeters", []],
  ["PullRequest", 488, "Retry failed Peppol deliveries", "In Review", "Jana Vos", ["backend"]],
  ["Issue", 465, "Show the VAT number on the credit note", "Done", null, []],
  ["DraftIssue", 0, "Payment reminder after 14 days", null, null, []],
  ["Issue", 479, "Archive paid invoices after a year", "Todo", null, ["idea"]],
].map(([type, number, title, status, who, labels], i) => ({
  id: `PVTI_lADOBeacon0${i + 1}`,
  isArchived: false,
  updatedAt: "2026-11-09T09:00:00Z",
  fieldValueByName: status ? { optionId: GH_OPTIONS.find(o => o.name === status)!.id } : null,
  content: {
    __typename: type,
    title,
    ...(type === "DraftIssue"
      ? {}
      : {
          number,
          url: `https://github.com/beacon/billing/${type === "PullRequest" ? "pull" : "issues"}/${number}`,
          state: "OPEN",
          labels: { nodes: (labels as string[]).map(name => ({ name })) },
        }),
    assignees: { nodes: who ? [{ login: String(who).split(" ")[0].toLowerCase(), name: who }] : [] },
  },
}));
export function githubProjects(body: unknown): unknown {
  const q = String((body as { query?: string })?.query ?? "");
  const op = q.match(/^\s*(?:query|mutation)\s+(\w+)/)?.[1];
  const projects = (nodes: [string, string][]) => ({
    nodes: nodes.map(([id, title]) => ({ id, title, closed: false })),
  });
  if (op === "Boards")
    return {
      data: {
        viewer: {
          login: "demo",
          name: "Demo User",
          projectsV2: projects([["PVT_kwDOPersonal1", "Side projects"]]),
          organizations: {
            nodes: [
              {
                login: "beacon",
                name: "Beacon",
                projectsV2: projects([
                  [GH_PROJECT, "Billing roadmap"],
                  ["PVT_kwDOBeacon02", "Website"],
                ]),
              },
            ],
          },
        },
      },
    };
  if (op === "Fields")
    return {
      data: {
        node: {
          url: "https://github.com/orgs/beacon/projects/1",
          fields: { nodes: [{}, { id: "PVTSSF_lADOBeaconSt", name: "Status", options: GH_OPTIONS }] },
        },
      },
    };
  if (op === "Items")
    return { data: { node: { items: { nodes: GH_ITEMS, pageInfo: { hasNextPage: false, endCursor: null } } } } };
  if (op === "Move") return { data: { updateProjectV2ItemFieldValue: { projectV2Item: { id: "x" } } } };
  if (op === "Clear") return { data: { clearProjectV2ItemFieldValue: { projectV2Item: { id: "x" } } } };
  if (op === "Create") return { data: { addProjectV2DraftIssue: { projectItem: { id: "PVTI_lADOBeaconNew" } } } };
  throw new Error(`GitHub Projects query ${op} is not set up in the harness`);
}

// `calm` (fixture "builds-running"): nothing failed, only a build runs
// ---------- Buddy (fixture "buddy"): one linked project, three pipelines, read-only GETs as packages/integration-buddy allows them
const BUDDY = "https://eu.buddy.works/acme/web-shop/pipelines/pipeline";
export function buddy(path: string, calm = false): unknown {
  if (path === "/workspaces") return { workspaces: [{ domain: "acme", name: "Acme" }] };
  if (path.startsWith("/workspaces/acme/projects?"))
    return {
      projects: [
        { name: "web-shop", display_name: "Web shop" },
        { name: "api", display_name: "API" },
      ],
    };
  const pipelines = [
    {
      id: 11,
      name: "Deploy production",
      html_url: `${BUDDY}/11`,
      last_execution_status: calm ? "SUCCESSFUL" : "FAILED",
    },
    { id: 12, name: "Deploy staging", html_url: `${BUDDY}/12`, last_execution_status: "INPROGRESS" },
    { id: 13, name: "Tests", html_url: `${BUDDY}/13`, last_execution_status: "SUCCESSFUL" },
  ];
  if (path.startsWith("/workspaces/acme/projects/web-shop/pipelines?")) return { pipelines };
  const detail = path.match(/pipelines\/(\d+)\/executions\/(\d+)$/);
  if (detail) {
    const id = Number(detail[1]);
    const at = (m: number, sec = 0) =>
      `2026-10-01T06:${String(55 + m).padStart(2, "0")}:${String(sec).padStart(2, "0")}Z`;
    const action = (name: string, status: string, from?: [number, number], to?: [number, number]) => ({
      status,
      action: { name, type: "BUILD" },
      ...(from ? { start_date: at(...from) } : {}),
      ...(to ? { finish_date: at(...to) } : {}),
    });
    // 11 fails at its third action, 12 is at its second, the rest passed
    const actions =
      id === 11 && !calm
        ? [
            action("Git checkout", "SUCCESSFUL", [0, 0], [0, 4]),
            action("composer install", "SUCCESSFUL", [0, 4], [0, 55]),
            action("PHPUnit", "FAILED", [0, 55], [3, 8]),
            action("Build assets", "NOT_EXECUTED"),
            action("Deploy to staging", "NOT_EXECUTED"),
          ]
        : id === 12
          ? [
              action("Git checkout", "SUCCESSFUL", [0, 0], [0, 4]),
              action("composer install", "INPROGRESS", [0, 4]),
              action("Run tests", "ENQUEUED"),
              action("Deploy to staging", "ENQUEUED"),
            ]
          : [action("Git checkout", "SUCCESSFUL", [0, 0], [0, 4]), action("Run tests", "SUCCESSFUL", [0, 4], [3, 1])];
    return { id: Number(detail[2]), status: "SUCCESSFUL", action_executions: actions };
  }
  const run = path.match(/pipelines\/(\d+)\/executions/);
  if (run) {
    const id = Number(run[1]);
    return {
      executions: [
        {
          id: 1,
          start_date: "2026-10-01T06:55:00Z",
          finish_date: id === 12 ? "" : "2026-10-01T07:02:00Z",
          branch: { name: id === 12 ? "develop" : "main" },
          creator: { name: "Ada Lovelace" },
          html_url: `${BUDDY}/${id}/execution/1`,
        },
      ],
    };
  }
  throw new Error(`Buddy 404: ${path}`);
}

// ---------- Cloud Build (fixture "cloudbuild"): one linked project, two triggers and a manual build, read-only GETs as packages/integration-cloudbuild allows them
const CONSOLE = "https://console.cloud.google.com/cloud-build/builds";
// the build's steps: install, lint and test side by side, then docker build waits on all three; a running build is
// at its test, a failed one stopped there
function stepsOf(status: string, at: string) {
  const t0 = Date.parse(at);
  const stamp = (sec: number) => new Date(t0 + sec * 1000).toISOString();
  const step = (id: string, name: string, state: string, from: number, to: number, waitFor?: string[]) => ({
    id,
    name,
    status: state,
    ...(state === "QUEUED"
      ? {}
      : { timing: { startTime: stamp(from), ...(state === "WORKING" ? {} : { endTime: stamp(to) }) } }),
    ...(waitFor ? { waitFor } : {}),
  });
  const run = status === "WORKING";
  const bad = status === "FAILURE";
  return [
    step("npm ci", "gcr.io/cloud-builders/npm", "SUCCESS", 0, 38, ["-"]),
    step("lint", "gcr.io/cloud-builders/npm", "SUCCESS", 38, 59, ["npm ci"]),
    step("test", "gcr.io/cloud-builders/npm", run ? "WORKING" : bad ? "FAILURE" : "SUCCESS", 38, 102, ["npm ci"]),
    step("docker build", "gcr.io/cloud-builders/docker", run || bad ? "QUEUED" : "SUCCESS", 102, 140, ["test", "lint"]),
    step("docker push", "gcr.io/cloud-builders/docker", run || bad ? "QUEUED" : "SUCCESS", 140, 150),
    step("gcloud run deploy", "gcr.io/cloud-builders/gcloud", run || bad ? "QUEUED" : "SUCCESS", 150, 160),
  ];
}
export function cloudbuild(path: string, calm = false): unknown {
  if (path.startsWith("/v1/projects?"))
    return {
      projects: [
        { projectId: "northwind-web", name: "Northwind Web", lifecycleState: "ACTIVE" },
        { projectId: "northwind-api", name: "Northwind API", lifecycleState: "ACTIVE" },
      ],
    };
  if (path.startsWith("/v1/projects/northwind-web/locations/global/builds?")) {
    const build = (
      id: string,
      status: string,
      trigger: string,
      name: string,
      branch: string,
      sha: string,
      at: string,
    ) => ({
      id,
      status,
      buildTriggerId: trigger,
      createTime: at,
      startTime: at,
      ...(status === "WORKING" ? {} : { finishTime: at.replace(":00Z", ":40Z") }),
      logUrl: `${CONSOLE}/${id}?project=northwind-web`,
      substitutions: trigger ? { TRIGGER_NAME: name, BRANCH_NAME: branch, SHORT_SHA: sha } : {},
      steps: stepsOf(status, at),
    });
    return {
      builds: [
        build("b4", "WORKING", "t-stage", "Deploy staging", "develop", "c0ffee1", "2026-10-01T07:27:00Z"),
        build(
          "b3",
          calm ? "SUCCESS" : "FAILURE",
          "t-prod",
          "Deploy production",
          "main",
          "9f3a2b7",
          "2026-10-01T06:55:00Z",
        ),
        build("b2", "SUCCESS", "t-test", "Tests", "feature/checkout", "4d5e6f8", "2026-10-01T06:40:00Z"),
        build("b1", "SUCCESS", "", "", "", "", "2026-09-30T16:00:00Z"),
        build("b0", "SUCCESS", "t-prod", "Deploy production", "main", "1a2b3c4", "2026-09-29T09:00:00Z"),
      ],
    };
  }
  // cloudbuild-multi: production's triggers in europe-west1, one failed
  if (path.startsWith("/v1/projects/northwind-api/locations/europe-west1/builds?"))
    return {
      builds: [
        {
          id: "a1",
          status: "FAILURE",
          buildTriggerId: "t-api",
          createTime: "2026-10-01T08:00:00Z",
          startTime: "2026-10-01T08:00:00Z",
          finishTime: "2026-10-01T08:02:10Z",
          logUrl: `${CONSOLE}/a1?project=northwind-api`,
          substitutions: { TRIGGER_NAME: "Deploy API", BRANCH_NAME: "main", SHORT_SHA: "7e8f9a0" },
        },
      ],
    };
  throw new Error(`Google 404: ${path}`);
}

// ---------- Aikido (fixture aikido*): Orchard Health linked to two code repos, five open issue groups as the
// Security panel shows them, and their issues from the export. Fictional, like everything here.
const SEC = (ms: number) => Math.round(ms / 1000);
const AIKIDO_REPOS = [
  // Orchard Health's GitHub repos (project_repos in fixture aikido), so its Security tab shows both
  {
    id: 101,
    name: "orchard-web",
    provider: "github",
    url: "https://github.com/acme/orchard-web",
    last_scanned_at: SEC(NOW - 2 * HOUR),
  },
  {
    id: 102,
    name: "orchard-api",
    provider: "github",
    url: "https://github.com/acme/orchard-api.git",
    last_scanned_at: SEC(NOW - 3 * HOUR),
  },
  // a repo no project lists
  {
    id: 103,
    name: "bluebird-app",
    provider: "github",
    url: "https://github.com/acme/bluebird-app",
    last_scanned_at: -1,
  },
];
const repoLoc = (id: number) => ({ id, name: AIKIDO_REPOS.find(r => r.id === id)!.name, type: "code_repo" });
const AIKIDO_GROUPS = [
  {
    id: 48201,
    time_to_fix_minutes: 10,
    title: "Prototype pollution in lodash 4.17.15",
    type: "open_source",
    severity: "critical",
    severity_score: 92,
    locations: [repoLoc(101)],
    how_to_fix: "Upgrade lodash to 4.17.21 or later.",
    related_cve_ids: ["CVE-2020-8203"],
    first_detected_at: SEC(NOW - 30 * DAY),
  },
  {
    id: 48213,
    time_to_fix_minutes: 120,
    title: "SQL injection in OrderRepository::search",
    type: "sast",
    severity: "high",
    severity_score: 78,
    locations: [repoLoc(102)],
    how_to_fix:
      "User input goes straight into the query. Use a prepared statement with parameters instead of string concatenation.",
    related_cve_ids: [],
    first_detected_at: SEC(NOW - 19 * DAY),
  },
  {
    id: 48230,
    time_to_fix_minutes: 20,
    title: "Leaked Stripe key in git history",
    type: "leaked_secret",
    severity: "high",
    severity_score: 74,
    locations: [repoLoc(102)],
    how_to_fix: "Revoke the key in Stripe, then remove it from the file and keep it in the environment instead.",
    related_cve_ids: [],
    first_detected_at: SEC(NOW - 6 * DAY),
  },
  {
    id: 48244,
    time_to_fix_minutes: 15,
    title: "Container runs as root",
    type: "iac",
    severity: "medium",
    severity_score: 45,
    locations: [repoLoc(102)],
    how_to_fix: "Add a USER instruction with an unprivileged user to the Dockerfile.",
    related_cve_ids: [],
    first_detected_at: SEC(NOW - 40 * DAY),
  },
  {
    id: 48251,
    time_to_fix_minutes: 240,
    title: "Node 20 is end-of-life",
    type: "eol",
    severity: "low",
    severity_score: 20,
    locations: [repoLoc(101)],
    how_to_fix: "Move the base image to a supported Node version.",
    related_cve_ids: [],
    first_detected_at: SEC(NOW - 12 * DAY),
  },
].map(g => ({ description: null, group_status: "new", ...g }));
const issue = (id: number, group: number, repo: number, extra: Record<string, unknown>) => ({
  id,
  group_id: group,
  status: "open",
  severity: AIKIDO_GROUPS.find(g => g.id === group)!.severity,
  code_repo_id: repo,
  code_repo_name: AIKIDO_REPOS.find(r => r.id === repo)!.name,
  sla_remediate_by: SEC(NOW + 9 * DAY),
  ...extra,
});
const AIKIDO_ISSUES = [
  issue(9001, 48201, 101, {
    affected_file: "package.json",
    affected_package: "lodash",
    installed_version: "4.17.15",
    patched_versions: ["4.17.21"],
    cve_id: "CVE-2020-8203",
  }),
  issue(9002, 48213, 102, { affected_file: "src/Repository/OrderRepository.php", start_line: 88, end_line: 88 }),
  issue(9003, 48213, 102, { affected_file: "src/Repository/CustomerRepository.php", start_line: 41, end_line: 41 }),
  issue(9004, 48230, 102, { affected_file: "config/.env.dist", start_line: 12, end_line: 12 }),
  issue(9005, 48244, 102, { affected_file: "Dockerfile", start_line: 1, end_line: 1 }),
  issue(9006, 48251, 101, { affected_file: "Dockerfile", start_line: 1, end_line: 1 }),
];
/** Aikido's public API as integration_call answers it (the backend adds /api/public/v1 and the token). */
export function aikido(path: string, failWeb = false): unknown {
  const [route, q = ""] = path.split("?");
  const p = new URLSearchParams(q);
  if (route === "/repositories/code") return AIKIDO_REPOS;
  // fixture aikido-fail: Aikido refuses orchard-web's groups, orchard-api's still answer
  if (route === "/open-issue-groups" && failWeb && p.get("filter_code_repo_id") === "101")
    throw new Error("Aikido 500: Internal server error");
  if (route === "/open-issue-groups")
    return AIKIDO_GROUPS.filter(g => g.locations.some(l => l.id === Number(p.get("filter_code_repo_id"))));
  if (route === "/issues/export") {
    const group = Number(p.get("filter_issue_group_id"));
    const repo = Number(p.get("filter_code_repo_id"));
    const sev = p.get("filter_severities")?.split(",");
    const type = p.get("filter_issue_type");
    return AIKIDO_ISSUES.filter(
      i =>
        (!group || i.group_id === group) &&
        (!repo || i.code_repo_id === repo) &&
        (!sev || sev.includes(i.severity)) &&
        (!type || AIKIDO_GROUPS.find(g => g.id === i.group_id)!.type === type),
    );
  }
  throw new Error(`Aikido 404: ${path}`);
}

// ---------- Notion (fixture "notion"): two workspaces connected, four fictional pages shared with each integration
export const NOTION_MEETINGS = {
  id: "0b1d2e3f4a5b6c7d8e9f001122334451",
  kind: "data_source",
  title: "Meetings",
  workspace: "0b1d2e3f4a5b6c7d8e9f0011223344aa",
};
export const NOTION_WORKSPACES = [
  { id: "0b1d2e3f4a5b6c7d8e9f0011223344aa", name: "Northwind Studio" },
  { id: "0b1d2e3f4a5b6c7d8e9f0011223344bb", name: "Acme Bikes" },
];
export const NOTION_PAGES = [
  ["Northwind Portal", "2026-09-29T09:12:00.000Z"],
  ["Meetings", "2026-09-28T15:40:00.000Z"],
  ["Sales agenda", "2026-09-24T08:05:00.000Z"],
  ["Onboarding checklist", "2026-09-12T13:30:00.000Z"],
].map(([title, edited], i) => ({
  object: i === 1 ? "data_source" : "page",
  id: `0b1d2e3f4a5b6c7d8e9f00112233445${i}`,
  url: `https://app.notion.com/p/0b1d2e3f4a5b6c7d8e9f00112233445${i}`,
  last_edited_time: edited,
  ...(i === 1
    ? { title: [{ plain_text: title }] }
    : { properties: { title: { type: "title", title: [{ plain_text: title }] } } }),
}));
// the second workspace shares one page of its own
const ACME_PAGES = [
  {
    object: "page",
    id: "0b1d2e3f4a5b6c7d8e9f0011223344b1",
    url: "https://app.notion.com/p/0b1d2e3f4a5b6c7d8e9f0011223344b1",
    last_edited_time: "2026-09-20T10:00:00.000Z",
    properties: { title: { type: "title", title: [{ plain_text: "Frame sizes" }] } },
  },
];
export function notion(method: string, path: string, body?: { query?: string }, workspace?: string): unknown {
  if (method === "POST" && path === "/v1/search") {
    // a search by title, as Notion does it: words in the title, case aside
    const q = (body?.query ?? "").toLowerCase();
    const pages = workspace === NOTION_WORKSPACES[1].id ? ACME_PAGES : NOTION_PAGES;
    const titled = (p: object) =>
      JSON.stringify(
        (p as { title?: unknown; properties?: unknown }).title ?? (p as { properties?: unknown }).properties,
      );
    const results = pages.filter(p => !q || titled(p).toLowerCase().includes(q));
    return { object: "list", results, has_more: false };
  }
  if (path.endsWith("/markdown?markdown_version=v2"))
    return {
      object: "page_markdown",
      markdown: "## Goal\nA portal for Northwind's dealers.",
      truncated: false,
      unknown_block_ids: [],
    };
  // the Meetings database's schema: a date, a relation to the Clients database, attendees as text
  if (path.startsWith("/v1/data_sources/"))
    return {
      object: "data_source",
      title: [{ plain_text: "Meetings" }],
      properties: {
        Name: { type: "title" },
        When: { type: "date" },
        Client: { type: "relation", relation: { data_source_id: "0b1d2e3f-4a5b-6c7d-8e9f-001122334459" } },
        Attendees: { type: "rich_text" },
        Notes: { type: "rich_text" },
        Status: { type: "select" },
      },
    };
  // a project's page sits in the Clients database
  if (method === "GET" && path.startsWith("/v1/pages/"))
    return { object: "page", parent: { type: "data_source_id", data_source_id: "0b1d2e3f4a5b6c7d8e9f001122334459" } };
  // a published page's content replaced: Notion answers with the page as it is now
  if (method === "PATCH" && path.endsWith("/markdown"))
    return { object: "page_markdown", markdown: "", truncated: false, unknown_block_ids: [] };
  // a new page: Notion answers with the page and its link
  if (method === "POST" && path === "/v1/pages")
    return {
      object: "page",
      id: "0b1d2e3f4a5b6c7d8e9f00112233446a",
      url: "https://app.notion.com/p/0b1d2e3f4a5b6c7d8e9f00112233446a",
    };
  throw new Error(`Notion: ${method} ${path} is not in the harness`);
}
