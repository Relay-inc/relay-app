import { meetingNoteName, notionOf, withNotion } from "../../domain/calendar/rules";
import type { Meeting } from "../../domain/calendar/types";
import { summaryIn } from "../../domain/calendar/wrapup";
import { newPage, titleKeyOf } from "../../domain/notion/rules";
import * as backend from "../../infrastructure/backend";
import { t } from "../../shared/i18n";
import { urlOk } from "../../shared/markdown";
import { makeStore } from "../make-store";
import { toast } from "../navigation/navigation";
import { settings } from "../settings/settings";
import { meetingProjectOf } from "./calendar";
import { noteFor, remember } from "./meeting-view";

// A wrapped-up meeting to Notion: its saved summary (with its Next Steps) as a new page under the Notion page its
// project is linked to, or as a row in the linked database. Only on a click; the page's link goes into the note's
// `notion:`, so the button then opens it instead. Nothing in Notion is changed afterwards: publishing again after an
// edit makes a new page.

type Publish = { status: "busy" | "failed"; err: string };
export const useNotionPublishStore = makeStore<{ runs: Record<string, Publish> }>(() => ({ runs: {} }));
const mark = (id: string, run: Publish | null) =>
  useNotionPublishStore.setState(draft => {
    if (run) draft.runs[id] = run;
    else delete draft.runs[id];
  });

/** The Notion page or database the meeting's project is linked to, while Notion is on; null otherwise. */
export function notionTarget(meeting: Meeting) {
  const s = settings();
  const project = meetingProjectOf(meeting);
  return s.integrations.notion?.on === true && project ? (s.notion?.[project] ?? null) : null;
}

/** Publish the note's summary; the page's link into its frontmatter. */
export async function publishToNotion(meeting: Meeting) {
  const target = notionTarget(meeting);
  if (!target || useNotionPublishStore.getState().runs[meeting.id]?.status === "busy") return;
  mark(meeting.id, { status: "busy", err: "" });
  try {
    const note = await noteFor(meeting);
    const summary = summaryIn(note.text);
    if (!summary?.trim()) throw new Error(t("nt.noSummary"));
    const key =
      target.kind === "data_source"
        ? titleKeyOf(
            await backend.integrationCall("notion", "GET", `/v1/data_sources/${target.id}`, null, target.workspace),
          )
        : "title";
    if (!key) throw new Error(t("nt.noTitle", { title: target.title }));
    const made = (await backend.integrationCall(
      "notion",
      "POST",
      "/v1/pages",
      newPage(target, key, meetingNoteName(meeting), summary),
      target.workspace,
    )) as { url?: string };
    if (!made.url || !urlOk(made.url)) throw new Error(t("nt.noUrl"));
    // the note read again right before, so what changed meanwhile stays
    const fresh = await noteFor(meeting);
    const text = withNotion(fresh.text, made.url);
    const { hash } = await backend.writeNote(fresh.path, text, fresh.hash, false);
    remember(meeting, { path: fresh.path, text, hash });
    mark(meeting.id, null);
    toast(t("nt.published", { title: target.title }));
  } catch (error) {
    mark(meeting.id, { status: "failed", err: error instanceof Error ? error.message : String(error) });
  }
}
/** Where the note's summary is in Notion, when it was published. */
export const publishedIn = (noteText: string) => notionOf(noteText);
export const openInNotion = (url: string) => urlOk(url) && backend.openUrl(url);
