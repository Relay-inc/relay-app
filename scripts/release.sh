#!/bin/sh
# A release, built on this Mac instead of in GitHub Actions (macOS minutes there cost ten times Linux ones): Relay for
# Apple silicon and for Intel Macs as GitHub release v<version> with the version's section of CHANGELOG.md as its
# notes, and relay-server's image and Linux binaries (scripts/push-server-image.sh). Run it on main once the version
# bump is merged. The release stays a draft until everything is in it, and the installed apps hear of it last: when a
# run fails, run it again (a draft starts over, a published release only still gets offered to the apps). Needs Docker, pnpm, Rust with the Intel target (rustup target add x86_64-apple-darwin), a gh login
# that may write packages (gh auth refresh -h github.com -s write:packages), and the updater's signing key
# (~/.tauri/relay.key, or TAURI_SIGNING_PRIVATE_KEY): lose it and every install has to be
# reinstalled by hand. The installed apps update from latest.json on the `updates` branch (src-tauri/src/updater.rs),
# on Windows from latest-windows.json there: it stays at the last release that had a Windows installer.
# The phone app (mobile/) goes along as Relay_<version>_android.apk, signed with ~/.tauri/relay-android.properties
# (or the file RELAY_ANDROID_KEYSTORE names): lose that key and every phone has to uninstall before it can update.
# It needs the Android SDK and NDK (ANDROID_HOME, NDK_HOME; ~/Library/Android/sdk and its newest NDK by default).
# RELAY_SKIP_ANDROID=1 releases without it.
# Windows goes along as Relay_<version>_x64-setup.exe when RELAY_WINDOWS_SETUP names it: build it on a Windows machine
# with scripts/release-windows.ps1 and copy it here. This script signs it for the updater (the key stays on this Mac)
# and adds it to the release and to latest-windows.json. Without it the release is macOS only (and Android).
# Usage: scripts/release.sh
set -eu
cd "$(dirname "$0")/.."
version=$(node -p 'require("./package.json").version')
cargo=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ "$version" = "$cargo" ] || { echo "package.json is $version, Cargo.toml is $cargo" >&2; exit 1; }
# the install recipe (docs/relay-server.md) pins the image of this release
grep -q "ghcr.io/relay-inc/relay-server:$version}" deploy/relay-server/compose.yml || { echo "set the image tag in deploy/relay-server/compose.yml to $version" >&2; exit 1; }
# the release must be main as it is on GitHub, nothing more and nothing less
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || { echo "release from main (git checkout main)" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "the checkout has changes" >&2; exit 1; }
rustup target list --installed | grep -qx x86_64-apple-darwin || { echo "no Intel target (rustup target add x86_64-apple-darwin)" >&2; exit 1; }
git fetch -q origin main --tags
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "main is not origin/main (git pull)" >&2; exit 1; }
docker info >/dev/null 2>&1 || { echo "Docker is not running (relay-server's image needs it)" >&2; exit 1; }
gh api -i user | grep -i '^x-oauth-scopes:' | grep -q 'write:packages' || { echo "gh may not write packages (gh auth refresh -h github.com -s write:packages)" >&2; exit 1; }
repo=$(gh repo view --json nameWithOwner -q .nameWithOwner)
# the published release's latest.json and latest-windows.json onto the `updates` branch, latest.json last: once it
# names this version the release is done
offer() {
  gh api "repos/$repo/git/ref/heads/updates" >/dev/null 2>&1 ||
    gh api "repos/$repo/git/refs" -f ref=refs/heads/updates -f sha="$(git rev-parse HEAD)" >/dev/null
  manifests=$(mktemp -d)
  gh release download "v$version" -p 'latest*.json' -D "$manifests"
  for name in latest-windows.json latest.json; do
    [ -f "$manifests/$name" ] || continue
    old=$(gh api "repos/$repo/contents/$name?ref=updates" -q .sha 2>/dev/null || true)
    gh api -X PUT "repos/$repo/contents/$name" -f branch=updates -f message="Relay $version" \
      -f content="$(base64 < "$manifests/$name")" ${old:+-f sha="$old"} >/dev/null
  done
  rm -rf "$manifests"
  git fetch -q --tags
  echo "released v$version"
}
is_draft() { gh release view "v$version" --json isDraft -q .isDraft 2>/dev/null || true; }
if [ "$(is_draft)" = false ]; then
  offered=$(gh api -H "Accept: application/vnd.github.raw" "repos/$repo/contents/latest.json?ref=updates" -q .version 2>/dev/null || true)
  [ "$offered" != "$version" ] || { echo "v$version is already released" >&2; exit 1; }
  echo "v$version is published, but the apps were not told yet"
  offer
  exit 0
