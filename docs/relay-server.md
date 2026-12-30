# Running a relay-server

A relay-server keeps your team's workspaces in sync and can run Relay conversations while laptops are closed. It runs
in one of two roles, chosen when it is set up: personal (your own devices, the workspaces end-to-end encrypted, the
server reads nothing) or team (accounts by email, the server keeps the workspaces readable, see
[workspaces.md › Two roles](workspaces.md#two-roles)). This guide sets one up on a Linux box with Docker in about fifteen minutes, with one compose file
([`deploy/relay-server/compose.yml`](../deploy/relay-server/compose.yml)). A machine of your own with Docker (Linux,
Unraid, or a Mac with Docker Desktop or OrbStack) takes the same route: Add a server › A machine of your own shows these
commands with your folder and this Relay's version filled in. A second Mac can also be a machine with the Relay app
itself, without Docker. How the server works and what it can and
cannot see: [packages/relay-server/README.md](../packages/relay-server/README.md) and [workspaces.md](workspaces.md).

## Requirements

- A Linux box (amd64 or arm64) that stays on, with 1 GB of RAM to spare and disk for the workspaces.
- Docker Engine 25 or newer with the compose plugin (`docker compose version`). On Unraid, the Docker Compose Manager
  plugin.
- One TCP port the Macs can reach (47800 by default).
- Outbound HTTPS at the first start: the container installs Claude Code then. A server that only holds workspaces
  never uses it, and starts without it when the download fails.
- Relay on the Macs at the same version as the server. The image tag is the Relay version it belongs to.

## Install

```sh
mkdir relay-server && cd relay-server
base=https://raw.githubusercontent.com/Relay-inc/relay-app/main/deploy/relay-server
curl -fsSLO "$base/compose.yml" -O "$base/backup.sh" -o .env "$base/.env.example"
chmod +x backup.sh
docker compose up -d --wait
```

`.env` holds what you can change: the name Relay shows for the machine (`RELAY_HOST`), the port (`RELAY_PORT`), the
RAM for the mirror's working copy and another image tag. `--wait` returns once the healthcheck passes.
`docker compose ps` shows `healthy`, `docker compose logs` shows `listening on 0.0.0.0:47800`.

While the image is private (see [The image](#the-image)), log in first with a GitHub token that has `read:packages`:
`docker login ghcr.io -u <your GitHub user>`, the token as the password.

The healthcheck is `relay-server health`: a TLS handshake with the server's own certificate on its port and one
request. It needs a relay-server that has the command, an older image prints its usage and passes.

## Open the port

Allow TCP on `RELAY_PORT` from where the Macs are: the office network, the VPN, or your home addresses. The server
speaks only mutual TLS with pinned certificates, a device that is not paired fails in the handshake, but there is no
reason to show the port to the whole internet.

On the box itself, with ufw:

```sh
ufw allow from 192.168.1.0/24 to any port 47800 proto tcp
```

At a cloud provider, an ingress rule on the box's network (security list, security group or firewall rule):

| Direction | Protocol | Source                                      | Port  |
| --------- | -------- | ------------------------------------------- | ----- |
| Ingress   | TCP      | `203.0.113.0/24` (your office or VPN range) | 47800 |

Give the box a DNS name (`relay.example.com`) and pair with that name. Moving to another box is then a DNS change,
not a new pairing for every Mac.

## First pairing

```sh
docker compose exec relay-server relay-server pair --host relay.example.com
```

It prints a `relay://` line that works once, for 10 minutes. Paste it in Relay on your own Mac: the workspace menu › Add a server…, A machine of your own, Pair (Join takes it too).
Tick Only for workspaces when this Mac should use the server for workspaces and nothing else.

Everyone else joins through a workspace's invite link and needs no pairing line.

Conversations on this machine need a Claude login, a server for workspaces only does not. On the machine's page in
Relay (an organisation's server: its Server tab), Claude login › **Sign in…**: the server runs `claude auth login`,
Relay shows its sign-in link, you sign in in your browser and paste the code the page shows back into Relay. The login
stays in the volume. The page says as whom the server is signed in, and Sign in again… switches the account. By hand
it is still `docker compose exec -it relay-server claude`, then `/login`.

**Codex** runs there too. It is not installed by itself: on the machine's page (an organisation's server: its Server
tab), Keep it up to date › **Install Codex** runs OpenAI's own installer on the server, into the volume. Then ChatGPT
login › **Sign in…**: the server runs `codex login --device-auth`, Relay shows its link and a code, you sign in in your
browser and enter the code there. By hand: `docker compose exec relay-server codex login --device-auth`. On Relay on a
Mac or Windows as the machine it is that computer's own Codex and login.

Each device's Codex conversations are in a folder of their own inside its working copy, with links to the server's
login and settings, so their sessions are sealed on disk as Claude Code's are. A Codex conversation
stays on that machine's login: at its limit it waits for the reset. It moves between your Mac and the machine as one with
Claude Code does (Runs on), when both are signed in to the same ChatGPT account.

A paired phone starts Codex conversations there too: New asks for the agent once Codex is signed in on the machine and
switched on in Relay on your laptop, which has been open since (it sends its Codex settings and models along, as it does
Claude Code's).

**Codex's sandbox in the container.** On a Mac Codex runs its commands in a sandbox and only asks to leave it. Docker's
default seccomp profile does not let a container make one. Relay notices, and Codex then runs there without a sandbox
and asks before every edit and every command (codex 0.179: `ls` too), whatever approval you picked, except when you
picked no sandbox yourself (Settings › Agents › Codex). The machine's page says so. To have the sandbox, give the
container what it needs in `compose.yml` and recreate it:

```yaml
security_opt:
  - seccomp=unconfined
  # on a host with AppArmor (Ubuntu, Debian), not tested:
  # - apparmor=unconfined
```

That takes a layer of Docker's own away from everything in the container, Claude Code's commands too, so it is off by
default. It needs an image with bubblewrap: one from this version or newer.

## A team server

Instead of a first pairing, on a fresh volume:

```sh
docker compose exec relay-server relay-server team you@example.com --host relay.example.com --name "Example Studio"
```

`--name` is the organisation's name every Mac shows (in the workspace menu, on invites, in "Example Studio can read").
It is optional: an organisation admin sets or changes it in Relay too, and without one Relay shows the host.

The server is a team server from then on and pairs no devices. The line it prints is an invite link for one device of
that address, which is an organisation admin. In Relay: the workspace menu at the bottom left › Add a server…, A server for an
organisation walks through these steps and ends with that link: paste it, Log in. Join takes it too. Run the command again for a new link (a second Mac, or to get back in).

Then, in Relay, on Organisations and servers (Settings › Servers; the workspace menu opens it there too), the
organisation's tabs:

- **People**: the accounts (turn off, make organisation admin), open invites, and Invite people: addresses, an
  organisation role and a role per workspace. A new address gets a link for one of its devices, which you send
  yourself. The server sends no mail. An address that has an account is only added.
- **Workspaces**: every workspace, New workspace… (with or without history, chosen here and for good), and on a
  workspace's page its members and their roles.
- **Sign-in**: invite links only, Google or Microsoft Entra ID, with the steps in the provider's console. With one set,
  anyone with an account logs in with the server's sign-in link (Copy sign-in link) and their organisation account,
  without an invite.
- **Server**: the commands to update, back up and restore it, run on the box.

For Google, make an OAuth client of type Desktop app in the Google Cloud console and give the client ID and your
Google Workspace domains. For Entra, register an app with a Mobile and desktop redirect URI `http://localhost`, and
give its application (client) ID and your tenant ID. Neither needs a client secret. The server checks every ID token
itself (issuer, audience, expiry, the nonce bound to the device, the tenant or the domain), so it needs outbound HTTPS
to the provider for its keys.

### An organisation from a server you have

A server that already holds shared workspaces can't run `relay-server team` (it refuses: a team server starts on a
data folder of its own). Relay makes it one in place instead: Organisations and servers › the server › **Make it an
organisation…**, offered on a server for workspaces only, to a Mac that is admin of a workspace there. It needs:

- that Mac to be admin of every workspace on the server and to sync each of them: it hands over their keys;
- an organisation name (optional), your address (the organisation admin), and an address for every other device
  paired there. Devices with the same address are one account. A device left without one is unpaired, and so is
  every phone.

The server checks the keys against the workspaces' records before it changes anything. Then each address is an
account, each device a session of it, and each workspace keeps its members by address with their role (the highest
of their devices'). Invite links of the workspaces stop working. Every Mac that syncs a workspace there follows at
its next sync (it asks the server who it is and keeps the server as an organisation); a device that got no address
stops syncing.

The workspaces are no longer end-to-end encrypted against the server from then on: the server keeps their keys, as
on any team server, and gives them to whoever an admin lets in. History, documents and files stay as they are. The
server and every Mac need 0.0.92 or later; an older Mac can't read a key set from a workspace whose key changed
before.

## Shared Slack bot

A team server can hold one Relay bot for the whole Slack workspace: anyone mentions it in a channel or sends it a DM,
and their own Relay answers in the thread. Slack spreads a Socket Mode app's events over all its connections, so the
team server holds the one connection and hands each event to the right person's Relay. With Relay open on several of
your Macs, the first one to take a question keeps that thread: follow-ups in it go to that Mac alone while it is
online, so they land in the same conversation. When it is closed, or doesn't take the follow-up within a few seconds,
your other Macs get it, and the one that answers keeps the thread from then on.

1. Print the app's manifest on the box:

   ```sh
   docker compose exec relay-server relay-server slack manifest --name "Relay"
   ```

   `--name` is the app's name in Slack (Relay without it). On [api.slack.com/apps](https://api.slack.com/apps): Create
   New App › From an app manifest, pick the workspace, paste the JSON. It has Socket Mode and interactivity on, the
   events `app_mention` and `message.im`, and the bot scopes the server calls, with `users:read.email` to know who
   wrote, `channels:history` / `groups:history` to read the thread a mention is in, and the agent experience
   (`agent_view`, `assistant:write`, the `app_home_opened` event) for the panel below.

2. Install it to the workspace and copy the Bot User OAuth Token (`xoxb-`). Under Basic Information › App-Level Tokens,
   make one with `connections:write` (`xapp-`).
3. Give both to the server. From Relay: Organisations and servers › the organisation › **Slack bot** (organisation
   admins), which also shows the manifest of step 1. Or on the box, where it asks for them on stdin, so they stay out of the shell's history, and checks them with
   Slack:

   ```sh
   docker compose exec relay-server relay-server slack set
   ```

   A running server connects within seconds. `relay-server slack status` shows the workspace, the bot user and
   whether it is connected; `relay-server slack unset` removes the tokens and disconnects.

4. Each person picks Team bot in Relay › Settings › Mentions.

The server matches the sender's Slack email to a team account. Someone with no account (or one that is turned off)
gets a reply in the thread that they're not linked to Relay; someone whose Relay isn't running gets "<name>'s Relay is
offline". Nothing is queued: they ask again once it's on. With several Macs of one account online, the first to take
the event answers.

A mention inside a thread brings that thread along: the Relay that answers reads what was said before the mention
(and, on a follow-up, what was said since the bot last posted there), so a question asked earlier in the thread
needn't be repeated. It reads only threads routed to its account, never a channel's history. A bot set up before this
version lacks the two history scopes: update its manifest in Slack (App Manifest, or paste the one from step 1 again)
and reinstall the app; until then mentions work as before, without the thread.

**The agent panel.** With the agent experience in the manifest, Relay sits in Slack's top bar and opens in a panel
next to the channel you're in. The panel is your DM with the bot, private to you: each conversation is a thread there,
titled after its first question. While Relay works on a question, in the panel or in a channel's thread, Slack shows it
as working instead of a "Looking into it" message. A new conversation gets the project of the channel you're looking at, when your channel map in Settings ›
Mentions has it, and opening the panel suggests a few questions for that project (or for your day and week). Tagging
@Relay in a channel works as before and answers in public; the panel is for your own questions. Slack may need a paid
plan for the agent features; without them the DM works as it did.

**Ask Relay.** Every message has Ask Relay in its ⋯ menu (More actions), also in a DM between two people, where
the bot can't be added. The message goes to the Relay of whoever clicked, which answers under it, visible only to
them ("Only visible to you"), through the link Slack gives with the click. Relay gets that one message, not the
conversation around it, and treats it as someone else's text. A follow-up goes on in Relay: Slack accepts answers
there for 30 minutes after the click. A bot set up before this version lacks the shortcut: update its manifest and
reinstall the app.

What the team server sees: the text of each mention, DM and Ask Relay message and the answers (not an Ask Relay answer, which goes from the Mac to Slack), in plaintext, as they pass through to
Slack, and the earlier messages of a thread when its owner's Relay reads them. It keeps none of it. The log has the event's kind, channel ID and route only, and shared vaults stay end-to-end
as before. The tokens are in `data/slack.json` (0600).

## Update

Keep the server at the version of the Relay apps that use it, they speak one protocol. Two ways:

- **From Relay.** When Relay is newer, the machine's page on Organisations and servers shows Update to <version>; for an
  organisation's server, its Server tab does, for its organisation admins (the Overview shows the server's version). Relay sends the server the
  Linux binary from its GitHub release, with its signature. From a workspace admin the server takes only an
  official, signed release. The binary stays in the volume (`data/bin/relay-server`) and every start prefers it
  while it is newer than the image's, so recreating the container keeps the update. The commands on this page
  (`docker compose exec relay-server relay-server team …`, `pair`, `slack`, …) run that binary too. An image before
  0.0.94 does not hand them over yet: there, run `/home/relay/data/bin/relay-server <command>` until the image is
  0.0.94 or newer.
- **The image tag.** Set `RELAY_SERVER_IMAGE=ghcr.io/relay-inc/relay-server:<version>` in `.env` (or take the newer
  `compose.yml`), then `docker compose pull && docker compose up -d --wait`.

Make a backup before either.

**Relay on a Mac as the machine** updates from another Mac or a phone in the same place. Its server asks the Relay app
on that Mac, which it opens when it is closed, to install the newest release as Settings › Updates there does; Relay
then restarts, and the server with it. That stops the conversations it runs for other devices, so while any of them
works the update asks first (Update anyway). It needs someone logged in on that Mac, and does not go while a meeting is
being recorded there. A Mac on 0.0.104 or older is updated once at the Mac itself.

**Claude Code** is installed once, at the first start, into `~/.local` (a volume), and a new image does not update
it. The machine's page and an organisation's Server tab show its version and **Update Claude Code**, which runs
`claude update` on the server (for its owner, a workspace admin or an organisation admin) and says which version it
went to, or what `claude update` printed when it failed. Conversations already running keep their version until
they restart. Not on Relay on a Mac or the Relay app on Windows as a machine: Relay there updates Claude Code under
Settings › Updates. By hand: `docker compose exec relay-server claude update`. **Update Codex** next to it does the same with `codex update`.

## What the server keeps

Everything is in the one volume `relay`, mounted at `/home/relay`:

| Path                                                | Content                                                                                                                                                       |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `data/identity.crt.der`, `data/identity.key.der`    | The server's certificate and private key. Every paired Mac pins this certificate.                                                                             |
| `data/clients.json`                                 | The paired devices: name, certificate fingerprint, date, whether it came in through an invite                                                                 |
| `data/team.json`                                    | A team server's accounts, sessions (device to account), invites, the sign-in setting, and per workspace its key, members and roles                            |
| `data/vaults/<id>/`                                 | A workspace: `vault.json` (members, roles, open invites and the signed member list), `blobs/` (one sealed record per file), `docs/` (sealed document updates) |
| `data/mirror/<device>/`                             | A laptop's sealed mirror and GitHub token, when it uses the machine for conversations                                                                         |
| `data/pending/`, `data/profiles/`, `data/sids.json` | Open permission cards, each laptop's agent settings, which conversation runs which session                                                                    |
| `data/slack.json`, `data/slack-status.json`         | A team server's Slack bot tokens (0600) and its connection state, see [Shared Slack bot](#shared-slack-bot)                                                   |
| `data/serve.json`, `data/pairing.json`              | The port it listens on, an open pairing code                                                                                                                  |
| `data/bin/relay-server`                             | The binary of the last update from Relay                                                                                                                      |
| `.claude/`                                          | Claude Code's login and transcripts                                                                                                                           |
| `.codex/`                                           | Codex's login and settings, and Codex itself                                                                                                                  |
| `repos/`                                            | The repos conversations work in                                                                                                                               |

**Idle conversations.** An agent whose conversation had no message, turn, open card or background task for 2 hours
ends; the next message starts it again on the same session (`RELAY_BROKER_IDLE_SECS` in the server's environment
changes the time). The same holds for the conversations on a Mac or PC itself. An agent keeps running for as long as
its Remote Control is on. Agents whose server is gone end after 24 hours, whatever they were doing. A transcript whose
last line is over 8 days old leaves the RAM disk: its sealed copy in `data/mirror/` stays, and opening or resuming the
conversation unpacks it again.

**What a hard stop loses.** What agents write is sealed from the RAM disk to `data/mirror/` as they work: a conversation
each second, the vault, context, plugins and memory every 5 seconds. A power cut, or a container that stops, loses what
came after that. A Mac's server that is told to stop seals everything first.

**Diagnostics.** `data/diagnostics.log` (and `.log.1`, together at most about 8 MB) has a line a minute with the memory of
the server, its agents and their brokers and what it works on, one at once when the memory jumps by 256 MB, and one for
each request that took 100 MB or 10 seconds. It names conversations by their key, never a file or a text. `relay-server
diagnostics` sums it up: the starts (and whether the run before logged a stop), the moments with the most memory and the
requests it grew most for. With Relay on a Mac as the machine: `relay --relay-server diagnostics`.

The orchestrator's workers run here too when its composer on the Mac says so: they go on with the Mac closed and open
their pull request from here, for which the machine needs to be connected to GitHub (Settings › Machines › GitHub).
An automation with this machine as its Where starts here with the Mac closed, at its time or on what happens on GitHub.
After a restart of the server it waits until the Mac connects
([README › Automations](../packages/relay-server/README.md#automations)).

What a personal server does not keep: the workspace keys, file names or paths, or a readable byte of a workspace. Records are sealed
on the Macs. The server sees how many files there are, their sizes, when they change and who the members are
([workspaces.md › Trust](workspaces.md#trust)). The mirror's plain-text working copy is a RAM disk (`work`) that is
gone at every stop. A team server keeps each workspace's key in `team.json`, so it and whoever runs it can read the
workspaces.

## Backup and restore

A damaged `clients.json`, `team.json` or `vault.json` (a full disk, a power cut) is never written over: the server says
at its start which file it is and on which line, and refuses what would change it. Repair the file or restore a backup.

```sh
./backup.sh backup                          # relay-server-<date>.tar.gz in this folder
./backup.sh backup /mnt/backup/relay.tar.gz
```

It pauses the server while tar reads the volume, so nothing changes meanwhile, and then lets it go on. That takes a few
seconds, or longer when `repos/` is large. Nothing restarts: agents at work carry on after it, and automations keep
their times. Laptops reconnect on their own. A backup that fails leaves the file that was there. Claude Code itself and
the RAM disk are left out. A cron line for every night:

```
30 3 * * * cd /opt/relay-server && ./backup.sh backup /mnt/backup/relay-$(date +\%u).tar.gz
```

The backup holds the server's private key and the list of paired devices: keep it as safe as the box.

**On a new box** (or the same one after a disk failure):

1. Install Docker, put `compose.yml`, `.env`, `backup.sh` and the backup in a folder.
2. `./backup.sh restore relay-2026-11-10.tar.gz`. It refuses a volume that already holds a server identity, unless you
   add `--force`: then the data there is set aside until the backup is unpacked, and put back when that fails. A file
   that is damaged or holds no server is refused before anything changes.
3. `docker compose up -d --wait`.
4. Point the DNS name at the new box, or give it the old address. The Macs connect to the address in their pairing
   line.

The server comes back with the same certificate, so every Mac accepts it without a new pairing. What changed after
the backup is not on it: a device paired later pairs again, and each member's Mac still holds its own copy of every
workspace file.

A restore writes a new random value to `data/generation`, which the server names in its answers. A Mac that synced
with another one compares everything afresh: nothing is deleted on either side, a file only one side has goes to the
other (so one deleted since the backup comes back), and one that differs keeps both, the server's as a conflict copy.
Workspace documents are read again from the start, and each Mac sends what the restored log lacks. Relay has to be as
new as the server for that: an older one takes the backup's files for changes. A copy of the volume put back by hand
does not write the value, so restore with `backup.sh`. A backup from before a workspace's key changed (a member left)
holds the older key only: Macs on the newer one cannot send to it, so make a new backup after a member leaves.

**Without the certificate** there is no way back to the same server. Every Mac refuses it during the handshake,
because it no longer is the server they paired with, and nothing on the server can change that. Treat it as a new
server: each Mac forgets the machine and pairs again (or joins through a new invite), and admins make the workspaces
again and invite their members. A team server is set up again with `relay-server team`, a workspace filled from one
member's folder. The members' folders on their Macs are untouched.

## The image

`ghcr.io/relay-inc/relay-server` gets a tag per Relay release, for amd64 and arm64. No workflow builds it:
`scripts/release.sh` runs `scripts/push-server-image.sh` on a Mac during every release, before it is published, which pushes the image
with the version and `latest` and attaches the Linux binaries with their signatures to the GitHub release. Between
releases there is no new image. `scripts/release.sh` refuses to release while the tag in `compose.yml` is not the
version being released.

The package is private today, so every server needs `docker login ghcr.io`. Making it public is a setting of the
package, not of a workflow: an owner of the Relay-inc organisation opens the package on GitHub (Packages ›
relay-server › Package settings) and changes its visibility to public under Danger Zone. The organisation's
package settings must allow public packages. Once public, `docker login` is no longer needed and nothing else in
this guide changes.

## Test the recipe

`deploy/relay-server/smoke.sh` runs the whole thing on one machine: it builds the image's test target from the
checkout (a stand-in claude, nothing to install), starts `compose.yml` on port 47899, waits for the healthcheck, pairs a
throwaway certificate with the printed line and asks `info` over mutual TLS, then backs up the volume, deletes it,
restores it and checks the server came back with the same certificate and still knows the device. It needs OpenSSL 3
or newer (`OPENSSL=/opt/homebrew/bin/openssl` on a Mac, LibreSSL does not send the client certificate).
`RELAY_SERVER_IMAGE=ghcr.io/relay-inc/relay-server:<version>` tests a published image instead.
