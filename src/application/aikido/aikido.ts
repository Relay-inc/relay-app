import {
  exportQuery,
  fixMatches,
  fixPrompt,
  groupsOf,
  issuesOf,
  issuesPage,
  matchRepos,
  newAlarms,
  settled,
  type AikidoRepo,
  type FixFilter,
  type Group,
  type Issue,
} from "../../domain/aikido/rules";
import { pickedOf } from "../../domain/pipeline/rules";
import * as backend from "../../infrastructure/backend";
import { storage } from "../../infrastructure/storage";
import { t } from "../../shared/i18n";
import { sendMsg } from "../conversations/actions";
import { startChat } from "../conversations/chats";
import { makeStore } from "../make-store";
import { readRepos } from "./repos";
import { select } from "../navigation/navigation";
import { settings } from "../settings/settings";

// Aikido in the main window: the open issue groups of the Aikido code repos that are a vault project's GitHub repos
// (matched on their URL, domain/aikido matchRepos), for the Security panel, and a conversation that fixes them.
// Read-only: every call is a GET the backend allowlists (packages/integration-aikido), with an access token the
// backend keeps to itself.

type ProjectIssues = { groups: Group[] | null; repos: number[]; err: string; at: number };
type AikidoState = {
  projects: Record<string, ProjectIssues>; // per vault project: its matched repos and their groups
  // every code repo the client sees (names, URLs, last scans) and every project's GitHub repos, read together
  repos: { list: AikidoRepo[]; slugs: Record<string, string[]>; at: number } | null;
  issues: Record<number, Issue[]>; // per group, the open issues (at most 10), once its row unfolded or it is fixed
  seen: Record<string, number[]>; // per vault project, the groups the user saw in the panel
  fixing: boolean; // a fix is being started: its issues and checkouts are read before the conversation shows
};
const SEEN = "aikidoSeen";
export const useAikidoStore = makeStore<AikidoState>(() => ({
  projects: {},
  repos: null,
  issues: {},
  seen: storage.get<Record<string, number[]>>(SEEN, {}),
  fixing: false,
}));
const set = useAikidoStore.setState;
const get = (path: string) => backend.integrationCall("aikido", "GET", path, null);

const NONE: number[] = [];
export const aikidoOn = () => settings().integrations?.aikido?.on === true;
/** The Aikido code repos of a vault project (its GitHub repos that Aikido scans), while Aikido is switched on; known
 *  once `loadAikido` read them. */
export const aikidoOf = (project: string): number[] =>
  aikidoOn() ? (useAikidoStore.getState().projects[project]?.repos ?? NONE) : NONE;
const region = () => String(settings().integrations?.aikido?.region ?? "eu");

// ponytail: Aikido allows 20 calls a minute per workspace. Read when the title bar or the tab shows, at most every 5
// minutes, no background polling; a refresh is 1 call per 200 repos (shared by every project) plus 1 per matched
// repo (more only past 100 groups a repo).
const FRESH = 5 * 60_000;
const PAGES = 3;
let reading: Promise<NonNullable<AikidoState["repos"]>> | null = null;
/** Aikido's code repos and the projects' GitHub repos, from the store while fresh; one read at a time. */
function knownRepos() {
  const had = useAikidoStore.getState().repos;
  if (had && Date.now() - had.at < FRESH) return Promise.resolve(had);
  reading ??= (async () => {
    const repos = { list: await readRepos(), slugs: await backend.projectRepos(), at: Date.now() };
    set(draft => {
      draft.repos = repos;
    });
    return repos;
  })().finally(() => {
    reading = null;
  });
  return reading;
}
// after a failure the next read may come sooner: a refused call or a dropped network is usually gone in half a minute
const RETRY = 30_000;
/** The project's open issue groups, worst first, unless they arrived less than 5 minutes ago (30 seconds after a
 *  failure). Its matched repos are kept as soon as they are known, so the Security tab shows even when reading the
 *  groups fails, and says why there. A repo that fails does not hide the others: their groups show, its error with them.
 *  A failure (the rate limit among them) keeps what was there. */
export async function loadAikido(project: string, force = false) {
  const had = useAikidoStore.getState().projects[project];
  const wait = had?.err ? RETRY : FRESH;
  if (!aikidoOn() || (!force && had && Date.now() - had.at < wait)) return;
  const keep = { groups: had?.groups ?? null, repos: had?.repos ?? NONE };
  const save = (next: Omit<ProjectIssues, "at">) =>
    set(draft => {
      draft.projects[project] = { ...next, at: Date.now() };
    });
  save({ ...keep, err: "" });
  let ids: number[];
  try {
    const known = await knownRepos();
    ids = matchRepos(known.list, known.slugs[project] ?? []);
  } catch (error) {
    return save({ ...keep, err: String(error) });
  }
  save({ ...keep, repos: ids, err: "" });
  const results = await Promise.allSettled(ids.map(repoGroups));
  save({
    ...settled(
      results,
      ids.map(id => repoName(id)),
      keep.groups,
    ),
    repos: ids,
  });
}
async function repoGroups(repo: number) {
  const out: Group[] = [];
  for (let page = 0; page < PAGES; page++) {
    const answer = await get(
      `/open-issue-groups?filter_code_repo_id=${repo}&filter_status=open&per_page=100&page=${page}`,
    );
    out.push(...groupsOf(answer, repo));
    if (!Array.isArray(answer) || answer.length < 100) break;
  }
  return out;
}