fi
. scripts/updater-key.sh
android=${RELAY_SKIP_ANDROID:-}
windows=${RELAY_WINDOWS_SETUP:-}
if [ -n "$windows" ]; then
  [ -f "$windows" ] || { echo "no Windows installer at $windows" >&2; exit 1; }
  [ "$(basename "$windows")" = "Relay_${version}_x64-setup.exe" ] || { echo "$(basename "$windows") is not Relay_${version}_x64-setup.exe" >&2; exit 1; }
else
  echo "RELAY_WINDOWS_SETUP is not set: this release has no Windows installer"
fi
if [ -z "$android" ]; then
  : "${RELAY_ANDROID_KEYSTORE:=$HOME/.tauri/relay-android.properties}" "${ANDROID_HOME:=$HOME/Library/Android/sdk}"
  [ -f "$RELAY_ANDROID_KEYSTORE" ] || { echo "no Android release key at $RELAY_ANDROID_KEYSTORE (or RELAY_SKIP_ANDROID=1)" >&2; exit 1; }
  [ -d "$ANDROID_HOME" ] || { echo "no Android SDK at $ANDROID_HOME" >&2; exit 1; }
  : "${NDK_HOME:=$(ls -d "$ANDROID_HOME"/ndk/* 2>/dev/null | sort -V | tail -1)}"
  [ -d "$NDK_HOME" ] || { echo "no Android NDK (NDK_HOME)" >&2; exit 1; }
  export RELAY_ANDROID_KEYSTORE ANDROID_HOME NDK_HOME
fi
notes=$(mktemp)
{
  scripts/changelog-section.sh "$version"
  echo
  echo "---"
  echo "Relay is not notarized by Apple yet: the first time you open it, macOS refuses. Open System Settings ›"
  echo "Privacy & Security and click Open Anyway (or run \`xattr -dr com.apple.quarantine /Applications/Relay.app\` once)."
  echo "From then on Relay updates itself (signed in to gh with access to this repo)."
  [ -n "$android" ] || echo "On an Android phone: install the .apk, then pair it from Relay on your Mac (Settings › Machines › Add phone)."
  # ponytail: true while WINDOWS_SIGN is off (docs/development.md › Releasing for Windows), drop it once it is on
  [ -z "$windows" ] || echo "On Windows: the installer is not signed yet, so SmartScreen says it protected your PC. Click More info, then Run anyway."
} > "$notes"

