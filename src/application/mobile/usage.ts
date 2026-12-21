import type { ServerLogin } from "../../domain/mobile/usage";
import { phoneServerUsage } from "../../infrastructure/mobile";
import { makeStore } from "../make-store";

// The Claude logins on the phone's server with their limits. The last answer stays on screen while the next read runs
// (a read asks Anthropic once per login and may take a while); the phone's backend keeps it for 5 minutes, as the
// desktop's poll does, so opening the sheet again is cheap and only `fresh` reads again.
type UsageState = { logins: ServerLogin[] | null; error: string; busy: boolean };
export const useServerUsageStore = makeStore<UsageState>(() => ({ logins: null, error: "", busy: false }));
const set = useServerUsageStore.setState;

export async function loadServerUsage(fresh = false) {
  if (useServerUsageStore.getState().busy) return;
  set(draft => {
    draft.busy = true;
  });
  try {
    const logins = await phoneServerUsage(fresh);
    set(draft => {
      Object.assign(draft, { logins, error: "" });
    });
  } catch (error) {
    set(draft => {
      draft.error = error instanceof Error ? error.message : String(error);
    });
  }
  set(draft => {
    draft.busy = false;
  });
}
