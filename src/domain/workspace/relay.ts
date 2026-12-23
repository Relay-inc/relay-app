import { limitOf, projectFor, said, textOf, workspaceFolder, type RelayCall } from "../conversations/relay.ts";
import type { Project, Snapshot } from "./types";

// What an agent gets of its workspace's projects through the `relay` command (commands/window.json), and what it may
// ask to change about them, checked before the user sees a card.

type Snap = Pick<Snapshot, "projects" | "vault" | "contexts">;
type Call = Pick<RelayCall, "vault" | "args">;
type Repos = Record<string, string[]>;

export const PROJECT_STATES = ["Active", "Blocked", "Quiet", "Paused"] as const;

const own = (snap: Snap, vault: string) =>
  snap.projects.filter(p => (p.vault || workspaceFolder("", snap)) === workspaceFolder(vault, snap));
/** The workspace's contexts: those it lists, and those only a project names. */
const contextsIn = (snap: Snap, vault: string) => [
  ...new Set([
    ...(snap.contexts?.[workspaceFolder(vault, snap)] ?? []),
    ...own(snap, vault)
      .map(p => p.context)
      .filter(Boolean),
  ]),
];
/** An argument that is one of `options`, whatever its case. */
function oneOf(args: RelayCall["args"], name: string, options: readonly string[], fallback = "") {
  const value = said(args[name]) || fallback;
  const found = options.find(o => o.toLowerCase() === value.toLowerCase());
  if (!found) throw new Error(`no ${name} '${value}': ${options.join(", ")}`);
  return found;
}

const row = (project: Project, repos: Repos) => ({
  name: project.label ?? project.name,
  context: project.context,
  state: project.state,
  last_touched: project.last,
  open_items: project.open,
  repos: repos[project.name] ?? [],
});

export function listProjects(snap: Snap, call: Call, repos: Repos, kinds: string[]) {
  const { args } = call;
  const contexts = contextsIn(snap, call.vault);
  const context = said(args.context) && oneOf(args, "context", contexts);
  const state = said(args.state) && oneOf(args, "state", PROJECT_STATES);
  return {
    contexts,
    kinds,
    projects: own(snap, call.vault)
      .filter(p => (!context || p.context === context) && (!state || p.state === state))
      .slice(0, limitOf(args.limit, 200, 100))
      .map(p => row(p, repos)),
  };
}

/** The project a call names; it must name one. */
export function projectOf(snap: Snap, call: Call): Project {
  textOf(call.args, "project");
  const key = projectFor(snap, call);
  const project = snap.projects.find(p => p.name === key);
  if (!project) throw new Error("project names one of project.list");
  return project;
}
export const readProject = (project: Project, repos: Repos, note: string) => ({
  ...row(project, repos),
  ...(project.aliases.length && { aliases: project.aliases }),
  left_off: project.summary,
  open_items: project.open_items,
  status: project.stand,
  note: note || null,
});

export function newProject(snap: Snap, call: Call, kinds: string[]) {
  const name = textOf(call.args, "name");
  if (own(snap, call.vault).some(p => [p.name.split("\u001f")[0], p.label].includes(name)))
    throw new Error(`already a project: ${name}`);
  return {
    name,
    context: oneOf(call.args, "context", contextsIn(snap, call.vault)),
    kind: oneOf(call.args, "kind", kinds, kinds[0]),
    state: oneOf(call.args, "state", PROJECT_STATES, "Active"),
  };
}
export function newContext(snap: Snap, call: Call) {
  const name = textOf(call.args, "name");
  if (contextsIn(snap, call.vault).some(c => c.toLowerCase() === name.toLowerCase()))
    throw new Error(`already there: ${name}`);
  return name;
}
export function newState(project: Project, args: RelayCall["args"]) {
  const state = oneOf(args, "state", PROJECT_STATES);
  if (state === project.state) throw new Error(`it is ${state} already`);
  return state;
}
/** The repos a call links, as relay_config.rs keeps them; "-" for none. */
export function reposOf(args: RelayCall["args"]) {
  const text = textOf(args, "repos");
  if (text === "-") return [];
  const repos = text
    .split(/[\s,]+/)
    .filter(Boolean)
    .map(repo =>
      repo
        .replace(/^https:\/\/github\.com\//i, "")
        .replace(/\/+$/, "")
        .replace(/\.git$/, "")
        .toLowerCase(),
    );
  const bad = repos.find(repo => !/^[\w.-]+\/[\w.-]+$/.test(repo));
  if (bad) throw new Error(`not owner/repo: ${bad}`);
  return [...new Set(repos)];
}