# how long each step took, at the end (a release builds five times; this shows which one to make faster)
started=$(date +%s) took=""
step() { now=$(date +%s); took="$took$1 $((now - started))s, "; started=$now; }
# CI=true: Tauri's bundle_dmg.sh then skips the Finder (AppleScript) window layout, which fails when the script
# runs without a logged-in Finder session (from an agent, over ssh). The DMG gets Finder's default layout.
export CI=true
pnpm install --frozen-lockfile
step install
# the updater's archive of an app, signed: made here and not by the build, which would need the key in its environment
archive() {
  COPYFILE_DISABLE=1 tar --no-xattrs -czf "$2" -C "$1" Relay.app
  sign "$2"
}
pnpm tauri build
step "Apple silicon"
dmg="target/release/bundle/dmg/Relay_${version}_aarch64.dmg"
[ -f "$dmg" ] || { echo "no $dmg after the build" >&2; exit 1; }
# ad-hoc signed as a whole (signingIdentity "-"): with only the linker's signature on the binary macOS calls a
# downloaded Relay damaged, with no way to open it from System Settings
codesign --verify --deep --strict target/release/bundle/macos/Relay.app || { echo "Relay.app is not signed as a whole" >&2; exit 1; }
tgz="$(mktemp -d)/Relay_${version}_aarch64.app.tar.gz"
archive target/release/bundle/macos "$tgz"
# the same for Intel Macs, the speech models on the CPU (src-tauri/Cargo.toml)
pnpm tauri build --target x86_64-apple-darwin
step Intel
intel=target/x86_64-apple-darwin/release/bundle
idmg="$intel/dmg/Relay_${version}_x64.dmg"
[ -f "$idmg" ] || { echo "no $idmg after the build" >&2; exit 1; }
codesign --verify --deep --strict "$intel/macos/Relay.app" || { echo "the Intel Relay.app is not signed as a whole" >&2; exit 1; }
itgz="$(dirname "$tgz")/Relay_${version}_x64.app.tar.gz"
archive "$intel/macos" "$itgz"
apk=""
if [ -z "$android" ]; then
  (cd mobile && node ../node_modules/@tauri-apps/cli/tauri.js android build --apk --target aarch64 --ci)
  built=mobile/src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk
  [ -f "$built" ] || { echo "no $built after the build" >&2; exit 1; }
  # signed with Relay's key, or a phone refuses it (and could not update an install made with it)
  signer=$(ls -d "$ANDROID_HOME"/build-tools/*/apksigner | sort -V | tail -1)
  "$signer" verify "$built" || { echo "$built is not signed" >&2; exit 1; }
  apk="$(dirname "$tgz")/Relay_${version}_android.apk"
  cp "$built" "$apk"
  step Android
fi
exe=""
if [ -n "$windows" ]; then
  exe="$(dirname "$tgz")/$(basename "$windows")"
  cp "$windows" "$exe"
  sign "$exe"
fi

# the draft of a run that failed halfway may hold files of older code
[ "$(is_draft)" != true ] || gh release delete "v$version" --yes
gh release create "v$version" "$dmg" "$tgz" "$idmg" "$itgz" ${apk:+"$apk"} ${exe:+"$exe"} --draft --target "$(git rev-parse HEAD)" --title "Relay $version" --notes-file "$notes"
rm -f "$notes"
TAURI_SIGNING_PRIVATE_KEY=$signing_key TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$signing_password scripts/push-server-image.sh
step relay-server

# the update for the installed apps, kept with the release so that a second run can still offer it: the url is the API
# url of the .app.tar.gz (the app downloads it anonymously, or with the user's gh token when there is one). Windows: the
# setup.exe itself, the updater runs it with /UPDATE (no admin, the app closes, NSIS installs, Relay restarts)
asset() { gh release view "v$version" --json assets -q ".assets[] | select(.name == \"$1\") | .apiUrl"; }
# manifest <file> then per platform its name, the url of the update and the update itself (its .sig next to it)
manifest() {
  VERSION="$version" NOTES="$(scripts/changelog-section.sh "$version")" node - "$@" <<'JS'
const { readFileSync, writeFileSync } = require("node:fs");
const [file, ...rest] = process.argv.slice(2);
const platforms = {};
for (let i = 0; i < rest.length; i += 3) {
  if (!rest[i + 1]) throw new Error(`${rest[i]} is not in the release`);
  platforms[rest[i]] = { signature: readFileSync(`${rest[i + 2]}.sig`, "utf8").trim(), url: rest[i + 1] };
}
const { VERSION: version, NOTES: notes } = process.env;
writeFileSync(file, JSON.stringify({ version, notes, pub_date: new Date().toISOString(), platforms }, null, 2));
JS
}
dir=$(dirname "$tgz")
set -- darwin-aarch64 "$(asset "$(basename "$tgz")")" "$tgz" darwin-x86_64 "$(asset "$(basename "$itgz")")" "$itgz"
if [ -n "$exe" ]; then
  winurl=$(asset "$(basename "$exe")")
  manifest "$dir/latest-windows.json" windows-x86_64 "$winurl" "$exe"
  # Windows apps up to 0.0.106 read latest.json; drop this once none of them are left
  set -- "$@" windows-x86_64 "$winurl" "$exe"
fi
manifest "$dir/latest.json" "$@"
gh release upload "v$version" "$dir"/latest*.json
rm -rf "$dir"
gh release edit "v$version" --draft=false >/dev/null
offer
echo "took: ${took%, }"
