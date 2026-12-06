import { messageOf, parseShare, usable, type Share } from "../../domain/mobile/share";
import { sharePending, shareFinish, shareUpload } from "../../infrastructure/mobile";
import { sendMsg, setTyped } from "../conversations/actions";
import { makeStore } from "../make-store";
import { openConversation, startConversation } from "./phone";

// What another app shared to Relay (Android's share sheet): the "Shared to Relay" screen's state and what its Send does.
// share: what came in, null when no screen shows; sent: the server's path per local copy, so a retry after a failure
// does not upload again; error: why the last Send failed.
type ShareState = { share: Share | null; sent: Record<string, string>; busy: boolean; error: string };
export const useShareStore = makeStore<ShareState>(() => ({ share: null, sent: {}, busy: false, error: "" }));
const set = useShareStore.setState;
const text = (error: unknown) =>
  error instanceof Error ? error.message : typeof error === "string" ? error : JSON.stringify(error);

const paths = (share: Share) => share.files.map(f => f.path).filter(Boolean);

/** Ask the plugin for a share that came in (at start, and while the app runs: a share brings Relay up). A new share
 *  replaces one still shown. */
export async function checkShare() {
  const next = parseShare(await sharePending().catch(() => null));
  if (!next) return;
  const old = useShareStore.getState().share;
  if (old) shareFinish(paths(old), false).catch(() => {});
  set(draft => {
    Object.assign(draft, { share: next, sent: {}, busy: false, error: "" });
  });
}

/** Cancel: the copies go and Relay steps back to the app that shared. */
export function cancelShare() {
  const { share } = useShareStore.getState();
  set(draft => {
    draft.share = null;
  });
  if (share) shareFinish(paths(share), true).catch(() => {});
}

/** Send: the files to the machine, then the first message to a new conversation (`where` null) or to the one picked,
 *  which opens. A failure stays on the screen with its reason. */
export async function sendShare(own: string, where: string | null) {
  const { share, sent } = useShareStore.getState();
  if (!share) return;
  set(draft => {
    Object.assign(draft, { busy: true, error: "" });
  });
  try {
    const files = usable(share);
    const there: string[] = [];
    for (const f of files) {
      const path = sent[f.path] ?? (await shareUpload(f.path, f.name));
      there.push(path);
      set(draft => {
        draft.sent[f.path] = path;
      });
    }
    const message = messageOf(share, own, there);
    if (where === null) await startConversation(message, own.trim() || share.subject || share.text);
    else {
      await openConversation(where, true);
      setTyped(message);
      await sendMsg();
    }
    set(draft => {
      draft.share = null;
    });
    shareFinish(paths(share), false).catch(() => {});
  } catch (error) {
    set(draft => {
      draft.error = text(error);
    });
  } finally {
    set(draft => {
      draft.busy = false;
    });
  }
}
