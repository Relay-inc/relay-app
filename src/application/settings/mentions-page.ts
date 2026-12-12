import { isMemberId, withChannel, withoutTrusted, withPolled, withTrusted } from "../../domain/settings/mentions";
import type { Message, PolledMentions, TeamSlackBot } from "../../domain/settings/types";
import * as backend from "../../infrastructure/backend";
import { t } from "../../shared/i18n";
import { makeStore } from "../make-store";
import { useSettingsStore } from "./store";
import { openRoute } from "./servers";
import { commit, openLink, save } from "./window";

// Settings › Mentions: the Slack workspace (connected over Socket Mode by the backend, src-tauri/src/slack.rs), which
// vault project each Slack channel belongs to, and who may ask (domain/settings/mentions). The tokens go straight to
// the backend's keychain and never come back.
type MentionsPageState = {
  status: backend.SlackStatus | null; // null until read
  channels: { id: string; name: string }[] | null; // the channels the bot is in, null until read
  projects: { id: string; name: string }[]; // the vault's projects for the channel picks
  manifest: string; // the app manifest, shown while adding
  adding: boolean; // the manifest and token form is open
  busy: boolean;
  message: Message | null; // under the Slack card
  channelsMessage: Message | null;
  peopleMessage: Message | null;
  bots: Record<string, TeamSlackBot | null>; // per team server signed in to, its shared bot (null: an older server)
};
export const useMentionsPageStore = makeStore<MentionsPageState>(() => ({
  status: null,
  channels: null,
  projects: [],
  manifest: "",
  adding: false,
  busy: false,
  message: null,
  channelsMessage: null,
  peopleMessage: null,
  bots: {},
}));
const set = useMentionsPageStore.setState;
const current = () => useSettingsStore.getState().settings;
const said = (error: unknown): Message => ({ text: String(error), ok: false });

let watching = false;
/** The page shows: the status (followed live from then on), the projects, the channels when connected. */
export async function showMentionsPage() {
  if (!watching) {
    watching = true;
    void backend.onSlackStatus(status => set(draft => void (draft.status = status)));
  }
  const [status, snapshot] = await Promise.all([
    backend.slackStatus(),
    backend.snapshot().catch(() => ({ projects: [] })),
  ]);
  const projects = (snapshot.projects || [])
    .map(project => ({ id: String(project.name), name: project.label || String(project.name) }))
    .sort((a, b) => a.name.localeCompare(b.name));
  set(draft => {
    draft.status = status;
    draft.projects = projects;
  });
  if (current().slack || current().slackHub) await loadChannels();
  await loadBots();
}

/** Which team servers have a shared bot: Team bot is offered only for those (and the one already picked). */
async function loadBots() {
  const teams = current().teams ?? [];
  const bots = await Promise.all(
    teams.map(team =>
      backend
        .teamCall<TeamSlackBot>(team.fp, { op: "slack_bot" })
        .catch(() => null)
        .then(bot => [team.fp, bot] as const),
    ),
  );
  set(draft => void (draft.bots = Object.fromEntries(bots)));
}
/** An organisation admin without a bot yet: Organisations and servers on that organisation's Slack bot tab. */
export const setUpTeamBot = (fp: string) => openRoute(`org:${fp}#settings`);

/** Own Slack app ("") or the shared bot of team server `fp`: the backend reconnects the chosen way. */
export async function chooseBot(fp: string) {
  await save({ ...current(), slackHub: fp });
  set(draft => void (draft.channels = null));
  if (current().slack || current().slackHub) await loadChannels();
}

async function loadChannels() {
  try {
    const channels = await backend.slackChannels();
    set(draft => {
      draft.channels = channels;
      draft.channelsMessage = null;
    });
  } catch (error) {
    set(draft => void (draft.channelsMessage = said(error)));
  }
}

/** Add workspace (or Edit): the manifest to create the app from, and the token fields. */
export async function startAdding() {
  const manifest = await backend.slackManifest();
  set(draft => {
    draft.manifest = manifest;
    draft.adding = true;
    draft.message = null;
  });
}
export const cancelAdding = () => set(draft => void (draft.adding = false));
export const openSlackApps = () => openLink("https://api.slack.com/apps");

/** Check the tokens with Slack, keep them, connect. */
export async function connect(appToken: string, botToken: string, me: string) {
  if (!isMemberId(me)) return set(draft => void (draft.message = { text: t("mn.badId"), ok: false }));
  set(draft => void (draft.busy = true));
  try {
    const saved = await backend.slackConnect(appToken, botToken, me);
    commit(saved);
    set(draft => {
      draft.adding = false;
      draft.message = { text: t("mn.connected", { team: saved.slack?.team.name ?? "" }), ok: true };
    });
    await loadChannels();
  } catch (error) {
    set(draft => void (draft.message = said(error)));
  } finally {
    set(draft => void (draft.busy = false));
  }
}

/** Close the connection and forget the tokens, the workspace, its channels and people. */
export async function disconnect() {
  try {
    commit(await backend.slackDisconnect());
    set(draft => {
      draft.adding = false;
      draft.channels = null;
      draft.message = null;
    });
  } catch (error) {
    set(draft => void (draft.message = said(error)));
  }
}

/** A channel's project; "" sends it to General. */
export const mapChannel = (channel: { id: string; name: string }, project: string) =>
  save(withChannel(current(), channel, project));

/** Trust a Slack user by member id, named as Slack names them. */
export async function addPerson(id: string) {
  if (!isMemberId(id)) return set(draft => void (draft.peopleMessage = { text: t("mn.badId"), ok: false }));
  try {
    const person = await backend.slackPerson(id.trim().toUpperCase());
    await save(withTrusted(current(), person));
    set(draft => void (draft.peopleMessage = null));
    return true;
  } catch (error) {
    set(draft => void (draft.peopleMessage = said(error)));
  }
}
export const removePerson = (id: string) => save(withoutTrusted(current(), id));

/** GitHub or Linear mentions: switched on or off, or who besides you may ask there. */
export const setPolled = (key: "githubMentions" | "linearMentions", change: Partial<PolledMentions>) =>
  save(withPolled(current(), key, change));
