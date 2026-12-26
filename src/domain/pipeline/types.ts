// The board pipeline: Relay picks tickets from one column of a project's board, a worker of the orchestrator builds
// each in a worktree of every repo of the project, Relay opens a PR in each repo it changed and moves the ticket on
// (application/pipeline/runner.ts).

/** A project's pipeline, settings.pipelines[vault project]. The columns are ids in the grouping `group`. */
export type Pipeline = {
  /** off: Relay leaves the board alone, also ended runs and PRs in review (see paused) */
  on: boolean;
  /** paused from the pipeline's conversation: no new tickets and nothing picked up again (review comments on a PR wait too,
   *  they would start the worker), while ended runs still land on the board and merges and closes are still followed.
   *  Absent: not paused */
  paused?: boolean;
  /** a checkout picked by hand, an absolute path: for a repo Relay does not find among the project's own (Settings ›
   *  Projects, GitHub repositories), or in place of the one it finds for that repo. Empty: only the project's own */
  repo: string;
  /** more checkouts picked by hand, one per repo, besides `repo` (from before there could be several) */
  checkouts?: string[];
  /** per repo of the project, by its GitHub name ("acme/web"): left out of the pipeline, and the command Relay checks
   *  that repo with before it pushes (see checks). Absent: in, without checks */
  repos?: Record<string, { off?: boolean; checks?: string }>;
  /** the branch work starts from; empty: the remote's default branch */
  base: string;
  /** the branch the PRs go to; empty or absent: the branch work started from */
  into?: string;
  /** the board's grouping the columns are in (Productive: "list" or "status"); empty: the provider's first */
  group: string;
  /** tickets here are picked up */
  pick: string;
  /** a picked ticket while its worker runs */
  busy: string;
  /** a ticket with its PR open */
  review: string;
  /** a ticket that needs a person: questions, no PR, a failed run */
  input: string;
  /** a ticket whose PR was merged */
  merged: string;
  /** only tickets with this label are picked; empty: every ticket in the pick column */
  label: string;
  /** only tickets assigned to the user of this Relay (the card's `me`); absent: anyone's */
  mine?: boolean;
  /** workers running at once */
  parallel: number;
  /** Relay's validation of a done before it pushes (orch.rs validate): a shell command in each worktree the agent
   *  changed (lint, static analysis, tests: now per repo in `repos`, this one only still counts for `repo` when that
   *  has none), a review of each diff by an agent ("" the first that can, a provider id, "off"), and how many times a
   *  failure goes back to the agent before a person gets the ticket */
  checks?: string;
  reviewer?: string;
  rounds?: number;
  /** auto: Relay picks up every ticket in the pick column; manual: only the tickets you start from the ticket window.
   *  Absent: auto */
  mode?: "auto" | "manual";
  /** the agent reports its plan on the ticket first and builds once the ticket comes back to it; absent: off */
  plan?: boolean;
  /** the agent that builds the tickets and answers in the pipeline's conversation, a provider id; empty or absent:
   *  Claude Code. A worker, and the conversation until it starts over, stay on the agent they began on */
  agent?: string;
  /** a skill of that agent the worker follows for the ticket (e.g. ticket-flow:develop), within Relay's own rules; the
   *  skill then judges whether the ticket is ready and whether it needs a plan approved, so Relay's pre-flight and
   *  `plan` are skipped, and with Relay's review on, the skill's own review is skipped. Empty or absent: Relay's flow */
  skill?: string;
  /** Relay's comments on the ticket are internal, kept from the client (Productive); absent: hidden */
  hidden?: boolean;
  /** tickets a person told the pipeline to leave alone, wherever they are on the board, until they unignore them:
   *  never picked up, landed or moved, their PRs not followed. Absent: none */
  ignored?: IgnoredTicket[];
};

/** A ticket the pipeline leaves alone, by its card id, with what the strip and the conversation name it by. */
export type IgnoredTicket = { id: string; number: string; title: string; url: string; at: number };

/** What a pipeline worker carries about its ticket (orch.rs keeps it as given). */
export type Ticket = {
  pipeline: string; // the vault project
  provider: string;
  project: string; // the tracker's project
  board: string;
  card: string;
  number: string;
  title: string;
  url: string;
};

/** A checkout of a project's repo, as pipeline_repos finds it on this Mac. */
export type PipelineRepo = { slug: string; path: string };

/** A PR as orch_pr reads it from gh, one per repo the worker opened one in. */
export type PrStatus = {
  url: string;
  state: "OPEN" | "MERGED" | "CLOSED";
  reviewDecision: string | null;
  reviews: {
    author: { login: string } | null;
    authorAssociation?: string;
    body: string;
    state: string;
    submittedAt: string;
  }[];
  comments: { author: { login: string } | null; authorAssociation?: string; body: string; createdAt: string }[];
  /** gh's statusCheckRollup: a check run (`status`, `conclusion`) or a commit status (`state`) each; absent from before */
  checks?: PrCheck[];
  inline: {
    user: { login: string } | null;
    author_association?: string;
    body: string;
    path: string;
    line: number | null;
    created_at: string;
  }[];
};

/** One entry of a PR's check rollup, as gh gives it. */
export type PrCheck = { status?: string | null; conclusion?: string | null; state?: string | null };

/** A tool call of a pipeline's conversation, for the runner to do (src-tauri orch.rs pipe_webview). */
export type PipeToolCall = { id: number; project: string; tool: string; args: Record<string, unknown> };

/** Where a worker's end takes its ticket, and what the comment on it says. */
export type Step = {
  mark: string;
  to: "review" | "input" | "merged";
  /** partial: PRs in some repos, a repo it changed got none */
  kind: "pr" | "partial" | "nopr" | "blocked" | "failed" | "merged" | "closed";
};
