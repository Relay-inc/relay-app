import type { PolledMentions, Settings, SlackChannel, SlackPerson } from "./types";

// Settings › Mentions: which vault project a Slack channel belongs to, and who besides you may ask Relay in Slack.
// Both are app settings (settings.json), next to `boards` and `pipelines`; the backend keeps the workspace itself.

/** The channel rows: every channel the bot is in, then the mapped ones it is no longer in, by name. */
export function channelRows(settings: Settings, inSlack: { id: string; name: string }[]) {
  const mapped = settings.slackChannels ?? {};
  const rows = inSlack.map(c => ({ id: c.id, name: c.name, project: mapped[c.id]?.project ?? "" }));
  for (const [id, c] of Object.entries(mapped)) if (!rows.some(r => r.id === id)) rows.push({ id, ...c });
  return rows.sort((a, b) => a.name.localeCompare(b.name));
}

/** The settings with `channel` mapped to `project`; "" takes it out (then it goes to General). */
export function withChannel(settings: Settings, channel: { id: string; name: string }, project: string): Settings {
  const next: Record<string, SlackChannel> = { ...settings.slackChannels };
  if (project) next[channel.id] = { name: channel.name, project };
  else delete next[channel.id];
  return { ...settings, slackChannels: next };
}

/** A Slack member id as Slack shows it (Profile › ⋯ › Copy member ID): U or W, then capitals and digits. */
export const isMemberId = (id: string) => /^[UW][A-Z0-9]{2,19}$/.test(id.trim().toUpperCase());

/** The settings with `person` trusted; you and someone already listed are not added twice. */
export function withTrusted(settings: Settings, person: SlackPerson): Settings {
  const list = settings.slackTrusted ?? [];
  if (person.id === settings.slack?.me.id || list.some(p => p.id === person.id)) return settings;
  return { ...settings, slackTrusted: [...list, person] };
}

/** The settings without `id` among the trusted. */
export const withoutTrusted = (settings: Settings, id: string): Settings => ({
  ...settings,
  slackTrusted: (settings.slackTrusted ?? []).filter(p => p.id !== id),
});

/** The settings with a polled source (GitHub, Linear) changed: switched on or off, or its trusted usernames. */
export function withPolled(
  settings: Settings,
  key: "githubMentions" | "linearMentions",
  change: Partial<PolledMentions>,
): Settings {
  return { ...settings, [key]: { on: false, trusted: [], ...settings[key], ...change } };
}

/** Usernames typed in a list, by comma or space: the ones a GitHub login or Linear username can be, each once. */
export const usernames = (text: string) => [
  ...new Set(
    text
      .split(/[\s,]+/)
      .map(name => name.replace(/^@/, ""))
      .filter(name => /^[A-Za-z0-9._-]{1,60}$/.test(name)),
  ),
];
