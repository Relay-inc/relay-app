import { boardOfLink, parseLink, unhandled } from "../domain/navigation/deep-links";
import * as backend from "../infrastructure/backend";
import { session } from "../infrastructure/storage";
import { isActive, isPrimary } from "../infrastructure/window";
import { t } from "../shared/i18n";
import { provider } from "../shared/plugins";
import { settings } from "./settings/settings";
import { openFoundCard } from "./board/board";
import { openProject, quickProjects, toast, toggleQuickAsk } from "./navigation/navigation";
import { openMeetingView } from "./calendar/meeting-view";
import { useCalendarStore } from "./calendar/store";

/** A relay:// link from outside the app (Raycast, a launcher, any web page). Deliberately unlike Lit, which sent
 *  `ask?q=` at once: an ask link only opens Cmd-K with its question typed, and nothing goes to an agent until the user
 *  presses Enter there (where a matching project can be picked as always). */
function handleLink(link: string) {
  const parsed = parseLink(link);
  if (parsed?.kind === "ask") toggleQuickAsk(true, parsed.text);
  else if (parsed?.kind === "open") {
    const [best] = quickProjects(parsed.query);
    if (best) openProject(best.name);
    else toggleQuickAsk(true);
  } else if (parsed?.kind === "meeting") {
    // Relay's own copy when the calendar has it, else the meeting as the link gives it: its view, where Prep, Record and
    // Start notes are one click each (recording never starts from a link alone)
    void openMeetingView(useCalendarStore.getState().list.find(x => x.id === parsed.meeting.id) ?? parsed.meeting);
  } else if (parsed?.kind === "ticket") {
    // the ticket window over the board linked to a vault project, where Start conversation is one click (work never
    // starts from a link alone)
    const tracker = provider(parsed.provider);
    const ref = boardOfLink(settings().boards, parsed);
    if (tracker && ref) void openFoundCard(tracker, { id: parsed.id, ref });
    else toast(t("link.noBoard", { tracker: parsed.provider }));
  }
  // a join link (a server's invite, sign-in or pairing link) is the backend's: it keeps the link and opens
  // Organisations and servers › Join with it filled in (lib.rs on_open_url, then the `vault-invite` ping, boot.ts).
  // Nothing connects from the link alone, the user presses the button there.
}

// a webview reload boots again and the launch links come back: the ones handled in this app launch are remembered
const HANDLED = "handledLinks";
function handleOnce(link: string) {
  session.set(HANDLED, [...session.get<string[]>(HANDLED, []), link]);
  handleLink(link);
}
/** The link that launched the app, once per launch (in the main window), then every one opened later (in the active
 *  window, which the backend brought up). */
export async function listenToLinks() {
  if (isPrimary()) unhandled(await backend.launchLinks(), session.get<string[]>(HANDLED, [])).forEach(handleOnce);
  backend.onDeepLink(link => isActive() && handleOnce(link));
}
