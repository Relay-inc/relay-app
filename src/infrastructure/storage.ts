// The UI's own state (the conversations' metadata, the sidebar's order and folds, the board's last pick, the settings
// window's `prefsTab`), in ui-state.json in Relay's data folder (`ui_state_get`, `ui_state_set`), so a development
// build and the installed app on this Mac see the same. It used to be the webview's localStorage, which is per origin:
// the first start with the file takes what this webview's localStorage still holds. Read once, when this module
// loads (a top-level await: every module that imports it, the stores that read it while loading among them, waits
// for it), then from memory. The keys and their encodings are the ones the app
// always used: most hold JSON (`get`/`set`), a few a bare string (`getRaw`/`setRaw`).
// With more than one Relay window (Cmd-N) only the active one writes: the others apply the same agent events and
// would write the same keys from an older copy. Each write reaches the other windows (`ui-state`), and a store that
// reads a shared key at load follows it there with `storage.watch`.
// Another Relay on this machine (a development build next to the app) is followed the same way: the backend watches
// the file and sends its changes as `ui-state` from "outside" (src-tauri/src/uistate.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isActive, whenLeft, windowLabel } from "./window";

let state: Record<string, string> = {};
// no file here (the phone, a test): the webview's localStorage keeps it, as before the file
let noFile = false;
const timers = new Map<string, ReturnType<typeof setTimeout>>();
// quiet like localStorage was: without the backend (a test) nothing is kept beyond memory
// a line in ui-state.log (src-tauri/src/uilog.rs), the evidence when a write goes missing; never throws
const log = (text: string) => void invoke("ui_state_log", { text }).catch(() => {});
// a write the backend has not answered after this long is logged: a write that never returns fails nowhere, and the
// conversations made meanwhile lose their record at the next start (16-19 Dec 2026: three days, no line in the log)
const STUCK_MS = 10_000;
const write = async (key: string) => {
  if (noFile) {
    try {
      localStorage.setItem(key, state[key]);
    } catch {
      /* no localStorage, or it is full: memory only */
    }
    return;
  }
  const stuck = setTimeout(() => log(`write ${key} still not done after ${STUCK_MS / 1000} s`), STUCK_MS);
  try {
    await invoke("ui_state_set", { key, value: state[key] });
  } catch (error) {
    log(`write ${key} failed: ${error}`); // without the backend (a test) this goes nowhere either
  } finally {
    clearTimeout(stuck);
  }
};
// the keys a not-active window skipped, logged once until it writes again (not per keystroke)
const skipped = new Set<string>();
// a burst of writes to one key (a draft being typed) goes out once, a quarter second after the last, and at the latest
// a second after the first: writes that keep coming faster than the quarter second (a throttled hidden window, a
// stream of agent events) would otherwise put the write off for good
const DEBOUNCE_MS = 250;
const MAX_WAIT_MS = 1000;
const since = new Map<string, number>();
function put(key: string, value: string, now = false) {
  state[key] = value;
  const waiting = timers.has(key) ? Date.now() - (since.get(key) ?? 0) : 0;
  clearTimeout(timers.get(key));
  timers.delete(key);
  if (!isActive()) {
    if (!skipped.has(key)) log(`skipped write ${key}: not the active window`);
    skipped.add(key);
    return Promise.resolve();
  }
  skipped.delete(key);
  // at once without a file: it costs nothing, and the phone may stop the app right after
  if (now || noFile) return write(key);
  if (!waiting) since.set(key, Date.now());
  timers.set(
    key,
    setTimeout(
      () => {
        timers.delete(key);
        write(key); // reads state[key] now: the latest value
      },
      Math.max(0, Math.min(DEBOUNCE_MS, MAX_WAIT_MS - waiting)),
    ),
  );
  return Promise.resolve();
}

/** What this webview's localStorage holds, the UI state from before the file. */
function local() {
  const out: Record<string, string> = {};
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i)!;
      out[key] = localStorage.getItem(key) ?? "";
    }
  } catch {
    /* no localStorage */
  }
  return out;
}
/** Read the UI state. The first time, localStorage's becomes the file in one go (`ui_state_init`): a reload halfway
 *  would otherwise leave a file with a few keys, read as taken over for good. */
async function load() {
  try {
    state = await invoke<Record<string, string>>("ui_state_get");
  } catch {
    state = local();
    noFile = true;
    return;
  }
  if (Object.keys(state).length) return;
  const old = local();
  if (!Object.keys(old).length) return;
  try {
    state = await invoke<Record<string, string>>("ui_state_init", { state: old });
  } catch {
    state = old;
  }
}

await load();

// what is still waiting goes out when another window becomes the active one, before that one writes
whenLeft(() => {
  for (const [key, timer] of timers) {
    clearTimeout(timer);
    timers.delete(key);
    void write(key);
  }
});
const watchers = new Map<string, Set<() => void>>();
void listen<{ key: string; value: string; from: string }>("ui-state", ({ payload }) => {
  if (payload.from === windowLabel || state[payload.key] === payload.value) return;
  state[payload.key] = payload.value;
  watchers.get(payload.key)?.forEach(follow => follow());
}).catch(() => {});

export const storage = {
  log,
  get: <T>(key: string, fallback: T): T => {
    try {
      return JSON.parse(state[key] || "") ?? fallback;
    } catch {
      return fallback;
    }
  },
  set: (key: string, value: unknown) => {
    put(key, JSON.stringify(value));
  },
  getRaw: (key: string) => state[key] || "",
  /** Written at once: another window may read it right after (the settings window's `prefsTab`). */
  setRaw: (key: string, value: string) => put(key, value, true),
  /** Run `follow` when another window wrote `key` (read it again with `get`). */
  watch: (key: string, follow: () => void) => {
    (watchers.get(key) ?? watchers.set(key, new Set()).get(key)!).add(follow);
  },
};
/** sessionStorage, as quiet: it lives as long as the webview, so it survives a reload but not an app restart. */
export const session = {
  get: <T>(key: string, fallback: T): T => {
    try {
      return JSON.parse(sessionStorage.getItem(key) || "") ?? fallback;
    } catch {
      return fallback;
    }
  },
  set: (key: string, value: unknown) => {
    try {
      sessionStorage.setItem(key, JSON.stringify(value));
    } catch {
      /* storage unavailable */
    }
  },
};
