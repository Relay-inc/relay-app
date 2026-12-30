#!/bin/sh
# Backup and restore of relay-server's volume (docs/relay-server.md › Backup and restore).
#   backup.sh backup [file]     pauses the server, writes the volume to a .tar.gz, lets it go on
#   backup.sh restore <file>    into the volume of a server that is not running, on this box or a new one; --force after
#                               it replaces the data of the server that is there, kept as data.old until all is unpacked
# The certificate (data/identity.*.der) is in the backup: without it every paired Mac refuses the server.
# Left out: the RAM working copy (work) and Claude Code itself (.local, .cache), which the next start installs again.
# Runs against compose.yml next to this script, COMPOSE_PROJECT_NAME picks another project (the smoke test does).
set -eu
# the backup holds the server's private key: readable by its owner only
umask 077
dir=$(cd "$(dirname "$0")" && pwd)
compose() { docker compose -f "$dir/compose.yml" "$@"; }
# a container of the service itself, with its volume, no ports, as the image's user
volume() { compose run --rm --no-deps -T --entrypoint "$@"; }

case ${1:-} in
backup)
  out=${2:-relay-server-$(date +%Y%m%d-%H%M%S).tar.gz}
  running=$(compose ps -q --status running relay-server)
  # written next to it first: a backup that fails leaves the one that was there
  part=$out.part
  trap 'rm -f "$part"; exit 130' INT TERM HUP
  # paused, so nothing changes while tar reads it. Not stopped: that ends the agents, and after a start no automation
  # runs until its Mac connects
  if [ -n "$running" ]; then
    # Ctrl-C or a lost connection from here on still lets it go on. Its output goes nowhere: that may be the lost connection
    trap 'trap "" INT TERM HUP; compose unpause relay-server >/dev/null 2>&1' EXIT
    compose pause relay-server
  fi
  status=0
  volume tar relay-server czf - --exclude=./work --exclude=./.local --exclude=./.cache -C /home/relay . > "$part" || status=$?
  [ -z "$running" ] || compose unpause relay-server
  trap - EXIT INT TERM HUP
  [ "$status" = 0 ] || { rm -f "$part"; echo "backup failed" >&2; exit "$status"; }
  mv -f "$part" "$out"
  echo "wrote $out ($(du -h "$out" | cut -f1)), keep it as safe as the server: it holds its private key"
  ;;
restore)
  file=${2:?usage: backup.sh restore <file>}
  [ -f "$file" ] || { echo "no file $file" >&2; exit 1; }
  # paused counts too: a backup is reading it, or was killed before it let the server go on
  [ -z "$(compose ps -q --status running --status paused relay-server)" ] || { echo "stop the server first: docker compose -f $dir/compose.yml stop" >&2; exit 1; }
  # looked at first: a backup cut short, or another archive, must not cost the server that is there
  names=$(tar tzf "$file") || { echo "$file is damaged or no backup: nothing changed" >&2; exit 1; }
  printf '%s\n' "$names" | grep -qx '\(\./\)\{0,1\}data/identity\.key\.der' || { echo "$file has no server in it: nothing changed" >&2; exit 1; }
  # never over another server's identity by accident: that one's Macs would all refuse it afterwards
  if [ "${3:-}" != --force ] && volume test relay-server -e /home/relay/data/identity.key.der; then
    echo "this volume already has a server identity, add --force to replace it" >&2; exit 1
  fi
  # an earlier restore that was cut off left the old data aside: that is the server, what lies in data is half a backup
  volume sh relay-server -c 'cd /home/relay && if [ -d data.old ]; then rm -rf data && mv data.old data; fi'
  # aside, not under it: what is newer than the backup would else stay between its files
  volume sh relay-server -c 'cd /home/relay && if [ -d data ]; then mv data data.old; fi'
  # generation: tells the Macs that these files went back in time, so none takes an old one for a change or a missing
  # one for a delete (docs/relay-server.md)
  if volume sh relay-server -c 'cd /home/relay && tar xzf - && od -An -N16 -tx1 /dev/urandom | tr -d " \n" > data/generation && [ -s data/generation ]' < "$file"; then
    volume rm relay-server -rf /home/relay/data.old
  else
    volume sh relay-server -c 'cd /home/relay && rm -rf data && if [ -d data.old ]; then mv data.old data; fi'
    echo "restore failed: the server's data is as it was" >&2; exit 1
  fi
  echo "restored $file, start it with: docker compose -f $dir/compose.yml up -d"
  ;;
*) echo "usage: backup.sh backup [file] | restore <file> [--force]" >&2; exit 2 ;;
esac
