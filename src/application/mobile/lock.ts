import { asksToApprove, locksAfter, type LockMode } from "../../domain/mobile/lock";
import { authenticate, lockMode, lockSet } from "../../infrastructure/mobile";
import { t } from "../../shared/i18n";
import { makeStore } from "../make-store";

// The phone's lock (Settings › Lock). It keeps out who holds the unlocked phone; the secrets themselves are sealed by the
// Keystore, not by the fingerprint: a notification has to open them while nobody is there.
// mode: null until it is read, everything stays covered then; asking: the phone's own prompt shows (or the mode is read)
// away: in the background, covered so the app switcher has nothing to show
type LockState = { mode: LockMode | null; locked: boolean; asking: boolean; away: boolean };
export const useLockStore = makeStore<LockState>(() => ({ mode: null, locked: true, asking: true, away: false }));
const set = useLockStore.setState;
const get = useLockStore.getState;

let left = 0; // when the app went to the background, 0 while it is there
let confirmed = 0; // when the user last proved who they are
let refused = 0; // when a prompt was last cancelled: the app coming back from under it is not the user coming back
let retried = 0; // when it was last asked again by itself, so a phone that keeps taking the prompt away stops asking
type Who = "yes" | "no" | "none" | "gone";
let prompt: Promise<Who> | null = null;

/** The phone's own prompt: "none" when the phone has no screen lock to ask for, "gone" when the phone took it away (the
 *  home button, a call). One at a time. `tap`: a recognised face takes a tap too, for what should not go by itself. */
function confirm(reason: string, tap = true) {
  prompt ??= authenticate(reason, tap)
    .then(
      (): Who => {
        confirmed = Date.now();
        left = 0;
        return "yes";
      },
      (error: unknown): Who => {
        const code = (error as { code?: string } | null)?.code;
        return code === "passcodeNotSet" ? "none" : code === "systemCancel" ? "gone" : "no";
      },
    )
    .finally(() => {
      prompt = null;
    });
  return prompt;
}

/** Ask for the user and take the cover off, by itself whenever the locked app shows; the button is for after a cancel. A
 *  phone whose screen lock was removed since (which takes that lock) opens. */
export async function unlock() {
  let who: Who = "no";
  set(draft => {
    draft.asking = true;
  });
  try {
    const mode = get().mode ?? (await lockMode());
    who = mode === "app" ? await confirm(t("phone.lock.open"), false) : "yes";
    const locked = who === "no" || who === "gone";
    set(draft => {
      Object.assign(draft, { mode, locked });
    });
  } catch {
    // the mode could not be read: it stays covered, the button tries again
  }
  set(draft => {
    draft.asking = false;
  });
  if (who === "gone" && Date.now() - retried > 3000) {
    retried = Date.now();
    // in the background it asks when it is back
    if (document.visibilityState === "visible") await unlock();
  } else if (who === "no" || who === "gone") refused = Date.now();
}

/** At start: covered until the mode is read, and locked again when the app was away too long. */
export function bootLock() {
  document.addEventListener("visibilitychange", () => {
    const away = document.visibilityState === "hidden";
    const lock = !away && locksAfter(get().mode, left, Date.now());
    left = away ? Date.now() : 0;
    set(draft => {
      draft.away = away;
      if (lock) draft.locked = true;
    });
    if (!away && get().locked && !prompt && Date.now() - refused > 1000) void unlock();
  });
  void unlock();
}

/** Resolves when the app is open: a link that arrives with it (a widget, the voice tile) does nothing behind the lock. */
export function whenOpen() {
  // the link comes before the page hears it is back
  if (locksAfter(get().mode, left, Date.now()))
    set(draft => {
      draft.locked = true;
    });
  if (!get().locked) return Promise.resolve();
  return new Promise<void>(open => {
    const off = useLockStore.subscribe(state => {
      if (state.locked) return;
      off();
      open();
    });
  });
}

/** Whether something may be approved now: asks for the user when the lock says so. */
export const mayApprove = async () =>
  !asksToApprove(get().mode, confirmed, Date.now()) ||
  ["yes", "none"].includes(await confirm(t("phone.lock.approving")));

/** Change the lock, after the prompt: it proves the prompt works on this phone, and that it is the owner who turns it
 *  off. The problem as text, "" when it changed or the user cancelled. */
export async function setLock(mode: LockMode) {
  const who = await confirm(t("phone.lock.change"));
  if (who === "no" || who === "gone") return "";
  if (who === "none" && mode !== "off") return t("phone.lock.none");
  try {
    await lockSet(mode);
  } catch (error) {
    return String(error);
  }
  set(draft => {
    draft.mode = mode;
  });
  return "";
}
