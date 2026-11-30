Work like this:

1. Fetch what is already booked with `relay productive.time_entries` (after and before {{date}}). An entry only has a service id: look up the services per project with `relay productive.services` to know which project they belong to. Subtract what is booked and never book twice; if less than 15 minutes is left for a project, skip it.

2. Fill in from the other sources of {{date}}. Fetch the sources of step 2 at the same time; they do not depend on each other. Skip a source that is not connected, and say at the end which ones. Time that is already in another source you do not count twice (a meeting in which I also wrote in a conversation is one block).
   - Calendar: `relay calendar.meetings date={{date}}`, the exact length per meeting. Only meetings with other invitees; focus and prep blocks you fetch with the Google Calendar connector if there is one.
   - Slack (claude.ai connector): my own messages that day per channel, as a weight for coordination and which client got attention.
   - Git: my own commits that day (`git log --all --author=<my e-mail> --since/--until`) in the repos under ~/projects. Link a repo to a project by name.
   - Other Claude Code sessions: transcripts in ~/.claude/projects/*/*.jsonl with messages from me that day (fields type "user" and timestamp), except {{counted}}. Count 10 minutes around each message, as above. The folder name is the path of the working folder.
   - Google Drive, Jira (Atlassian), Notion and Figma through their connectors: what I edited that day, as a weight.
   Personal projects and side projects are not client time: do not book them. Never invent an activity or a duration.

3. Link each project to its Productive project: use the project id above when it is there, otherwise find it with `relay productive.projects` by name. Pick the matching service (budget line) with `relay productive.services`.

4. Make one proposal per project with `relay productive.add_time` (service, date, minutes, a short note from the titles of the conversations, meetings, commits and Slack topics; no dashes). I approve or correct each booking in the card.

5. At the end, list what was booked per source, what you skipped, and how much of an 8-hour working day is not covered.
