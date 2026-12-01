import { meetingNoteName, notionOf, withNotion } from "../../domain/calendar/rules";
import type { Meeting } from "../../domain/calendar/types";
import { summaryIn } from "../../domain/calendar/wrapup";
import { meetingParent, pickedFields, rowProperties, schemaOf } from "../../domain/notion/meetings";
import { newPage, pageIdOf, titleKeyOf } from "../../domain/notion/rules";
import * as backend from "../../infrastructure/backend";
import { t } from "../../shared/i18n";
import { urlOk } from "../../shared/markdown";
import { makeStore } from "../make-store";
import { toast } from "../navigation/navigation";
import { meetingsTargetOf } from "../settings/notion";
import { settings } from "../settings/settings";
import { meetingProjectOf } from "./calendar";
import { noteFor, remember } from "./meeting-view";

// A wrapped-up meeting to Notion: its saved summary (with its Next Steps) as a new page, only on a click. Where it goes
// is domain/notion/meetings `meetingParent`: the project's linked database, else the "Meetings go to" target (a row in
// a database gets its date, a relation to the project's page and the attendees where the schema has them), else under
// the project's page. The page's link goes into the note's `notion:`, so the button then opens it instead. Nothing in
// Notion is changed afterwards: publishing again after an edit makes a new page.

type Publish = { status: "busy" | "failed"; err: string };
export const useNotionPublishStore = makeStore<{ runs: Record<string, Publish> }>(() => ({ runs: {} }));
const mark = (id: string, run: Publish | null) =>
  useNotionPublishStore.setState(draft => {
    if (run) draft.runs[id] = run;
    else delete draft.runs[id];
  });

/** Where the meeting goes in Notion while Notion is on (its parent and the project page to relate to); null otherwise. */
function placeOf(meeting: Meeting) {
  const s = settings();
  if (s.integrations.notion?.on !== true) return null;
  const project = meetingProjectOf(meeting);
  return meetingParent((project && s.notion?.[project]) || null, meetingsTargetOf(s));
}
/** The Notion page or database the meeting would be published to, for the button; null when nowhere. */
export const notionTarget = (meeting: Meeting) => placeOf(meeting)?.parent ?? null;

/** Publish the note's summary; the page's link into its frontmatter. */
export async function publishToNotion(meeting: Meeting) {
  const place = placeOf(meeting);
  if (!place || useNotionPublishStore.getState().runs[meeting.id]?.status === "busy") return;
  const { parent, relateTo } = place;
  const call = (method: string, path: string, body: unknown = null) =>
    backend.integrationCall("notion", method, path, body, parent.workspace);
  mark(meeting.id, { status: "busy", err: "" });
  try {
    const note = await noteFor(meeting);
    const summary = summaryIn(note.text);
    if (!summary?.trim()) throw new Error(t("nt.noSummary"));
    let key: string | null = "title";
    let extra = {};
    if (parent.kind === "data_source") {
      const answer = await call("GET", `/v1/data_sources/${parent.id}`);
      key = titleKeyOf(answer);
      const schema = schemaOf(answer);
      // the relation is to the database the project's page is in
      const source = relateTo
        ? (((await call("GET", `/v1/pages/${relateTo.id}`)) as { parent?: { data_source_id?: string } }).parent
            ?.data_source_id ?? null)
        : null;
      // the fields picked in Settings belong to the meetings target; a project's own database picks automatically
      const target = meetingsTargetOf();
      const picks = target && target.id === parent.id ? target.fields : {};
      extra = rowProperties(schema, pickedFields(schema, picks, source), meeting, relateTo);
    }
    if (!key) throw new Error(t("nt.noTitle", { title: parent.title }));
    const made = (await call("POST", "/v1/pages", newPage(parent, key, meetingNoteName(meeting), summary, extra))) as {
      url?: string;
    };
    if (!made.url || !urlOk(made.url)) throw new Error(t("nt.noUrl"));
    // the note read again right before, so what changed meanwhile stays
    const fresh = await noteFor(meeting);
    const text = withNotion(fresh.text, made.url);
    const { hash } = await backend.writeNote(fresh.path, text, fresh.hash, false);
    remember(meeting, { path: fresh.path, text, hash });
    mark(meeting.id, null);
    toast(t("nt.published", { title: parent.title }));
  } catch (error) {
    mark(meeting.id, { status: "failed", err: error instanceof Error ? error.message : String(error) });
  }
}
/** The published page's content replaced by the note's summary as it is now (an edit after publishing), with the
 *  token of the workspace the meeting goes to. The page keeps its title and fields; nothing else in Notion changes. */
export async function updateInNotion(meeting: Meeting) {
  if (useNotionPublishStore.getState().runs[meeting.id]?.status === "busy") return;
  mark(meeting.id, { status: "busy", err: "" });
  try {
    const note = await noteFor(meeting);
    const id = pageIdOf(notionOf(note.text) ?? "");
    if (!id) throw new Error(t("nt.noPage"));
    const summary = summaryIn(note.text);
    if (!summary?.trim()) throw new Error(t("nt.noSummary"));
    await backend.integrationCall(
      "notion",
      "PATCH",
      `/v1/pages/${id}/markdown`,
      { type: "replace_content", replace_content: { new_str: summary }, markdown_version: "v2" },
      placeOf(meeting)?.parent.workspace,
    );
    mark(meeting.id, null);
    toast(t("nt.updated"));
  } catch (error) {
    mark(meeting.id, { status: "failed", err: error instanceof Error ? error.message : String(error) });
  }
}
/** Where the note's summary is in Notion, when it was published. */
export const publishedIn = (noteText: string) => notionOf(noteText);
export const openInNotion = (url: string) => urlOk(url) && backend.openUrl(url);