/** The panel is shown: every group it lists counts as seen, so only a new critical or high one turns it red again. */
export function markSeen(project: string) {
  const groups = useAikidoStore.getState().projects[project]?.groups;
  if (!groups) return;
  const ids = groups.map(g => g.id);
  const before = useAikidoStore.getState().seen[project] ?? [];
  if (ids.length === before.length && ids.every(id => before.includes(id))) return;
  set(draft => {
    draft.seen[project] = ids;
  });
  storage.set(SEEN, useAikidoStore.getState().seen);
}
/** "fail" while the project has a critical or high group the user has not seen in the panel, else null. Pass the
 *  state to use it in a selector: `useAikidoStore(s => aikidoAttention(project, s))`. */
export function aikidoAttention(project: string, s: AikidoState = useAikidoStore.getState()): "fail" | null {
  const groups = s.projects[project]?.groups;
  return groups && newAlarms(groups, s.seen[project] ?? []).length ? "fail" : null;
}

/** A group's open issues (file and lines, package, CVE), at most 10, fetched once. */
export async function loadIssues(group: number): Promise<Issue[]> {
  const had = useAikidoStore.getState().issues[group];
  if (had) return had;
  const list = issuesOf(
    await get(`/issues/export?format=json&filter_status=open&filter_issue_group_id=${group}&per_page=10&page=0`),
  );
  set(draft => {
    draft.issues[group] = list;
  });
  return list;
}
/** The name of a linked repo, as Aikido calls it. */
export const repoName = (id: number, list = useAikidoStore.getState().repos?.list) =>
  list?.find(r => r.id === id)?.name ?? String(id);

/** The checkouts on this Mac of the repos by Aikido's name ("" when there is none), as the board pipeline finds them. */
async function checkouts(project: string, names: string[]) {
  const found = await backend.pipelineRepos(project, pickedOf(settings().pipelines?.[project])).catch(() => []);
  const path = (name: string) =>
    found.find(r => r.slug.split("/").pop()!.toLowerCase() === name.toLowerCase())?.path ?? "";
  return Object.fromEntries(names.map(name => [name, path(name)]));
}
const home = (path: string) => path.replace(/^\/Users\/[^/]+/, "~");
async function start(
  project: string,
  title: string,
  note: (checkout: string) => string,
  prompt: (c: Record<string, string>) => string,
  names: string[],
) {
  const found = await checkouts(project, names);
  const where = Object.values(found).filter(Boolean).map(home).join(", ") || t("ak.noCheckout");
  const key = startChat(project, { title, note: note(where) });
  await select(key);
  sendMsg(prompt(found));
}

// one at a time: a second click while the first is being started would give two agents one branch
async function fixing(run: () => Promise<void>) {
  if (useAikidoStore.getState().fixing) return;
  set(draft => void (draft.fixing = true));
  try {
    await run();
  } finally {
    set(draft => void (draft.fixing = false));
  }
}

/** "Fix met Claude": a conversation under the project that fixes exactly this group on `fix/aikido-<id>`. */
export const fixWithClaude = (project: string, groupId: number) => fixing(() => fixGroup(project, groupId));
async function fixGroup(project: string, groupId: number) {
  const group = useAikidoStore.getState().projects[project]?.groups?.find(g => g.id === groupId);
  if (!group) return;
  const issues = await loadIssues(groupId).catch(() => []);
  const names = [...new Set([...issues.map(i => i.repo), ...group.repos.map(id => repoName(id))].filter(Boolean))];
  await start(
    project,
    `Aikido: ${group.title}`,
    checkout => t("ak.startedOne", { repo: names.join(", "), id: group.id, checkout }),
    found => fixPrompt([group], issues, found, `fix/aikido-${group.id}`),
    names,
  );
}
/** The scope of a filter as a conversation's title and note name it ("quick wins"). */
const SCOPE = {
  "critical-high": "ak.scope.critical-high",
  critical: "ak.scope.critical",
  "quick-wins": "ak.scope.quick-wins",
  dependencies: "ak.scope.dependencies",
  all: "ak.scope.all",
} as const;
/** "Fix kritieke en hoge" and the other choices of its menu: per linked repo one conversation for the groups that
 *  `filter` takes (domain/aikido FIX_FILTERS), on `fix/aikido-repo-<id>-<filter>`. */
export const fixGroupsWithClaude = (project: string, repoIds: number[], filter: FixFilter) =>
  fixing(async () => {
    for (const id of repoIds) await fixRepo(project, id, filter);
  });
async function fixRepo(project: string, repoId: number, filter: FixFilter) {
  const groups = (useAikidoStore.getState().projects[project]?.groups ?? []).filter(
    g => g.repos.includes(repoId) && fixMatches(filter, g),
  );
  if (!groups.length) return;
  const name = repoName(repoId);
  // ponytail: one export of at most 100 issues per repo; a group past that gets its repo names, not its files
  const issues = issuesOf(
    await get(
      `/issues/export?format=json&filter_status=open&filter_code_repo_id=${repoId}${exportQuery(filter)}&per_page=100&page=0`,
    ).catch(() => []),
  );
  const scope = t(SCOPE[filter]);
  await start(
    project,
    t("ak.titleFilter", { scope, repo: name }),
    checkout => t("ak.startedFilter", { repo: name, scope, n: groups.length, checkout }),
    found => fixPrompt(groups, issues, found, `fix/aikido-repo-${repoId}-${filter}`),
    [name],
  );
}
/** The region's issues page in Aikido: its API has no link to one issue, and no other host opens. */
export const openInAikido = () => backend.openUrl(issuesPage(region()));
