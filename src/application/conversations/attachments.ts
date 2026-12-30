import { t } from "../../shared/i18n";
import { fewAtOnce } from "../../shared/few-at-once";
import type { Img } from "../../domain/conversations/types";
import { fileName, PICTURE } from "../../domain/conversations/files";
import * as backend from "../../infrastructure/backend";
import { blobUrl, fileOf } from "../../infrastructure/images";
import { toast } from "../navigation/navigation";
import { makeStore } from "../make-store";
import { useConversationsStore } from "./store";
import { prepImages } from "./images";

// Files attached by their path: dropped from Finder, picked with +, or pasted after a Finder copy. Nothing is copied:
// a picture goes inline (read from its path, like a pasted one), every other file or folder goes as its path.

/** Paths as what waits in a composer: the pictures as images, the rest as paths. A picture that cannot be read inline
 *  (too big, broken) goes as its path too: the agent can still read it. */
export async function fromPaths(paths: string[]): Promise<{ images: Img[]; files: string[] }> {
  const read = await Promise.all(
    paths.map(async (path): Promise<Img | string> => {
      if (!PICTURE.test(path)) return path;
      try {
        const [mediaType, data] = await backend.readImage(path);
        const [image] = await prepImages([fileOf(mediaType, data, fileName(path))]);
        return image ?? path;
      } catch {
        return path;
      }
    }),
  );
  return {
    images: read.filter((x): x is Img => typeof x !== "string"),
    files: read.filter((x): x is string => typeof x === "string"),
  };
}

// A conversation's file is a path on the agent's machine (a server, a work machine, the Mac seen from the phone): it is
// fetched to this device first (`file_fetch`), which hands a path on the Mac back as it is.

/** How fetching a conversation's file stands while it is not there: fetching, or why not (its machine is offline,
 *  it is over 25 MB, it moved or is gone, anything else). */
export type FileState = "fetching" | "offline" | "too big" | "not found" | "failed";
const FAILS: string[] = ["offline", "too big", "not found"];
/** Per conversation file (`fileId`), its state: none once it came. */
export const useFileStates = makeStore(() => ({ state: {} as Record<string, FileState> }));
export const fileId = (key: string, path: string) => `${key}\n${path}`;
const mark = (id: string, state?: FileState) =>
  useFileStates.setState(draft => {
    if (state) draft.state[id] = state;
    else delete draft.state[id];
  });
/** A conversation's file as a path on this device; its state says why when it rejects. */
async function fetched(key: string, path: string) {
  const id = fileId(key, path);
  mark(id, "fetching");
  try {
    const local = await backend.fileFetch(key, path);
    mark(id);
    return local;
  } catch (why) {
    mark(id, FAILS.includes(String(why)) ? (String(why) as FileState) : "failed");
    throw why;
  }
}
/** The machine a conversation runs on, by name, when it is not this Mac. */
export function machineOf(key: string) {
  const s = useConversationsStore.getState();
  const id = s.machines[key]?.id;
  return id ? (s.machineList.find(machine => machine.id === id)?.name ?? "") : "";
}

// a conversation asks for all its pictures as it opens, and each is a connection to the agent's machine: it refuses some
// when a few devices open a long one at once
const pictures = fewAtOnce(4);
/** A picture at `path` as a blob url to show (release it with `releaseUrl`); rejects when it cannot be read, or when
 *  nobody waits for it any more (`gone`) before its turn comes. `key`: the conversation it belongs to, which fetches it
 *  first. */
export const pictureUrl = (path: string, key: string, gone: () => boolean) =>
  pictures(async () => {
    const [mediaType, data] = await backend.readImage(key ? await fetched(key, path) : path);
    return blobUrl(mediaType, data);
  }, gone);
export { releaseUrl } from "../../infrastructure/images";

// ---------- where a drop goes: the field drawn last (Cmd-K over the composer), wherever in the window it lands
// `at`: where the pointer is in the window's pixels (a page's editor shows the line the files would land on)
type Point = { x: number; y: number };
type DropTarget = { over: (on: boolean, at?: Point) => void; drop: (paths: string[], at?: Point) => void };
const targets: DropTarget[] = [];
/** A field that takes dropped files while it is mounted. Returns the unregister. */
export function dropTarget(target: DropTarget) {
  targets.push(target);
  return () => {
    const at = targets.indexOf(target);
    if (at >= 0) targets.splice(at, 1);
  };
}
/** Started once at boot: Finder drops on the window go to the top drop target. */
export const listenToFileDrops = () =>
  backend.onFileDrop(({ over, paths, at }) => {
    const top = targets[targets.length - 1];
    if (!top) return;
    top.over(over, at);
    if (paths?.length) top.drop(paths, at);
  });

/** The files copied in Finder as paths, [] when the clipboard holds none. */
export const pastedPaths = () => backend.pastedFiles().catch(() => [] as string[]);
/** The files picked with +, as paths. */
export const pickedPaths = () => backend.pickFiles().catch(() => [] as string[]);
/** An attached file opened from where it is, or shown in Finder. A file that moved or is gone says so: in a toast, or
 *  for a conversation's file (`key`, fetched first) in its state, which its chip shows. */
export async function openAttached(path: string, reveal: boolean, key?: string) {
  let local = path;
  if (key)
    try {
      local = await fetched(key, path);
    } catch {
      return;
    }
  try {
    await backend.openFile(local, reveal);
  } catch {
    if (key) mark(fileId(key, path), "not found");
    else toast(t("file.missing", { name: fileName(path) }));
  }
}
