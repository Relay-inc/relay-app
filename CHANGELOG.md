# Changelog

Every PR adds a line under **Unreleased**, in the group that fits (Added, Changed, Fixed, Removed). CI fails a PR
that doesn't touch this file; the `skip-changelog` label opts out (docs, CI, refactors nobody notices).

To release: move Unreleased under a new version heading with the date, then set that version in `package.json`,
the root `Cargo.toml` (`[workspace.package]`, the app and relay-server read it there, `tauri.conf.json` reads it from
`package.json`) and the image tag in `deploy/relay-server/compose.yml`. Once that is on main, run `scripts/release.sh` on a Mac, on main: it builds Relay and publishes it as
GitHub release `v<version>` with this version's section as its notes, then pushes relay-server's image and attaches
its Linux binaries (`scripts/push-server-image.sh`). The Windows installer is built on a Windows machine with
`scripts/release-windows.ps1`, not in GitHub Actions: `RELAY_WINDOWS_SETUP=/path/to/Relay_<version>_x64-setup.exe`
makes the script add it to the release (docs/development.md › Releasing for Windows). Versions follow
[semver](https://semver.org); the format follows [Keep a Changelog](https://keepachangelog.com).

## [Unreleased]

### Fixed

- Steps and explanations Claude gives with a question show in full in the conversation, above the question's card, on the Mac and on the phone. With the newest Claude models only a short summary of them arrived, under Thinking. On the phone the card then starts as a small bar, so you can read them first; tap it to answer (#933).

## [0.0.109] - 2027-01-02

### Added

- Attach any file to a message on the phone: + now offers Gallery and Files, up to 20 MB a file. Android's share sheet
  also offers Relay for every kind of file, not only pictures, PDFs, text and mails. A conversation shared from your Mac
  still takes pictures only (#931).

### Fixed

- A picture that waits in the phone's message box can be removed again: its × shows without a mouse (#931).
- Send now and Stop keep the answer the agent was in the middle of: it knows where it stopped when you go on, on the Mac
  and on the phone. Before, it forgot everything it had written in that turn (#930).

## [0.0.108] - 2026-12-30

### Added

- Continue a conversation in another agent: right-click it › Continue in, or the buttons in the bar that says a usage limit was reached. A new conversation opens that gets the history with your first message, and the two link to each other (#916).
- The search in the sidebar and in the archive now also looks in what was said in your conversations, and shows the line it found. The very first search reads all your conversations and can take a few seconds. Conversations that run on a work machine are not searched. Agents can do the same in their own workspace with `relay conversation.search` (#917).

- `relay-server diagnostics` shows what a work machine's memory did, the times it was stopped without a clean end, and which requests used the most. The server keeps this in its data folder, so it is still there after the machine restarts (#925).

### Changed

- A conversation that had no message for 2 hours ends its process, on a work machine and on your own computer, also while Relay is open, so it no longer holds memory. Your next message starts it again where it was. One that is working, waits for your answer, has background work or has Remote Control on goes on. Something you asked an agent to do by itself more than 2 hours later no longer happens in such a conversation: make it an automation (#925, #928).
- With its window hidden, Relay asks Claude Code for its sessions once a minute instead of every 10 seconds, which saves battery. It asks at once when you come back (#928).
- A work machine writes much less to its disk while an agent works in a long conversation (#928).
- A conversation on a work machine that you did not use for 8 days leaves the machine's RAM disk and stays there encrypted on disk. Opening it brings it back (#925).
- The first start says what Claude does without asking: it runs in auto mode, and it writes decisions into the vault after a conversation. You can switch the writing off right there (#922).
- A new installation starts with a sidebar that shows names. Who already uses Relay keeps the icons, and right-clicking the sidebar still switches (#922).
- A work machine uses much less of its processor while nothing happens: it checks the vault's files for changes every 5 seconds instead of every second. If it loses power, the last 5 seconds of what an agent wrote in the vault can be lost; a conversation still loses at most a second (#926).

### Fixed

- On the phone, a conversation you open again or come back to downloads only the messages that are new, instead of the whole conversation with its pictures each time. For conversations with Claude Code, once the work machine or the Mac it runs on is updated too (#927).
- On the phone, conversations go on right after you come back to the app. It kept waiting on a connection that was gone (#927).
- Conversations with many pictures open faster, most of all on the phone (#927).
- Opening a long conversation with many pictures no longer makes the machine it runs on read the whole conversation again for each picture. That could take gigabytes of memory and stop every conversation there (#926).
- A long conversation no longer slows down while the agent writes, on the Mac and on the phone (#926).
- Opening a long conversation with many images on a work machine no longer takes gigabytes of the machine's memory, which could make it stop every conversation there (#925).
- Windows: the built-in terminal and "Resume in external terminal" start PowerShell. A conversation of a shared vault can't be continued in a terminal there yet (#924).
- Windows: Privacy & access no longer shows switches for actions that agents are always refused there, and says which ones those are (#924).
- Repeating meetings from Outlook calendars, whose time zone has a Windows name such as "Romance Standard Time", show under Today again (#924).
- Relay no longer freezes while a conversation starts, or gets a message, on a work machine that answers slowly. Your other conversations go on during such a start, and a second message or a stop for the one that starts goes through once it is there (#918).
- A backup of the relay server no longer restarts it: the server pauses while the backup is written and then goes on, so agents keep working and automations keep their times. A backup that fails leaves the earlier file as it was (#919).
- Enter in an empty message box no longer allows the permission card that waits, so an Enter meant for a message cannot run a command. Outside a field Enter still allows the only card, and its button shows ↵ then (#920).
- Vault check's Repair and Repair all no longer write without asking: you first see each note that changes, with the old and the new value, and one Undo puts the notes back. A note edited since the repair is left as it is (#923).
- A template's `<% tp.date.now("YYYY-MM-DD", 7) %>` now gives the date a week from now instead of today's. Negative offsets and durations such as `"P1W"` work too; a form Relay cannot work out, like one with a reference date, stays as written (#923).
- A permission card for a command also says what the agent runs it for, on the phone too, and screen readers announce a card when it comes up (#920).
- ⌘W with the focus in a terminal closes that terminal, no longer the whole conversation (#921).
- A screen reader hears that an agent started and that it is done, instead of the seconds that pass (#921).
- Small grey text and the ring around what has the keyboard focus are darker in light mode, so they can be read. The ring is clearer in dark mode too (#921).
- Settings name every agent that can read your mail. They said only Claude Code, but Codex can too (#922).
- Relay starts normally when a conversation cannot be read, because its work machine is away for example. The start stopped there, and permission cards never showed. The open conversation and the cards also show sooner (#928).
- A turn that runs on a work machine no longer keeps your Mac awake (#928).
- Agents of a work machine whose server is gone for good now end after 24 hours. One that waited for an answer or was working stayed until the machine restarted (#928).

## [0.0.107] - 2026-12-26

### Fixed

- A mistake in a workspace's `.relay/config.json`, a missing comma for example, no longer resets it. Relay leaves the file alone and shows on which line it is damaged. Until it is repaired, agents cannot use extensions (#899).
- Relay no longer starts empty over a damaged file of its own (conversations, settings, pinned models, worktrees, machines, the sidebar). It keeps the file next to the new one and tells you. These files are now also written whole, so a full disk leaves the old one (#899).
- Adding a reminder no longer replaces the reminders file when Relay cannot read it. A file with a character in another encoding still shows its reminders (#899).
- A shared workspace whose sync state is damaged says so instead of bringing deleted files back (#899).
- relay-server never writes over a damaged list of devices, accounts or members. It says which file is damaged and on which line, and a power cut can no longer leave one empty (#899).
- Pasting a long text in an embedded terminal no longer freezes Relay when the program there does not read its input (#900).
- Answering a card and forgetting a machine no longer freeze Relay while they wait for the network. A machine you forget and pair again syncs from the start (#900).
- A work machine that sleeps no longer delays the cards of your other machines (#900).
- Archiving a conversation no longer removes a git worktree that another conversation made (#900).
- A mistyped password while you connect a mail account again no longer removes the one that worked (#900).
- Relay starts when your shell's profile hangs or an agent's process is stuck: it goes on with the PATH of the time before (#900).
- An agent that asks about a recording gets the answer from the window that records, also when you last used another one (#900).
- On Windows the integrations, calendar feeds and version checks can reach their services (#900).
- A shared workspace's notes are complete after its key changed: a Mac that was behind on a long note could leave out edits made before the change, or edits made with a key it had not received yet (#902).
- A big file syncs over a slow connection: Relay gave up after a fixed time, also while it was still coming in (#902).
- A note that keeps changing while it has a sync conflict no longer gets a new conflict copy every minute (#902).
- A file on your Mac is no longer deleted when an agent on the server makes it bigger than the sync limit, or when the server cannot read its sealed copy (#902).
- After a relay-server is restored from a backup, Relay deletes nothing and keeps both versions of a file that differs. Update Relay on every Mac before you restore (#902).
- `backup.sh restore --force` checks the backup before it replaces the server, and puts the old data back when it fails (#902).
- One file over the sync limit no longer makes Relay fetch the machine's whole file list every few seconds (#902).
- Turning off your last plugin no longer leaves a sync error on a paired machine (#902).
- A big shared workspace uses far less data and battery while nothing changes in it (#902).
- Files with an accented letter in their name sync again with a Mac that runs as your server, and no longer go back to an old version after a restart (#902).
- Allowing the deletes a machine's sync held back deletes only the files that were listed, not ones that came up since (#902).
- A conversation on the server no longer stalls while a notification to your phone is slow to go out (#902).
- A Slack message to Relay gets an answer when your Mac is asleep, instead of silence, and a hiccup at Slack no longer tells you that you have no account (#902).
- A conversation no longer hangs when an agent or a tool writes a byte that is not valid text (#902).
- A server with a very long conversation stays quick for your other devices: it reads only what was added to it (#902).
- A board pipeline's agent that reports done with something still to fix no longer shows as ended without a report, and its next done is checked, pushed and gets its pull request (#903).
- An agent you write to directly after it was blocked, failed or stopped has its done handled like any other: checks, push and pull request (#903).
- After a crash or a restart no worker shows as running with nothing behind it: one whose agent is gone has ended, checks and reviews that were cut off start again, and a worker whose agent cannot start says so (#903).
- A worker you stop stays stopped, also when Relay is checking or pushing its work at that moment or a message still waited for it (#903).
- Commits someone else pushed to an agent's pull request branch are never pushed away: the agent takes them in first (#903).
- The orchestrator's and the automations' records survive a full disk or a crash while they are saved, and a damaged file is kept next to the new one instead of overwritten (#903).
- Workers start from the newest commits on GitHub, also in a pipeline without a base branch, and a slow connection no longer holds up the other workers (#903).
- The orchestrator's limit on workers at once holds when several start together, and a pipeline's ticket that has to wait for room stays in the pick column (#903).
- An automation that starts on a GitHub event tries again when another worker is in the way or its run could not start, and says which event it was (#903).
- Review comments written while the agent works on earlier ones reach it after that run (#903).
- One deleted or failing ticket no longer stops the rest of its board pipeline (#903).
- A pipeline that builds with Codex waits for Codex's limit, not for Claude's (#903).
- Projects stay in the sidebar after you edit the project table on its page: a table with aligned columns is read like any other (#904).
- Undo of what Claude did in a note keeps the text you typed there while Claude was working (#904).
- Renaming a page to a name with a space keeps the Markdown links to it working (#904).
- Renaming a page in a large workspace counts its links in a moment instead of keeping the Mac busy (#904).
- Notes with Windows line endings keep their one set of properties when Relay sets a project's state, repairs a card or files a note (#904).
- The project table and the notes Repair changes are never left half written, and an edit someone else made at that moment is kept (#904).
- A page or folder can no longer get a name with #, |, [, ] or ^, which broke every link to it. A file you drop on a page gets a name without them (#904).
- An Inbox note with a relative link in it can be filed again (#904).
- Renaming or moving a page also updates its links after a stray backtick, links with encoded letters or parentheses in them, and relative links like `[[../Notes/Plan]]` (#904).
- Search, backlinks and collections no longer keep an earlier version of a note that was written twice within a second (#904).
- A link with its own text inside a table counts in backlinks, the graph and collections (#904).
- Links to a page with an accent in its name follow a rename, also when the disk stores the accent separately (#904).
- Pages in folders more than six deep show in Pages, search and backlinks (#904).
- One project note with a date that does not exist no longer stops the project index from updating (#904).
- Relay reads a large workspace into its search index much faster the first time (#904).
- Deleting one of My points in a meeting's briefing no longer empties the point after it, and a point with a dollar sign in it is kept as typed (#905).
- Text with headings pasted into a meeting's notes no longer stops them from saving or doubles a part of them. The headings become smaller ones in the note; what is in a code block stays as pasted (#905).
- The wrap-ups you still owe from the last two days show on Today again when your meeting notes are kept in a folder of their own, as Relay makes them (#905).
- Opening another meeting while one is being recorded no longer shows the recorded one (#905).
- Opening a meeting again shows its notes as they are now, so an edit made in Obsidian in between is not overwritten (#905).
- Each mail on Today keeps its own reply: starting one under another mail no longer replaces the draft you were writing or mixes up who it goes to. With "Mark read after" unticked the mail stays unread (#905).
- A comment on a ticket under Today is sent once, however often you press Comment while it is on its way (#905).
- When a reminder cannot be ticked or moved, Relay says why instead of 'Done', and it stays on Today. Undoing a snooze brings the reminder back to Today at once (#905).
- A ticket's status on Today goes back to what it was when the tracker refuses the change, and Relay tells you why (#905).
- After a restart, removing one comment of a review or taking over a finding no longer touches another one (#905).
- A mail you read or archived elsewhere leaves Today and the unread count, also when it is no longer among the newest 50. A mail you mark as read while Relay is checking for new ones stays read (#905).
- When a pull request of yours moves its ticket to the review column, Today knows it at once, so a second pull request of that ticket doesn't move it again (#905).
- Clicking Fix twice in the Security panel starts one conversation instead of two on the same branch (#905).
- You can type a folder with a space in its name as the destination of an Inbox note (#905).
- A comment or ticket that did reach your tracker is no longer reported as failed when only reading it back failed, so you don't post it twice. When a tracker does not answer in time, Relay says to check there first (#905).
- A Trello card shows its due date in your own time zone (#905).
- A meeting recording survives when Relay crashes, quits or updates in the middle of it: the kept recording can be transcribed again, also one an earlier version left behind. Settings › Updates does not install while a meeting is being recorded (#905).
- When your microphone disappears during a recording (a headset that disconnects), Relay goes on with the microphone that is there, and says so in the recording bar while there is none (#905).
- Two quick messages in the same Slack thread go to one conversation instead of starting two (#905).
- A direct message to Relay in Slack with a screenshot or file gets an answer; Relay says it can't open the file itself (#905).
- An answer that Slack refused for a moment, or that found no network, is posted a little later instead of never (#905).
- Settings › Mentions lists every channel the bot is in, also past the first 200 (#905).
- An agent that reads a long list from Productive, such as the hours of a quarter, is told when there are more pages and can read them, so a total no longer stops at the first 200 (#905).
- A mail with a large attachment opens on a slow connection too (#905).
- With a paired phone, Relay no longer downloads every calendar and searches the whole vault each minute (#905).
- A point of a meeting's briefing that you edit is saved when you click elsewhere, not only when you press Enter (#905).
- A change in the Settings window no longer undoes what the main window or a sign-in saved while Settings was open: automations, a paused pipeline, the sidebar and Notion workspaces stay (#906).
- Two quick changes in Settings both stay, and a change that was saved is no longer reported as failed (#906).
- A setting that could not be saved goes back to what it was and says why, on every Settings page, in the sidebar and for agents' access to a tool (#906).
- Escape in a menu or a name or address field in Settings closes only that, not the whole window (#906).
- Removing a calendar or a Notion workspace no longer switches a disconnected Calendar or Notion back on (#906).
- Removing a mail account and saving also removes its app password from the keychain (#906).
- A role change or removal in a team workspace that failed says so (#906).
- Settings asks first before it turns an account off, takes a member out of a workspace, disconnects Slack, removes the organisation's Slack bot, or removes a plugin or a Notion workspace (#906).
- Resetting a shortcut is refused when another command or dictation has its default keys by now, instead of giving both the same keys (#906).
- A tracker's form keeps what you typed when saving it fails (#906).
- The phone pairing code in Settings is renewed before it expires, also after you were on another page (#906).
- Settings › Privacy & access lists every tool agents can use: Notion, Buddy, Cloud Build, Aikido and comments on pages were missing (#906).
- A page that changed on disk while another one was open (an agent, another app, a sync, a version restored from its history) opens with that change. Before, it could show its old text, and the next edit wrote that over the file (#901).
- What you typed in a page that could not be saved is there again when you come back to it, with the same Reload or Keep mine, and a message says so when you leave. Before, it was gone (#901).
- Saving a page twice in a row no longer says that the note changed on disk when only your own edit did (#901).
- A note with Windows line endings stays as it is when you only read it, keeps its line endings when you edit it, and shows its properties. A property change no longer gives it a second frontmatter (#901).
- A note with a number or an empty item in a list property opens. Before, it left the whole window blank; a page that can't be shown now says so, with a way back (#901).
- A heading typed at the top of a new page is no longer written twice when you then change a property, an icon or a cover (#901).
- In a collection, dragging a card to another lane or editing a cell changes only that value: the other people or links of the note stay, links keep their alias, and a card dropped on a person or a project links to it. A text cell with several values is edited in the note (#901).
- Sorting a collection of thousands of notes no longer freezes the window (#901).
- A date filter in a collection counts the notes of its last day whose date has a time (#901).
- A ticked to-do without text no longer turns off the formatting of the whole page (#901).
- Adding, moving or removing a table row or column keeps the cells a row has past the header (#901).
- Double brackets in code (`[[ -f a.txt ]]`) show as written and are no link (#901).
- In a table, a link with an alias opens its note and a picture stays there after you change its width (#901).
- Typing in a very long page no longer waits for the whole page at every key (#901).
- A message that could not be sent is no longer lost: it is back in the field with its pictures and files, or, when you typed something new meanwhile, it stays above the composer as not sent, for you to send, edit or clear. Relay never sends it again by itself. On the phone, New, Capture and Share stay open with the reason (#907).
- The phone keeps your drafts and the messages held for the next turn when Android closes the app. After a restart, held messages wait until you send them (#907).
- Sharing into a conversation from the phone leaves the draft and the photos there alone (#907).
- A first message for which Relay asks the project stays in the field until you answer, so it is not lost when you open another conversation first (#907).
- Stop says so when it did not get through, and the conversation goes on in view. "Send now" on a held message waits for the stop, so the message no longer reaches the turn that is being stopped (#907).
- After a lost connection, a message that waited for the agent no longer shows twice, held messages go out when the turn turns out to be over, and an answer that was being written stays (#907).
- A terminal conversation no longer shows its whole transcript twice (#907).
- Coming back to a conversation on the phone no longer shows what was said meanwhile twice (#907).
- An answer to a card on the phone that waits for the connection says so on the card, and your last answer counts when you change your mind meanwhile (#907).
- A card you just answered no longer comes back for a moment (#907).
- A reply from an Android notification that could not be sent stays on the notification, with its buttons, so you can send it again (#907).
- Stop in the phone's progress notification also stops a conversation shared from your Mac, and says so when there was nothing to stop (#907).
- Typing in a conversation on the phone pauses the microphone, so what you type is no longer overwritten (#907).
- After a wrap-up that failed in part, the phone can send the steps that failed again, without repeating those that worked (#907).
- A phone recording that runs into a full disk stops with a notification and keeps what was recorded, instead of closing the app (#907).
- Reading a conversation with pictures again no longer uses more memory each time (#907).
- An agent hears in neutral English that you skipped its question or denied a request (#907).
- Settings › Updates on Windows no longer shows an error after a release that has no Windows installer: Relay stays on the newest version that has one, and says so when it is up to date. A PC gets this with its next update (#908).
- The Artifact drawer's This Mac view shows the page again instead of an empty frame (#908).
- On Windows a page's pictures and audio, a plugin's view and an Artifact's local page load, and reloading the window no longer asks to open a link (#908).
- A backup of relay-server that is interrupted starts the server again (#908).
- Checks of two workers that start at the same moment no longer mix up their output, and an automation's precheck neither (#908).
- A pull request review is posted on the commit you read. When new commits came in, nothing is posted: the review shows the new diff, moves your comments along with their lines and asks you to look again (#909).
- "Approve and merge" on the phone merges only what the phone showed: when the pull request got new commits, it says so and merges nothing. A fix as large as the previous one now also refreshes the diff (#909).
- The Git drawer stays on the project you opened while a commit or push of another one still runs, and each project keeps its own commit message (#909).
- The Git drawer shows the diff of a file with a space or an accent in its name, whatever your own git settings for diffs are, and no longer ends a diff with a line that is not in the file (#909).
- The Git drawer has a push button on a repo with commits that are not pushed: after a Commit, or when the push of Commit & Push failed. The commit message clears once the commit is made (#909).
- A file that changed again after you ticked it in the Git drawer shows a half tick, since a commit takes the older version. Click it to stage everything (#909).
- Space presses the button that has the focus, and typing with a dialog open stays in that dialog instead of landing in the message field behind it (#909).
- One Escape does one thing: closing a menu or a dialog no longer also closes the drawer, leaves the page or starts stopping the turn, and Escape closes the dialog for moving a project to another workspace (#909).
- Dialogs keep Tab inside, take the focus when they open and give it back, and are announced to a screen reader. The buttons on a sidebar row can be reached with Tab, and the arrow keys work in its right-click menu (#909).
- Words typed in quick capture while a note is being saved stay in the field (#909).
- A project that cannot be deleted completely comes back from the trash instead of losing only its folder (#909).
- Skills and slash commands come from the Claude account that is active, not always from the first one (#910).
- A project's conversation is named after what you typed in the phone's list and in the terminal sessions, no longer after the project line Relay sends along (#910).
- A Codex command with a lot of output no longer slows the window down while it runs: it shows the end of the output, and all of it once it is done (#910).
- A Claude session followed from the terminal shows the output, images and changes of commands that take longer than two seconds (#910).
- An OpenCode session from the terminal that stays open no longer has its whole history read again every two seconds (#910).
- An OpenCode subagent that asks for permission or has a question shows a card, instead of waiting for an answer that never comes (#910).
- When a server refuses a file halfway, Relay shows the server's reason instead of a broken connection (#911).
- Stopping a conversation on the server also cancels the message that waits there for your usage limit to reset, so it no longer starts again by itself hours later (#911).
- A message that waits on the server for your usage limit is no longer lost when the server restarts while your Mac is asleep: it goes out once your Mac connects. When it cannot be sent for another reason, your phone gets a notification (#911).
- A server with many conversations no longer holds all of them up while a phone opens its list, a sign-in waits for its code, or a command there is slow to answer (#911).
- An organisation's server keeps answering everyone while the sign-in provider is slow to respond (#911).
- Relay on a new phone, or installed again, asks to pair instead of saying the server cannot be reached. Android no longer backs up or moves its data, which only opens on the phone that made it (#913).
- The phone app asks the server nothing while it is in the background and no agent works in the open conversation, and a server that does not answer is no longer asked again before the last try ended (#913).
- A permission card shows everything it allows: the change of an edit, the whole new file or text, what else a command asks for, and the rule "Always allow" keeps (#914).
- A card of an agent that stopped goes with it, so an answer never reaches the agent's next request (#914).
- Enter with only files attached sends them, it no longer allows the card that waits (#914).
- Allowing "stop" or "throw away" a recording only counts for the recording the card named (#914).
- A conversation that read your mail with `relay` stays marked after its agent stops, and its text only goes to agents that may hold mail (#914).
- A message from another conversation no longer counts as files you attached (#914).
- The board pipeline only passes on PR comments of people with rights on the repo (#914).
- A ticket's agent starts again from its board, not as a task of the orchestrator (#914).
- Slack only offers Allow for a request its message shows in full (#914).
- Relay's jobs on your notes keep to the agent's permissions of the vault, and take what a note says as text (#914).
- A phone starts only agents on a server, never a program of its own choice (#914).
- A server with someone's own conversations becomes an organisation only from their own device, an invite never lowers a member's role, and a workspace admin only installs a newer Relay (#914).
- A server closes connections that never ask anything, and stops trying hard when it has none left to give (#914).
- Stopping relay-server on a Mac first locks the working copy, so nothing of it lands on the disk (#914).
- With the whole app locked, a phone's notification takes no reply; a link from another app or web page no longer starts a recording or voice mode (#914).
- The card for a new ticket names its board, and the one for a page from a template says where it can land (#914).

## [0.0.106] - 2026-12-25

### Added

- A conversation can answer its own questions while you are away: the composer's "…" on the Mac and the conversation's settings on the phone let the agent decide for itself, pick the option it recommends, or pick the first one. It works with every app closed, tool permissions still ask you, and nothing is pushed for a question it answered (#889).
- An agent can look at your other conversations: with `relay` it lists those of its workspace, reads one, follows it while it works and sees what waits for you. It cannot answer a card for you. Settings › Privacy & access › Conversations switches it off. Not on Windows yet (#880).
- An agent can work with your conversations: start one, send it a message, stop, rename, move, archive and reopen it. Each asks you first with a card that names the conversation; let them run under Settings › Privacy & access › Conversations (#881).
- An agent can work with your projects: with `relay` it lists the projects of its workspace and reads one, and it makes a project or a context, sets a project's state and links its GitHub repos. Reading runs, each change asks you first; change that under Settings › Privacy & access › Projects. Not on Windows yet (#882).
- An agent can work with your pages: with `relay` it searches and lists the pages of its workspace, sees what links to one and reads its versions, and it makes a page (also from a template, or today's note), copies, moves with its links, restores, pins and opens one. Looking runs, each change asks you first; change that under Settings › Privacy & access › Pages. Needs Files (Settings › Labs), not on Windows yet (#883).
- An agent can work with your day: with `relay` it reads what is on Today and when, your time per project and how far a meeting is, and it snoozes, hides or plans an item, prepares a meeting and drafts its wrap-up for you to accept. Only from a conversation in your own vault. Looking runs, each change asks you first; change that under Settings › Privacy & access › Today and Meetings. Not on Windows yet (#884).
- An agent can record a meeting for you: with `relay` it starts and stops a recording, saves one again that failed and attaches an audio file from elsewhere. Turning on the microphone and throwing a recording away ask you each time, whatever you chose under Settings › Privacy & access › Meetings (#885).
- An agent can work with your pull requests: with `relay` it lists the ones that wait for you and your own, reads one with its checks, comments and diff, and has your review agent review it. Posting a review and merging ask you each time, and are refused when new commits came in while the card waited. Only from a conversation in your own vault. Not on Windows yet (#887).
- An agent can work with your boards in any connected tracker: with `relay` it reads a board, finds and opens a ticket, and it makes, moves, comments on, assigns and labels one, or starts a conversation about it under its project. Reading runs, the rest asks you first. An action you keep agents from in a tracker stays off for its boards. GitHub Projects cards are listed, made and moved, not opened. Not on Windows yet (#888).
- The orchestrator's workers can run on your server: pick it in the orchestrator's composer, and new workers go on with the Mac closed. A worker with a repo pushes its branch and opens the pull request from there, and its report reaches the orchestrator when the Mac is back. Claude Code only; update the server first (#894).
- An automation can run on your server, with the Mac closed: pick the machine under its Where, and its result waits for you when the Mac is back. Claude Code only; the sheet warns when the prompt needs your mail, a board or `gh`, which a server does not have. Update the server first (#895).
- An automation can start on what happens on GitHub: a workflow fails on a branch, your review is requested, or an issue gets a label (#895).

### Changed

- On the phone a conversation's model and effort moved from two pills above the message field into one button in the field, which opens a sheet with the model, the effort and how it answers its own questions (#889).
- A conversation that takes a moment to load shows the outline of its messages, which then rise into place, on the Mac and on the phone. One that loads at once shows no outline (#886).
- An update shows how it goes in its own button: Relay's shrinks to a progress bar and grows back when it restarts, an agent's or a server's has a spinner and ends on a check (#886).
- Switches stretch as they move. Settings › General › Small animations and Reduce motion turn it off (#886).

### Fixed

- A question from an agent shows its paragraphs, steps and commands on the card, on the Mac and on the phone: it was one block of bold text. Claude is told to put steps in its message and keep the question short. Copy on a code block works on the phone (#896).
- The phone no longer says Not connected about a conversation that goes on: a long one gets a minute to load instead of ten seconds, new messages come in meanwhile, and only when its earlier ones don't load it says so. Not connected goes away by itself once your machine is heard again (#892).
- On the phone, a question's last answers and its Submit no longer end up below the screen, as when the machine can't be reached or a task runs: the card shrinks to the room there is and scrolls (#890).

## [0.0.105] - 2026-12-23

### Added

- Update a Mac that runs as a machine from your phone or another Mac, as you can a Linux server: Relay there installs the newest version and restarts. When conversations are working on that Mac it says how many would stop and asks first. That Mac needs this version once, updated at the Mac itself (#858).
- Codex conversations do more of what Claude Code's do: they move along with their project to another workspace, deleting one puts its session file in the Trash, the notes they read and wrote show in Recent and the Pages graph, they count for Time from sessions, and Cmd-K has Reload skills and plugins for them (#860).
- Codex does Relay's own jobs too: page actions, filing the Inbox, fixing properties from the vault check, finding project icons and writing a closed Codex conversation's decisions to the vault. They used to need Claude Code. The agent that does them is your default one, and the buttons name it (#862).
- Codex reads your mail in a conversation and writes drafts, as Claude Code does, with the same limits: nothing is sent, and a workspace's conversation reads none. New conversations only (#866).
- Settings › Agents › Codex has a Skills page: what Codex can use in this vault and where each skill comes from (#867).
- A board pipeline can build with Codex: Settings › Projects › Pipeline › How the agent builds has the agent. The pipeline's conversation runs on it too, from its next Start over (#871).
- The orchestrator can run on Codex: pick the agent in its empty conversation, and its workers run on the same one. Start over, new in its title bar, gives it an empty conversation while the workers run on (#870).
- Codex conversations can run on another machine: pick it under Runs on, for a machine with this version where Codex is installed and signed in (a Mac or Windows PC with Relay, a server you put Codex on). They keep running with your laptop closed, on that machine's login (#873).
- Codex on your phone: start a conversation on it (New asks for the agent when Codex is signed in on your machine), and follow, answer and stop the ones that run there or are shared from your Mac. Cards and notifications name the agent that asks. Your laptop needs this version too, and open once after (#875).
- Codex on your server from Relay: Install Codex, Update Codex and the ChatGPT login are on the machine's page and an organisation's Server tab, next to Claude Code's. In a container without room for its sandbox Codex asks before each command and edit, and the page says so (#874).
- A Codex conversation moves between your Mac and a machine, as one with Claude Code does: pick another place under Runs on. Both need to be signed in to the same ChatGPT account, and the machine needs this version (#876).
- An automation can run on Codex: pick the agent next to its model. Its permissions mean the same as with Claude Code, it reports in Waiting for you, and with a repo it works and commits in its own worktree (#869).
- More than one login for Codex (Settings › Agents › Codex › Accounts), each its own folder: pick the one new conversations use, or let each start on the one with the most room. A conversation stays on the login it began on, as Codex ties it to that account (#868).
- The subagents of a Codex conversation show next to it, as Claude Code's do: what each is doing, its own page with every step, and Stop. A stopped one is no longer waited for (#865).
- `/btw` works in a Codex conversation: ask something on the side, also while it works, without it becoming part of the conversation (#863).

### Fixed

- A conversation in which a subagent read your mail stays marked as one that touched mail, also after its agent stopped: it cannot move to a machine, a shared workspace or your phone (#877).
- What a Codex subagent said no longer shows as the conversation's own answer, its end no longer ends the conversation's turn, and it is no longer in the list as a conversation of its own (#865).
- A Codex conversation you continue as a copy shows what was said before (#865).
- A Codex conversation no longer stays busy after a message that reached Codex while it was working: Codex answers both in one go, and Relay kept waiting for a second answer (#864).
- A Codex conversation can no longer change what agents may do by editing the vault's `.relay/config.json` (#866).
- In a workspace, a Codex command that writes a file with a here-document no longer fails with "operation not permitted" (#862).
- A Pi session you continue as a copy can no longer take over the token usage of the session it was copied from (#859).
- The page of a Mac that runs as a machine no longer shows Docker commands to update it, but where to do it on that Mac (#858).

## [0.0.104] - 2026-12-22

### Added

- The phone shows the usage limits of the Claude logins on its server, under Machine and settings: the tightest limit first, then each login's meters and when they reset, as the desktop shows them. A conversation on a server with several logins names the one it runs on now in its header, and follows it when the server moves it at a limit (#843).
- Swipe a conversation in the phone's list to either side to archive it, as in a mail app, with Undo for a few seconds. One that is still working would stop, so there the swipe asks first. The long press menu now says Archive too, the same word as on the Mac (#847).
- The phone opens on your conversations at once, as they were last time, instead of a spinner until your machine answers. When it does not answer you still see them, with since when (#848).
- Scrolled up in a conversation on the phone, a button takes you back to the latest, with a dot when something new came in, as on the Mac (#848).
- The phone app moves: a conversation slides in and back out, sheets rise and can be dragged down to close, an archived conversation slides off and the list closes over it, and a question or plan card folds smoothly. A turn that finishes while you watch gets a small check, and on Android you feel a tick when a swipe is far enough and when an answer went through. Reduce motion turns the movement off (#850).
- **See what Claude does without opening Relay** (Android): leave the app while a turn runs and a notification shows the conversation, what it is doing now and for how long, with Stop. It goes when you come back or the turn ends. A card or a finished turn now also notifies you when the phone was still connected in the background, which the server's push left out (#851).
- A question on the phone about a picture has the picture on its card: what Claude sent since your last message, or else its latest screenshots. A tap shows it large (#852).
- Pull a list on the phone down from its top to refresh it: Now, Work, Chats and Today ask the machine again at once (#853).
- Android: swiping back on a list shows the home screen under your finger before you let go, as other apps do. With a conversation, a sheet or a picture open, back still closes that first (#854).
- Android: Relay's icon takes the colours of your wallpaper when themed icons are on (#855).
- **A lock for the phone**, off until you turn it on under Machine and settings: Relay asks for your fingerprint, face or screen lock before you approve something (a permission, a plan, a merge), or to open the app at all, after a minute away again. The prompt comes by itself, there is no button to tap first. With the whole app locked the app switcher does not show what is in it, and with either a notification has no Allow button (#856).

### Fixed

- **Pictures behind a question on the phone**: a question or a plan from Claude could cover almost the whole conversation, so a picture it asked about could not be seen. Tapping the card's title ("Claude asks") now folds it to a small bar and back, with what you picked kept, and a tap on a picture in a message or a step shows it large, which did nothing on the phone before (#845).
- **The phone keeps what you were doing**: Android's back button closes a large picture, a sheet or a menu first instead of leaving the conversation or closing Relay. A question you answered halfway still has your picks and typed answer after you leave the conversation and come back. A tap beside the Capture sheet, or back, keeps your words and photos for the next time you open it; Cancel drops them (#846).

## [0.0.103] - 2026-12-22

### Fixed

- **Conversations with Claude start again**: in 0.0.102 a conversation that had to start Claude waited ten seconds and then said "claude start: There is no connection to the conversation right now: your message was not sent", and left a Claude process running each time. A message sent while Claude is working can no longer get stuck the same way. (#844)

## [0.0.102] - 2026-12-21

### Added

- A server now carries on a conversation by itself when a turn hits a usage limit, with the Mac closed: it restarts the agent on the server's next claude.ai login with room, on the same session, and sends the turn again; with no login free it waits for the earliest reset and sends it then, also after a restart of the server. Settings › Agents' auto-switch (and the conversation's pin) and auto-retry decide, for conversations started from the Mac and from the phone. The Mac leaves such a conversation to the server and follows the login it moves to; with an older server it does both as before (#840).

### Changed

- Your phone and your Mac now follow all their conversations on a server over one connection per server instead of one each, so the server knows right away when a device is gone, one conversation that cannot keep up is closed and picks up where it was without holding the others back, and an older server or app keeps working as before (#841).
- The mirror on a work server seals a growing conversation transcript by what it grew by, in appended chunks, instead of sealing the whole file again every second; a file changed anywhere else is sealed whole, a chunk that is missing or damaged is reported and what is proven is restored, and a transcript past 64 MB (up to 2 GB) keeps being sealed (#838).
- A mirror round with nothing changed on this Mac or on the work server no longer downloads the server's file list or plans anything: the server numbers its file lists and the app asks for them only when the number moved. A server or app from before this version still works as it did, with a full list every round (#838).

### Fixed

- Two devices that start different conversations on a server no longer wait for each other, and starting, stopping, replacing and forgetting one conversation now run one after the other (#839).
- Stopping a conversation on a server now also stops the right agent when it has been replaced in the meantime: a stop meant for an older agent does nothing (#839).
- When a device is revoked, the conversations it had running on the server stop within seconds, with its saved sessions, titles and open questions (#839).
- After a server update, an idle conversation whose agent host is from an older protocol version is stopped so the next message starts a current one on the same session (not one that is mid-turn, waiting for an answer or running background tasks) (#839).
- A server no longer treats a missing, damaged or half-written list of paired devices as every device being revoked: it stops no conversation, wipes no mirror and closes no stream until the list reads again (#839).
- Forgetting a conversation on a server no longer sometimes leaves it in the phone's list, because the agent's last message put its session back (#839).
- A conversation you share from your Mac to your phone now shows its questions and permission requests, and whether a turn runs, as the conversation itself holds them, each phone has its own place in it, an answer given without a connection is sent when it is back, and messages and answers say whether the Mac took them; the phone's commands stay signed and checked on the Mac, and an older phone or Mac keeps working as before (#835).
- A Claude conversation that runs on this Mac now shows its questions and permission requests, and whether a turn runs, as its own host holds them, so they stay right after the app restarts and a second answer says it was answered already; what the conversation did while the app was closed (a tool request, a limit, a turn end) is handled when it opens again, the session is saved from the host's state, and a request the app raised itself (a `relay` action) is no longer dropped along with the host's (#837).
- The mirror on a work server removes a file's sealed copy only after the file was gone in two checks in a row, writes each removal to a sealed delete journal first (kept 30 days), finishes an interrupted removal only while the file is still gone, and waits 10 minutes, with the folder still marked as the server's, before it removes more than a fifth of a folder at once. An agent that deletes a folder's last file now removes it from the mirror too (#836).
- A conversation that runs on a server now shows its questions and permission requests, and whether a turn runs, as the server holds them, so they no longer vanish or get lost; messages, answers and stop say whether the server took them, and an answer you give while the connection is down is sent when it is back (#834).
- On a server on this version, answering a question or permission request from a second device now says it was answered already, instead of reporting success; stopping a conversation goes through the conversation itself (#833).
- A conversation's title and session that first appeared while the server was down show up in the phone's list after the server is back (#833).
- The mirror on a work server no longer reads a missing file as a delete when its working copy lost its marker (a RAM disk that came back empty): it restores what is missing from the sealed store and removes nothing from it. A working copy marked as another device's is cleared and rebuilt (#832).
- A damaged mirror state file (the sealed store's check or id, this Mac's sync state or key) now shows as an error in the mirror status instead of silently starting from empty; a new key is only made when there is no key file (#832).
- The server no longer seals new files in folders the app skips, such as an agent's `node_modules`. Blobs already sealed stay until their file is deleted (#832).

## [0.0.101] - 2026-12-21

### Added

- A protocol library for numbered, acknowledged conversation streams (`relay-protocol`); nothing uses it yet (#826).
- A conversation's broker can serve the numbered protocol beside the current one; no app uses it yet (#827).
- **Reconnect a mail account**: when Test in Settings › Integrations › Mail fails on the sign-in or finds no password
  in the keychain, the account's row gets a Reconnect button. It opens the connect steps with the address and server
  filled in, so only the new password is left to type (#819)

### Fixed

- After a server restart, questions and permission requests that were already waiting show up again on the phone at once (#828).
- On the phone, with a server on this version, questions come from the conversation itself, so they cannot go missing on a dropped connection. An answer that could not be sent says so and is sent when the connection is back; a message that could not be sent says so and is not sent later (#829).

## [0.0.100] - 2026-12-21

### Fixed

- **One agent per conversation**: two devices opening the same conversation at the same moment no longer start two
  agents on one session (#824).
- **Stop never hits another program**: when a conversation's agent ends by itself, stopping or forgetting that
  conversation afterwards no longer signals the old process number, which the system may have given to something else (#824).
- **A server whose working copy went missing keeps its sealed copy**: when the RAM disk was ejected or came back empty,
  the server deleted every sealed file of that device. Now an empty working copy deletes nothing (#823).
- **The mirror's key and bookkeeping survive a crash**: a crash while the mirror wrote its key, its base manifest or
  its store check could leave a half-written file. These files are now written whole or not at all, and a damaged key
  file is reported instead of being replaced by a new key (#823).
- **A phone that loses its connection notices and keeps reconnecting**: a dead connection to your laptop is closed
  instead of hanging on, a device that stopped reading is dropped instead of holding its conversation open, and a
  phone that could not reconnect within its first minute keeps trying every 30 seconds instead of giving up (#822).
- **A stray line from the laptop no longer ends a conversation**: only the agent's own exit line ends its stream, any
  other line is skipped (#822).
- **An answer that could not be sent keeps its card**: when the conversation had stopped or the write to it failed, the
  card was already gone and the answer lost. Now the card stays and you see the error, so you can answer again (#821).
- **Answering a card that is already gone says so**: a card another device had answered or closed could still be
  answered here, and the app reported success though nothing was sent. Now it tells you it was answered already (#821).
- **Questions no longer vanish on a bad connection**: when a work machine did not answer once, its open questions and
  permission requests disappeared and came back with a new notification. They now stay until it has failed to answer
  three times in a row (#821).
- **A question answered on your phone does not flash up again on the Mac**: after another device answered, the Mac
  closed its card but could show the same question once more until the next refresh (#821).
- **A question stays on the phone until you answer it**: a question or permission request vanished from the phone within
  a second when a background subagent finished a tool call. Now only the result of the request's own tool call, or the
  end of the turn, closes it (#820).
- **A question that got lost on a dropped connection shows up again**: when the connection to a conversation dropped as
  Claude asked something, the phone never showed it while the conversation was open. Now the phone also shows what the
  server still has waiting, except what you just answered (#820).

## [0.0.99] - 2026-12-21

### Added

- **Codex plugins in Settings**: Settings › Agents › Codex has the Plugins tab Claude Code has, run on `codex plugin`:
  install and remove plugins from Codex's marketplaces, add, refresh and remove marketplaces. `/plugin` in a Codex
  conversation opens it. Turning a plugin off and updating one stay in the codex terminal, the CLI has no command for
  them (#816)
- **Codex's MCP servers in Settings › Plugins**: a Run by Codex section lists the servers in Codex's own config.toml
  with how each one is doing, and signs one in, tries a failed one again or switches one off. Cmd-K's reload now also
  has a running Codex conversation pick up skills changed on disk (#817)
- **Codex asks in a card**: a question Codex asks you (request_user_input), a form or link an MCP server asks for and a
  request for more sandbox permissions show in the same card as Claude Code's questions and permissions, and your answer
  goes back to Codex (#814)
- **Codex switches models without a restart**: picking another model in a Codex conversation no longer restarts
  Codex, the next message runs on the new one. Moving a Codex conversation to another machine stops its turn cleanly
  first, and a new Codex conversation is titled by Codex itself, so without Claude Code on it still gets one (#813)
- **Codex conversations show what Claude's do**: how full the context is, a compaction as it runs and how far it
  shrank the context, what a command prints while it runs, and the lines a file edit changed. A Codex conversation
  opened again shows the same, instead of the code it ran its commands from (#812)
- **Sign in to Codex from a conversation**: a Codex turn refused because nobody is signed in now shows the sign-in
  card, whose button runs `codex login` and opens the ChatGPT sign-in in the browser. Codex installed outside npm and
  Homebrew also updates itself from Settings › Updates (#815)

## [0.0.98] - 2026-12-20

### Fixed

- **The phone keeps up with a conversation after it was away**: coming back to the app kept the old connection when
  it still looked open, though nothing arrived on it any more, so a conversation stopped updating until the app was
  closed. Now every followed conversation gets a new connection when the app comes back, one that drops is followed
  again on its own, and what was on its way to the old one is read from the transcript (#807)
- **A dead connection to a server is noticed within half a minute**: when the phone switched from Wi-Fi to mobile
  data, or the laptop slept, a followed conversation kept waiting on a connection whose network was gone, for many
  minutes. Relay now checks a quiet connection to a server every few seconds and drops one that does not answer, so
  the conversation reconnects (#808)
- **A conversation on the phone no longer stays on "working" after its turn ended**: when the end of a turn was on a
  connection that went, the phone kept showing it as running, and a message sent then waited behind it. When the
  phone follows a conversation again it asks the server whether a turn still runs there, and ends one that does not (#809)

## [0.0.97] - 2026-12-20

### Added

- **Answer Claude's questions in phone voice mode**: a question card is read out loud with its options numbered, and
  you answer with a number ("two", "de tweede"), an option's name, several for a question that takes more ("one and
  three"), or your own words. Several questions on one card are asked one after the other; "repeat" asks again.
  Permissions and plans still wait on the screen. (#797)

### Fixed

- **Conversations land in the Archive after a restart**: the saved conversation list could stop being written for
  days without an error, so every conversation started in that time came back archived and untitled at the next
  start. A write now goes out within a second however often the list changes, no longer waits behind other work, and
  one that hangs is noted in `ui-state.log`. (#802)
- **The phone says what happens when a conversation opens**: the header shows "Reading the conversation…" and then
  "Connecting to Claude Code…" instead of nothing. A conversation that does not open says what to do (open Relay on
  the laptop for a locked vault, check the connection, update the machine) with a Try again button, and the machine's
  own words underneath. (#805)
- **Long conversations open on the phone again**: a conversation full of screenshots no longer fails with "line too long".
  The phone gets the newest pictures (about 8 MB) and shows older ones as a placeholder (#804).
- **"Hey relay" when the phone hears "Hey Riley"**: voice mode also takes Riley, Reilly, Rely, Re-lay and Relais as the
  Desk's name, so the question no longer goes to the open conversation as a message. (#797)
- **Small animations when something finishes**: the check on an Allowed line draws in, the end of a turn rises into
  place, Today's empty state settles in with one ring when you clear the last item, and a worker's crab hops once
  when it is done. Only for what just happened; Settings › General › Small animations and Reduce motion turn them off.
  (#793)
- **Lists move a little when they change**: a sidebar count rolls down when something is cleared, a new conversation
  rises in under its project, a conversation that needs you rings once when it stops working, a card's ring fills
  with one ring when it is done, and a reminder you tick gets its check and a line through it before it goes. (#794)
- **Small animations on Today and in meetings**: Today's now line glides to its place the first time you open Today,
  the minutes until the next meeting roll over, the red dot rings once when a recording starts, a next step's check
  draws in when it is saved, and quick capture says Saved to Inbox before it closes. (#795)
- **Relay says when things recover**: a working line that went quiet says "Output again after 2 min 10 s" for a moment
  when output comes back, a machine that stopped answering is announced as back, and the check on a copy button draws in.
  (#796)
- **Moving a conversation with background tasks running**: moving it to or from a machine cut its subagents and
  shells off mid-call, and the conversation there kept waiting for them. Relay now asks first: wait, or stop them and
  move. Claude hears which tasks were stopped with the next message, and the subagents panel no longer shows this
  Mac's stopped subagents as running for a conversation on a machine (#799).
- **Switching accounts for a conversation on a machine**: picking another account, or auto-switch at a limit, kept
  the conversation on the account it ran on, so every message was refused again for the same limit. It now goes on
  with the account you picked once no turn is running. The machine needs this version of Relay (#801).

## [0.0.96] - 2026-12-18

### Added

- Phone: voice mode (beta, switch it on under Labs in the phone's settings). The headphones button in a conversation
  starts it: Relay sends what you say once you stop talking, reads the start of the answer out loud with the phone's
  own voice and listens again. Say "stop" to end. (#781)
- Phone voice mode reads Claude Code's own one-line recap of the turn, and what it still needs from you, instead of
  the start of the answer; other agents, or a turn without a recap, still get the start of the answer. (#782)
- Phone voice mode on Android listens to earbud and Bluetooth remote buttons: a tap sends what you said, or skips the
  reading and listens; a double tap says the last answer again. (#783)
- Phone voice mode on Android has a Quick Settings tile, "Relay voice": a tap opens Relay in the conversation voice
  mode last talked to and starts listening. (#784)
- Phone voice mode answers "what's waiting?" with what needs you across all conversations, and "switch to …" moves
  voice mode to the conversation you name. English and Dutch phrases. (#785)
- Phone voice mode: "hey relay, …" asks the Desk, a hidden conversation on the machine on a fast model, about all your
  conversations in your own words; it answers in a sentence or two and can move voice mode to the one you mean. (#788)
- relay-server starts voice mode's Desk bare: no tools, none of your MCP servers, settings or hooks, and in a folder
  of its own, so it answers faster and cannot touch the vault. (#790)

### Changed

- **Pipelines no longer take a row in the sidebar**: a pipeline is a chip on its project's row (tickets waiting on you,
  busy of max agents, or Paused) that opens its conversation, and a project with only a paused pipeline leaves the
  sidebar. Right-click a project for a Pipeline submenu (Pause or Resume, its conversation, its board, its settings),
  and the new Pipelines view lists every pipeline with its own pause and Run pipelines for all of them.

### Fixed

- **A meeting's wrap-up reads the whole transcript**: it got only the first 20,000 characters (about 23 minutes of
  talk), so the draft of a longer meeting left out the rest and said the recording stopped halfway. Claude now takes
  up to 300,000 characters, on stdin instead of as an argument.
- **A conversation shows that it loads**: while its history is being read, a spinner and "Loading the conversation…"
  show instead of the empty-conversation line, on the Mac and on the phone (#780).
- **Archived conversations no longer come back after a restart**: a conversation whose saved record went missing is
  put back in the Archive instead of the sidebar, and `ui-state.log` now notes every write that leaves conversation
  records out, to find where they go missing.

### Removed

- **Server updates no longer go through `gh` on the Mac**: the server downloads its own release since 0.0.95. A
  relay-server older than 0.0.95 now asks to be updated once by hand.

## [0.0.95] - 2026-12-16

### Added

- **Update the server from the phone**: when your Linux server runs an older Relay than the phone, the phone's
  settings offer to update it. The server now downloads the official, signed release from GitHub itself, also when
  the Mac updates it, so the Mac no longer needs the GitHub CLI for it. (#769)
- **A conversation's files**, wherever its agent runs: the files Claude sent and the files you attached open on the
  phone and on a Mac whose conversation runs on a server or work machine, fetched through the server. A chip says
  when that machine is offline, a file is too big or it moved. The title bar's Files button (a folder on the phone)
  lists them all, with the conversation's Artifacts. (#763)
- **Codex can send you files**: it hands a file over with `relay conversation.send_file path=…`, and the file shows in
  the conversation on the Mac and the phone as Claude's do, also after a reload. (#765)

### Changed

- The send button only sends. While Claude works, a message you send is queued above the field and goes out when the
  turn ends; you can send one now, edit it or remove it. Stop moved to the working line above the field, and a stop
  keeps the queue until you send or clear it. (#774)

### Fixed

- **Background work of a server conversation shows on the Mac**: subagents, shells and monitors that started while the
  Mac did not follow the conversation (asleep, closed, another window) now show above its composer once the Mac
  follows it again, as the phone already did. (#775)

- **An answered question from a conversation on a server no longer stays on screen** until the server catches up: the
  Mac hides the server's copy of a question it already answered. (#770)
- **Stopping a conversation that runs on a server** no longer makes its next message start a new conversation: it
  continues the same one, stays in the phone's list and keeps its history. A conversation moved from the Mac to a
  server shows up on the phone too. (#771)
- **A conversation shows everything that happened while you were away**, also after the Mac slept or the phone came
  back mid-turn: the assistant's text and tool calls from the gap no longer go missing, and a conversation that got
  live events before you opened it now reads its whole history. (#772)
- **A message sent with only a picture no longer leaves the next ones waiting**: Claude Code echoes it without text,
  so the conversation now moves it, and any older message it passed, out of "Waiting until Claude Code reads it" when
  a later echo arrives. (#768)
- **Claude no longer says a file it sent you failed**: in a conversation that runs on a server, Claude told you a file
  "could not be delivered" though Relay showed it; it now says the file is in the conversation. (#763)
- **A conversation started on a server shows its first lines**: what Claude said before the device that started it
  connected (its session, the answer to Relay's setup) no longer goes missing on that device. (#763)
- **Codex's `relay` actions no longer ask for approval every time**: on a Mac, Codex's sandbox now lets it reach
  Relay, and nothing else on the network, so `relay conversation.send_file` and the other actions just run. Not in a
  workspace, and not when your own Codex config sets its sandbox's writable folders, network or permission profile. (#766)

## [0.0.94] - 2026-12-13

### Added

- **Link for a new device** on an organisation's People tab: an organisation admin makes an invite link that logs one
  more device in to an account that is there, yours too, without a new account. Invite people now says where to find
  it for an existing account (#753).
- **Update an organisation's server from Relay**: its Server tab shows the server's version and, when Relay is newer,
  Update to <version> for an organisation admin: Relay sends the signed release, as it does for a machine. The
  Overview shows the version too.
- **Voice input on an iPhone**: the mic in the phone's message field dictates on iOS too, as on Android, in the
  phone's language and on the phone itself where it can. The first tap asks for speech recognition and the
  microphone. (#757)

- **Ask Relay on any Slack message**: in a message's ⋯ menu, also in a DM between two people, where the bot can't
  be added. Your Relay answers under the message, visible only to you. Update the Slack app's manifest and reinstall
  it to get the shortcut.
- **Update Claude Code on a server from Relay**: a machine's page and the Server card on an organisation's Settings tab
  show the Claude Code version there and Update Claude Code, which runs `claude update` on the server and says what it went to. Before,
  Claude Code on a server stayed at the version its first start installed. (#758)
- **Sign a server in to Claude from Relay**: the same pages show whether Claude Code there is signed in and as whom,
  and Sign in… gives the sign-in link to open in your browser and a field for the code it shows. No more `docker
compose exec` and `/login` on the box. (#759)

### Changed

- **Organisations and servers, plainer**: the list shows one line under each entry and a dot for online or offline,
  and Add a server is now Add or join: a Got a link? field first, then a machine of your own or a server for a team,
  with what each means. This Mac shows its shared workspaces and one switch, Let your other devices use this Mac;
  Claude warnings only when something is wrong. A machine's page reads What it does for you, Keep it up to date and
  Shared workspaces kept here, with addresses and fingerprint under Technical details and Forget at the bottom.
  Setting up a team server is one page in three steps, the commands behind Show the commands (#761).
- **The organisation page is simpler**: three tabs for an admin (People, Workspaces, Settings) instead of six, and
  none for a member, who sees their devices, their workspaces and Sign out. People lists each account with its
  devices, Add a device (a sheet with the link) and the role and turn-off actions under ⋯; invites wait under Waiting
  to join. Settings holds how people add a new device, the Slack bot and the server, with the technical details
  folded away. Open setup items show as one strip at the top (#754).
- **`relay-server` commands in a container run the server's updated binary**: `docker compose exec relay-server
relay-server team …` (or `pair`, `slack`, …) used the image's older binary after an update from Relay, which could
  lack the command (#753).
- **Slack shows Relay as working in a channel's thread too**, not only in the panel: no more "Looking into it in
  General" post (it stays for a Slack app without the agent experience, or a team server before this version).
- **A Slack question finds its project by name**: without a mapped channel, the one project the question (or the
  thread before it) names, by its name or an alias, is the conversation's project.
- **Server links open Relay where you join**: an organisation's sign-in or invite link, a workspace invite and a
  pairing line now read `relay://join?server=…`, and clicking one opens Organisations and servers › Join with the link
  filled in. Nothing connects until you press the button there. Links made by an older server or Relay no longer
  work: update the server, then make the link again (#752).

### Fixed

- **A Slack thread stays on the Mac that answered it** with the team bot: with Relay open on several Macs, a follow-up
  could be answered by another Mac, in a new conversation with its own vault and repos. Now the Mac that took the first
  question keeps the thread while it is online; your other Macs only get it when that one is closed or doesn't take it
  within a few seconds. The team server needs this version.
- **Joining an organisation that lets no new Mac in says why**: instead of "received fatal alert:
  CertificateUnknown", Relay says the organisation has no sign-in set up yet (ask an admin for an invite link), or
  that the invite was used already or has expired (#752).

## [0.0.93] - 2026-12-12

### Added

- **Relay as a Slack agent**: with the updated manifest (reinstall the app), Relay sits in Slack's top bar and opens
  in a panel next to the channel you're in. Conversations there are private to you, titled after their first
  question, show Relay as working while it does, start in the project of the channel you're viewing (by your channel
  map), and opening the panel suggests questions for that project. Own and team bots; the team server needs this
  version. Tagging @Relay in a channel works as before.

### Fixed

- **Slack bot tab stuck on Connecting…**: after saving the tokens the tab now asks the team server again every few
  seconds until the bot is connected or failed, instead of showing the state from the moment you saved.
- **A Slack mention knows its thread**: tagged in a thread, Relay now reads what was said there before the mention,
  and on a follow-up what was said since it last posted, so "can you answer this?" under a question works. Own and team
  bots both; the Slack app needs the new `channels:history` and `groups:history` scopes: update its manifest and
  reinstall it (until then mentions work as before).
- **Relay answers a Slack question in the asker's language**: the language of their latest message, not that of the
  prompt, the thread before it or the vault.
- **A channel without a project no longer makes Relay ask which project**: it finds the project in the question and
  the thread, and asks only when nothing names one.

## [0.0.92] - 2026-12-12

### Added

- **Set up the team's Slack bot from Relay**: an organisation admin gets a Slack bot tab on the organisation's page
  (Organisations and servers): copy the manifest, create the app in Slack, paste its two tokens, and the team server
  checks them with Slack and connects. New tokens and Remove bot are there too; `relay-server slack set` on the box
  still works. Needs the team server on this version.
- **Make a server an organisation in place**: a workspaces-only server you're admin of every workspace on gets Make it
  an organisation on its page (Organisations and servers). Give it a name, your address and one per other device
  (none: it's unpaired); the workspaces stay with their history, their keys go to the server, and every member keeps
  their workspaces and role as an account. Other Macs follow at their next sync. Needs the server and every Mac on
  this version.

### Changed

- **Organisations and servers moved to Settings**: it's the Servers page in the settings window now, next to the
  rest, instead of a page in the main window. The workspace menu, an invite link, Workspace settings of a team
  workspace and Settings › Mentions open it there.
- **Team bot first in Settings › Mentions**: with nothing connected yet and a team server that has a bot, the page
  offers Use the team bot, with your own Slack app as the other choice. Team bot is only offered for a server that
  has one; an organisation admin of a server without one gets Set up a bot for it.

## [0.0.91] - 2026-12-12

### Added

- **Automations (beta)**: a project runs a prompt on its own, hourly, daily, on weekdays, weekly or by cron, and only tells you under Waiting for you when it found something or needs you. An optional check skips a run without a turn, a run missed while the Mac slept runs once on wake within its grace, and each automation keeps its run history (sidebar › Automations). Automations is in beta: switch it on in Settings › Labs first; off, the view is hidden and nothing runs on a schedule (#724).
- **Team bot in Settings › Mentions**: on a Mac signed in to a team server, choose the team's shared Slack bot
  instead of your own Slack app. Mentions and DMs to it run on your Relay with your channel-to-project map, and the
  answers and approval messages go back through the team server, which sees them in plain text. (#736)
- **One Relay bot for the whole team (team servers)**: an admin sets the team's Slack bot on the team server with
  `relay-server slack set`, and a mention or DM to it goes to the Relay of whoever wrote it, matched by their Slack
  email address. Someone without an account, or whose Relay isn't open, gets a reply in the thread saying so. The
  team server sees these messages in plaintext; the Mac side follows in a later release. (#734)
- **Setting up the team's Slack bot**: `relay-server slack manifest` prints the Slack app manifest for the team bot,
  to paste in Slack's Create New App › From an app manifest, and the relay-server guide walks through creating the
  app, setting its tokens and what the team server sees. (#735)

## [0.0.90] - 2026-12-11

### Added

- **Connect Slack (Settings › Mentions)**: Relay writes the manifest for your own Slack app, you create it in Slack and
  paste its two tokens (kept in the keychain), and Relay connects over Socket Mode, so no public URL is needed. The
  page shows whether it is connected and on which Mac, which vault project each Slack channel belongs to (the rest
  goes to General), and who besides you may ask Relay in Slack. Mentions and DMs reach Relay's log for now; answering
  them comes next. Mentions is in beta: switch it on in Settings › Labs first; off, the Mentions page is hidden and
  Relay does not connect to Slack (#722).
- **Ask Relay in Slack**: tag Relay in a mapped channel or send it a DM and it answers in the thread, in that
  channel's project (General asks which one first); a reply in the thread continues the same conversation. The
  conversation shows who asked where with a link back, you can steer it privately, and "Post answer to thread" decides
  whether its answer goes to Slack. Code work runs in a worker whose report and PR link land in the thread. People
  you trust run read-only without asking, everything else waits for your approval; anyone else is told who can ask (#723).
- **Approve from Slack**: when someone you trust asks Relay for something that needs your approval, Relay sends you a
  Slack DM with who asked where and the exact command, and Allow, Deny and Open in Relay; their thread says it waits
  for you. Slack can only allow starting a worker on a repo and that worker's edits and commands inside its own
  worktree: anything else shows only Open in Relay. Only your own clicks count, and whichever answers first (Relay,
  your phone or Slack) wins, after which the DM says where it was answered (#725).
- **Ask Relay on GitHub and in Linear (Settings › Mentions)**: switch on GitHub, Linear or both and Relay checks every
  2 minutes for mentions and review requests (GitHub) or mentions and issues assigned to you (Linear) on repos and
  teams mapped to a project. It answers with a comment as you, ending with "via Relay"; a later mention on the same
  issue continues the conversation, and each mention runs once. Only you and the usernames you list as trusted can ask;
  anyone else is ignored without a reply. Like Slack, it only runs with Mentions (beta) on in Settings › Labs (#726).

### Changed

- **Archive and Delete instead of Close**: a conversation's menu, the × on its row, middle-click and ⌘W now archive it
  (the same as Close did: it stops, and Reopen or the Archive view brings it back on the same session), and a red
  Delete takes it out of Relay for good, with Undo; once the Undo is gone, a Claude Code transcript goes to the Trash.
  The Archive view groups by Today, This week and Earlier, filters on a project, and reopens or deletes several ticked
  conversations at once. (#718)
- **A tidier conversation menu**: right-click on a conversation shows its title, project and agent on top, then the
  actions in groups with an icon each. The two phone items move into a Phone submenu with a tick on what is on, Move
  to workspace becomes a submenu with a tick on the current workspace, and a pinned conversation shows a tick in place
  of the pin. (#719)

## [0.0.89] - 2026-12-11

### Added

- **Newer speech models for dictation and meetings**: Cohere Transcribe 2, Qwen3-ASR 0.6B and 1.7B, and Granite Speech
  5 (English) in Settings › Voice. (#701)
- **Who said what in a recorded meeting**: the voices in the room, or of several people on a call, are told apart and
  written as Speaker 1, 2 and so on, and the summary may guess who is who (marked as a guess). In a 1:1 the transcript
  names the other person, as the live view does. Settings › Voice › Tell speakers apart, on by default; its 109 MB model
  comes with the meeting model. (#702)
- **A more accurate final transcript for meetings**: Settings › Voice › Meetings now has a Live model, used during the
  meeting, and a Final transcript model that transcribes the whole recording again after Stop, for example Parakeet V3
  live and Cohere Transcribe 2 for the transcript and summary. While it runs, the meeting shows which model and how far
  it is. "Same as live" (the default) keeps things as they were; if the final model is missing or fails, the live
  transcript is kept. (#705)
- **Live text while dictating in the composer** (Settings › Voice, off by default): with the new Nemotron Unified ASR
  model the words appear while you speak, and the text of the whole recording replaces them when you stop. (#702)

### Changed

- Dictation and meetings run every speech model on transcribe.cpp, on the GPU of a Mac with Apple silicon (Parakeet,
  Canary and Cohere ran on the processor before), and an Intel Mac now has every model, not only Whisper. A model
  downloaded before is downloaded once more in the new format; the old copy is removed on start, and the model you
  picked stays picked. (#701)
- **Settings › Voice, laid out again**: the three ways to dictate with their keys, then what dictation and meetings
  each use side by side (model, spoken language, Live text, telling speakers apart and the speaker model's state), then
  the models on this Mac as a table: what each is good for, its languages and size, which one is in use, filtered on
  the language you speak. Meetings can now have a spoken language of their own. (#704)

### Fixed

- A meeting note Relay makes has `context:` (the context of the project the meeting is about) and `date:` (the meeting's day) in its frontmatter, so the vault's views by context and by date find it. Without a matching project `context:` stays empty, so the gap shows in the note
- Two Relays open at once on one computer (a development build next to the app, or the app started twice) no longer
  undo each other's changes: a conversation renamed, removed or moved in one shows in the other, and stays after a
  restart. (#698)
- A conversation deleted from the archive stays deleted: the next start no longer puts it back in the sidebar under
  its first message. (#699)

## [0.0.88] - 2026-12-09

### Added

- **Open and stop background tasks on the phone**: tapping a subagent under a conversation opens what it is doing, its own transcript, with a back button; a running subagent or command gets a stop button. A subagent's transcript needs an updated relay-server, and is not shown yet for a conversation shared from the Mac. (#693)
- **See which account a conversation runs on**: the composer's "…" now starts with "Running on", the account its next message uses (with its address), also when auto-switch or a pin moved it.
- **Pick an account for a conversation on a server**: a conversation that runs on a work machine can now pin one of that machine's own logins from the "…", each with how much of its plan is left; before, only the limit rule was offered there. Needs a server whose logins Relay has read.

### Fixed

- **A phone reads only its own laptop's conversations on the server**: a transcript asked for by a phone now comes only from a conversation of the laptop it is linked to, in that laptop's working copy, never another laptop's or the server owner's own sessions. Needs the server updated. (#693)
- **The phone shows background tasks that started before you opened the conversation**: opening a conversation that runs on a server now lists the subagents and commands already running there, not only ones that start afterwards. Needs the server updated too. (#692)
- **Phone screenshots in the test harness work again**: the harness's phone views open conversations from the Chats tab and the New button the phone has now, instead of timing out. (#695)

## [0.0.87] - 2026-12-09

### Added

- Paste a screenshot into a meeting's notes: it is saved in the attachments folder, gets a notes line of its own with the time and shows as the picture. (#687)
- **Pin conversations to the top**: right-click a conversation or terminal session and choose Pin to top. Pinned ones sit in a Pinned group above the contexts, with their project next to the title; drag to reorder, or drag a conversation onto the group to pin it. Unpin puts it back under its project. (#686)
- **Account per conversation**: the composer's "…" picks the Claude account one conversation runs on and what it does at its limit (follow Settings, switch to the next account, or stay and wait), over Settings › Agents. The next message moves it there, and a chip shows when a conversation differs.

### Changed

- **A meeting in a collection opens its meeting view**: clicking a meeting in Meetings (table, board or calendar) opens prep, live and wrap-up, with Publish to Notion, instead of the bare note. The meeting view's "…" menu has Open note, and Open in Notion once it is published; a note published to Notion shows Open in Notion under its title.
- **A machine's RAM disk is 4 GiB, not 1**: the mirror's working copy on a Mac server (vault plus conversation transcripts) could fill the old 1 GiB disk and fail writes. `relay-server serve --ram-disk-size <GiB>` (1 to 64) sets another size. Syncthing's `.stversions` and `.stfolder` folders are no longer mirrored. (#685)

### Fixed

- **A server's RAM disk no longer fills up with subagent transcripts**: relay-server now moves finished subagent transcripts (nothing in them for an hour) off the RAM disk into a sealed, encrypted archive on disk, every 10 minutes and when the disk runs low. Archived subagent steps are not shown until restored. (#684)

## [0.0.86] - 2026-12-08

### Fixed

- **No more “other Claude session” bubbles**: the safety notice Claude Code adds after a subagent's report no longer shows in the conversation as a message you sent. (#682)
- **A question from a conversation on a server shows once**: a question or permission card from a conversation that runs on a server no longer shows twice on the Mac (once from the conversation's stream, once from the server's list). (#681)

## [0.0.85] - 2026-12-07

### Fixed

- **A subagent that was resumed shows as running again**: when Claude resumes a background subagent with SendMessage (after it stopped or hit an error), it now shows in the background tasks above the composer again, instead of staying hidden as ended while it works. (#679)
- **The phone shows the whole conversation after you continued it on the Mac**: opening a conversation on the phone, or coming back to the app with one open, now reads it again, so turns taken on the Mac in between show up instead of only after restarting the app. (#676)
- **Messages from other agents no longer show as your own words**: when Claude Code folds another agent's message (`<agent-message from=…>`), a task notification or a reminder into a message you sent during a turn, Relay now shows only what you typed. The agent's message gets its own folded line, "From agent …", which opens on a click, in the conversation and after a reload. (#677)
- **No more "Claude finished" pushes while Claude is still working**: a turn that ends with background tasks still running (a background command, a subagent, a monitor) no longer sends "Claude finished on <machine>" to the phone; the push comes when the last turn after those tasks ends. Needs the updated relay-server. (#678)

## [0.0.84] - 2026-12-07

### Added

- **A running turn says when it has gone quiet**: after 90 seconds without output (and no tool still running) the working line turns amber and says how long, so a stalled conversation no longer looks the same as a busy one. A conversation on a machine that stops answering says so on the same line instead of "is working" (#672)

### Fixed

- **Conversations on a machine switch Claude accounts too**: a machine with several claude.ai logins now runs a conversation on the active account (matched by email), with "Most room" and Switch accounts automatically working as on the Mac, also on a limit hit mid-conversation. Each login's transcripts stay sealed with the mirror. Add a login there with `CLAUDE_CONFIG_DIR=<folder> claude` (relay-server README, Several Claude logins). (#673)
- **Files Claude sends show in the conversation again**: when Claude Code could not also upload a file to claude.ai ("not on a project thread"), the file stayed hidden in the folded tool steps. Relay now shows it from disk as a thumbnail or file chip.
- **Conversations that lost their saved record come back under their project**: they used to be rebuilt as General conversations. Relay also logs problems saving its state to `ui-state.log` in its data folder. (#669)
- **Queue a message from the phone during a running turn**: Send stays while you type and the message waits its turn, as Enter does on the desktop; Stop shows only when the field is empty. (#670)

## [0.0.83] - 2026-12-06

### Added

- **Next meeting widget on Android**: a 2×2 home-screen widget shows the next meeting within a day: its time, "in N min" (or "now" while it runs) and the title, with Record, which opens Relay and starts the phone recording for that meeting, and a mic that opens Capture. It says "No more meetings today" when there is none, and keeps the last meeting with "Updated HH:MM" when your Mac has been offline for a while. The app updates it while it shows the Mac's day; "in N min" is worked out when the widget draws, redrawn at the meeting's start and every 5 minutes in the hour before it. When Relay is closed it learns of a new meeting only when you open it. (#668)
- **Reply to a finished turn from the notification**: Reply under "Claude finished" sends your answer as a new message to the conversation without opening the app; in the car Gemini dictates it. A conversation that no longer runs says to open Relay.
- **Relay in Android Auto**: a conversation's notification is a chat with Claude as the sender, so Android Auto lists it and Gemini reads out what Claude asked or answered; a question takes a spoken reply, and Mark as read clears it.
- **Phone notifications say what Claude asked or answered**: the push is sealed for your phone alone (Web Push encryption, RFC 8291), so ntfy only carries ciphertext, and the notification shows the conversation's name and the question or Claude's answer. The lock screen keeps the short line.
- **Now and Chats on the phone**: a bottom bar opens Now first: everything that waits on you across conversations, the longest waiting on top, how long each has waited, and a badge with the count. A permission has Deny and Allow right there, a question its options as buttons (or Answer… to open it), a plan opens to read. Under it, what is working. Chats is the conversation list as before. (#651)
- **While you were away, on the phone**: a conversation opened again after a while starts with a card saying how long you were away, a line on what happened (Claude Code's own summary of the turn when it sent one, else the start of its last message) and the steps it took, unfolded on demand.
- **Plans on the phone**: when Claude asks to leave plan mode, the plan shows as a numbered list with Change… and Approve plan.
- **Answer from the phone's notification**: a notification for a permission request has Deny and Allow buttons (Allow asks for your unlock first), a question has its options as buttons or a Reply field, and the answer goes to the conversation without opening Relay. The notification then says Allowed, Denied or why it failed. Needs relay-server updated too. (#652)
- **Share to Relay from your Android phone**: Relay appears in the share sheet for text, pictures, PDFs and mails. A "Shared to Relay" screen previews what you shared, offers asks that fit it (estimate the change, draft a reply, shape a ticket, save as thread; describe a picture; summarize a file), and starts a new conversation or adds to one in your list, with your own words and the model pick. Files go into the vault on the server under `Attachments/Shared` (20 MB at most) and the message names their paths, so Claude can read them. Needs relay-server from this version for files; text works with any. (#653)
- **Capture on the phone**: a round mic in the middle of the bottom bar opens a sheet that starts dictating at once. The words land in a box you can also type in (pause and resume the mic), photos come from the camera or the gallery, and Send to picks Start agent, Vault inbox, Reminder or Ticket. Photos go into the vault on the server under `Attachments/Shared`. Start agent opens a new conversation with your words; the other three start an agent with an instruction (save as an Inbox note, add a reminder with the date you said, shape a ticket), since the phone can't write to the vault or run `relay` actions itself yet. No project picker yet: the phone doesn't know your projects. Needs relay-server from #653 for photos. (#654)
- **Home-screen widgets on Android**: "Needs you" (2×2) shows how many cards wait on you and how many agents are working; a tap opens Now, or the conversation itself when exactly one card waits. "Capture" (2×1) opens the Capture sheet with dictation already running. The counts follow the app, each push and a refresh about every 30 minutes without opening Relay, and the widget says when it last updated. Dark mode follows the phone. (#656)
- **Phone: catch-up after a restart, quick reply, swipe, direct share**: the "While you were away" card now also shows after the app was closed (the last 50 conversations you left are remembered). When Claude Code has a guess at your next message, it shows as a chip above the composer that fills the field. A permission card on Now swipes right to Allow and left to Deny (the buttons stay). The Capture sheet's Camera button has a camera icon. The Android share sheet's first row offers New conversation and the 3 conversations you left most recently; picking one opens Shared to Relay with Where already set. (#657)
- **Work and PR review on the phone**: a Work tab shows the Mac's board pipelines, one project at a time: how many tickets are up next, building, in review and done, what needs a person (ignore the ticket, answer it, approve a plan, try a failed run again), each agent with its progress and step, PRs ready to review and what is up next, with Pause and Resume. A PR opens a review screen with the pipeline's own summary in plain words, CI, security and Relay's checks, the diff file by file, Claude's notes, Ask for a change (dictated or typed, it reaches the ticket's agent as review feedback) and Approve and merge, which is only there when every check is green and asks for confirmation first; otherwise it opens the PR on GitHub. Now lists the PRs waiting for review. The Mac must be open for the buttons to work. (#659)
- **Record a meeting on your Android phone**: a Record a meeting card on Now (and a link in the Capture sheet) records with the microphone, also with the screen off, and shows the time, how loud it is, Mark (a moment, with a label if you like) and Note (a typed line). On Stop the recording goes to your Mac in the background, which transcribes it and writes the meeting note and summary like an uploaded recording, with your marks and notes in the note. If your Mac is offline it waits and goes when it is back. There is no live transcript on the phone. (#661)
- **Today on the phone**: a Today tab shows the Mac's day: a strip from yesterday to three days ahead, the meetings (an ended one with "note ready · N next steps", the next one with its briefing points and Prep with Claude), the reminders due with a checkbox, and Fill from my day, which starts the Mac's Time from sessions as a conversation to review (nothing is booked from the phone). Tap an ended meeting to wrap it up: pick a reminder or ticket for each next step and a follow-up mail draft, then Do N actions; the Mac runs them and the phone shows what each came to. Now has a card for the next meeting. The Mac publishes the day to your server while Relay is open and says "Mac offline · updated HH:MM" with its buttons off when it is not. Record on the next meeting's card starts the phone recording for it. Booking time from a wrap-up and a booked-versus-target bar are not there yet. (#666)

## [0.0.82] - 2026-12-06

### Added

- **Close a conversation from the phone**: a long press on a conversation in the phone's list offers Close. It leaves the list with an Undo bar for a few seconds, then stops (its session and transcript stay). One shared from your Mac closes on the Mac too, with the Mac’s own undo, and is no longer shared. (#643)
- **Archive of closed conversations**: right-click a project or General › All closed conversations… opens every conversation you closed, newest first, with a search. Reopen puts one back in the sidebar; Delete takes it out of Relay for good (with Undo), its transcript stays on disk. Before, only the last 8 per project could be reopened. (#641)
- **Voice in the phone's composer**: a mic button next to Send dictates with Android's own speech recognition, the words coming into the field as you speak, after what you typed. Tap again to stop; the first tap asks for the microphone.

### Changed

- **Usage counts your work machines too**: the Usage view now adds the Claude tokens and cost of your conversations running on a work machine to this Mac's, per model, per conversation and in the totals. A conversation that moved between the Mac and a machine counts each message once. A machine that is offline, or runs an older relay-server, adds nothing until it answers. (#649)

### Fixed

- **Phone notifications while the laptop has the conversation open**: a question or a finished turn pushed to no device as long as any device followed the conversation, so a laptop left open silenced a locked phone. Now only the device that follows it goes without.
- **Subagents and background work on the phone**: a conversation lists its running subagents and background commands above the composer (what each is, how far, how long), and counts as Working in the list while one still runs after the turn ended.
- **Links in the phone's conversations**: tapping a web or mail link did nothing. It now opens in the phone's browser or mail app.
- **A long question on the phone**: a question whose text was longer than the card ran out of it, under the composer, and its options and Submit could not be reached. The question now scrolls with its options, the card keeps Skip and Submit in view. (#648)

## [0.0.81] - 2026-12-06

### Fixed

- **A card on the phone can always be answered**: a question or permission the phone listed for a conversation it had not opened yet failed with "no such card" on Submit. Answering now follows the conversation first and writes the answer to it. A card answered on the laptop (or cancelled) also closes on the phone once the conversation moves on, instead of staying behind.
- **Long answers in the phone's question card**: the option rows keep their height instead of squeezing into each other, and the options scroll inside the card while the question and Submit stay in view.
- **A card answered on the phone closes on the laptop**: a permission or question answered on the phone (or cancelled) stayed on the Mac, and touching it there failed. The conversation's next line now closes the card, as it does on the server.

### Added

- **Phone notifications through UnifiedPush**: Relay on the phone registers with ntfy as a UnifiedPush distributor (Machine and settings › Notifications › Turn on notifications) and tells relay-server its endpoint, which then pushes "Claude is waiting" and "Claude finished" to the phone itself: Relay's own notification, a tap opens the conversation. Without ntfy installed the topic link stays as before.
- **The phone's machine sheet: addresses, pair again, notifications**: the phone can reach its machine on several addresses (the pairing line from Add phone now carries all of them), shows each labelled with the one in use, and lets you add or remove one without pairing again. Pair again (scan or paste) works while paired, and Turn on notifications opens the ntfy app on this phone's topic.

## [0.0.80] - 2026-12-06

### Added

- **Several addresses per machine**: a work machine can have a LAN and a Tailscale address (Settings › Machines › Add address). Each is labelled from the address itself, Relay tries the one that worked last first and falls back to the others (1.5 s per try), the row says which one is in use ("via LAN"), and shared vaults on that machine follow. A machine with one address behaves as before.
- **The phone's new design**: the list has Needs you (Deny / Allow right in the list, a question opens), Running and Earlier, a search by title and a New button; a conversation has a docked permission card, a model and effort pill, an auto-growing field, photos and a card of the files it changed; a question shows its options as rows, one at a time; the new-conversation sheet says where it runs (the Mac comes later). When the Mac is offline the phone says you can read along, and the field is off.
- **Share with phone in one tap**: right-click a conversation and pick Share with phone (or Stop sharing with phone), whichever Claude account it runs on. While it is shared, the title bar's menu has Stop sharing. It does what `/share-phone` does, which keeps working (#629).

### Fixed

- **This Mac as a machine keeps running after an update**: updating Relay on a Mac that runs conversations for other Macs could leave its server stopped until you switched it off and on. Switching it on now also shows Running once the server is up, instead of Stopped (#631).
- **The phone copes with a machine that does not answer**: at a cold start without a connection it shows "Can't reach your machine" with a Try again button instead of spinning forever, and keeps showing the last list with an offline notice once it has one. The "vault locked" line stays when the conversations do not load, and errors on the phone are red text instead of a grey code block.
- **A conversation opens at the bottom on the phone, and follows**: it opens at its latest message once the history is in, follows what streams in while you are at the bottom, and stays put once you scroll up. It is the desktop's stick-to-bottom, now one shared hook.
- **The phone's list shows what waits on you in every conversation**: relay-server now tracks the open permission cards and running turns of all conversations, so "Needs you" and "Working" show for conversations you have not opened on the phone yet.
- **No raw keys as titles on the phone**: a card whose conversation is not in the list is titled by the first thing said in it, else "Conversation".
- **The phone marks conversations that run on your Mac**: "On your Mac" on the row and in the header, and when the Mac does not answer, a readable "Mac is offline" notice instead of a bare error.

## [0.0.79] - 2026-12-05

### Fixed

- **A subagent's report no longer shows as a message of yours**: when a subagent handed its report back during a turn, the report appeared in the conversation as if you had typed it, wrapped in notes meant for the agent. It stays out now, as it already did after reopening the conversation (#627).
- **Files Claude sends show in the conversation**: when Claude hands you a file, Relay no longer reports "not delivered".
  A picture shows as a thumbnail, any other file as a chip, with the caption; a click opens it, Option-click shows it in Finder (#625).
- **Attachments stay with their conversation**: an image or file waiting in the composer no longer shows up in another conversation when you switch before sending. It waits where you attached it, like the text you typed (#626).

## [0.0.78] - 2026-12-02

### Added

- **Fold a project in the sidebar**: hovering a project turns its icon into a chevron, a click on it hides or shows the project's conversations. Folded, the project's row carries the count of what waits in its pipeline. (#603)
- **Sign in with Notion**: connect any Notion workspace you're a member of without a workspace owner: create your own
  OAuth connection in Notion with the redirect URI shown in Settings › Integrations › Notion, paste its client ID and
  secret, then Sign in with Notion and pick the pages Relay may use. Relay renews the token when Notion asks (#623).

## [0.0.77] - 2026-11-30

### Added

- **Notion**: connect a Notion workspace under Settings › Integrations › Notion with an internal integration's token.
  Relay only reads, and only the pages shared with that integration; agents search and read them with
  `relay notion.search` and `relay notion.read` (#609).
- **A project's Notion page**: link a vault project to a Notion page or database under Settings › Projects, and
  agents read that page with `relay notion.read project=<project>` (#610).
- **Publish a meeting to Notion**: once a wrap-up is accepted, a meeting whose project is linked to a Notion page or
  database gets _Publish to Notion_: the summary with its next steps becomes a new page there, and the button then
  opens it. Agents can do the same with `relay notion.publish`, which asks first. The integration now needs Notion's
  _Insert content_ capability too (#612).
- **Meeting prep reads Notion**: when a meeting's project is linked to a Notion page, its prep reads that page for the
  briefing's goal and what happened since last time (#613).
- **Several Notion workspaces**: add one integration token per workspace under Settings › Integrations › Notion. A
  project's link remembers its workspace, and agents pick one with `workspace=`; without it they use the first (#614).
- **Where meetings go in Notion**: Settings › Integrations › Notion › Meetings sends every meeting to one page or
  database, such as a shared Meetings database. A database row also gets the meeting's date, a relation to the
  project's Notion page and the attendees, each picked from the database's fields automatically or chosen by hand (#615).
- **Find a Notion page by name**: the Notion pickers in Settings › Projects and Notion › Meetings get a search box, so a
  page older than a workspace's 100 most recently edited ones can be linked too (#617).
- **Update in Notion**: a published meeting gets _Update in Notion_ next to _Open in Notion_, which replaces the page's
  content with the summary as it is now, instead of a second page after an edit (#618).
- **Prep reads the team's meetings**: with a Meetings database set, a meeting's prep also lists the team's meetings
  about the client in Notion, colleagues' included, and reads the latest ones for what happened since last time.
  Agents get the same list with `relay notion.meetings project=<project>` (#619).
- Builds tab: every build row has a bar with a segment per step (green done, orange running, red failed, grey waiting or
  not run), a running build says which step it is at, and a click opens the list of steps with their durations, the
  steps that wait on others and those that run side by side. A failed step is boxed, the steps after it say they did
  not run. The button at the bottom opens the run in Buddy or Cloud Console; the row itself no longer does. A running
  build is read every 5 seconds while the tab is open (#611).

### Changed

- Links to the Google Cloud console open in the Google account the gcloud login uses, not the browser's first one
  (#611).

## [0.0.76] - 2026-11-30

### Fixed

- A conversation you just closed no longer shows up again under General for a minute or two while Relay reads it for
  the vault: Relay's own background Claude jobs are no longer listed as terminal sessions (#605).
- Quitting Relay, or its restart after an update, no longer crashes once you have used dictation or transcribed a
  meeting, so the next start no longer reports that Relay quit unexpectedly (#607).

### Added

- Cloud Build: a vault project links several GCP projects and locations (staging and production, other regions), and
  Settings › Projects offers the ones its Terraform points at (the `google` provider's project, each
  `google_cloudbuild_trigger`'s location, every `*.tfvars` as an environment), only those the gcloud login sees. The
  Builds tab shows each trigger with its project and location; `relay cloudbuild.builds` takes `gcp_project=` and
  `location=` to pick one (#604).

## [0.0.75] - 2026-11-30

### Added

- **Claude Code plugins in Settings**: Agents › Claude Code › Plugins lists what is installed (switch on or off, update, remove), what the marketplaces offer (filter, install for you or for this vault) and the marketplaces themselves (add, update, remove), without the terminal. Typing `/plugin` in a Claude Code conversation opens it, and open conversations pick up a change right away. A plugin's own MCP servers no longer show under Plugins › Run by Claude Code. (#599)
- **A plugin's MCP server on its row**: in Agents › Claude Code › Plugins, a plugin that brings an MCP server shows whether it is connected, needs a sign-in or failed, with the Sign in, Reconnect or Switch off button right there. (#601)

### Removed

- A project's overview (an empty conversation in a project) no longer shows work-state's "Left off" paragraph under its name: it grew to a wall of text that repeated what the cards below show. "Last worked on" stays. (#600)

### Changed

- The prompts Relay writes for you (meeting prep and notes, mail replies and tickets, PR reviews, time booking, Aikido fixes) are in English now instead of Dutch; replies still follow the language of the mail or meeting (#598).

## [0.0.74] - 2026-11-28

### Added

- **Aikido, Buddy and Cloud Build in the `relay` command**: agents and you in a terminal can read them with `relay aikido.status`, `aikido.repos`, `aikido.match`, `aikido.groups`, `aikido.issues`, `buddy.pipelines` and `cloudbuild.builds`, to see why a project's Security or Builds tab shows what it shows. Read-only, they run without asking, go through the same checks as the app, and never print a token or client secret. (#595)

### Fixed

- **Aikido's Security tab** shows for a project as soon as its GitHub repos are found in Aikido, also when reading the issues fails: the tab then says why, shows the repos that did answer, and tries again after half a minute or when you open it (before, any failure hid the tab for five minutes). Repo URLs in other shapes (ssh, without https, with more after the repo) now match too, and Save in Settings › Integrations › Aikido says which projects matched. (#593)
- **The drawer no longer squeezes the conversation**: a drawer dragged wide leaves the conversation 420 px, and in a window under 1120 px it lies over the conversation instead of taking a column. In a narrow conversation the composer's pickers wrap with the mic and send button kept in view, the pipeline bar wraps, and the project home shows one column with its rows cut short instead of spilling out. (#594)

## [0.0.73] - 2026-11-28

### Added

- **A project home**: a new, empty conversation in a vault project shows a small overview above the composer instead of a blank column: the project's "Left off" line and when you last worked on it, then a card each for what waits on you, your tickets (in progress first, with a link to the board) and failed or running builds with the open PRs. A row opens the conversation, ticket, or the Builds or PRs tab. It goes away with your first message, and a card with nothing to show is left out. (#589)

- **The project panel has tabs**: the right drawer of a project conversation now carries a strip of tabs in its header (Pull requests, Builds, Git, Files, Terminal), the open one with its name, each with a dot when it needs you. Builds is new: Buddy pipelines and Cloud Build triggers of the project in one list. A tab's icon also shows in the title bar, before the buttons, while it needs you (a build that runs or failed, a review waiting on you, a PR sent back with changes requested): at most three, red first, then blue, then orange; a click opens the panel on it. (#588)

- **Google Cloud Build** (Settings › Integrations › CI/CD), read-only: link a vault project to a Google Cloud project in Settings › Projects and its title bar shows a Cloud Build button. The dot is the worst status of its triggers, the menu lists each trigger with its last build (branch, commit, when), a click opens the build's log in the Google Cloud console. It uses your `gcloud auth login`, no token is stored in Relay. (#587)
- **Aikido Security** (Settings › Integrations › Security), read-only: connect with an Aikido API client (scopes `repositories:read` and `issues:read`, kept in the keychain), and a vault project's GitHub repos (Settings › Projects) that Aikido scans are found by their URL, with nothing to link (GitHub repos only). The project panel gets a Security tab that lists the open issue groups worst first, filtered per repo, with where they are and how to fix them; "Fix met Claude" starts a conversation that fixes exactly that finding on its own branch, runs the repo's checks and opens a PR, and the footer's "Fix kritieke en hoge" does that for a repo's critical and high issues, with a menu for only critical, quick wins (≤ 30 min by Aikido's estimate), dependency updates or everything, one conversation per repo. A critical or high issue you have not seen yet puts the Security icon in the title bar in red, and the project home shows a Security · Aikido card with the three worst. (#590)

### Changed

- **A project's title bar has two buttons on the right**: a More menu (resume in terminal, Remote Control, show in graph, the pipeline's conversation) and the project panel, whose dot is the most urgent of its tabs. The Buddy and Cloud Build buttons, and the PRs, Git, Files and Terminal buttons, moved into the panel's tabs. (#588)
- **Settings › Integrations has a CI/CD group**: Buddy moved there from Other, next to Cloud Build. (#587)

### Fixed

- **Settings › Integrations › Buddy, Cloud Build and GitHub**: the help text, the fields and the buttons no longer sit on top of each other; they get the same spacing as Productive's and Mail's pages. (#590)

## [0.0.72] - 2026-11-27

### Added

- **Search in Settings**: a field on top of the page list (⌘F, Ctrl+F on Windows) that finds a setting by its label, its hint or its section. Results show the page and section; Return or a click opens the page, scrolls to the setting, rings it for a moment and marks the words you typed. Esc clears the field (#583)
- **Keep vault changes automatically** (Settings › General, off by default): what Relay's Claude runs write to the vault comes into the Changes feed already kept, under Reviewed, instead of waiting for Keep one entry at a time (#574)
- **A project's board is picked in one place: Settings › Projects › General**. A Board section with the tracker (only the ones set up under Integrations), its project and the board, the ones named like the project first. Picking a board links it at once, Unlink drops it, and the project list shows which tracker a project uses. Changing the board of a project whose pipeline is on switches the pipeline off until you check its columns (#571)

### Changed

- **Settings › Projects** regrouped: General keeps identity, board and repositories, each saying where it is stored (this Mac or the vault). Base branch and PRs into moved to Pipeline next to the checks as Branches & checks, the ticket flow reads left to right on one line, and the daily website-icon lookup sits in a menu on the list's icon button (#581)

- **Settings › Agents has a bar on top: "New conversations use [agent] on [where]"**, the default agent and where new conversations run (that moved here from General; the "on" part shows when you have a machine of your own). An agent's General tab starts with its Version (with Changelog and Update, as in Updates) and Program, then Accounts, with how much of each plan is left when known, and a link to its MCP servers. **Every MCP server is now on Plugins**, in two sections: Run by Relay (your plugins) and Run by Claude Code (the servers Claude Code runs, with Sign in, Reconnect and so on, and an Import button per server that replaces Import from Claude Code) (#580)
- **Settings regrouped into pages in four groups**: General now holds only how Relay looks, with new pages Vault (vault folder, other folders, the files Relay reads, git backup, "Workspace folder" is now "Vault folder"), Automation (the switches for what Relay does on its own, Pause all pipelines is now Run pipelines there and gone from a project's Pipeline tab), Privacy & access (macOS permissions, which only offer System Settings where something is missing, and what agents may do with Reminders and Knowledge workspaces) and Labs (Files, and Mail's archive, delete and Inbox/Other, which moved out of Mail's integration page). Long hints are shortened, with the detail behind an info button (#578)
- **Settings › Integrations is a list and a page, like Projects and Agents**: the integrations in four groups (Boards, Code, Mail and calendar, Other) with a status line each, the picked one's settings on the right. Each page ends with Agent access, a one-line summary of what agents may do with it and a link to Privacy & access, and Disconnect (with a box to also delete its token, passwords or iCal addresses from the keychain; Connect brings it back). The on/off switch in the list is gone, the sidebar's shown items are in General. "Boards per vault project" is gone, it only pointed to Projects. (#582)
- **What agents may do with your tools is one table** in Settings › Privacy & access: a row per tool (Reminders, Knowledge workspaces, Mail, Calendar, each board) with a summary like "3 run · 1 ask first", its switch, and its actions when you unfold it. Tools that are not connected are dimmed. (#582)
- **Settings › Shortcuts owns every key, Voice and Updates are tidier**. Shortcuts has a filter, two columns on a wide window, Workspaces 1 to 9 and the rest of Today folded until you open them, and the dictation keys next to the others. Voice shows each dictation key read-only with a link to Shortcuts, lists the speech model in use first, and puts Language and Meetings side by side. Updates calls the agents "Agent programs", has Update all, and shows an agent that is not installed with a link to Agents (#577)
- Settings › Agents has the layout of Settings › Projects: your agents on the left (on, then off), the picked agent's settings on the right with tabs (General, and for Claude Code MCP servers and Skills). Its header switches it on or off and makes it the default. Where new conversations run and agent access to Knowledge workspaces moved to Settings › General (#572)

### Removed

- The other places that linked a board to a project: the board list in Integrations, Vault project in the board's menu and the board picker on a pull request in Today. The board's menu and Today's Link a board now open Settings › Projects on that project (#571)

### Fixed

- **A subagent shows once in a conversation again**: the background tasks list above the composer no longer repeats the subagents the agents list already shows. A running subagent stops from its row in the agents list instead (hover icon)
- In dark mode the stop button of a running conversation shows a dark icon on its light circle, instead of a white one that was almost invisible. (#575)
- Productive statuses for a project (the `statuses` action agents use to move a ticket) always answered "this project has no workflow": the project was read without its workflow included, so Productive left the workflow's id out
- Clicking another project in the sidebar while a project's board is open now shows that project's board. Before, the
  title bar named the new project but the board kept showing the previous project's tickets. (#570)

## [0.0.71] - 2026-11-27

### Added

- A board pipeline can pick up only the tickets assigned to you (Settings › Projects › Pipeline, Only tickets assigned to me); tickets assigned to someone else or to nobody stay in the column. Trello and Linear cards now know when they are yours too, as Productive and GitHub Projects already did (#558)
- **`/btw` side questions**: type `/btw <question>` in a Claude conversation to ask something about it without interrupting Claude. The answer shows in a small card above the composer, also while Claude is working, and is not added to the conversation. Ask again to follow up; × or Esc closes the card (#559)
- Continue a Claude Code conversation on claude.ai or the Claude phone app: right-click it in the sidebar and pick Continue on phone. A phone icon in the title bar shows it is on, with the link to open or copy and Stop; what you type on the phone shows up in the conversation. (#562)
- Settings › Agents lists the skills Claude Code has in your vault, from you, the project or a plugin, and ⌘K gets "Reload skills and plugins" to pick up a skill or plugin you just added without starting a new conversation (#564).
- **MCP servers in Settings › Agents › Claude Code**: the servers Claude has in the vault with their state (connected, failed with its error, needs sign-in, starting, off). Sign in to one that needs it (the page opens in your browser; a claude.ai connector is connected on claude.ai), reconnect a failed one, or switch one off or on. New conversations pick up the change; running ones keep the servers they have (#565)
- Claude Code now suggests your next message after a turn: it shows grey in the empty message field, and Tab or the right arrow takes it. Claude Code's own setting `promptSuggestionEnabled` turns it off. (#566)
- **Where each Claude conversation stands**: after each turn Claude Code writes a one-line status, which shows in small text under the conversation's title in the sidebar. When the turn ended on something only you can do (a question, a choice), the conversation gets the blue dot until you answer. Not kept over a restart; the next turn writes it again (#561)
- Background tasks in a Claude conversation: what Claude has running (commands, subagents) is listed above the message box with its state and time, a command shows its output on a click and a hover icon stops it, and the list folds away under its header line; while Claude works, the line shows what it is doing now. (#563)

### Changed

- A board pipeline's Mark done is now **Ignore**, and it can be undone: the pipeline leaves an ignored ticket alone wherever it is on the board (no pick-up, no moves, no PR follow-up, its agent stops if it runs) and no longer moves it to the merged column. The ignored tickets are listed under Up next in the pipeline's strip, each with **Unignore**, which hands it back to the pipeline from where it was. The pipeline's conversation does both too (`ignore`, `unignore`), also for a ticket still waiting in the pick column. An ignored ticket a person moves to a done column leaves the list (#568)
- Each conversation keeps its own Artifact drawer: switching to another conversation and back opens the same artifact again, in the view you picked (This Mac or claude.ai), and a drawer you closed stays closed. The agents column comes back the same way; the terminal, Git and files drawers still follow the open conversation (#567)

## [0.0.70] - 2026-11-26

### Added

- **Claude's artifacts in the conversation**: a page, dashboard, deck or design that Claude Code publishes to claude.ai with its Artifact tool shows as a card where it was made, with its name, kind and version. Open shows it in the new Artifact drawer: from the file Claude wrote, on this Mac (instant, no sign-in), or live on claude.ai as others see it, signed in to claude.ai once. A republish reloads it, the conversation's other artifacts are a pick away, and a claude.ai artifact link in a message opens there too instead of in the browser (#553)
- Claude Code's Artifact tools are on in Claude conversations, so Claude can publish, read and update pages, dashboards and designs on claude.ai, read and restore older versions, and keep its data. A page Claude opens for you, or publishes asking to open it (a new design, a dashboard), shows in the Artifact drawer. A comment sent to Claude on an artifact the conversation watches starts a turn there that answers it on its thread, with a note that Claude started it itself (#554)

### Removed

- The Design drawer and its per-project link, and the relay-design tools (`design_read`, `design_prompt`, `design_snapshot`, `design_create`): Claude Code's Artifact tools and the Artifact drawer replace them. Claude Design as a separate product closes 14 Dec 2026 (#554)

## [0.0.69] - 2026-11-26

### Fixed

- Relay opened on a blank window when a pipeline had nothing waiting on you: the stage strip read the first Needs you ticket while drawing

## [0.0.68] - 2026-11-26

### Added

- Mark a pipeline ticket done: from its card in the pipeline's conversation, or by telling the conversation ("#322 is done"). Its agent stops if it runs, the pipeline drops it for good (not picked up, landed or resumed again, its PR no longer followed) and the ticket goes to the merged column when the pipeline has one

### Changed

- A pipeline's controls moved from the title bar to the stage strip's bar: how many agents run, the board link, Start over, and the state pill, which now is also the Pause/Resume button

### Fixed

- The Needs you lane of the stage strip no longer squeezes its rows when there are many: each keeps its height and the strip scrolls

## [0.0.67] - 2026-11-26

### Added

- A pipeline's conversation shows a stage strip under its title bar: a 40px bar with what is building, in review and up next and a crab per running agent, which opens (and stays open or closed per pipeline) into the tickets with their step, branch, PRs and whether their CI passed. What needs you is a short list there; clicking it scrolls the conversation to a card with the question and its options, the plan to approve, the failed run to try again or the ticket a person moved on, which is where you answer. The title bar now says whether the pipeline runs, is paused or is holding, and why (#546)

### Changed

- Clicking a project in the sidebar opens its board (Productive, Trello, Linear, Jira, whatever it is linked to), and the board button is gone from the title bar. Projects without a linked board still open their latest conversation; the heading in the board's title bar takes you back to it (#543)

### Removed

- The Notes drawer is gone from the project title bar and the quick-ask tool list, nobody used it. Notes you wrote there stay where they are: the ones in the Inbox are still Inbox notes, and older ones stay in the vault's .relay/notes folder (#544)

### Fixed

- The board pipeline never moves a ticket back from where a person moved it on the board: a run that ends, a merged or closed PR, or review comments leave a ticket a person put in a later or done column where it is, and review comments no longer start its agent behind their back. The pipeline's conversation says so; Build with agent or the pick column starts the agent again, with the held review comments (#545)

## [0.0.66] - 2026-11-25

### Changed

- The Board pipeline panel is gone, the pipeline's conversation does its work. Its title bar has Pause and Resume next to the board button (the tooltip says whether the pipeline runs, is paused or is paused with all pipelines), Pause all pipelines moved to Settings › Projects › Pipeline, and stopping agents or taking a ticket over is asked of the conversation. The title bar's pipeline button still opens the conversation from the project's other conversations and its board (#541)

## [0.0.65] - 2026-11-25

### Added

- Each board pipeline has its own conversation, on top of its project in the sidebar with a count of what waits on you. After every pass in which something changed it tells you which tickets wait on you (the agent's question and its options), which are stuck and why, what Relay did by itself and what runs, each with a link to the ticket and to its agent's conversation. Answer there and it acts on the ticket you name, through the same steps as the panel: answer, approve or change a plan, try again, take over, pause, or make a new ticket. It never acts on what a ticket says, only in a turn you started, taking over, stopping agents and new tickets ask you on a card first, and it cannot merge. The title bar's pipeline button opens this conversation, and from inside it the panel. Start over gives a fresh conversation with the pipeline as it is now (#539)
- A push or PR that failed on something passing is tried once more, and an agent of the pipeline that ended its turn without a report is asked for one, before its ticket goes to a person (#539)

### Changed

- The conversations of a pipeline's agents are no longer rows in the sidebar: open one from a link in the pipeline's conversation, the workers view or search (#539)

### Fixed

- The pipeline panel shows each ticket where it is on the board, not where its agent last left it: a ticket a person moved on (reviewed, pushed, merged) says so with its column and offers no answer, which would have started the agent on finished work. A ticket a person took to the review column gets its PR followed (found on the agent's branch), and one moved to merged or done leaves the panel (#538)

## [0.0.64] - 2026-11-24

### Fixed

- The context meter of a new conversation shows the model's real window from the start, not 200k until its first turn ends (a long first turn, like a plan and its build, showed 200k throughout): Relay remembers the window each model reported (#536)

## [0.0.63] - 2026-11-24

### Fixed

- Comments Relay posts on a Productive task (an agent's PR summary, or one you write) show their markdown as formatting: bold, code, lists and links instead of raw `**` and backticks (#534)

## [0.0.62] - 2026-11-24

### Fixed

- Closing "A recording from … was never transcribed" no longer brings it back on the next view: the close button asks once, then Discard throws the recording away for good. A meeting recorded by mistake can be removed with Delete meeting in the Meeting view's "…" menu: its note, transcript and audio go to the workspace's trash (#531).
- Settings › Projects: picking a checkout by hand for a second repo no longer clears the one picked for the first; each repo keeps its own (#532).

## [0.0.61] - 2026-11-24

### Added

- A panel per board pipeline, from the pipeline button in a project's title bar (also on its board) or from a pipeline worker's page: every ticket it works on with where it is on the board, its agent's state and for how long, the branch, the PR links and what the agent asks, the tickets waiting in the pick column, plus whether the pipeline runs, how many agents run against its maximum and why it holds (plan used up, runs without a PR). Pause stops new tickets, picking tickets up again and feeding review comments back, while ended runs still land on the board and merges are still followed. Pause and stop agents also stops the running ones after a confirmation, Take over stops one agent after a confirmation and sends its ticket to a person, and one switch pauses every pipeline at once. (#523)
- Answer what the board pipeline hands to a person right in its panel: a question (or one of the answers the agent offers), a plan to approve, a failed run or one without a PR to try again, and tickets the pipeline sent back before an agent started. The answer goes on the ticket as a comment and the ticket goes again: its agent picks it up at once when there is room, else the ticket waits in the pick column (a paused or full pipeline), and a hand-picked pipeline continues it with Build with agent. (#528)

### Changed

- A board pipeline PR follows the repo's own PR template when it has one (.github/, the root or docs/, or .github/PULL_REQUEST_TEMPLATE/): the agent fills in every section, n/a with the reason where it cannot, and Relay adds the ticket, the other repos, the checks, the review notes and the decisions after it. Without a template the description is as before. (#525)

### Fixed

- A board pipeline ticket whose description changed, or that got answers in its comments (with the agent's question they answer), before it went back to its agent (moved back to the pick column, or review comments on its PR) is now reviewed against the ticket as it reads then, answers included, not as it read at the start: the review no longer sends work back as off-ticket for following the new text. Relay's other comments on the ticket are left out. (#522)
- A board pipeline worker over several repos is pushed again when a protected branch moved only in a repo it did not change (someone pulled a merge there while it ran). The moved branch stays in its report. One in a repo it changed, or with a tip the remote does not have, still holds the push. (#526)

## [0.0.60] - 2026-11-24

### Added

- A meeting button in the title bar, next to New conversation, and Record a Meeting Now in the Conversation menu, start a recording from any view. While one runs the button shows a red dot and opens its meeting. You can rename the meeting while it records, in the title of its Meeting view; the new name is used for the transcript, the note and the summary. While it records, the menu bar icon shows a red dot and the meeting on top of its menu, with Open meeting and Stop recording (#512)
- A Calendar layout for the Meetings and Threads collections, next to Table and Board: a month or a week, each note on the day of its `date:`, filters applied as in the table. Notes without a date are listed under the grid. (#433)

### Changed

- The board pipeline has a branch to start from and a separate branch the PRs go to, so work can start from main and go to staging. Left empty, the PRs go to the branch the work started from, as before. The repo rows in its settings keep a long repo name and path on one line, the full path in the tooltip. (#520)
- Settings › Projects is a list of projects with the picked one beside it, in two tabs: General (name and icon, the repos with their checkout on this Mac and whether agents may change them, the branches) and Pipeline (the switch, the ticket flow as steps, how the agent builds, the review). Search and filter the list on Pipeline on or Needs setup. The settings window opens larger, 1280×800. (#524)

### Fixed

- Cmd-V outside a field pastes into the composer on the Mac too: the Edit menu took the key before Relay saw it. (#521)

## [0.0.59] - 2026-11-23

### Changed

- The board pipeline builds in every repo of its project: a ticket that needs the backend and the frontend gets a worktree of each, on one branch, and a PR in each repo the agent changed, with the checks of that repo. Settings › Projects lists the project's repos found on this Mac, each with its own checks and a switch to keep agents out of it; the single checkout is now an optional extra. A ticket moves on once all its PRs are merged, and goes to a person when a repo it changed got no PR. (#517)
- Pasting with Cmd-V (Ctrl-V on Windows) in a conversation while the composer is not focused now pastes into the composer, as typing already did. (#518)

## [0.0.58] - 2026-11-21

### Added

- Antigravity as an agent: conversations run on Google's Antigravity CLI (`agy`) with the login it has, next to Claude Code, Codex, OpenCode and Pi. Edits and commands ask on a card first, a conversation continues in the terminal, and the Usage view shows the plan and the tokens of the conversations Relay ran. Switch it on in Settings › Agents. It runs in the main vault only, and Antigravity does not report how much of the plan is left. (#513)

### Changed

- Codex asks less: a command that needs more than its sandbox (the network, a folder outside the vault) is now weighed by Codex's own reviewer instead of put on a card. Settings › Agents › Codex › Approvals brings the cards back. In a workspace every approval still reaches you. (#513)

## [0.0.57] - 2026-11-21

### Added

- Claude in Chrome in Relay's conversations: when it is on by default for the account (`/chrome` › Enabled by default, `claudeInChromeDefaultEnabled`), a conversation gets the browser tools like the terminal does. Not in a shared vault, where the browser's logins are yours, and not on a work machine. (#514)
- Upload recording on a meeting: pick an audio file recorded elsewhere (phone, Zoom or Teams download, voice memo) and Relay transcribes and summarises it as if it had recorded it. The transcript names its one voice Speaker. (#511)
- Mark as unread in a conversation's menu in the sidebar: the conversation turns bold again and shows under Agents waiting on you in Today until you open it. On an unread one the item reads Mark as read. (#510)

## [0.0.56] - 2026-11-17

### Added

- Relay for Intel Macs, next to the one for Apple silicon, and it updates itself like that one. Dictation there has Whisper only: Parakeet and the other ONNX models have no build of their runtime for Intel Macs. (#507)
- Start working on a card, or Start conversation in its ticket window, now also tells the agent to work in a git worktree on the team's branch (`fix/417-decimal-quantities`, `feat/…` unless the card says bug or fix), to reuse that branch when it exists, to start the PR title with the ticket number and to put the ticket link in the PR body. A project with several repos asks which one first. (#506)
- When a PR of yours that is not a draft is linked to a card that is in progress, Relay moves the card to the PR open column of the project's pipeline settings, once per PR. Nothing moves without that column set. (#506)
- `relay://ticket?provider=productive&id=<task id>` opens that ticket in Relay, with Start conversation one click away. Work never starts from the link itself. (#506)
- Agents in a conversation can carry a Productive ticket through the flow: look a ticket up by its number, list the statuses it can move to, move it, assign it, edit its title and description, add subtasks and mark what blocks what. Each change asks first. Comments an agent posts are now hidden from the client by default on client projects. (#503)

### Changed

- "The account with the most room" (Settings › Agents › New conversations use) now weighs what is left of an account's limits against the time until they reset, instead of taking the least used one. An account with 20% left shortly before its reset goes first, since that room is lost otherwise, and one that would run out long before its reset goes last. The tightest of the session and weekly limits decides (#509).

## [0.0.55] - 2026-11-16

### Added

- A meeting that starts while nothing records gets a small window at the top right, "Meeting started, not recording", with Skip and Record. It stays above every app and next to a full-screen call until one of the two is clicked, the meeting ends, or a recording starts some other way. A notification would vanish after a few seconds and is hidden while the screen is shared. (#501)
- A worker now logs its decisions as it goes (what it chose, why, where the evidence is, how it turned out). The trail shows on its page, and a board pipeline's PR description lists it under Decisions. (#450)
- A turn Claude Code refuses because it is not signed in shows a card with a Sign in button instead of "Not logged in · Please run /login": the button starts Claude Code's own login for the account that conversation runs on and opens the sign-in page in your browser. A conversation on a work machine says to sign in on that machine. (#499)

### Fixed

- A subagent's commands and messages no longer show up in the conversation while it runs, mixed in with Claude's own steps. They stay in the agents column and on the subagent's page, as they already did after reopening the conversation (#500).

## [0.0.54] - 2026-11-15

### Added

- Settings › Agents › "New conversations use" has a choice "The account with the most room": with several Claude accounts, each new conversation starts on the signed-in account whose plan limits are least used for its model. A conversation stays on the account it started on, so nothing is read again on another account. Switching automatically still moves it when that account runs out (#495).
- A machine's mirror can sync every 5, 15, 30 or 60 minutes instead of all the time: How often it syncs, on the machine's page under Mirror this Mac. With an interval a change reaches the other side up to that much later; changing a mirror setting or settling held deletions syncs at once (#496).

### Fixed

- The mirror no longer rewrites its record of the last sync after a round that changed nothing. With a mirror on, that wrote the whole record to disk every few seconds, megabytes for a large vault (#496).

## [0.0.53] - 2026-11-13

### Added

- The workspace menu at the bottom left groups the workspaces by where they live: On this Mac, each machine of your own with the encrypted workspaces it keeps, another server's encrypted workspaces under its address, and each organisation under its name. Who can read them shows once on the group (Only you, Encrypted, "<name> can read"), each row says your role in a shared workspace or its note count, and ⌃1 to ⌃9 follow the menu's order (#492).

- An organisation has a name, kept on its server, so every Mac shows the same one: on Organisations and servers (its title and square, the list, "<name> can read"), and on its workspaces' pages. An organisation admin names it in place on Overview, or when connecting under Add a server, and `relay-server team <email> --name "<name>"` sets it on the box. A name is one line of visible text: characters that hide or reorder text are refused. Before you log in, Join and the connect step show the server's address and certificate first, and Check this server asks it the name it gives itself ("calls itself …", and a warning when another organisation you are in has that name). Relay contacts the server only on that click. A server without a name shows its address as before (#491).

- Add a server on Organisations and servers: first what the server is for (a machine of your own, a server for an organisation, or one someone else runs), side by side with who can read it, then its steps. A machine of your own with Docker (Linux, Unraid or a Mac) is set up with Docker Compose, like an organisation server: the commands fetch `compose.yml`, pin this Relay's version in `.env` and pair with `docker compose exec`, and a machine's update command sets the new version there. A second Mac can still be a machine with the Relay app. An organisation server gets its requirements, who does what, the commands for the box with your values filled in (also to copy as text for whoever runs it), and the link to log in. Setting one up stays in the list until it is connected. Join takes any line in one field and says what it is before anything happens: an organisation's invite or sign-in link, an invite to an encrypted workspace, or a pairing line. A folded table under each field explains why it does not connect. This Mac and each machine have a page there with what Settings › Machines and Workspaces showed. Settings › Machines and Workspaces are gone, where conversations run and the agents' access to knowledge workspaces moved to Settings › Agents, and an invite link that opens Relay goes to Join (#490).

- Organisations and servers, a page in the main window, opened from the bottom of the workspace menu (Organisations and servers…, Add a server…) or from a row under the pages in Settings. It lists this Mac, your machines and your organisations. An organisation has Overview (people, invites and workspaces at a glance, the sign-in link, and what is still to set up), People (accounts, open invites with New link, which withdraws one and makes a fresh link with the same roles, and Invite people: several addresses with an organisation role and a role per workspace in one go), Workspaces (every workspace with its admins and your role, New workspace… with the choice of history explained), Sign-in (invite links, Google or Microsoft Entra, with the steps in the provider's console) and Server (update, back up and restore, as commands for whoever runs the box). A member sees Overview and Workspaces. Team workspaces show "<server> can read" in ochre. Settings › Organisation and the team servers in Settings › Workspaces moved there (#489).

- Teams on a trusted server: `relay-server team you@example.com` sets up a team server, where an account is an email address and a device logs in with an invite link or the organisation's Google or Microsoft Entra sign-in. The server keeps each workspace's key and reads it, so Relay marks those workspaces "Server reads along". Settings › Workspaces lists each team server's workspaces with Sync here…, makes one (also without history: no names on changes) and invites an address as admin, member or reader. A reader's Mac only pulls and its pages open read-only, and the server refuses its writes. Settings › Organisation lets an organisation admin turn accounts off (their devices are out at once), make organisation admins and set the sign-in. A personal server works as before (#475).
- Conversations can search the team workspaces without history this Mac syncs with `relay knowledge.search query=…`, also from a conversation fenced to another workspace. It returns passages only: the note's path, the workspace, the matching line and a score, at most 20, never an author or a time and never your own vault, and only for a conversation the Relay app runs. Settings › Workspaces › Agent access can make it ask or switch it off (#475).
- Relay installs on Windows x64 with `Relay_<version>_x64-setup.exe`: for the current user without admin rights, with `relay://` links, `relay` in cmd and PowerShell, and an uninstall that removes it all. Relay on Windows updates itself like on the Mac. The installer is built on a Windows machine with `scripts/release-windows.ps1` and added to a release by `scripts/release.sh`, not built in GitHub Actions. It is not code-signed yet, so Windows shows a SmartScreen warning when it is opened: More info, then Run anyway (#479)
- Relay compiles for Windows, and every PR is checked on macOS and Windows. It does not work on Windows yet: conversations and the `relay` command report that local sockets are not supported, and the login PATH, the `.claude` link of a vault, Whisper and this computer as a work machine are missing there (#451)
- A new vault and a new team workspace start with an `AGENTS.md` next to `CLAUDE.md`, so Codex and OpenCode load the same rules as Claude Code (it points at `CLAUDE.md` and `System/rules/`, nothing is copied). Checking a vault reports a missing `AGENTS.md` and repairs it on request, an existing vault never gets one unasked (#452).
- Conversations and the `relay` command run on Windows: local sockets are named pipes open to the user only, `relay` from an agent is traced to its conversation as on macOS, agents, plugins and their children run in a Job Object that ends them together, and the PATH is read from Windows' stored PATH (#454)
- Secrets (integration tokens, plugin secrets, mail passwords, calendar addresses) are kept in Credential Manager on Windows. On the Mac they stay in the keychain as before (#457)
- Vaults on Windows: `.claude` links to `System/` as a directory junction (no admin rights needed), a workspace round there leaves out files whose names Windows cannot hold and lists them on the workspace's page in Settings › Workspaces with the case clashes every computer skips, and the vault check lists Git Bash, jq and Python 3 when the vault's hooks or project index need them and they are missing (#458)
- On Windows, Relay has the normal title bar, a sidebar in the theme's colour that follows light and dark, Ctrl where macOS has ⌘ in every shortcut and its label (Settings › Shortcuts included), toasts for a finished turn or a waiting card, and a `relay://` link or a second start goes to the window that is already open (#459)
- A recipe to run relay-server for a team on a Linux box with Docker: `deploy/relay-server/compose.yml` on the published image with a healthcheck (`relay-server health`), `backup.sh` to back up and restore the server with its certificate, so paired Macs keep trusting it on a new box, and a guide in `docs/relay-server.md` from opening the port to the first pairing, updates and what the server keeps (#467).
- On Windows, recording a meeting takes the microphone and what the computer plays, transcribes it with the ONNX models and keeps the audio as .wav. A microphone switched off in Windows' privacy settings is said before the recording starts, and Settings › Permissions shows it (#470)
- On Windows, Whisper works for dictation and meetings, on the processor: download it in Settings › Voice like on the Mac (#471)
- On Windows, dictating into any app works: the shortcut records wherever the cursor is, the text is pasted with Ctrl+V into the window that was in front, and the clipboard is put back after. Its keys there are Ctrl+Space in Relay, Ctrl+Shift+Space for a new conversation, Ctrl+Alt+Space to paste and Ctrl+Alt+N for quick capture, changeable in Settings › Shortcuts. A microphone switched off in Windows' privacy settings is said in the pill and the composer (#472)
- On Windows, the Design drawer works: Google's sign-in popup opens and closes by itself, and an agent's snapshot of the drawer comes back as a picture (#473)
- A Windows PC can be a work machine: Settings › Machines › This Mac as a machine registers a scheduled task that runs Relay's server at logon, and relay-server itself builds and runs on Windows, updates by starting the new version (one server at a time) and keeps its working copy on disk in a folder only the user may open, since Windows has no RAM disk (#474)

### Changed

- Settings has its own Workspaces and Organisation tabs. Workspaces lists every workspace of this Mac with its server and role, and opens a page per workspace with its folder, members, invites, sync and Leave. Organisation shows only for an organisation admin of a team server. Machines keeps pairing, updates, the mirror, GitHub and the repos. An invite link and the workspace switcher open Workspaces (#480)
- Codex runs in team workspaces and other vault folders next to Claude Code. Relay declines a Codex permission request for a path outside the workspace (or into another vault, Relay's data or Claude's config) before it becomes a card, and keeps Codex in its sandbox and asking there. OpenCode and Pi stay in the main vault. (#456)
- Codex in a team workspace can no longer change `.claude`, `CLAUDE.md`, `AGENTS.md` or its own config there without asking, and starts without the MCP servers, plugins and apps of your own Codex config. A workspace needs Codex 0.163 or newer. (#468)
- Codex in a team workspace no longer reads your files outside it: only the workspace, the system's and Homebrew's programs, git's own config and the temp folder. A workspace's `.codex` and `.agents` no longer sync, what synced before stays where it is. (#469)

### Fixed

- Vaults and workspaces on Windows: Claude Code's fence was written in a path form Claude Code never matches there, and a vault folder with `\` in its path (every Windows path) was refused on save. The fence now uses the `/c/Users/...` form Claude Code compares against, a vault on a drive letter is accepted, and one on a network share is refused (#478)
- Workspaces on Windows: Relay's guard for Codex read paths the macOS way, so a path with `\`, a drive letter, another case or `%USERPROFILE%` got past it or a workspace's own files were refused, and its system programs were the Mac's. A workspace's policy is now found however its folder is written, and Codex's permission profile there reads Windows' folders and git's config under the profile folder (#476, #477)
- The Pi agent was only declared as a dependency of the macOS build, so a build for any other system failed on it (#451)

## [0.0.52] - 2026-11-11

### Changed

- With **Switch accounts automatically** on, a conversation refused for its usage limit now moves to the next account with room and goes on right away, instead of waiting for the next message (#487). The orchestrator and its workers move too: a worker no longer reports as ended without a report.
- Usage shows the limits of every account of an agent, with the one in use marked, instead of only that one (#487).

### Fixed

- The first message after a conversation moved to another account (or restarted for an effort switch) no longer fails with "broker: no socket": the old process's broker removed the new one's socket on its way out (#487).
- A subagent that ran in the foreground no longer shows as running, with its clock ticking, for 15 minutes after it handed back (#486).

## [0.0.51] - 2026-11-11

### Fixed

- A conversation no longer loses its transcript when two Claude accounts share one transcript folder (a symlinked `projects` in the account's config folder): continuing it emptied the file, and the next message answered "No conversation found". A transcript that moves between accounts is now written through a temp file, so it is the old one or the new one, never a half.

## [0.0.50] - 2026-11-10

### Added

- GitHub Projects as a board: pick one of your own or your organizations' projects per vault project, its Status field makes the columns. Drag a card to change its status, New task adds a draft item, a click opens the issue or pull request on GitHub. Set it up with a token under Settings › Integrations › GitHub Projects (#483).

## [0.0.49] - 2026-11-08

### Added

- Views inside a page can be edited and inserted: a cell of a page's base table writes that note's property (the block's text stays the same), a base grouped by a property shows as a board whose cards move between lanes, / → View inserts a table of the page's meetings, and new projects from the starter vault's template come with one.
- Views inside a page: an Obsidian base, as a fenced `base` block or an embedded `![[x.base]]`, shows in the page as a table of the notes it lists, with `this` as the page it is in, so a project page can list its own meetings and Obsidian shows the same view. A base that uses more than Relay reads (formulas, other view types, functions outside the subset) shows Open in Obsidian instead.
- Type `/meeting Kickoff` (or any note type with a home in the type registry) in a page to make that note from its template in its home, with the page's project as `about:` and today's date, link it where you typed and open it (Back returns to the page); one Undo takes the link out and moves the note to the trash, and a title that names an existing note of that type links it instead.
- Note types live in one registry, `.relay/types.json` in the vault: each type's fields, required keys, home, template and collection columns. Tidy, Collections, new notes and the Properties panel read it (a field with a fixed list of values, like a project's `status`, gets a select that marks a value outside the list), Relay writes it out as the Claude rule `System/rules/vault/types.md`, and the starter vault's hook checks notes against it.
- A typed page has a header made from its type: the type, where it belongs (Context › Project), and the type's fields, each with its editor. A link field only offers notes of its type (`with:` people, `about:` projects and contexts) and can create a missing one, like a new person in the context's People folder; an empty `context:` or `about:` shows as a slot to fill, and "Add property" offers the type's missing fields first. The right rail groups backlinks by relation, like "Meetings about this project".
- A page can carry an emoji icon and a cover picture, saved as `icon:` and `cover:` in its frontmatter. Hover the header for Add icon and Add cover; the cover is copied into the attachments folder and shown as a banner above the title. The note's own icon wins over its project's icon, and a cover whose file is gone just isn't shown.
- The Pages tree shows a page's icon in place of the file glyph, and a project row the emoji of its project note when it has one (else its project icon). Changing the icon in the page header updates the row right away. (#427)
- The Meetings collection has a Calendar layout next to Table and Board: a month (Monday first) or a week, each meeting on its `date:` day with its stage, a click opens it, and the meetings without a date listed under the grid. Filters and the context apply as in the table, and a saved view keeps Calendar. Threads get it too. The collections' "today" is now the local date, so just after midnight a meeting of yesterday counts as over.

### Changed

- A note always opens as a page in the middle, wherever you click it: a [[link]] in a conversation, a tool call's file, the Files drawer, a meeting's note, a scratch note's related notes, Usage, ⌘-click in the editor, ⌘↵ in ⌘K and a note made with `/meeting`. The page's bar shows "← the conversation" you came from, and that button, ⌘[ or Esc goes back to it where you were scrolled, with its drawer open again. Pages work with Experimental › Files off too (the switch only hides the Pages tab), a link to a note that doesn't exist says so instead of opening an empty page, and the page's More menu has Open in default app.
- The Vault check is one list instead of the Health and Garden tabs: every finding sits under its kind (health first), each group with its count, its action and its first three paths, and Tidy structure, Ask Claude and Move to trash share one dry run sheet. Orphans are now called Unlinked notes, so they no longer read like the rules for missing folders.
- The Pages tab shows a vault by type: contexts, their projects, and per project or context its notes in a group per type, with the typed notes of no context under No context and the notes without a `type:` under Unsorted, newest first, with Tidy. Folders hide behind Show files at the bottom (kept per workspace; an admin's). New page on a project or context asks for the type and puts the note in the type's home with `about:` set, and a note dropped onto a project gets `about:` without moving.
- Relay stays responsive when many notes change at once, like after a git pull or a long Claude run: the notes list and the related notes are refreshed once per burst instead of once per note, and the note list is read off the main thread. (#415)
- Less CPU and no UI stalls while a terminal conversation is open: the list of running sessions is read at most every 2.5 seconds instead of with every poll, and the polls for questions, subagents, the sidebar and sending a message no longer run on the UI thread. The vault is scanned once per refresh instead of once per project, and `claude --version` is not run again for every message. (#414)

### Fixed

- Productive subtasks show on the board and in the ticket window: a parent card counts its done subtasks (1/3), the ticket window lists them under the description (a row opens the subtask) and a subtask links back to its parent. The board's task list leaves subtasks out, as Productive's own board does, and the ticket never asked for them
- A meeting note from a recording gets its people, `context:` and `about:` filled from the vault: attendee emails are matched to Person notes, a company note's `domain:` is the fallback, and what stays unknown is named instead of asked when nobody is there to answer.
- Back to the notes in a meeting's Wrap-up no longer blanks the window when nothing was recorded: the transcript panel rendered in a loop until React gave up. The mail composer's recipient fields had the same loop waiting for them.

### Removed

- The read-only note panel in the right drawer: notes open as pages instead.
- The one-time move of old scratch notes from `.relay/notes` into the Inbox is gone: the Inbox and a project's notes drawer no longer scan for them or show the move banner. Notes still left in `.relay/notes` stay on disk but Relay no longer shows them. (#426)

## [0.0.48] - 2026-11-05

### Added

- Tables in a page are a real grid, also with the cursor outside them: no pipes or `---` row, a bold header, columns aligned as the markdown says (`:--`, `:-:`, `--:`), a wide table scrolling inside itself. Click a cell and type: the columns are re-padded as you go, a `|` is stored as `\|`, Tab / ⇧Tab / Enter / the arrows move between cells, Backspace never takes a pipe, ⌘A selects the cell first. Hover a table for the row and column menus (insert, move, delete, align); `/table` makes a 3-column table with the cursor in its first header cell; pasting tab-separated data from Sheets, Excel or Numbers makes a table or fills cells from the cursor. The file stays a plain markdown table. (#407)
- Recent in Pages: hover a note and click × (or press Delete on it) to take it off the list, and Clear on the header empties it. The note itself is untouched, it comes back only when a conversation reads or writes it again, and the list stays as you left it after a restart (#406)

### Changed

- Pages: under every context and every project one "Collections" folder (closed until you open it, remembered) replaces the "linked here" divider and the separate Collections rows, so nothing shows twice. A context lists Meetings, Documents, People, Projects and Threads, a project Meetings, Documents, Threads and People, each with its count, the newest four and Show all, which opens the collection filtered on that context or project. A context's saved views are in its folder (#406)

### Fixed

- A page's Changes panel scrolls again when a run's changes are longer than the panel: the open entry was squeezed to the panel's height and its lower diffs were cut off (#405)

## [0.0.47] - 2026-11-04

### Added

- Vault check › Garden tab: where your notes are decaying, each with a count and an action. Notes outside their home (Tidy structure), meetings without a project (pick one per row, it writes `about:`), broken links (open at the link), orphans, unused attachments (Move to trash, one Undo) and notes without a type (Ask Claude to fix properties, in Changes with Undo). Nothing runs on its own; bulk actions show a dry run first
- Collections: Meetings, Documents, People, Projects and Threads of a context as a table or a board (Pages › Collections under a context). Filter by a property or a date range, sort, group by; click a cell to edit a property (a project link opens a list of projects) and drag a card on a board to set its property: only that note's frontmatter changes, the rest of the file stays as it was. A meeting's stage is worked out from its text, so that board only opens cards. Save view keeps it in `.relay/views/` on this Mac and it comes back under Saved views. "Show all" under a project's linked Meetings, Documents, Threads or People now opens the collection filtered on that project (#398)
- An Inbox for notes without a place: ⌃⌥⌘N from any app (or the menu bar icon's Quick capture) opens a small window with a text field and a mic, and Save to Inbox writes `Inbox/<date time>.md` in your vault (the key is changeable in Settings › Shortcuts; ⌘⇧N is Finder's and the browsers', so it is not the default). The Pages tab has an Inbox row with its count; the Inbox lists the notes, and File with Claude proposes per note a title, type, folder and links, with Accept, Edit (the folder as a path picker, the type's home marked), Skip and Accept all. Nothing moves until you accept; an accepted note moves with its links, and each filing is an "Inbox filing" entry in Changes with Undo. A project's scratch notes are now Inbox notes with `about:` set; the ones from before (in Relay's own folder) show a dry run and move on one click, with one Undo (#397).
- A Changes feed for everything Relay's own Claude runs write to your notes: the pill in the page bar (with the number still to review) opens a panel with one entry per run (a conversation's capture on close or idle, or a page action), its one-line reason, the notes it touched and a diff per note with Keep and Undo, or Keep all and Undo all; kept entries collapse under Reviewed and stay 30 days on this Mac only. Undo puts a note back only while it is as the run left it; a note you edited since shows the merge of your edit and the undo (or, when you changed the same lines, is left alone) and nothing is overwritten. Ask Claude in the page bar became a menu, also on a selection: Summarise into a section, Extract next steps to reminders, Link mentions, Fix properties, Split into notes, each running in the background with its result in the feed. A meeting's prep (its briefing), a wrap-up's Accept, a decision added to a project note and a follow-up mark show in the same feed, each with Undo. The page bar's More menu holds Add to conversation, Reveal in Finder and Copy path. (#396)
- ⌘K is now the palette: it also lists your conversations (matched on title and project name, the project on the right) and commands in one Commands group: New conversation here, Today, a project's terminal, notes, design, git, files, agents and workers, Settings and each of its pages, Check for updates. A command named exactly comes first, the list stops at 8 rows, and Enter with nothing selected still sends a quick question. Text of 6 or more words, or ending in `?`, lists nothing (unless a filter pill is set) and Enter asks it. (#401)
- ⌘K (and ⌘O) also searches your notes: by name and by content, with the matching line marked and its place, narrowed by `type:`, `in:` and `#tag` (each becomes a pill), ↵ opens, ⌘↵ opens beside the chat, ⇥ searches another workspace. Pin notes from their menu to show them under Favourites above Recent, make a note from any of the vault's templates (New from template on a folder or project, or as a ⌘K action; a meeting goes to its home with `about:` set), open Today's note from Pages or Today, sort a folder by last changed; unfolded folders and sorts are remembered. (#393)
- A project's page in Pages shows what points at it, without moving or writing anything: under its folder a thin "linked here" divider with Meetings, Documents, Threads and People (built from `about:`, `context:` and `with:` of notes elsewhere in the vault, the newest four with Show all), and under the page's body a read-only "From links" with its meetings, documents, people, open reminders and conversations. A note about two projects shows in both (#386).
- The workspace check finds notes that sit outside the folder their type goes in (meetings, transcripts, daily notes and threads loose in `Calendar/`) and offers Tidy structure: a dry run says how many notes move and how many links change, and Apply moves them all as one run with one Undo. Only an admin can do it in a shared workspace (#385).
- Pages are written without seeing markdown: headings, bold, links, lists, to-dos, quotes and callouts show only as they look, also on the line you are on, and the arrow keys and Backspace step over the hidden `##`, `**` and `](…)`. Typing `## `, `**bold**`, `- ` or `[] ` still works and the file holds exactly that markdown. Select text for a toolbar (bold, italic, strikethrough, code, link, Turn into) or press ⌘B, ⌘I, ⇧⌘X, ⌘E; ⌘K on selected text makes it a link (without a selection it is still the palette), and a link's address changes in a small popover. Backspace at the start of a heading, list item, to-do or quote makes it plain text. "Show markdown" in the page menu (⇧⌘M, Settings › Shortcuts) shows the raw text again and is remembered. The meeting notes behave the same. (#402)
- Files inside a page: paste a screenshot, or drop or pick (`/` → File) files, and they are copied to `Attachments/<year>` and embedded by name (25 MB max per file). Pictures, PDFs, audio and `![[Note#Heading]]` sections show in place, a picture's width handle writes `|<width>`, and renaming an attachment rewrites the embeds that point to it. (#391)
- A page has a right rail you can fold (the button next to its folder path; kept per workspace): the outline of its headings (a click jumps there, the heading in view is marked), the notes that link to it with the line around each link (a click opens that note at that line), unlinked mentions of its name or aliases with a Link button that turns the words into a `[[link]]`, related notes, and the conversations that read or wrote it this week. The folder path above a page is now the note's real folder, with an `about:` chip when it has one.
- Point a conversation at a note: type `@` and a name in the message field and pick the note, it becomes a chip and the message carries its absolute path for the agent to read (Claude and Codex alike). "Add to conversation" in a page's menu and ⌥↵ in ⌘K put the chip in the open conversation of the note's project, or a new one. A note of another workspace than the conversation's says "Switch workspace to add this note". (#395)

### Changed

- New meeting notes go into `Calendar/Meetings/<year>/` and link their project in `about:` when the title names one. A recording's transcript is saved as a note next to its meeting (`….transcript.md`, linked to the meeting note) and its audio goes to `Attachments/<year>/` (or Obsidian's attachment folder). A vault can choose other folders under `homes` in `.relay/config.json`. Existing notes stay where they are and are still found (#384).

## [0.0.46] - 2026-11-04

### Added

- Today is built around your meetings: the day as a strip of hours with each meeting's stage (planned, briefed, live, wrapped, followed up), how much of the working day is free, a card above the queue for the next meeting (with its briefing and Join when it starts within 30 minutes, the recording while you record), and one row for the meetings of the last three days that still need their summary. Press M to open the next or running meeting (#379).
- The briefing of a meeting has a fixed shape (goal, people, what is left from last time, mail threads, my points) that Prep writes in the meeting's language and the Meeting view draws as blocks: a thread opens in Mail, my points can be typed in, and prepping again keeps your points and the steps you ticked (#378).
- After a meeting is wrapped up you can draft a follow-up mail from its summary: Claude writes a short recap with the next steps, addressed to everyone invited, which you edit and save as a draft in your mail account. Relay never sends it; the meeting note records that it was drafted (#377).
- A meeting has a Wrap-up step: after Stop (or from the stepper) Claude drafts the summary from your notes, the transcript and the briefing, in the vault's shape (summary, bullets, Next Steps). You edit or regenerate it, route each of your next steps to a reminder or a ticket, add a decision to the project's note with one click, and Accept writes it into the meeting note (#376).
- A meeting has its own view, opened from Today, the recording bar, Cmd-K or a `relay://meeting` link: its briefing, a notes editor that stamps every line with the time (⌘1 marks an action, ⌘2 a decision, ⌘3 a question) saved into the meeting note, the live transcript next to it with a click to quote a line, and a language pick for the transcription (#363).
- A meeting note remembers which calendar event it belongs to (`event:` in its frontmatter), so renaming the event
  no longer loses its note and briefing (#362).

### Changed

- The notes graph moved from the Brain view into Pages: Graph at the top of the Pages tab draws the notes of the workspace you're in, a click opens the note as a page, and the conversation glow and "Show in graph" on a conversation still light up what it read and wrote (#381).
- Fictional data in tests, fixtures and examples: the repository is public, so names of real clients, companies and colleagues are gone from fixtures, mocks, comments and this changelog (#380).
- The vault's meeting notes have one shape: Summary with bullets and **Next Steps**, no separate Decisions, Actions and Open sections. Recording a meeting no longer opens a conversation to write the note; the draft is in the meeting's Wrap-up (#376).

### Removed

- The Brain view and its sidebar item are gone, Pages covers browsing and searching the vault (#381).
- The Commonwealth integration is gone: no Commonwealth page in Settings › Integrations, and a conversation about a project no longer gets that project's team brain or its read tools without a card. A Commonwealth plugin you installed in Claude Code yourself still loads like any other plugin (#382).
- Meetings are no longer items in Today's queue, and the folded "earlier" meetings are gone: the strip shows the whole day. The Today count no longer counts a meeting about to start (#379).

### Fixed

- A recorded meeting is transcribed in one language: the note's `language:`, else the language set in Settings, else
  the one it hears in the first minute. Dutch meetings no longer come out with English or Spanish fragments, and the
  language is written into the meeting note (#362).
- A kept recording you retry after a restart keeps its meeting, so the summary starts like after any recording (#362).

## [0.0.45] - 2026-11-04

### Added

- A meeting is transcribed while you record it: the transcript grows live in Today's big pane (opened when you press
  Record, or by clicking the recording bar), and after Stop only the last few seconds are left to do (#360).
- Record a meeting that is not in your calendar: "Record a meeting now" on top of Today starts recording at once,
  and the transcript and meeting note follow as for any recorded meeting (#358).

### Changed

- A track that hardly said anything (the Mac's in a meeting in the room, a notification or two) is left out of the
  transcript and the audio (#360).
- Transcribing a recorded meeting is several times faster: the speech model hears up to 25 seconds at a time instead
  of every short stretch on its own (a 2-hour meeting went from about 1,200 model calls to about 330) (#359).

## [0.0.44] - 2026-11-02

### Added

- Buddy pipelines in a project's title bar: link a Buddy project to a vault project (Settings › Projects) and a button
  shows the worst status of its pipelines, with each pipeline's last run in its menu; a click opens it in Buddy. Set up
  in Settings › Integrations › Buddy with a region and a personal access token. Read-only: the backend only lets GET
  through on workspaces, projects, pipelines and executions, whatever the token allows (#356).

### Fixed

- A zoomed image taller than the window now starts at the top and scrolls, a smaller one stays centred (#354).

## [0.0.43] - 2026-10-30

### Added

- `relay://meeting?do=prep|record|note&uid=…&start=…` (from Keel's calendar): Relay finds the meeting by `uid@start`, or
  takes it as the link describes it, and offers Prepare, Record or Make the note in a toast. The link never starts a
  conversation or the microphone by itself.
- Move a conversation to another workspace from its right-click menu: it continues there as a general conversation,
  with its transcript. Refused while it runs or waits on a card, runs on a work machine or is shared with the phone,
  when it is not Claude Code, and when it read mail and the target is a team workspace.
- Check workspace… (workspace menu, and the Folders heading in Pages) lists what a workspace lacks for Claude to work
  in it: files of the starter, a context's note or rule, its table in work-state, notes that name another context,
  project cards without `status` or `last`, rules for a folder that is gone, rows without a note. Repair (an admin's,
  in a shared workspace) writes what is missing and never overwrites a file. New context now also writes the
  context's rule.
- A command's output: click a Bash step open and what it printed shows under the command, live and in older
  conversations (Claude Code).
- A meeting recording that failed to transcribe is offered again in Waiting for you after a restart, with the time it
  started, and a hint to keep the laptop open while it transcribes.
- Today shows the meetings that already ended: "1 earlier" on top of the queue folds them open, dimmed, with when
  they ended. A click opens the meeting's note item while it is in the queue.

### Changed

- **A meeting's briefing is written into its note in the vault**: Prepare has Claude put the briefing under `## Briefing` in the meeting's note (`YYYY-MM-DD Title`, made if it isn't there yet), and opening the meeting under Today shows that section, with Edit (saved back into the note, ⌘↵), Open the note and Open the conversation. Prepare still opens the earlier conversation instead of starting a second one, and the meeting note made after the meeting keeps the briefing. Before, the briefing only lived in Relay (the conversation's answer, or what you rewrote under Today)

### Fixed

- Transcribing a meeting no longer hangs for good when the Mac went to sleep meanwhile: a stretch the speech model
  does not answer for is tried once more with the model reloaded, then marked as untranscribed in the transcript.
- A note deleted or moved in a shared workspace stays gone: once it had been a shared document, its old file on the
  relay-server came back on every Mac within a minute or two, and a moved folder kept its old copy.

## [0.0.42] - 2026-10-29

### Added

- Pages tab: add a context or a project from a right-click menu, without Obsidian. New context sits on the Folders heading,
  New project on a context's heading (also on the Chats tab). A project gets its note from the vault's template of
  the type picked and a row in work-state. A project's menu sets its state (Active, Blocked, Quiet, Paused), starts a
  conversation, opens its note, and deletes it with Undo. A context without projects shows with New project under it.

### Fixed

- **A member who updated late can join the member list**: a member of a team workspace whose Relay updated after the workspace got its member list was never on it, so Make admin failed with "not on this workspace's member list" and Remove couldn't work either. Members now shows such a member as Not on the list, and an admin adds it with Add to list, on the same proof as the upgrade used

## [0.0.41] - 2026-10-29

### Added

- **Make a member an admin of a workspace**: an admin sees Make admin / Make member next to each member under Members, a signed entry in the member list that the server's role follows. A workspace's role badge and the Members list read the member list now, so an admin whom another admin's upgrade to 0.0.40 added as a member no longer shows Admin while the documents switch stays out of reach
- **Move or copy a project from the Pages tab**: right-click a project there for the same Move to / Copy to workspace
  as on the Chats tab.

### Changed

- **Pages tab keeps the vault's own files apart**: CLAUDE.md, AGENTS.md and the `System`, `scripts`, `Resources/Meta` and `Resources/Templates` folders no longer sit between your notes. An admin of the workspace (always, in your own vault) finds them folded under System at the bottom and in the search; a member of a shared workspace doesn't see them in the tab, and the note counts leave them out
- **The vault keeps up with conversations you never close**: a conversation that sits for 30 minutes after a turn is read for the vault too, not only one you close, and a conversation already read is read again only when something new was said. What gets written is held to decisions and their reason, where a project stands and dated follow-ups, without the steps or detail, and a conversation is asked to update its project note itself when it settles something (#336)
- **Usage is back next to the workspace**: the gauge sits beside the workspace in the sidebar's footer again, with its dot when a limit gets close, instead of inside the workspace menu. A click opens a summary above it: each agent's plan limits with when they reset, and the tokens and cost today and this week. View details opens the Usage view (#334)

### Fixed

- **Workspaces stay apart**: switching workspace puts away the page, conversation or project board that belongs to the one you left, and the note in the drawer, and opens what was open in the new one, else Today. Coming back opens it again. A page names its own workspace in its bar, not the one the sidebar shows
- **Editing a shared page together is live again**: moving the cursor on a shared page closed the workspace's live connection, so the other members never saw your cursor and your edits reached them only at the next 10 s round. Cursors now show, and a file saved in a team workspace goes out at once; with relay-server updated too, the other members' Relay fetches it at once instead of within 10 s (#337)
- **Settings › Machines reads clearer**: a machine's workspaces sit in its own row now, under "Workspaces on <machine>" in a card of their own like its repos, instead of in an indented strip between the machines. The buttons of a machine or a workspace stay together on the right and move under the name as a group when the window is narrow, instead of one at a time

## [0.0.40] - 2026-10-29

### Added

- **Files is experimental, off until switched on**: Settings › General › Experimental › Files turns on the Pages tab, a note as a page and everything built on it (editing, blocks, properties, managing files, changes from outside merged in, live co-editing, history, comments, mentions and the Inbox). Off, which is the default for everyone, Relay is as before: the sidebar has no tabs and a note opens in the side panel. The switch for making a team workspace's notes documents shows only with Files on; a workspace that already has documents keeps syncing them either way (#331)
- **Mentions and an Inbox for comments**: in a comment or reply on a team workspace's page, @ lists the other members by what you type, and the one you pick is mentioned. A member who is mentioned gets a banner once (and a push without text on a paired phone), also when the comment came while they were offline. The workspace menu of a team workspace gets an Inbox with its open threads that mention you or are on a page you edited; a click opens the page on that thread, and resolving it takes it out. Author names in a page's history now show for every member, not as hex (#330)
- **Comments on a page**: the speech bubble in a page's bar opens its comments beside it (in the history's place, one at a time). Select text and click Comment, or press ⌥⌘M, to start a thread; reply, resolve, reopen, and delete what you wrote. The commented text is marked in the page and a click on it opens its thread; resolved threads fold away under Resolved. On a shared workspace's document the comments sync to every member, live, each shown under the name of the member who really wrote it, and they stay on their words while anyone edits around them; on any other note they stay on this Mac. Comments never change the note's file. Agents get `relay comments.list` and `relay comments.reply` (asks first) for their own workspace's pages (#329)
- **A page's history**: the clock in a page's bar opens its versions beside it, newest first: who made each, when, and what made it (Claude, on disk, restored), with the lines added and removed. Pick one to see what changed since, and Restore makes it the page's text again. In a shared workspace a note that is a document has every editing session from its log (history is kept for good), and a restore is an edit like any other, so every member gets it and it shows in the history itself. Any other note shows the commits of its workspace's git repo that changed it, also across a rename; a workspace that is no git repo has no history (#328)
- **Edit a shared page together**: a page whose note is a document of a shared workspace is edited live with the other members on it. What they type shows as they type it, their cursors and selections show with their names, and their avatars sit in the page's bar. What is typed here goes straight into the document, which writes the file, and ⌘Z undoes only your own typing. A change Claude or Obsidian makes to the file lands in the open page too (#327)
- **A page merges changes made outside Relay**: when Claude, Obsidian, git or a shared round changes the file of a page you have open, the change lands in the editor while you keep typing, as long as you did not change the same lines; the changed lines are marked "Updated by Claude" or "Updated on disk" for a moment, and ⌘Z does not undo them. Changes on the same lines show the Reload / Keep mine bar as before. Relay now watches the workspace folders for this, so the Pages tab also shows a new, renamed or removed note right away instead of within 30 seconds (#305)
- **Manage pages and folders in the Pages tab**: right-click a page or folder for New page, New folder, Rename…, Move to…, Duplicate, Reveal in Finder, Copy path and Delete, or drag a page or folder onto a folder to move it there. A rename or move rewrites the links to it across the workspace ([[Name]], [[Name|alias]], [[folder/Name]], [[Name#heading]], embeds and markdown links), keeping each link's form, and first says how many ("Update 3 links in 2 notes"); a name two notes share is left alone. A note changed after the count stops the move, and a stopped or failed move puts back what it wrote, naming anything it could not. Delete asks first and moves it into the workspace's .trash/ with Undo; in a shared workspace it says it deletes for every member. A project's own note keeps its name: rename the project from the sidebar. In a shared workspace a move's old files pass the sync's delete brake for one round, as server deletes of the content they had; a delete is braked like any other. The page view also shows the bottom bar now (Undo, errors), which it left out before (#304)
- **Edit a page's properties in its header**: each frontmatter key is a row to edit, by what its value is: text (offering the values the key already has in the workspace's notes), a date picker, a list as chips with an × each and a box to add one, a [[note]] link with an arrow to open it, or a checkbox. Remove a key with its ×, drag its name to move it, add one at the bottom with a name and a type. Only the edited key's lines change in the file: comments, quoting and keys Relay does not know stay as they were, and a hand-written line YAML refuses (an unquoted `:` in a description) stays editable as text (#303)
- **Notion-like editing on a page**: type / on an empty line for a menu of blocks (headings, to-do, bulleted and numbered list, quote, callout, code, table, divider, link to page) that puts their markdown there; [[ completes the workspace's note names; the handle left of a block drags it elsewhere (a heading takes its section along, a list item its nested items) and opens Turn into, Duplicate and Delete, plus Add row and Add column on a table; Tab and Shift-Tab move between a table's cells and Tab in the last one adds a row; a URL pasted over selected text makes it a link. The file stays plain markdown (#302)
- **Shared workspaces' notes as documents, when an admin turns it on**: Settings › Machines has a switch per shared workspace, off by default, which an admin turns on for every member. Then an admin's Relay turns the workspace's notes into documents a few at a time, so members' edits to them merge instead of making conflict copies. A change to such a note's file (Claude, Obsidian, a page's save, git) goes into its document as the part that changed, on top of what others changed meanwhile, never as the whole file over it, and says who made it. A note moved in the Pages tab keeps its document; one deleted there goes from every Mac and comes back with Undo; a note's file deleted any other way is written back. An older Relay keeps syncing the other files and gets "update Relay" for a note that is a document now (#326)
- **Documents in shared workspaces, underneath**: a note several members edit can now be a document that merges their edits instead of a file copied whole. The relay-server keeps per document an append-only log of updates sealed on the members' Macs, plus snapshots, and never deletes them (the history to come); a pushed edit reaches the other members over the live channel at once, and every round pulls what is missing and writes the note. A note keeps its document when it is renamed. Nothing makes a note a document yet: that comes with turning existing notes into documents and the editor (#325)
- **A workspace's key changes when someone leaves**: removing a member, a member leaving or `relay-server revoke` makes an admin's Relay rotate the workspace key on its next round. The new key goes to every member left, sealed to each one's own public key, and the server refuses writes under the old one, so what is written after does not open with what the removed member holds. Who is in a workspace and which key is current now come from a signed member list that every Mac checks from the workspace's creator, so the server cannot hand out a key of its own, add or promote anyone, or hide a removal; holding entries back is noticed, also from other members' files. A new workspace starts its list at once; an existing one gets it from its first admin on this version. Settings › Machines warns about a member list it cannot trust, and an admin can trust a member's new keys after they set up Relay again. Old files keep their key; an invite carries every key, so a new member reads all of it. Needs the relay-server of this release (#322)
- **A live channel for shared workspaces**: next to the sync every 10 s, Relay keeps a connection to the workspace's server open, over which members' changes will reach each other within moments (the documents edited together come next; this is the channel). The frames are sealed on each Mac like the files, and the server passes them on without keeping them. The workspace menu says per team workspace whether it is live or syncing every 10 s. A removed member's channel closes at once. Needs the server updated to this release; an older one keeps working with rounds only (#321)
- **A moved project takes its conversations along**: Move to workspace now moves the project's Claude Code conversations too, with their transcripts, so they show under the project in the new workspace and continue there. One that ran with Codex or OpenCode, or that read mail when the target is a team workspace, stays behind as a general conversation, and the dialog says which and why. Into a team workspace the dialog also lists the conversations under the same tick. The move waits while one of them is working, waiting on you, on a work machine or shared with the phone. Copy leaves conversations where they are (#299)
- **A page merges changes made outside Relay**: when Claude, Obsidian, git or a shared round changes the file of a page you have open, the change lands in the editor while you keep typing, as long as you did not change the same lines; the changed lines are marked "Updated by Claude" or "Updated on disk" for a moment, and ⌘Z does not undo them. Changes on the same lines show the Reload / Keep mine bar as before. Relay now watches the workspace folders for this, so the Pages tab also shows a new, renamed or removed note right away instead of within 30 seconds (#305)
- **Manage pages and folders in the Pages tab**: right-click a page or folder for New page, New folder, Rename…, Move to…, Duplicate, Reveal in Finder, Copy path and Delete, or drag a page or folder onto a folder to move it there. A rename or move rewrites the links to it across the workspace ([[Name]], [[Name|alias]], [[folder/Name]], [[Name#heading]], embeds and markdown links), keeping each link's form, and first says how many ("Update 3 links in 2 notes"); a name two notes share is left alone. A note changed after the count stops the move, and a stopped or failed move puts back what it wrote, naming anything it could not. Delete asks first and moves it into the workspace's .trash/ with Undo; in a shared workspace it says it deletes for every member. A project's own note keeps its name: rename the project from the sidebar. In a shared workspace a move's old files pass the sync's delete brake for one round, as server deletes of the content they had; a delete is braked like any other. The page view also shows the bottom bar now (Undo, errors), which it left out before (#304)
- **Edit a page's properties in its header**: each frontmatter key is a row to edit, by what its value is: text (offering the values the key already has in the workspace's notes), a date picker, a list as chips with an × each and a box to add one, a [[note]] link with an arrow to open it, or a checkbox. Remove a key with its ×, drag its name to move it, add one at the bottom with a name and a type. Only the edited key's lines change in the file: comments, quoting and keys Relay does not know stay as they were, and a hand-written line YAML refuses (an unquoted `:` in a description) stays editable as text (#303)
- **Notion-like editing on a page**: type / on an empty line for a menu of blocks (headings, to-do, bulleted and numbered list, quote, callout, code, table, divider, link to page) that puts their markdown there; [[ completes the workspace's note names; the handle left of a block drags it elsewhere (a heading takes its section along, a list item its nested items) and opens Turn into, Duplicate and Delete, plus Add row and Add column on a table; Tab and Shift-Tab move between a table's cells and Tab in the last one adds a row; a URL pasted over selected text makes it a link. The file stays plain markdown (#302)
- **Move or copy a project to another workspace**: right-click a project, Move to workspace or Copy to workspace. Its notes (the project's folder), its work-state row (or its card, in a workspace that builds its work-state from cards), its icon, Design link, linked repos and scratch notes go along. Nothing is written when something of that name is already there, and a move removes only what was copied, once every write worked. Into a team workspace the files are listed and Move waits until you tick that every member may see them; files a team workspace does not sync stay behind. Conversations that already started stay in the workspace they ran in, as general conversations there (#296)

### Changed

- **Edit a page**: a page in the middle column is now an editor. The markdown stays as it is in the file, shown as Obsidian does: headings, bold and italic, links and [[links]], lists, to-dos (tick one to change the file), quotes and callouts look formatted, and the line you are on shows its markdown. A [[link]] opens its page, ⌘-click opens it in the right drawer. What you type is saved a second after you stop, when you leave the page and with ⌘S; the frontmatter and the title line stay untouched. When the note changed on disk since you opened it, nothing is written and a bar offers Reload or Keep mine. A note over 1 MB stays read-only. In a team workspace the change goes out with its next round, as a change made in Obsidian does (#301)
- **A page opens in the middle**: a note picked in the Pages tab now opens as a page in the middle column instead of the right drawer: its folders, icon and title, its properties, for a project's note how many conversations it has and the time of the latest, then the note itself. The bar shows when the note was last edited and Ask Claude, which starts a conversation in the note's workspace with its path typed in. Notes opened from a conversation still open in the drawer (#300)
- **Chats and Pages in the sidebar**: two tabs under the search, each with its count; ⌘. swaps them (Settings › Shortcuts). Pages lists the notes of the workspace shown: Recent (the notes your conversations read and wrote this week), then per context its projects with their note counts (a project unfolds to its folder), then every folder of the workspace. The search finds notes by name, and a note opens in the right drawer (#298)
- **One workspace at a time, picked in the sidebar's footer**: your own vault is now your Personal workspace, next to the vault folders you added and the shared workspaces. The footer shows the workspace with its note count; click it for the list of workspaces (⌃1 to ⌃9 switch too, changeable in Settings › Shortcuts), Open a folder as workspace…, New workspace from template… and Workspace settings. The sidebar's projects, general conversations and search follow the workspace shown, and a new general conversation you start there runs in it (one from a reminder, a ticket or the Brain stays in Personal). A conversation that ran in a folder since removed shows under Personal with that folder's name. Reminders, mail and Today stay on your Personal workspace. Usage, light/dark and Settings moved from the footer into that menu; a usage warning or a Relay update puts a dot on the workspace's square. The app now says workspace where it said vault for these folders (#294)

## [0.0.39] - 2026-10-27

### Changed

- **Shared vaults are now called workspaces**: Settings › Machines, the composer and the sidebar speak of workspaces, the team space a relay-server syncs into a folder on each member's Mac. Your own vault stays your vault, and the composer's pick now reads Runs in, with Your vault as its first entry (#290)
- **A new workspace starts as a team workspace**: a workspace made in an empty folder no longer starts as a personal vault. Its rules say several people write here and that personal notes stay in each member's own vault, `team.md` (what the workspace is for, who works in it, how the team works together) replaces the personal profile, and there is no Personal context. Ask Claude to set it up: the setup now interviews you about the team, and offers to convert a workspace that started as a personal vault. Every member's Mac gets Relay's skills in the workspace locally, also after joining (skills never sync), and a skill folder of your own with the same name is left alone (#290)
- **The plan card uses the full width**: when Claude leaves plan mode, the plan reads over the whole card and Deny and Allow sit in one row under it, like on the other cards, instead of in a narrow column next to it (#291)

## [0.0.38] - 2026-10-27

### Added

- **A vault admin keeps the server**: when you are admin of a shared vault (from an admin invite, or made admin because the last one left), its server shows under Settings › Machines for shared vaults only, and you can update it there, to an official Relay release only (the server checks its signature). It runs no conversations for you and keeps no mirror, the server refuses those too. It goes from the list once you are admin of no vault there (#288)
- **Pick the vault of a new conversation**: with more than one vault, a new conversation's composer has a Vault pick next to the agent and model. A general conversation runs in the vault you pick and stays there, shown in the sidebar with its vault's name. In another vault than your main one it runs on this Mac with Claude Code. A conversation about a project runs in that project's vault (#286)

### Changed

- **Shared vaults moved to Settings › Machines**: a vault shows under the machine that keeps it, with New shared vault on this machine next to it. A vault you joined with an invite link, on a server that is not one of your machines, shows under Shared vaults at the top of the page, where Join with a link is too. An invite link that opens Relay now opens Machines with the join form filled in. General keeps Other vault folders (#287)

## [0.0.37] - 2026-10-27

### Added

- **A machine for shared vaults only**: pairing a machine in Settings › Machines can tick "Only for shared vaults". Your own vault, Claude context and memory never go to that machine, and conversations do not run there, so a team vault can live on a company server that never sees your private vault (#284)

## [0.0.36] - 2026-10-27

### Added

- **Notes in another vault open from a conversation**: a link to a note of a shared vault or another vault folder opens in the side panel, with that vault's name in front of its folders, and a link in it to another of its notes works too. A name both vaults have opens your own vault's note (#278)
- **Question cards show an option's preview and take a note**: when an agent's question carries a mockup, code or sketch per option, the card shows the one you point at or pick; once you pick, you can add a note to your choice. Both go back to the agent with the answer (#280)
- **Linear cycles as boards**: a Linear team that uses cycles offers Current cycle (follows whichever cycle is active) and each running and upcoming cycle next to All issues and its projects. A new issue on a cycle board lands in that cycle (#282)
- **Vault usage**: the Usage view has two tabs, AI usage (as before) and Vault usage: how many notes Claude Code and Codex read, wrote and edited and how often they searched the vault, this week and today, the notes read and changed most (a click opens one) and the week per folder. Counted from the tool calls in their local logs; Codex reads through shell commands, so its numbers are an estimate (#281)
- **Claude Design's questions reach the conversation**: when Claude Design answers with a clarifying question instead of a design, `design_prompt` and `design_create` return the question with each option's label and say that it waits; the next `design_prompt` answers it (option labels and/or free text) instead of failing with "no send button". `design_create` also names the project's GitHub repos in the first prompt, so the design matches the codebase
- **Shared vaults on a relay-server**: Settings › General › Shared vaults makes a vault on a paired machine, or joins one with an invite link (`relay://…`, single use, 24 h). The server keeps only encrypted files, sealed on each Mac, and every Mac syncs the vault into a folder of its own. A conversation stays in its project's vault: it cannot read your other vaults, nothing a member writes runs on your Mac, and your own mail, reminders and calendar stay out of it. The project index (`work-state.md`) is rebuilt on each Mac from the synced project cards, so two people only clash on a card they both changed. A vault's conversations run with Claude Code, on this Mac. What the fence does and does not do: `docs/shared-vaults.md` (#278)

### Fixed

- **macOS asks for the microphone again**: Relay lacked the entitlement the hardened runtime needs for it, so macOS never showed the prompt and dictation recorded silence, while Settings › General kept saying "Asked on first use". A build not signed by Apple still asks again after each update (#277)

## [0.0.35] - 2026-10-26

### Added

- **Files drawer**: the folder button next to Git shows the project's folders as a tree, as PhpStorm shows a project: its code folders from the vault's index and its folder in the vault. A folder opens on a click, files git sees changed show in its colour and ignored ones grey. A click on a file opens it: a vault note in the right drawer, a document or picture in its own app, code and text in a window over the app. A right-click shows it in Finder (#267)

### Changed

- **Diffs side by side in the Git drawer**: a file's diff, in the drawer and in a commit of the log, shows the old file on the left and the new one on the right, like JetBrains. A removed run of lines sits next to the added run that replaces it, long lines wrap so both sides stay level. The button in the diff's header switches back to one column. Line comments for the agent work in both views (#270)
- **Git drawer replaces Changes**: a project conversation can show a Git drawer with every repo of the project on this Mac and the worktrees the conversation made. Per repo you see the branch, tick files to stage them, discard a file's changes (after a confirmation), fold a repo to its header, and write one commit message under all repos (or let the model suggest one): Commit or Commit & Push makes a commit with it in every repo with ticked files, as in JetBrains. Under the commit box a log per repo draws the branch as a graph, like Sourcetree: a row per commit with its subject, branches and tags, author and age. The colour squares pick the repo, All branches shows every branch, its top edge drags it higher. A click on a commit opens it over the app: its message, its files and each file's diff against the commit before. The arrow next to a repo's branch pulls it, fast-forward only: when the branch went its own way, git's message shows under the repo. Commit is blocked while a conversation of the project is working in that repo. Git's own error shows in the drawer when a push or hook fails. Off by default: switch it on in Settings › General › Git in project conversations (#266)

### Fixed

- **The mirror never overwrites an agent's edit on a machine**: a file an agent there wrote after a round compared both sides was pushed over without a trace. Now the machine refuses that write and the next round keeps both versions, with a conflict copy. Many deletes at once are held: when a round would delete more than a fifth of the vault on either side (at least 6 files), nothing goes until you choose Restore them or Delete them in Settings › Machines. A file the mirror deletes on this Mac, or replaces with a fifth of itself, is first kept 30 days in the mirror's trash (`mirror-trash` in Relay's app data). What an agent writes there is sealed every second instead of every 5 (#276)
- **A vault note fills the drawer**: the note stayed 520 px wide in a wider drawer, and a table's narrow columns broke their words per letter ("Poi nts"). The note now takes the drawer's width and a column is never narrower than its longest word, also in a conversation's tables (#271)
- **Updates without the GitHub CLI**: Relay finds and installs its updates without `gh` or a GitHub login, now that the repo is public. Settings › Updates said "gh not found" instead (#265)

## [0.0.34] - 2026-10-26

### Added

- **The end of a turn says what the turn did**: next to its duration, the line under the answer counts the file edits, failed tools and agents of that turn, and what it cost when the agent reports it (Claude Code, OpenCode, pi). Claude Code reports its cost over the whole process, so Relay now takes the difference per turn (#260)
- **Subagents show their context**: an agent's row, its line in the Agents column and its page show the context of its latest request ("42k context"), and "cut off" in red when its answer stopped at the output limit (Claude Code) (#260)
- **Find in a conversation**: ⌘F (or ⌃F) opens a find bar above the open conversation. Every match is marked, ↵ and ⇧↵ walk them with a count like "3 of 12", Esc closes it. It searches what the conversation shows, so the text inside a folded step is left out until you open it. The keys are in Settings › Shortcuts (#261)

### Changed

- **The context meter stands out**: the percentage next to the model pick gets a ring that fills up. It turns orange from 70% and red from 90%, where it was grey until 90% (#262)

### Fixed

- **A conversation's title is in the language you wrote in**: the generated title came out in Dutch for English messages too, because the prompt asking for it was written in Dutch. The prompt is English now and names the rule (#263)
- **The context meter counts against the right window after a restart**: a conversation on a 1M model, read again from its transcript, counted against 200k until its next turn ended, so 300k showed as 100% in red. The conversation now keeps the window its last turn reported, and without one, more than 200k counts as a 1M window (#262)

## [0.0.33] - 2026-10-24

### Fixed

- **The terminal button shows a conversation's open terminal**: clicking it again on a conversation that already runs in the project's terminal drawer shows that tab, instead of resuming the conversation in a new one. Once that shell has exited, it starts a new one as before (#253)
- **An arrow key at the edge of a field no longer types a character**: → at the end of the composer (and ← at the start) left an invisible control character (0x1d, the classic Mac arrow code) in the text. The key is unhandled by the page when the caret cannot move, and the webview typed it in. Relay now swallows those keys (#258)

### Added

- **Shortcuts in Settings**: a Shortcuts page lists every key Relay takes (anywhere, in a conversation, on Today, in Mail, dictation) and lets you change each one: click it and press the new key, the arrow puts it back. A key that would type in a field, that macOS or the Edit menu has, or that another command already has is refused with the reason. Tooltips and the menu bar follow (#256)
- **More than one Relay window**: Cmd-N (Window › New Window) opens another window with all of Relay, starting on Today. Both keep the same conversations, folders and Today up to date, and closing a window leaves its conversations running. The menu, a banner's click and dictation go to the window you used last, and banners come once (#257)
- **Cmd-Shift-T reopens the conversation closed last**, like a browser tab (#257)

### Changed

- **Cmd-T starts a conversation in this project**, the way a browser tab opens next to the one you're in. A general conversation is Cmd-Option-T. Cmd-N opens a new window now (#257)

### Removed

- **⌘1 to ⌘8 in Settings**: the sidebar showed them next to each page, but they did nothing (#256)

## [0.0.32] - 2026-10-22

### Fixed

- **Agents see a ticket's screenshots**: Start conversation on a ticket attaches its pictures to the new conversation, and a board pipeline's worker gets them as files on this Mac (their paths in its brief). Before, the agent only got the tracker's links, which it cannot open. Productive's originals load with the login of Relay's viewer window: open one picture there and sign in once (#251)
- **A ticket's picture opens in the viewer again**: the viewer window stayed white, because the guard for links in mails also refused the picture and the tracker's login in that window (#250)
- **Signing in with Google in the Design drawer no longer crashes Relay**: the Google popup opened as a Relay window, which aborted the app. It now opens as a plain window that closes itself once you're signed in (#249)

### Added

- **Continue a Mac conversation on your phone**: type `/share-phone` in a conversation that runs on this Mac and your phone lists it, reads it and writes to it through the machine it is paired with, while it keeps running here (Relay must be open). `/unshare-phone` stops it, the composer marks a shared one. The phone signs everything it sends and this Mac checks it, so the machine passes it on but cannot add anything of its own. A phone added before this version: Add phone again (#252)
- **Folders in the sidebar**: right-click a project (or General) › New folder groups its conversations. Drag a conversation onto a folder to put it there, the folder's + starts a new conversation in it, a click folds it to a count. Deleting a folder keeps its conversations under the project (#254)
- **Drag a conversation to another project**: drop it on another project, on a folder there, among that project's conversations, or on General. It moves there like with Change project…, and its next message tells the agent. Terminal sessions move along too, outside any folder (#254)
- **License**: Relay is source-available under the Functional Source License (FSL-1.1-ALv2). Use, change and share it for anything but a competing commercial product, every release becomes Apache-2.0 two years after it ships (`LICENSE.md`) (#247)

## [0.0.31] - 2026-10-20

### Added

- **Back up the vault to git**: Settings › General › Git backup takes a remote (ssh, https or a path on a disk); every 5 to 60 minutes Relay commits the vault and pushes it there, with your own git login. It only pushes, never pulls, and refuses a repository anyone can read. The last sync and any error show under it (#245)
- **See the pictures Claude looks at**: a Read of an image or a screenshot from an MCP tool shows it on hover over its step, a click opens it large in the zoom, like a pasted image. Also in older conversations, from the transcript (#244)

## [0.0.30] - 2026-10-19

### Added

- **A Design tool next to Terminal and Notes**: paste a project's Claude Design (claude.ai artifact) link and the canvas shows live in the right drawer, next to the conversation; you sign in to claude.ai once in it (#241)
- **Claude Code can work on the Design canvas**: a Claude Code conversation gets `design_read` (the canvas files), `design_snapshot` (a picture of the drawer), `design_prompt` (sends Claude Design a message and returns its answer) and `design_create` (starts a design for a project that has none, and saves its link). The Design drawer opens by itself. `design_prompt` and `design_create` act on your claude.ai account and run without asking; set `{"design": {"*": "ask"}}` under `actions` in the vault's `.relay/config.json` to get a card first (#242)

### Fixed

- **The orchestrator's empty state shows again after you close every worker**: the middle showed only the bare "The orchestrator. Give it a task…" line while the workers column was already empty, because closed workers still counted (#239)
- **A waiting message's time no longer sits on its bubble**: a message sent while the agent works showed its time half over the bubble; it now sits under it like on any other message, with "Waiting until … reads it" below (#240)

## [0.0.29] - 2026-10-16

### Added

- **OpenCode conversations show their subagents**: the agents column lists the agents an OpenCode conversation started with its task tool, with their last step, and opens each one's messages. An agent counts as done once it ends its turn or has been quiet for 15 minutes (#235)

### Changed

- **A vault note in the side panel reads as a document**: one bar with where it lives, copy path, open and close; the note's title and description on top; its properties folded into one line you can open; inline code without boxes; and a list of the notes it links to (#238)
- **The model pick can be searched**: with more than 10 models (OpenCode and Pi list hundreds through OpenRouter) the composer's model menu opens on a filter field. Type part of the name and press Enter to pick the first match. Model and effort are now the same menu as the agent pick instead of a native select (#234)
- **A vault note in the drawer reads like a document**: its frontmatter is a table of properties (empty ones left out, links clickable), headings step down with a rule under each section, tables get lines, task lists lose their bullets, and an Obsidian callout (`> [!note] Title`) is a tinted box, also in an answer (#233)
- **Leaving plan mode shows the plan**: the card puts Claude's plan as formatted markdown on the left and Allow and Deny on the right, instead of the plan as raw JSON (#233)
- **Stuck workers show up**: once a minute Relay checks the orchestrator's running workers. One that waits more than 10 minutes on a permission card, or whose turn runs 20 minutes without output, shows "Looks stuck" in the workers column and the reason on its page, and the coordinator hears about it once so it can tell you or stop it. The mark goes as soon as the worker moves again (#225)
- **The coordinator finds its way back after a compaction**: `workers` now gives each worker's brief (its first 400 characters), your answer to it and whether it looks stuck, and lists the newest 30, and the coordinator is told to call it after its conversation was compacted. The orchestrator selftest (`scripts/orch-selftest.sh`) now also checks that workers call `step`, that a worker needing a decision reports blocked with options, and that none is left marked stuck (#225)

### Fixed

- **Conversations no longer show twice**: Claude Code (2.1.299 at least) lists Relay's own conversations among its sessions, so a new or resumed conversation also showed as a terminal session under General until Relay knew its session id. Relay now recognises its own processes and leaves them out of the terminal sessions (#228)
- **A code block's copy button copies every time**: it showed its tick but sometimes left the clipboard as it was, because the webview's clipboard was refused now and then. The app now puts the text on the clipboard itself, for every copy button (#236)

## [0.0.28] - 2026-10-15

### Changed

- **The terminal button resumes a conversation inside Relay**: it opens in a tab of the project's terminal drawer on the right instead of iTerm or Terminal, and the shell stays after Claude quits. Option-click still opens the external terminal, and so does a conversation without a project (#230)

### Fixed

- **Switching between light and dark** happens in one frame: the sidebar, the page and the text change together instead of one after the other, and the sidebar keeps its frosted glass during the switch (#231)
- **Project icons load again**: since the React frontend no favicon was stored, so a website typed as a project's icon kept the default folder and a new vault got no icons at all. The favicon was read with `fetch()` on a data url, which the app's content security policy blocks, and it is decoded directly now. A website set as the icon also stays: its favicon is stored beside it instead of replacing it, and an icon changed while a favicon run is busy is left alone (#229)

## [0.0.27] - 2026-10-15

### Added

- **Times in a conversation**: each message you send shows when you sent it under it (the day too when it was not today), the line that ends a turn shows when it ended next to how long it took, and while a turn runs the working line counts up how long it has been going (#224)

### Fixed

- **A downloaded Relay opens again**: the DMG's app was only signed by the linker, so macOS called it damaged after a download, with no way past it short of `xattr`. The app is now signed (ad-hoc) as a whole: macOS still refuses it the first time because Apple has not notarized it, and System Settings › Privacy & Security › Open Anyway opens it. The release script checks the signature before it publishes (#226)

## [0.0.26] - 2026-10-14

### Added

- **A skill for the board pipeline**: Settings › Projects › pipeline › Skill names a Claude Code skill (for example `ticket-flow:develop` from your team's tools) that the agent follows for every ticket. Relay still pushes, opens the PR and moves and comments on the ticket; where the skill would ask a person or post on the ticket, the agent reports it and Relay puts it on the ticket. With a skill set, the skill judges whether a ticket is clear and whether it needs a plan approved (so Relay's pre-flight and Plan first drop out), and with Relay's review on, the skill skips its own review: one review per diff. Relay's checks and review stay the gate before the PR. Empty keeps Relay's own flow (#218)
- **Follow Claude Code's agents**: when Claude Code starts agents in a conversation, an Agents button in its title bar opens their column next to it (crab, what it was asked, the step it is on, how long), running ones first. An agent opens as its own page with the whole transcript (its brief, the tools it ran, what it wrote), followed live while it runs; Esc goes back to the conversation. A click on an agent above the composer opens the same page, instead of its last three messages (#210)
- **Orchestrator redesign**: the workers list is a column next to the Orchestrator, with its conversation first, then the latest run's workers and the earlier ones; a dot marks the ones waiting on you. A worker opens as a page beside the column: its state, step, question, report, the files it changed (+/− per file, read from git) and flags, with the composer talking to that worker and Esc going back. Reports in the conversation show as worker cards. A worker's question comes with buttons for the answers it offers (and a field for your own); answering on the card or the page sends it to the orchestrator and clears both. A worker that ended without a report offers Ask for the report and Restart. The title bar counts what runs, waits on you and is done; the composer drops the agent, model and effort picks here; an empty Orchestrator explains itself with three tasks to start from (#203)

### Changed

- **Prompts follow Anthropic's guidance**: text from third parties (mail, tickets, diffs, invites, the agent's own claims, a first review) now goes into the prompts inside its own tag (`<mail from=...>`, `<ticket>`, `<diff>`, `<agent_claims>`, `<meeting>`, `<review agent=...>`), with a closing tag inside it made harmless, and every prompt says so with the same sentence instead of its own warning. The time booking fetches its sources in parallel, the orchestrator is told to dispatch independent workers in one turn, the worker's step count matches the `step` tool (3-8), the mail-to-ticket prompt says one task without subtasks, and the vault capture uses today's date (#220)
- **Prompts in markdown**: every prompt Relay sends to a model (mail, meetings, pull request reviews, time booking, the orchestrator and the board pipeline, the vault capture, the title) is now a file in `prompts/` instead of a string in the code, so it can be read and edited in one place. The text sent does not change (#212)

### Fixed

- **Long reviews no longer drop their end unseen**: a pull request review sent up to 60,000 characters to a provider that takes 20,000, so later files were cut while the review still counted them as read; the text is now sized to what the provider takes (one `WRITE_MAX` in agent-core). The orchestrator's fallback review (a provider that cannot open the worktree) now puts the agent's claims, including the earlier blocking findings, before the diff and cuts the diff to what is left, so a big diff no longer cuts the claims (#221)

## [0.0.25] - 2026-10-14

### Added

- **GitHub on a work machine**: Settings › Machines connects a machine to GitHub with a code you type on github.com, and lists its repos with what is not pushed, Push, and To Mac (the work lands on `relay/<machine>` in your checkout here, nothing is checked out). A conversation on a machine about a project with a repo gets that repo there, cloned at its first message, and the composer shows which one. Moving it back to this Mac with work not pushed asks first: push it to `relay/<machine>` and move, or move anyway (#217)

### Changed

- **Reminders in the menu bar**: each reminder shows its title with the project underneath and the project's icon (a folder when it has none), the date sits on the right. Later shows the next three, the rest is under More, so the menu stays short (#208)
- **Reminder actions run without a card**: `relay reminders.add`, `done` and `push` default to Runs, like a mail draft. The reminders are the vault's own file, every change is in its history. A choice in Settings › General › Agent access still wins (#216)

### Fixed

- **Conversation titles**: the generated title no longer turns into Haiku's answer to the first message ("I can't search online, so..."). The message now goes to Haiku as quoted text to title, not as a question to answer
- **Project index of an own vault**: Relay no longer empties `work-state.md` at start in a vault with its own `build-index.py` (other card fields than the starter's `last`). Such a vault now runs its own script at start, a starter vault keeps getting the app's copy (#215)
- **Conversation titles**: the generated title no longer turns into Haiku's answer to the first message ("I can't search online, so..."). The message now goes to Haiku as quoted text to title, not as a question to answer (#207)

## [0.0.24] - 2026-10-13

### Added

- **Crabs for the orchestrator's workers**: each worker in the list next to the Orchestrator is a pixel crab dressed for its model (astronaut for Fable, detective for Opus, chef for Sonnet, racer for Haiku, a hard hat for a board pipeline's worker), walking while it works, and a name of its own (Pinchy, Barnacle, ...) that stays with it. A finished one carries its state mark. Settings › General › Crabs for the orchestrator's workers switches them off; reduced motion keeps them still (#202)
- **Worker progress**: workers get a `step` tool and report their plan's steps as they go; the workers list shows a bar with "2/5" and the step they are on, and the coordinator sees it in `workers` (#202)

## [0.0.23] - 2026-10-12

### Added

- **Arrows in a long conversation**: scrolled up from the end, an arrow above the composer takes you down to the latest and follows the stream again, with a dot when output came in while you read back. A screen away from the top, an arrow beside the messages takes you back to the first one (#183)

### Fixed

- **Orchestrator**: a worker whose conversation you closed no longer stays in the workers list next to the Orchestrator; reopening the conversation brings it back (#201)

## [0.0.22] - 2026-10-12

### Added

- **Plugins (MCP Apps)**: Settings › Plugins adds MCP servers that Relay starts on your Mac, by hand or imported from Claude Code's MCP config. A plugin that brings a view (an MCP Apps `ui://` resource) gets a row in the sidebar as soon as it is saved and opens in the main pane (a tab per view when it brings several), in a sandbox that cannot reach Relay and has no network unless the plugin declares it; it can only call the tools you switch on for it. Secrets go to the keychain. `packages/plugin-example` is a small one to start from (#189)
- **Settings › Updates**: a new page with Relay's update and the coding agents. It lists every release since your version with its notes (a skipped version's too), Check now looks again, and Install and restart shows the download's progress. The agents section shows each installed agent against npm's latest version, with a Changelog link and an Update button that runs npm, Homebrew or the agent's own updater, whichever installed it (#188)

### Changed

- **Reminders in the menu bar**: the icon is the Relay mark in one colour, which follows a light or dark menu bar, with one number for what is overdue or due today, red while something is overdue. It replaces the alarm clock emoji and the two numbers (#184)
- **Updates check quietly, twice a day**: Relay looks for an update at start and every 12 hours instead of once a day, and no longer pops a dialog. A dot on the settings button in the sidebar says there is one, and the button then opens Settings › Updates; so does Relay › Check for Updates (#188)
- **Forgotten projects show as Quiet**: in a vault Relay set up, a project marked Active with no work (`last`) for 30 days shows as Quiet in the project index, and Active again once work is logged. Relay rebuilds the index at start with its own copy of `build-index.py`, so vaults made by an older Relay get this too (#194)
- **Vault updates on close are written, not proposed**: closing a conversation has Claude write what belongs in the vault straight in, with the vault's own rules and hooks. Nothing lands on Today and nothing is asked; the vault's git history is the review. Settings › General still turns it off (#193)
- **Board pipeline: the review remembers its last round**: when Relay's review sends an agent's work back, the next round first checks each of those findings against the new code (fixed, or "Not fixed:" and blocking again) before it reviews the rest, instead of starting from scratch every round (#195)
- **Board pipeline: the review forms its own view first**: the reviewing agent reads the ticket and the diff before the agent's own account of what it did, and treats that account as a claim to check. It also lists what it checked and found right; that list goes in the PR under the review's notes, so you know what you need not check again (#196)
- **Board pipeline: agents settle small choices themselves**: when a ticket leaves something open, the agent follows the ticket, then how the repo already does it, then the smaller change that is easiest to undo, and lists those choices under Decisions in the PR. It only stops with questions when done is unclear or the change would touch auth, money, data or something others rely on (#197)
- **Board pipeline: unclear tickets go back before an agent starts**: before Relay gives a ticket from the pick column to an agent, one quick check without tools asks whether an agent could build it without guessing. When not, the ticket moves to the input column with up to three questions on it, instead of costing a whole run. Skipped in plan mode and for tickets you start yourself (#198)
- **Board pipeline: stops taking tickets when it should**: a pipeline takes no new tickets while the Claude plan is used up, and stops after three agent runs in a row ended without a PR (blocked, failed or nothing to push), with one message saying why. Tickets moved back and tickets you start yourself still run, and the next PR lifts the stop (#199)

## [0.0.21] - 2026-10-12

### Added

- **Join a team brain from Settings**: Settings › Integrations › Commonwealth has a Team brain field. Paste the brain's repository and Join runs `commonwealth join`, which clones it and routes the repositories of its projects to it; the report shows under the field. Needs Commonwealth 0.8 (#186)
- **Vault setup**: after Start, Relay offers to set up the new vault with Claude (or Skip). A first conversation interviews you about yourself, your contexts, people, projects and how Claude should think along, and writes the answers into the vault; Productive projects can become project notes. Run it again from Conversation › Set Up Vault (#182)

### Fixed

- **Commonwealth notes file under the conversation's project**: a conversation about a project that routes to a brain also passes the project's name (`COMMONWEALTH_PROJECT`). Commonwealth 0.7 matches it against the brain's project list, so notes from a vault conversation about one project land in its own folder instead of under its first repo, and a name the brain doesn't know falls back to the repo as before (#185)

### Fixed

- **Permission cards for Claude**: a tool call or question that needs the user shows its card again and waits for the answer. The desktop answered every request as unsupported, so a vault without allow rules or auto mode had every edit refused, on this Mac and on a work machine
- **Auto mode by default**: a conversation whose Claude Code settings set no `defaultMode` starts in auto, as a terminal window does, instead of `-p`'s manual mode that asks for every edit. A mode set in the user's or the vault's settings stays, and a work machine gets auto when this Mac sets none
- **Old Claude Code**: a conversation on a Claude Code older than 2.1.294 now stops with "run `claude update`" instead of failing every turn on `unknown option '--thinking-display'`

## [0.0.20] - 2026-10-12

### Changed

- **Brain graph**: the six most common kinds get a colour instead of three, and links within one kind take its colour. Hovering a note fades the rest back, lights its links in its colour and names it on a pill, with the note's card in the corner instead of under the pointer. Dots stay solid when faded, so links no longer show through them, and the hovered note is drawn on top in its colour. Names fade in as you zoom, a dot can be dragged and the graph follows, a fresh layout grows in and Fit glides there (#178)
- **Conversations**: the chat column grows with the window, from the old 680px up to 1200px, so a wide window no longer leaves the messages in a narrow strip (#177)
- **Pairing a phone starts with the camera**: Scan the code is the main button on the phone, pasting the line sits behind Paste the line instead. While it connects the button shows a spinner, and a failed pairing says why (#174)
- **Add phone keeps its code fresh**: a pairing works for 10 minutes, so the QR code and line in Settings › Machines are replaced by new ones every 9 minutes while they show (#174)

### Fixed

- **Scanning the pairing code crashed the Android app**: the release build stripped what the barcode scanner needs to start (#174)
- **The phone could not reach a machine on Android 17**: the app now asks for access to devices on the local network (Android shows it as nearby devices); without it every connection timed out (#174)
- **The phone app froze while it talked to the machine**: those requests no longer run on the app's main thread (#174)
- **The phone app has Relay's icon** instead of Tauri's (#174)
- **Conversations the phone starts show on this Mac too**: Relay looks for them on each machine every 5 seconds and adds them to the list, with their history and live replies, and you can carry on in them from here. While this Mac follows one, the phone gets no notification for it (#175)
- **A Mac that runs conversations for other devices no longer shows them as open in the terminal**: those belong to the other device (its laptop or phone) and stay hidden on the machine itself (#175)
- **Conversations on a machine could not edit or run anything**: they started in Claude Code's default mode, so every tool call outside the allow rules asked for a permission the machine could not show. They now start in the same mode as a window on this Mac (`defaultMode` in `~/.claude/settings.json`, auto for most) (#176)
- **Reviewing your own PRs together**: Review together on your own PRs of a ticket still opened "This pull request no longer waits on you" when nobody else had a PR on that ticket. Today now knows the ticket of your own PRs too

## [0.0.19] - 2026-10-09

### Added

- **Add phone, per machine in Settings › Machines**: a QR code and a line that pair a phone with the machine as a device of this Mac. The phone sees this Mac's conversations and cards there, and can open the mirror with the key in the line while this Mac is closed. It may only work with conversations (no mirror files, no updates of the server, no further devices), and forgetting this Mac on the machine (`relay-server revoke`) unpairs its phones too. The phone app itself is not released yet (`mobile/`, a first Tauri build for Android and iOS) (#161)
- **A phone can start a conversation on a machine while this Mac is closed**: Relay tells each machine how this Mac starts Claude there (its Claude settings without mail and accounts, and the mirror's context, plugins and permissions), and relay-server builds the same command for the phone, in the mirrored vault (#161)
- **Relay for Android with each release** (`Relay_<version>_android.apk`): the phone app, signed with Relay's own key so a new version installs over the old one. Pair it by scanning the code from Settings › Machines › Add phone (or pasting the line); its key and the mirror's are sealed with the Android Keystore. Tapping a notification opens its conversation (#161)
- **Phone notifications through ntfy**: a machine notifies when Claude waits for an answer or finished a turn in a conversation no device follows, on an ntfy topic made from the mirror's key. Add phone shows the topic to subscribe to in the ntfy app. The notification only says that Claude waits or finished on which machine, nothing of the conversation (ntfy.sh is a public server) (#161)

### Changed

- **Several devices follow one conversation on a machine**: this Mac and its phone both get every line of a conversation there, and each gets what it missed when it comes back, without taking the conversation from the other. The protocol between Relay and relay-server changes with it: update every machine to this version (Settings › Machines › Update) (#161)

### Fixed

- **Reviewing your own PRs**: Review together on your own PRs opened "This pull request no longer waits on you". The review now finds its PRs in the PR list when Today does not queue them (your own PRs with green checks) (#171)

## [0.0.18] - 2026-10-09

### Fixed

- **PR tickets in the Pull requests view**: the PR detail shows the ticket a PR is about, or the way to one (link its repo to a project, link the project's board, pick a card), as Today does. PRs get their ticket as soon as the list loads, so PRs of a newly linked repo group under their ticket without waiting for Today to reload its cards (#168)
- **Review your own PRs together**: the PRs of one ticket under Yours get Review together too, not only the ones waiting for your review (#169)

## [0.0.17] - 2026-10-09

### Changed

- **Orchestrator permissions**: the coordinator and its workers run with the same permissions as any other conversation. Push, PR create, merge and comment no longer always ask, and workers are no longer denied the vault-wide files or a checkout of main: the role prompts still tell them what not to do
- **Meeting actions on Today**: Join and Record are their own icon buttons on a meeting instead of living under "…", and a meeting can no longer be snoozed (#166)

## [0.0.16] - 2026-10-09

### Added

- **Board pipeline**: Settings › Projects › a project with a linked board can pick tickets up by itself. Relay takes the tickets in one column (optionally only those with a label), moves each to a "building" column, and starts an orchestrator worker on it in its own worktree, with the ticket and its comments as the brief. When the worker reports done, Relay pushes the branch, opens the PR and moves the ticket to review with the link as a comment; questions, no PR or a failed run move it to a column for a person, with why. Review comments on the PR go back to the same worker, a merged PR moves the ticket on, and a ticket moved back to the pick column continues with its worker. Checked every 5 minutes while Relay runs, and right when a worker reports. The workers board shows each one's ticket and PR. It picks up automatically from the column, or only the tickets you hand-pick with Build with agent in the ticket window (that button also starts one right away in an automatic pipeline). Before it pushes, Relay validates the agent's done itself: everything committed, the pipeline's check command (lint, static analysis, tests) in the worktree, then a review by another agent that starts from the diff and can read the rest of the worktree (read-only: files and git, nothing written); a failure goes back to the agent as its next task, and after the last round (3 by default) the ticket goes to a person with what failed. Non-blocking review notes go in the PR. With Plan first on, the agent puts its plan on the ticket before writing code and builds once you send the ticket back. The reviewing agent gets the ticket's text, so it checks the change against what was asked. A bug ticket starts with a test that fails on the bug. A ticket in the pick column with no description, comments or files goes to a person instead of an agent. Each project has its own switch, and on Productive Relay's comments are hidden from the client unless you turn that off (#160)
- New users start with an empty vault: Start on the welcome screen creates one in `~/Relay` with the rules, skills, hooks and templates that give Claude a memory of your projects. "I have a vault" still lets you pick your own (#162)

### Changed

- **PRs grouped by ticket everywhere**: the Pull requests view puts the PRs of one ticket together under it, in both lists, by the same rule as Today, and a ticket's PRs waiting on your review have Review together there too, opening the same review as Today's item. Today also groups your own PRs that need a fix, and Fix with Claude on such a group takes all of them in one conversation. A group across repos names each repo in its subtitle (#164)

## [0.0.15] - 2026-10-08

### Added

- **The Brain view browses the vault and every Commonwealth brain**: Brain is always in the sidebar now. With Commonwealth on, a tab per brain sits next to the vault, otherwise you only see the vault. Each tab has Browse (folder tree, full-text search, the note with its tags and linked notes, `[[links]]` that stay inside that brain, and "Ask about it" to start a conversation with the note's path), Graph (every note as a dot coloured by kind, links as lines, zoom with a pinch, drag to pan, click to open, index notes hidden by default) and, on a brain, Review (the staged notes, as before) (#158)
- **Conversation glow**: in the Brain graph, the notes Relay's conversations read and wrote in the last 7 days light up, brighter the more recent, with reads and writes in their own colour. Hover a note to see which conversations touched it, or pick one conversation from the list. Browse has the same filter as "Touched". A conversation's title bar has a Brain button that opens the graph with only its notes lit. It reads Claude Code conversations only, and notes found with Grep or a shell command don't count (#158)
- **Permissions in Settings › General**: whether Relay has Full Disk Access, the microphone and Accessibility, with a button to each pane of System Settings (also for System Audio Recording and Notifications, which macOS does not report). Full Disk Access stops the separate prompts for Documents, Photos, Music and so on. A build not signed by Apple loses these grants with every update, and this is where that shows (#153)

### Changed

- **Booking time reads every source of a team timesheet skill**: the "Time <date>" conversation still starts from your Relay conversations, and the agent now adds the day's meetings (`relay calendar.meetings` takes a `date`), your Slack messages, your git commits, Claude Code sessions outside Relay (terminal, other repos), and what you edited in Google Drive, Jira, Notion and Figma, the same sources as a team timesheet skill. It skips a source that isn't connected and says so, never counts a meeting twice, and ends with how much of an 8-hour day is still uncovered. A day without Relay conversations is no longer stopped right away (#157)

### Fixed

- **A meeting recording that fails can be tried again**: Try again on the error transcribes the kept recording once more, after downloading the speech model say, and names the files by when the meeting started. Recording no longer starts without the meeting's speech model, so you don't find out after the meeting. A missing model now says so instead of "model", the audio only lands in the vault once the transcript worked (a retry gives no second copy), and a long error wraps so its close button stays in view (#152)
- **Changes shows only what the conversation wrote**: in a checkout the conversation did not make (the vault, a shared repo) the drawer lists only the files its tools edited, no longer every uncommitted change in it. A worktree it made still shows everything. Files it changed only through shell commands don't show in a shared checkout (#149)
- **A large paste no longer takes over the conversation**: the composer stops growing at 40% of the window and scrolls inside, so the messages and the send button stay in view (#151)
- **Banners no longer eat memory**: the process behind each unclicked banner grew by a few MB a minute (up to ~5 GB) and stayed alive after Relay quit, 46 of them held ~129 GB. The click wait in mac-notification-sys leaked a copy of the delivered banners 10 times a second; Relay now builds a patched copy (`src-tauri/vendor/mac-notification-sys`) and a banner stays at ~9 MB. A banner's process also exits once Relay quits (#150)

## [0.0.14] - 2026-10-07

### Added

- **A conversation's changes, from git**: the new Changes button in a conversation's title bar opens its changed files in the drawer, per repo it wrote in (the repos of the files it edited and the worktrees it made), against where its branch left the default branch, so committed and uncommitted work both show. A file opens its diff in a window over the app (‹ › step through the files, Esc closes it); click a line to comment on it, and the comments go to the composer together as one message for the agent. Files outside a git repo don't show, and in a shared checkout the diff holds every change in it, not only the agent's (#142)
- **Pick the agent for a PR review, and add a second one**: the PR detail has an agent picker next to Review, remembered for the next review and used by Today's review too. On the review screen, "Also review with …" lets another agent read the same diff: its findings join the list with its icon, and a line both agents flagged says so. Codex can now do these one-call reviews (`codex exec` with your config, rules and every tool off). The PR detail lists the conversations that reviewed it, and once one is done, "Second opinion with …" starts the picked agent on its own conversation: it gets the first review, reads the PR itself and says where it agrees, where not and what was missed (#146)

### Changed

- **⌘K answers faster and finds meetings**: cards from boards you already opened (and the ones Today reads) show while you type, each tracker's results show as soon as that tracker answers instead of after the slowest one, and a query you typed before shows its results at once. Today's meetings match on title, organizer or guest and open under Today (#141)

### Fixed

- **The composer shows line breaks**: text with newlines (Shift-Enter, or text put in from elsewhere) showed as one run-on paragraph (#142)
- **A running meeting opens under Today**: clicking a meeting while it runs opens it with its briefing; before, nothing opened between its start and its end (#140)
- **Commonwealth notes file under their project**: a conversation about a project whose repos route to a brain now tells Commonwealth that repo (`COMMONWEALTH_SOURCE`), so its captured notes no longer all land in the brain's `vault/` folder. Needs Commonwealth with kristoffeys/commonwealth#323 (#139)

## [0.0.13] - 2026-10-07

### Added

- **The briefing shows under Today**: a meeting you prepared shows its briefing (the answer to the prep question) when you open it under Today, with a button to the conversation. Prepare opens that conversation again instead of starting a second one. **Edit** rewrites the briefing in place (⌘↵ saves); saving it empty goes back to Claude's answer (#137)

## [0.0.12] - 2026-10-07

### Added

- Agents can search and read tickets: `relay productive.search`, `productive.task` and `productive.comments`; `relay trello.search` and `trello.card` (with its comments); `relay linear.search` and `linear.issue` (with its comments). Reads, so they run without a card unless Settings says otherwise (#134)

### Changed

- **Cmd-K finds open tickets only**: closed Productive tasks, archived Trello cards and completed or canceled Linear issues no longer show, and a spinner next to the hint says the trackers are still being searched (#135)

## [0.0.11] - 2026-10-07

### Added

- **Time from sessions**: from 16:00 Today offers "Book today's time", built from when you wrote in your Claude Code conversations that day (10 minutes around each message, rounded to 15 per project). Relay opens a conversation that subtracts what Productive already has and proposes one time entry per project, each one approved on its card. Settings › General switches it off: then the item goes and the transcripts are not read for it (#112)
- Commonwealth, the team brain, works without setup. When its Claude Code plugin is installed (Settings › Integrations › Commonwealth installs it, no fields to fill in, and its switch turns it off again), a conversation about a project whose GitHub repositories your own Commonwealth rules route to a brain reads that brain and stages what it learns; personal projects and projects no rule matches never touch one. The new Brain view lists the notes waiting for review, per brain, with Promote and Reject. Reading the brain runs without a permission card, staging a note with `remember` still asks (#47)
- **Cmd-K finds tickets**: type three letters and Cmd-K also lists the matching tickets from Productive, Trello and Linear (the ones set up in Settings › Integrations), under the projects. ↑↓ and Enter open the ticket over its tracker's board. A tracker that doesn't answer is left out, the others still show (#132)

## [0.0.10] - 2026-10-07

### Added

- **Relay updates itself**: at start and once a day Relay checks for a new release and offers to install it and restart; Relay › Check for Updates… looks right away. It downloads with your gh login, so you need gh signed in with access to the repo. This version still has to be installed by hand, once. (#129)
- **Closing a conversation proposes what it leaves for the vault**: Claude reads it once more for decisions, project state and follow-ups, and puts what is missing on Today as one item, with a toast to review it. Nothing is written until you press Apply, which makes the changes in a new conversation where you allow each edit; leave out what you don't want, or Skip all of it. Quick questions (fewer than 3 messages) and conversations about mail are skipped. Off in Settings › General. (#130)

## [0.0.9] - 2026-10-06

### Added

- **Whisper as a speech model**: Settings › Voice offers OpenAI's Whisper Large v3 Turbo (574 MB, about 100 languages including Dutch) next to Parakeet, Canary, Cohere and Moonshine, for dictation and meetings. It runs on this Mac's GPU via whisper.cpp. Building Relay now needs `cmake` (`brew install cmake`)

### Fixed

- **Mail that waits on you stays on Today, however old**: unanswered mail from a person dropped off Today after two days without being archived (a Friday mail was gone by Monday). It now stays until it is answered or archived. (#124)
- **A work machine keeps its own Claude settings**: a conversation started from the laptop sent Claude on relay-server to `~/.claude.json` outside the volume, so its settings were missing and gone with every new container. The server now always uses its own Claude config folder.
- **The spinner stops when Claude is done, and a message sent mid-turn shows where Claude read it**: a message you send while Claude works waits, dimmed, below the conversation until Claude takes it up, then moves into the conversation at that point. Claude often answers it in the turn already running; Relay used to wait for a second turn that never came, so the spinner kept spinning.
- **No more empty Thinking blocks**: when Claude keeps its reasoning to itself, Relay no longer shows a Thinking line that opens to nothing. (#126)

## [0.0.8] - 2026-10-06

### Added

- **Drag column edges to make them wider or smaller**: the sidebar, the right drawer, the lists in Today, Mail and Pull requests, the file tree and Claude panel of a PR review, and the side panel of a ticket. Each keeps its width across restarts; double-click an edge to reset it. (#121)
- **"Always allow" on a permission card**: when Claude offers to remember a choice (this command, the folder, edits for the session), the card has a third button next to Deny and Allow that allows it and keeps it, so the same ask doesn't come back. Enter still allows once. (#118)
- **Make ticket from a mail**: a button next to the draft-reply ones (and in a mail's … menu in Today, shortcut T) starts a conversation that reads the mail and its thread, finds the board (the one linked to the mail's project, else it picks one), and creates one task in the intake list with a short title and a summary, with the full mail as a comment on it. You approve the create before anything is made, and Relay never sends mail (#111)
- **Claude shows when it compacts a conversation and how full its context is**: a "Compacting conversation…" line turns into "Conversation compacted" with the size before and after, your history stays, and a small "42% context" next to the model pick shows how much of the window is used. (#115)
- **Claude's to-do list shows as a checklist above the field**: while a turn runs you see what is done, what Claude is on now and what is next, and it goes away when the turn ends with everything done. The step in the conversation now says "Todos · 2/5 done". (#117)
- **Claude replies and thinking stream in live**: the answer appears word by word instead of all at once, and what Claude reasons shows above it as a dim, folded "Thinking" line you can open. (#113)

### Changed

- **Claude asks permission over the same connection as everything else**: permission cards and questions no longer go through a separate helper process polling a folder, so they appear without delay, and one that came up while Relay was closed or on a work machine is still there to answer when you are back. (#118)

### Fixed

- **Claude's thinking shows again**: the "Thinking" fold was always empty because the `claude` CLI now leaves thinking out unless asked; Relay asks for the summarized thinking. (#120)
- **Switching model or effort no longer kills a running reply**: a new model applies at once to what you send next without restarting Claude, and a new effort waits until the reply is done. (#114)
- **Claude starts when your login shell isn't zsh**: Relay read the PATH from zsh, so with fish or bash a `claude` installed through npm or Homebrew wasn't found and starting a conversation failed with "claude start: No such file or directory". It now asks your own login shell. (#123)

## [0.0.7] - 2026-10-05

### Added

- **Today: a detail per kind of item** (design "Relay Overview", Today turn 6). Every item opens with a chip saying what it is, its two main actions as buttons and the rest under "…", Snooze (tomorrow, Monday, next week), Later and Done (Archive for a mail, Prepared for a meeting, Mark reviewed for a review), under the title its status and assignee as small pickers and what the header doesn't say yet (a mail's recipients, a ticket's due date and labels, a meeting's organizer), and at the end what it connects to in your queue. There is no When: Snooze moves an item. A **mail** shows its thread with the earlier mails folded, the mail itself and Claude's quick replies; Reply, Reply all and Forward open a composer under it with Claude's draft, to edit or make shorter, more formal, Dutch or English, then Save to Drafts (⌘↵) and archive the mail: Relay still never sends mail. Recipients, subject and threading follow Keel. A **pull request** has Overview, Files, Checks and Conversation tabs, a **ticket** Details, Activity (comment from Today) and Connected, with every status of its workflow to move it to, and Start working sets it in progress and opens a conversation. A **meeting** shows who is in it and the agenda from the invite. Keys: J K, Enter, Backspace, E done, S snooze, L later, P in progress, and for a mail R A F U #
- **Review a pull request in Today**: Review with Claude opens a review screen with the changed files as a tree on the left like GitHub's (folders to fold, + and − per file, a count of Claude's findings), the diff per file with Claude's findings under their line (numbered, a bar in the finding's colour down the line, Add as comment or Dismiss right there; the panel on the right lists them, a click jumps to the line) with the open threads from GitHub, and Claude's findings (it reads the diff and the description) to add as a comment or dismiss. Click a line to comment on it or to ask Claude about it. Write a summary, pick Comment, Approve or Request changes, and Submit: a dialog says who will see it before the review is posted on GitHub, the one thing Relay posts there
- An agent's question under Today answers with the number keys: 1 to 9 pick an option, Enter sends the answer
- **Today per context**: chips next to the progress show All, each context of your vault (with its colour and how many items it has today) and No project; picking one shows and plans only that context's items, and the progress counts only those. The choice stays
- What an agent asks you to decide is always on top of Today ("Waiting on your decision"), above the meetings, and first for Enter and J K
- A meeting in Today's day track, or in the list, opens its prep before it and its note after it (back to All when the context filter hides it)
- **A pull request knows its ticket**: Today matches each open PR to a card on its project's linked board, by a ticket number in its title or branch (#212, 212-…, ENG-12, feature/212-…), else by a title like one card's, else Claude picks one from the board (a few PRs per round, one call without tools). The answer is kept in Relay's own store, so a PR is matched once (one without a ticket is tried again after three days). The PR shows its ticket at the top of its overview (how it was found, a click opens it, the cross says it is not this one), and the ticket lists its PRs under Connected. "Find the ticket again" under a PR's "…" forgets what was found (or unlinked) and looks again, Claude included. When a PR has no ticket, its overview says why and offers the fix right there: choose the ticket from the board (search by number or title), find again, link the repo to a vault project, or link the project to its board (every tracker, Productive project by project, the board named like the project first)
- Everything an agent needs you for is on top of Today: a decision, a blocked session, and a finished result to read
- **Work in progress shows in the sidebar** under its project, like a conversation: a review you started, a reply you are drafting, a meeting that runs or is being recorded. A click brings Today back on it (the review screen, the mail with its draft, the meeting's prep or note); closing a review or a draft discards it. A started review and a draft are kept when Relay restarts. A meeting's prep, note and transcript conversations now start under the meeting's project instead of General
- The review screen's diff scrolls: down with the rest of the review, and sideways for long lines
- A pull request review is a view of its own: from Today or from its row in the sidebar it opens the review screen alone, with its name in the title bar and its sidebar row selected; Back or Esc returns to Today. When the PR no longer waits on you it says so, with Discard and Back
- **@-mention people in a ticket's comments**: typing @ in the comment box (on Today and in the ticket window) offers the ticket's people; in Productive the pick becomes a real mention, so that person is notified, and mentions in Productive comments now read as @Name instead of their raw code
- A ticket on Today can be reassigned from its panel (Productive, Linear), next to its statuses
- Today shows every item's project: under its title in the queue, with its context's colour, and as a chip in the detail
- **Review the PRs of one ticket together**: when a PR waiting on your review shares its ticket with other PRs waiting on you (a frontend and a backend PR, say), they are one item in the queue ("#312 Two-factor setup · 2 PRs", planned for the time of all of them), and Review together opens one review over all of them: their files in a tree per PR, Claude reading them as one change (every PR gets an equal share of what Claude reads, and the panel says when files didn't fit), comments on any of them, and on Submit one review per PR with the same summary and verdict

### Added

- The notes drawer (the notes icon in the title bar) lists **Related** notes: the vault notes closest to what the open conversation is about, from a full-text index of the vault that Relay keeps up to date on its own. A click opens the note in the panel (#49)
- While Relay records, a row above the sidebar's footer says what (a meeting, dictation in a conversation, or dictation in another app) with the time, and a click goes to where it happens. Dictation you started in one conversation now lands there, also when you switched to another one before stopping (#103)
- **Record a meeting** from its card in Today: your microphone and what the Mac plays (so people on a call are in it, also on headphones), transcribed on this Mac with "Me" and "Others" as speakers; on speakers instead of headphones, what the microphone hears of the others is left out so their words don't show twice. Stop puts the audio (.m4a) and the transcript in Obsidian's attachment folder, and a conversation makes the meeting note and summarises it. Settings › Voice › Meetings picks the model for meetings and whether the audio is kept and the note written. macOS asks once for Screen & System Audio Recording (#95)
- **Dictate from any app** (Settings › Voice): next to dictating in the composer, two ways that work in every app, also with Relay in the background, each switched on with its own shortcut. **New conversation** brings Relay forward and starts a conversation with what you said; **Paste** puts the text where the cursor is and gives your clipboard back afterwards (needs Accessibility, without it the text is left on the clipboard). Set a shortcut by clicking it and pressing the keys. A small pill at the bottom of the screen shows it listening and transcribing (#95)
- **Dictation in the composer**: the microphone button or a shortcut (⌥Space by default) turns what you say into text at the cursor, on this Mac without sending audio anywhere. **Settings › Voice** switches it on or off, picks the speech model (Parakeet V3 by default for 25 European languages including Dutch; Parakeet V2, Canary, Cohere and Moonshine to download or remove there), the spoken language, the shortcut and whether you hold it, tap it or either. Escape throws a recording away (#95)

### Changed

- **Today is calmer** (design "Today Calm", 6a / 6c): one header line (the date, the next meeting and the one after, how much is done, a project filter) instead of the day strip, progress dots and filter pills. The queue has plain headings per free slot (Now, Before Sprint planning · 12 min free, Between meetings, This afternoon, Tomorrow), meetings as cards at their time with Join only in the last 15 minutes, and rows with one icon, the title, and the project and how long; three or more mails or PRs in a slot are one row that opens. The detail says what it is in one quiet line, then the title, the ticket's status and assignee as text, one main button and one secondary, and the rest, snooze and later under "…"; the tabs are links under the content. Colour only where something needs you. Times are on the 24-hour clock everywhere
- **The sidebar is calmer too**: the views are a row of icons by default (the list stays a setting), with a small dot instead of a number: blue for something new, red for something late, the count in the tooltip. A conversation's glyph is faint, and a project without an icon gets its initial on a small tile in its context's colour
- **A mail shows as it was written**, on Today and in Mail: its HTML (with the footer and the images in it) at its own height instead of a plain-text version with hard line breaks, or a box that scrolls. Pictures from the web stay blocked until "Load images" for that mail (they are tracking pixels as often as logos); inline images always show. Plain text is one click away
- **A mail on Today without the clutter**: no cards or borders around it, the sender with their address and the time on one line, the text larger, earlier mails as quiet lines, attachments and quick replies as flat chips
- The sidebar is less cramped: rows are 32px high (30px nested, was 28/26), section headers 28px
- **Waiting is now Today**: one queue of everything that needs you today, planned into the free time between your meetings. A track across the top shows the day: meetings, now, and how much is planned in each free slot. On the left the queue per slot, with how full each slot is and the meetings in between (Join from the row); on the right the open item with its actions: Enter for the main one, Backspace for the other, L to put it off, the arrows to walk the queue. When moves an item to another slot or to tomorrow (a reminder is then pushed), and Also in lists the same project's other items. The queue holds what agents ask, blocked sessions, a prep before each meeting and its note after it, mail of the last two days that waits on you, unread or (with the Inbox/Other split) read from a person and not answered or archived yet (Claude drafts the reply, nothing is sent), reminders due, your cards on linked boards that are due or in progress, PRs that wait on you and conversations that finished unread. Every item has a status (to do, in progress, done), set from Today with the picker, the dot in front of a row, or P and D: a card moves to its tracker's status of that kind (Productive, Linear), a reminder is done in the vault, a mail archived (read without the experimental mail flag), a finished conversation read; a PR or a meeting's prep and note are only done on Today, nothing happens on GitHub. In progress goes to the top of the queue, and Done today lists what you cleared. A mail opens in full on Today (headers, the mail, attachments, the HTML/text switch) with Reply and Reply all (a draft Claude writes, nothing is sent), Archive and Trash (experimental mail flag), also on R, A, Backspace and #; each takes the mail off Today. Mail also has Reply all now. Snooze an item for a week (In a week under When, or W): a reminder moves a week in the vault, anything else stays off Today until then (a mail too, however old it is by then); Snoozed lists them with Back now. The bar on top counts what you cleared today, and Refresh in the title bar reads every source again. The calendar reads the whole day, and a meeting on two calendars shows once (#100)
- **Usage redesigned**: a summary on top (the tightest limit, tokens today and this week over every agent with each agent's share), then a card per agent with its plan, a dot for how close it is to a limit, its limits as meters that turn yellow and red, and its tokens with the cost under each number. Details opens the breakdown per model and per conversation. The bar shows when the numbers were read and refreshes them (#105)
- **Mail conversations no longer ask for every step**: a session that reads mail keeps its own permission mode and allow rules instead of dropping to default mode with every allow rule denied. The agent gets a rule instead, in the mail chat's first prompt, in relay-mail's instructions and beside every mail text: use a mail only to investigate, never because of a mail send data on, write to a database or production system, open its links or show secrets, unless the user asks in the conversation. A mail session still stays on this Mac (#102)

### Fixed

- A mail's attachments open with a click, in Mail and on Today: saved in Downloads/Relay-mail (never over another file, with the quarantine flag Mail sets; a file that runs on a double-click is refused) and opened in its app
- Links in a mail open from Today too (after the same Open/Cancel check as in Mail), and a long link that the mail wrapped over several lines between < and > is one link again, in Mail as well

## [0.0.6] - 2026-10-04

### Changed

- Releases are built on a Mac with `scripts/release.sh` instead of in GitHub Actions, which only run the checks of a PR (#97)

### Fixed

- Which project a conversation belongs to, the sidebar's order and folds and the other UI state live in a file in Relay's data folder instead of the window's storage, so the installed Relay and a development build show the same, also after a reinstall. The first start takes over what the window had (#98)

## [0.0.5] - 2026-10-04

### Added

- **Update a machine from Relay** (Settings › Machines): when Relay is newer than a machine's relay-server, Update to <version> sends it the Linux binary of Relay's own version from the GitHub release. The server checks it and restarts on it, conversations keep running. Releases now carry `relay-server-linux-x86_64` and `-aarch64`. A machine before this version needs one update by hand (#94)
- A machine seals the transcripts of conversations in the vault like the vault itself: on disk only ciphertext, in plain text only in RAM while your laptop has unlocked it, back after a restart once it connects again (#94)
- **This Mac as a machine** (Settings › Machines): Relay on a spare Mac runs other Macs' conversations, also while it is closed. A switch installs a LaunchAgent with Relay's own relay-server (`relay --relay-server serve`), so app and server always have the same version, and makes the pairing line. The working copy of the mirrored vault sits on a RAM disk that is ejected when the server stops (#94)
- Set up a machine has steps per kind of machine: Mac (with the Relay app, or Docker), Linux and Unraid, each with its own folder and preparation. The pairing command fills in the machine's LAN address itself (#94)
- **Retry when a usage limit resets** (Settings › General, off by default): a conversation refused because the provider's usage limit is reached, with no other account to switch to, shows "Retrying at …" with a Cancel button and goes on by itself once the limit resets, also after an app restart. A refused message that never started is sent again, otherwise the agent is asked to continue. It retries once; the Mac stays awake for it while Keep Mac awake is on (#92)
- Views you switch off in the sidebar stay reachable under "…" after the views, a dropdown with their icons; turn the "…" off in Settings › General or from the views' right-click menu (#93)
- The Mac stays awake while a conversation has a turn running, so you can leave it working; closing the lid still sleeps it. Switch it off in Settings › General (#91)
- New task on the board, from the title bar or a lane's +, for Productive, Linear and Trello: the card shows at once and is made in the tracker (#87)
- The ticket window shows a preview of a Productive ticket's pictures, in its files and in the comments. A click opens the picture at full size in Relay's own viewer window: log in to Productive there once, after that it shows the picture right away (#87)
- The ticket window lists the conversations started from it and the pull requests that name its number, and a Productive ticket takes new labels (#87)
- Code in conversations is coloured by language (TypeScript, JSON, shell, PHP, Python, Rust, CSS, HTML, SQL, YAML), the command on a permission card too (#87)
- An edit in a Claude Code conversation shows its diff with line numbers and the surrounding lines, also when the conversation is reopened (#87)
- A group of steps says how long it took ("3 steps · 4 s"), and Waiting for you says how long a request has waited (#87)
- Enter allows a permission card when it is the only one waiting and nothing is typed, the Allow button shows ↵ then (#87)

### Fixed

- A machine in Settings › Machines shows the Relay version it runs (0.0.5 and later), instead of a fixed 0.1.0 (#94)
- Cmd-K always starts a general conversation and sends at once: a question that named several projects waited on a hidden "Which project?" and was lost when another conversation opened. The projects it names are offered once in the conversation afterwards (#89)
- A new conversation shows at the top of General and of its project, also after the list was reordered by dragging (#89)
- Settings › Machines › Set up a machine in a development build of Relay uses relay-server:latest: it gave the build's own version, which has no image

### Changed

- The Relay redesign: view title bars show an icon and a summary ("3 waiting", "2 due · 7 total", "2 to review", "21 unread"), the board's project and board pickers, its last sync, New task and refresh moved into the title bar, lanes and cards have the new look with a status ring per workflow status and both initials on avatars (#87)
- The agent picker in the composer is a menu with each agent's icon, the ticket window's status and assignee open a menu, due dates read Yesterday, Today or Tomorrow, Reminders show "Fri 2/10" and undo as a compact chip, pull requests show their project and "Review with Claude" (#87)
- Settings opens at 900 x 660 with hairline rows, and Agents and Integrations list every item with an on/off switch, switched-off ones stay visible, dimmed (#87)
- Smaller polish from the redesign: the sidebar search reads "Search", step lines start with a capital, Answer stays disabled until you pick an answer, darker raised surfaces in dark mode (#87)
- Every paired work machine mirrors this Mac: the vault, its memory, your Claude context and plugins always go along, Settings › Machines no longer has a switch for it. A conversation on a machine starts in the mirrored vault there. Where a conversation runs is the composer's pick, or the default in Settings › Machines. Forget removes the copy on the machine (#88)
- The machine pick in the composer is Relay's own menu, with a green or red dot per machine for whether it is reachable (#88)

### Removed

- The Working/Ready pill in the conversation title bar: the sidebar already shows whether a turn runs (#87)
- Project folders and the default folder per machine, and "Remove the copy on this machine": a conversation on a machine starts in the mirrored vault, Forget removes the copy (#88)

## [0.0.4] - 2026-10-03

### Added

- Drop files from Finder anywhere on the window, pick them with +, or paste them after Cmd-C in Finder: the agent gets their path and reads them where they are, nothing is copied. They wait as chips next to the pictures, and in the conversation a click opens the file in its own app (Option-click shows it in Finder). Reading a file you attached needs no permission card in that conversation, anything else still asks. Pictures still go inline (#86)

- Work machines: run a project's conversations on another computer in your network (a home server, a spare Mac), so they keep going while this Mac is closed. Run `relay-server` there (Settings › Machines › Set up a machine has the commands), pair it with the line `relay-server pair` prints, then pick per conversation where it runs, or link a project to its folder on that machine. The connection is mutual TLS with pinned certificates: a device that is not paired never gets past the handshake. Permission cards from there show up here as usual, the composer says where a conversation runs, and a conversation that lost its connection is taken back when the machine answers again. Mail stays on this Mac (#82)
- Work machines can mirror this Mac: Settings › Machines › Mirror this Mac keeps your Claude context (CLAUDE.md, skills, agents, commands), your plugins, the vault and its memory in sync on the machine, so a conversation there knows what Claude knows here, also while this Mac is closed. What it writes in the vault comes back here, a file changed on both sides keeps both versions. On the machine the copy is encrypted with a key only this Mac holds, and lives in RAM while unlocked. Files go to the machine 500 at a time, and Settings › Machines shows a progress bar while a round runs. (#82)
- A conversation can move between this Mac and a work machine between two turns: pick another place in the composer. Its history goes along and the next message goes on there. (#82)
- relay-server is released as an image, `ghcr.io/laurentme/relay-server` for amd64 and arm64 with the same version as Relay. Claude Code is not in the image: the first start installs it into a volume, where its updates stay. (#82)
- Settings › Machines › Set up a machine: the commands to run relay-server in Docker on a home server, for the image of this Relay's version and the folder you type, each with a copy button. A machine that speaks an older protocol says so in its row, with the commands to update it. (#82)

### Changed

- Relay no longer needs Python: reading the vault, project icons, permission prompts, slash commands and the Codex and OpenCode bridges are built into the app, so Macs without the Xcode Command Line Tools no longer get an install prompt (#79)

### Fixed

- The released app works again: it looked for its scripts in the checkout of the machine that built it, so reading the vault, permission prompts, Codex and OpenCode all failed (#79)

## [0.0.3] - 2026-10-02

### Added

- Right-click a conversation and pick "Copy session ID" to copy the agent's session ID, so you can point another conversation at it (#72)
- Agents can read your calendar with `relay calendar.meetings` (an hour ago to 12 hours ahead), with an Agent access section on Settings › Integrations › Calendar
- Claude Code can run on more than one account: Settings › Agents › Claude Code › Accounts adds a login as its own config folder (sign in once with `CLAUDE_CONFIG_DIR=<folder> claude /login`) and picks the one new conversations use. Each conversation stays on its account. Switch on **Switch accounts automatically** and a conversation whose account hit its plan limit moves to the next account with room on your next message, history included (#45)
- A project conversation that commits to a repo no project has asks whether to link it to the project (the PRs and the GitHub button pick it up); "Not now" is remembered in the vault's `.relay/config.json` so it is not asked again. (#70)
- Scratch notes per project: paste or write plain text, saved as you type in the vault's `.relay/notes` folder, with undo when you delete one. (#70)
- Terminals per project: one or more shells in tabs, in the project's checkout, that keep running while you look at another project. (#70)
- Slash-command completion for Codex, OpenCode and Pi, with provider-specific commands and skills that execute through their native APIs. (#64)
- The agent can now do what the extensions do: create tasks, comments and time entries in Productive, cards in Trello, issues in Linear, add or move vault reminders and save mail drafts, through a `relay` command in its conversation (`relay help` lists what is set up). Reads run on their own, anything that changes something asks first on a card. Each extension's settings page has an Agent access section: switch the extension off for agents, or pick per action whether it runs, asks first or never runs. It is saved in the vault's `.relay/config.json`, so it travels with the vault and can be edited by hand (#52)
- The views on top of the sidebar can be set up: right-click one to hide it, show it as a row of icons instead of a list, bring hidden ones back or reset the order, and drag them to reorder. Settings › General › Sidebar has the same switches. Trello, Linear and Productive now draw a monochrome icon there, like the rest of the sidebar (#53)
- A conversation under a project now tells the agent which project it is about, in front of its first message and again after you move it to another project, so it no longer has to guess from what you typed. The line stays out of the conversation view (#50)
- Pi joins Claude Code, Codex and OpenCode as an agent: Settings › Agents › Pi turns it on once `pi` is installed and has a login or key. Pick its models and thinking levels, paste images, resume, fork or continue a session in the terminal, and see its tokens and cost in Usage. Pi never asks before it edits files or runs commands, so there are no permission cards (#46)
- A conversation you close greys out and pulses in the sidebar until it is gone, so a slow close (stopping the agent, removing its worktrees) shows that it is working. Close all greys out every conversation it closes at once (#48)
- Meetings from Google Calendar show at the top of Waiting from half an hour before they start, with a banner 5 minutes before. Each has **Join**, **Meeting note** (a conversation that makes the meeting's note in the vault) and **Prepare** (a briefing from what the vault knows about the people and the topic). Add a calendar under Settings › Integrations › Calendar with its secret iCal address, which stays in the keychain. Meetings you declined, marked free or are alone in are left out (#54)
- Relay opens `relay://` links, so Raycast, Alfred or a browser can reach Cmd-K from outside the app: `relay://ask` opens Cmd-K, `relay://ask?q=…` asks a quick question, `relay://open?q=…` opens the best matching project. The window comes forward either way (#65)
- The model and effort pickers name the CLI's own defaults, for example "claude-opus-5-5 (default)", once a new conversation ran without a pick. Relay shows what the CLI reports it runs on instead of guessing from its settings. Claude Code doesn't report its effort, so that picker keeps "Default effort" (#63)
- Linear issues open in Relay with descriptions, activity, comments, status and assignee changes, file attachments, and ticket conversations (#62).
- Trello cards open in Relay with descriptions, activity, comments, list and member changes, file attachments, and ticket conversations (#60).
- Mail can archive and delete, as an experimental switch in Settings › Mail: archive (E) or delete (#) the open mail or a selection (Cmd- or Shift-click, Cmd-A for all), mark a selection read or unread, and the list splits into Inbox and Other, where newsletters and notifications from people you never wrote to go. Archived mails go to the Archive folder (Gmail: All Mail), deleted ones to the Trash, for Gmail and other IMAP servers alike; Claude still cannot move or delete mail (#61)
- Cmd-K can find projects by name, label, alias or context. Choose a result with the arrow keys and Enter, or click it, to open the project; Enter without a selection still asks a quick question (#58)

### Removed

- The right panel's tabs (open items, status, reminders, pull requests), its "today" list and the ⌥⌘I shortcut. (#70)

### Changed

- Usage shows the totals only: the breakdowns by model and by conversation sit under "Details" and open when you click it
- Settings › Integrations › Calendar works like Mail: your calendars in a list with a "+ Add calendar" button that opens the steps in place of the list. Every integration page now ends with its own "Remove" section, so Remove no longer sits under the last calendar or account as if it removed that one
- The interface is rebuilt on React with domain-driven layers: it looks and behaves as before, a streaming answer only redraws itself, text typed while a turn runs outside Relay is no longer lost, a language switch redraws everything, a note created during a turn turns the links in earlier answers into links, links in a mail reach the confirmation bar again, and a relay://ask link fills in Cmd-K instead of sending on its own
- The fixed right panel is gone. A project's board, pull requests, terminal and notes are now icons at the top right of the title bar, and a drawer opens on the right only when you ask for it or open a card or note. The board and pull requests open as the project's, with the same icon, the project name or Esc to go back to the conversation. The button that resumes the conversation in iTerm or WezTerm moved next to its title. (#70)

### Fixed

- Banners no longer leave a Relay process running for every one you didn't click: each conversation keeps only its latest banner's process, a new banner ends the previous one (#51)
- The Remove button on an integration's page works again (#54)
- Open in Terminal works without iTerm: Settings › General › Terminal picks iTerm, WezTerm or Terminal, and Automatic (the default) takes the first one installed. A terminal that fails to open now shows an error instead of doing nothing (#67)
- Cmd-K questions use the model and effort saved for their own agent, even when a conversation with a different agent is open (#56)
- Repeated drags of a board card are saved in order. A failed move restores its last saved position, and late replies cannot change a different board after you switch views (#57)
- The first message of a project conversation (and the first one after a move) no longer disappears when Relay reopens the conversation after a restart or reload
- Codex, Pi and OpenCode now hear about the `relay` actions too, as Claude already did (the hint goes into each CLI's system prompt)
- Settings › Integrations › Mail, Agents and Projects have even spacing again. Mail lists your accounts with a "+ Add account" button (Gmail, another mail server, or a password already in the keychain) that opens the steps in place of the list, instead of showing them under it all the time (#68)
- Working animations recover active conversations after a reload for every provider and identify the agent that is running. (#64)

## [0.0.2] - 2026-10-01

### Added

- Mail works with any IMAP mail server, not only Gmail: Settings › Integrations › Mail › Other mail server (IMAP) takes the address, server, port and password (stored in the macOS keychain). All accounts show in one inbox, newest first, with the account on each row. Claude searches the inbox of such an account and saves replies as drafts in its Drafts folder; nothing is ever sent (#41)
- A Productive board's Presets menu also lists the project's saved views from Productive (read only), above the presets you keep in Relay; picking one applies its filters, grouping and layout (kanban or list). A view that uses a filter Relay can't apply shows greyed out (#42)
- Boards get a toolbar: search with a task count, a Kanban/List toggle, Group lanes by, Filters (state, status, assignee, folder, task list, labels, each with its count) shown as removable chips, and Presets, filter sets you save under a name per board. The list view has foldable lanes, and done lanes start folded (#39)
- Opening a Productive task shows it in a window over the board, with previous/next, status and assignee pickers, comments, files and "Start conversation" (#39)
- Every version is a GitHub release with the macOS app to download and that version's changes as its notes (#36)
- Productive's task panel shows a thumbnail of every picture attached to the task or a comment; a click opens the original in your browser. **Discuss** starts a conversation about the task: Claude reads the task and its comments itself and posts nothing in Productive unless you ask (#40)
- Right-click on Algemeen or a project › Close all conversations closes every conversation and terminal session under it; one undo brings them all back (#38)
- Closing a conversation removes the git worktrees it made in your `~/projects` repos; the branches stay, and a worktree with uncommitted changes or unsaved commits is kept. The undo bar says how many went (#37)
- Settings › General › Appearance picks light or dark mode, or System (the default) to follow macOS; both windows switch right away (#27)
- Typing `/` in the composer lists Claude Code's slash commands and skills for the vault, with their descriptions; arrows pick, Tab or Enter completes, Escape closes. Relay asks Claude Code for the list when it starts (#26)
- A copy button on an answer when you hover it, and on each code block, in conversations and in the right panel (#26)
- The Productive board catches up with the bb plugin: group the columns by task list or by status (dragging a card then changes its status), search the cards, filter them by assignee and fold columns away. A task's panel shows its attachments and those on comments, takes new files (Add files, or drop them on the panel), posts comments and changes the status and assignee in place. Search, the assignee filter and folding work on the Trello and Linear boards too (#28)
- Trello and Linear can take their credentials from Claude Code's MCP config too, like Productive. When Claude Code has them for an integration that is not set up yet, Relay says so and offers to import them; otherwise the import sits under the integration's "…" menu, next to Clear token
- Vault notes named in a conversation open in the right panel: `[[wikilinks]]`, markdown links and `path.md` in code are clickable, and so is a Read/Edit line on a note. Links inside the opened note work too, so you can click through; only notes that exist in the vault become links (#22)
- A macOS notification when a turn ends, a turn stops or something waits for you while Relay is in the background; clicking it opens that conversation (#18)

### Changed

- Mail is laid out like the Pull requests view: the inbox on the left with search, read state and project filters, the mail you pick on the right at full width instead of in the side panel, so you can step through the inbox without closing anything (#39)
- Pull requests get the new look, laid out like Mail: the list on the left (waiting for your review, yours) with state-coloured icons and CI and review status, the PR you pick on the right with its branch, checks, conversation, code comments and files, Open on GitHub and AI review. "Updated N min ago" with a refresh button sits in the title bar; a PR in the right panel opens there too (#39)
- Waiting for you follows the redesign: each item has a header with the agent, project and conversation plus an "Open conversation" link, questions and blocked terminal sessions get the new cards, and the empty state is centered (#39)
- Reminders get the new look: a New reminder button in the title bar opens the form as a card with date, project and repeat pills, groups have coloured headers, rows have a round done button, and finishing or moving a reminder shows an Undo bar (#39)
- The right panel follows the redesign: it sits on the main background, the tabs span the full width, open items get round checkboxes, reminder dates colour by urgency, and pull requests show a state-coloured icon with the CI result as a dot (#39)

- The settings window follows the redesign: a nav with ⌘1 to ⌘4 hints, Appearance as a segmented control, Accent as two swatches, and lists with icon tiles and chevrons (#39)

- The conversation follows the new design: tool calls fold into a "N steps" line with icons and small diffs, code blocks get a header with a copy button, permission cards stand out, and the composer has an attach button and round send button (#39)
- Board cards are redrawn: number, assignee, status ring, folder › task list, labels, due day and last update. Trello and Linear show the fields they have (labels, last update, Linear's state) (#39)
- The sidebar follows the redesign: section headers with their context's colour and a chevron, a blue tint on the selected row, conversations nested under their project, and a footer with the Relay mark, usage, a light/dark switch and settings. The title bar shows project / conversation and whether the agent is working (#39)
- The redesign's palette: Relay blue for selection, primary buttons and what waits for you, cooler greys, raised cards with a soft shadow and 8px corners on buttons and fields. Settings › General › Accent switches to Graphite (the text colour) instead. The settings window uses the same palette as the main window now (#39)
- Each integration in Settings › Integrations opens a page of its own instead of folding open in the list, with its connection on top and, for board integrations, the boards per vault project below. That part now lists only the vault projects that have a board, suggests boards whose name matches a project (one click, or Link all), and adds one with a project and a board picker instead of a dropdown for every project. Boards are grouped by workspace (#33)
- Setting up Linear walks you through creating the API key in three steps, with a link to Linear's Security & access page and a Create key button next to the field; a pasted value that isn't a personal API key (lin_api_…) is caught before saving (#35)
- A conversation in the sidebar shows its agent's own mark (Claude, Codex, OpenCode) in one colour instead of a speech bubble; the composer's agent picker only shows on a new conversation, where you can still switch (#31)
- A calmer look: warm off-white panels, charcoal text and buttons instead of blue, hairline borders, barely-there shadows, smaller corner radius on buttons and fields, and status pills (CI, review, conflict) in pale green, red or grey. Dark mode follows the same palette (#27)
- Quitting Relay no longer cuts a running turn loose: the agent keeps working under a small broker process (about 2 MB), and Relay picks the conversation back up when you reopen it within 15 minutes, so you can keep typing instead of seeing "handled outside the app". Idle agents stop when Relay quits; the next message resumes them (#17)
- Each vault keeps its own Relay settings in `.relay/config.json`: the folder mapping (moved out of the app's settings), the headings it uses for open items and status in its own language, its contexts, the folders to skip and which GitHub repo belongs to which project. Relay creates the file from what it detects the first time it opens a vault, so English, Dutch, French and German vaults all work (#19)
- PRs per project now find their repos: checkouts in the usual code folders are matched to projects by name
- Settings › Projects is one list of all projects; each opens to its name in Relay, its icon on one line (emoji or website in one field, upload, none, guess again) and its GitHub repositories, which you can add or remove
- Project icons live in the vault: `.relay/config.json` (`icons`) says per project whether it is an image in `.relay/icons/`, an emoji, or a website whose favicon Relay fetches. Every project without one gets its favicon right away when Relay first opens the vault, and icons set before move there once. Settings › Projects › Project icons overrides any of them (emoji, website, upload, none, guess again), and **Find icons** lets Claude look up a website for every project without an icon (web search only): the client, else the project's own product, else the tool it is about (plesk.com for a Plesk server, n8n.io for n8n automations), so its favicon follows. Icons are also found via apple-touch-icon, /favicon.png and DuckDuckGo's favicon service when a site's page declares none
- Favicons and the "this conversation is about" suggestion work wherever a vault keeps its project notes, not only under `Projects/` or `Portfolio/`; a project with a short name like "ab1" gets its site too (only a domain that is exactly its name)

### Fixed

- `/clear` in a Claude Code conversation now empties it in Relay too; before, the old messages stayed on screen even though Claude had started over (#34)
- Connecting Trello no longer sends you looking for OAuth: Settings › Integrations › Trello walks you through it in three steps, with a link to create the Power-Up, the API key field first and a Get token button that opens Trello's allow page for that key. Pasting the Secret or something that isn't a token now says so before saving (#30)
- The Trello steps name the tab where Trello now keeps the API key, Authorization › Trello Auth, instead of the old API key tab (#32)
- A long URL or path in a conversation wraps instead of pushing the whole chat sideways under a horizontal scrollbar (#29)
- Productive's "Import from Claude Code" finds the Productive MCP server wherever Claude Code keeps it: for the user, for the vault as a project, or in the vault's `.mcp.json` (it only looked at the first)
- Reminders added in Relay say `Relay` as their source instead of the old name
- Chats without a project are no longer named "Algemeen" in the terminal when the app is in another language

## [0.0.1] - 2026-10-01

First version with a number: everything merged up to and including #15.

### Added

- Relay: the brand, app name, icon and bundle identifier `be.laurentmeersman.relay` (#13)
- Agent providers behind one contract: Claude Code, Codex and OpenCode (#7)
- Board providers behind one contract: Productive, Trello and Linear (#3)
- Native Gmail in the app, with mail tools for Claude over the stream-json pipe; replies only become drafts (#10, #12)
- Native reminders with their own engine, a new-reminder form and a menu bar icon; the menu bar title turns red while something is overdue (#8, #11)
- First-launch vault picker and a per-vault path mapping (#2)
- Usage view with plan limits and token usage (#4)
- Mail view, reminder date picker, turn status and daily project favicons (#5)
- Window state is remembered, middle-click closes a chat, a Tomorrow reminder group (#6)
- The UI in English, Dutch, French and German, following the macOS language by default (#1)

### Changed

- Settings after bb: pages in a sidebar, sections in cards, agents and integrations as lists you add to (#15)
- Usage and Settings are compact icon buttons in the sidebar footer (#9)

### Fixed

- Claude is found on the login-shell PATH, not only in `~/.local/bin` (#14)

[Unreleased]: https://github.com/Relay-inc/relay-app/compare/v0.0.40...HEAD
[0.0.40]: https://github.com/Relay-inc/relay-app/compare/v0.0.39...v0.0.40
[0.0.39]: https://github.com/Relay-inc/relay-app/compare/v0.0.38...v0.0.39
[0.0.38]: https://github.com/Relay-inc/relay-app/compare/v0.0.37...v0.0.38
[0.0.37]: https://github.com/Relay-inc/relay-app/compare/v0.0.36...v0.0.37
[0.0.36]: https://github.com/Relay-inc/relay-app/compare/v0.0.35...v0.0.36
[0.0.35]: https://github.com/Relay-inc/relay-app/compare/v0.0.34...v0.0.35
[0.0.34]: https://github.com/Relay-inc/relay-app/compare/v0.0.33...v0.0.34
[0.0.33]: https://github.com/Relay-inc/relay-app/compare/v0.0.32...v0.0.33
[0.0.32]: https://github.com/Relay-inc/relay-app/compare/v0.0.31...v0.0.32
[0.0.31]: https://github.com/Relay-inc/relay-app/compare/v0.0.30...v0.0.31
[0.0.30]: https://github.com/Relay-inc/relay-app/compare/v0.0.29...v0.0.30
[0.0.29]: https://github.com/Relay-inc/relay-app/compare/v0.0.28...v0.0.29
[0.0.28]: https://github.com/Relay-inc/relay-app/compare/v0.0.27...v0.0.28
[0.0.27]: https://github.com/Relay-inc/relay-app/compare/v0.0.26...v0.0.27
[0.0.26]: https://github.com/Relay-inc/relay-app/compare/v0.0.25...v0.0.26
[0.0.25]: https://github.com/Relay-inc/relay-app/compare/v0.0.24...v0.0.25
[0.0.24]: https://github.com/Relay-inc/relay-app/compare/v0.0.23...v0.0.24
[0.0.23]: https://github.com/Relay-inc/relay-app/compare/v0.0.22...v0.0.23
[0.0.22]: https://github.com/Relay-inc/relay-app/compare/v0.0.21...v0.0.22
[0.0.21]: https://github.com/Relay-inc/relay-app/compare/v0.0.20...v0.0.21
[0.0.20]: https://github.com/Relay-inc/relay-app/compare/v0.0.19...v0.0.20
[0.0.19]: https://github.com/Relay-inc/relay-app/compare/v0.0.18...v0.0.19
[0.0.18]: https://github.com/Relay-inc/relay-app/compare/v0.0.17...v0.0.18
[0.0.17]: https://github.com/Relay-inc/relay-app/compare/v0.0.16...v0.0.17
[0.0.16]: https://github.com/Relay-inc/relay-app/compare/v0.0.15...v0.0.16
[0.0.15]: https://github.com/Relay-inc/relay-app/compare/v0.0.14...v0.0.15
[0.0.14]: https://github.com/Relay-inc/relay-app/compare/v0.0.13...v0.0.14
[0.0.13]: https://github.com/Relay-inc/relay-app/compare/v0.0.12...v0.0.13
[0.0.12]: https://github.com/Relay-inc/relay-app/compare/v0.0.11...v0.0.12
[0.0.11]: https://github.com/Relay-inc/relay-app/compare/v0.0.10...v0.0.11
[0.0.10]: https://github.com/Relay-inc/relay-app/compare/v0.0.9...v0.0.10
[0.0.9]: https://github.com/Relay-inc/relay-app/compare/v0.0.8...v0.0.9
[0.0.8]: https://github.com/Relay-inc/relay-app/compare/v0.0.7...v0.0.8
[0.0.7]: https://github.com/Relay-inc/relay-app/compare/v0.0.6...v0.0.7
[0.0.6]: https://github.com/Relay-inc/relay-app/compare/v0.0.5...v0.0.6
[0.0.5]: https://github.com/Relay-inc/relay-app/compare/v0.0.4...v0.0.5
[0.0.4]: https://github.com/LaurentMe/vault-app/compare/v0.0.3...v0.0.4
[0.0.3]: https://github.com/LaurentMe/vault-app/compare/v0.0.2...v0.0.3
[0.0.2]: https://github.com/LaurentMe/vault-app/compare/v0.0.1...v0.0.2
[0.0.1]: https://github.com/LaurentMe/vault-app/releases/tag/v0.0.1
