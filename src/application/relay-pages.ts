import type { RelayAnswer, RelayCall } from "../domain/conversations/relay";
import { said, workspaceFolder } from "../domain/conversations/relay";
import { noteName, placeOf } from "../domain/navigation/pages";
import {
  changeable,
  folderFor,
  foundPages,
  listPages,
  movedTo,
  pageFor,
  pageLinks,
  pageName,
  pageVersions,
  versionFor,
} from "../domain/navigation/relay";
import { projectOf } from "../domain/workspace/relay";
import * as backend from "../infrastructure/backend";
import { loadFavourites } from "./navigation/favourites";
import { abs, modelOf, movePageIn, noteTarget, openPageIn, restorePage, workspacePaths } from "./navigation/pages";
import type { Change } from "./relay-commands";
import { useWorkspaceStore } from "./workspace/store";
import { loadNotes, loadSnapshot, projectName } from "./workspace/vault";

// The `relay page.*` commands: the pages of the caller's own workspace, whichever one the sidebar shows.
const folderOf = (call: RelayCall) => workspaceFolder(call.vault, useWorkspaceStore.getState().snap);
/** The workspace of a call, and the page it names. The notes are read again for one made just now. */
async function pageOfCall(call: RelayCall) {
  const folder = folderOf(call);
  const root = abs("", folder);
  try {
    return { folder, root, path: pageFor(call.args, workspacePaths(folder), root) };
  } catch {
    await loadNotes();
    return { folder, root, path: pageFor(call.args, workspacePaths(folder), root) };
  }
}
/** What a command that made or moved a page answers: its path in the workspace, and the file. */
const made = (folder: string, path: string) => ({ path, file: abs(path, folder) });
const madeNow = async (folder: string, path: string) => {
  await loadSnapshot();
  return made(folder, path);
};

export const PAGE_READS: Record<string, (call: RelayCall) => Promise<RelayAnswer>> = {
  "page.search": async call => {
    const folder = folderOf(call);
    return { result: foundPages(await backend.findNotes(folder, said(call.args.query)), abs("", folder)) };
  },
  "page.list": async call => {
    const folder = folderOf(call);
    const root = abs("", folder);
    const within = folderFor(call.args, workspacePaths(folder), root);
    return { result: listPages(await backend.notesCollection(folder), call.args, within, root) };
  },
  "page.links": async call => {
    const { folder, path } = await pageOfCall(call);
    return { result: pageLinks(await backend.noteRail(folder, path)) };
  },
  "page.history": async call => {
    const { folder, path } = await pageOfCall(call);
    const { versions } = await backend.pageHistory(noteTarget(folder, path));
    return { result: pageVersions(versions, call.args) };
  },
  "page.templates": async call => ({ result: await backend.noteTemplates(folderOf(call)) }),
};

export const PAGE_WRITES: Record<string, (call: RelayCall) => Promise<Change>> = {
  "page.create": async call => {
    const folder = folderOf(call);
    const name = pageName(call.args);
    const model = modelOf(folder);
    const project = said(call.args.project) ? projectOf(useWorkspaceStore.getState().snap, call) : null;
    const page = project && model.contexts.flatMap(c => c.projects).find(p => p.key === project.name);
    const within = folderFor(call.args, workspacePaths(folder), abs("", folder)) ?? page?.folder?.path ?? "";
    changeable(within ? `${within}/${name}.md` : `${name}.md`);
    const place = placeOf(model, within);
    const asked = said(call.args.template);
    const templates = asked ? await backend.noteTemplates(folder) : [];
    const template = templates.find(x => x.toLowerCase() === asked.toLowerCase());
    if (asked && !template) throw new Error(`no template '${asked}': ${templates.join(", ")}`);
    return {
      shown: {
        name,
        ...(template && { template }),
        // a type with a folder of its own puts the page there (templates.rs)
        folder: `${within || "/"}${template ? `, or where ${template} pages go in this workspace` : ""}`,
        ...(project && { project: projectName(project.name) }),
      },
      run: async () =>
        madeNow(
          folder,
          template
            ? await backend.newFromTemplate(
                folder,
                template,
                within,
                page ? noteName(page.note) : place.about,
                project?.context ?? place.context,
                name,
              )
            : await backend.createNote(abs(within, folder), name, false),
        ),
    };
  },
  "page.daily": async call => {
    const folder = folderOf(call);
    return { shown: {}, run: async () => madeNow(folder, await backend.dailyNote(folder)) };
  },
  "page.duplicate": async call => {
    const { folder, path } = await pageOfCall(call);
    changeable(path);
    return { shown: { path }, run: async () => madeNow(folder, await backend.duplicateNote(abs(path, folder))) };
  },
  "page.move": async call => {
    const { folder, root, path } = await pageOfCall(call);
    changeable(path);
    const to = movedTo(call.args, path, root);
    if (
      modelOf(folder)
        .contexts.flatMap(c => c.projects)
        .some(p => p.note === path)
    )
      throw new Error("a project's own note stays where it is: the project goes by its name");
    // also refuses a place that is taken or outside the workspace
    const { links, notes } = await backend.movePath(abs(path, folder), abs(to, folder), true);
    return {
      shown: { path, to, links_rewritten: links, in_notes: notes },
      run: async () => {
        await loadFavourites(folder); // its pin follows
        return made(folder, await movePageIn(folder, path, to));
      },
    };
  },
  "page.restore": async call => {
    const { folder, path } = await pageOfCall(call);
    changeable(path);
    const { kind, versions } = await backend.pageHistory(noteTarget(folder, path));
    const { text, ...version } = versionFor(versions, call.args);
    return { shown: { path, ...version }, run: () => restorePage(noteTarget(folder, path), kind, text) };
  },
  "page.pin": async call => {
    const { folder, path } = await pageOfCall(call);
    const pinned = await backend.favourites(folder);
    const off = ["no", "false", "0"].includes(said(call.args.pinned).toLowerCase()) || call.args.pinned === false;
    if (pinned.includes(path) !== off) throw new Error(off ? "it is not pinned" : "it is pinned already");
    return {
      shown: { path, pinned: !off },
      run: async () => {
        await backend.setFavourites(folder, off ? pinned.filter(p => p !== path) : [...pinned, path]);
        await loadFavourites(folder);
      },
    };
  },
  "page.open": async call => {
    const { folder, path } = await pageOfCall(call);
    return { shown: { path }, run: () => void openPageIn(folder, path) };
  },
};
