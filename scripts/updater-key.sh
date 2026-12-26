# Sourced by release.sh and push-server-image.sh, with $version set: the updater's signing key (~/.tauri/relay.key, or
# TAURI_SIGNING_PRIVATE_KEY: a path or the key itself) and sign(). The key leaves the environment here and goes to the
# signer only, so no build script of a dependency reads it from there.
signing_key=${TAURI_SIGNING_PRIVATE_KEY:-$HOME/.tauri/relay.key} signing_password=${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD
[ -n "${signing_key##/*}" ] || [ -f "$signing_key" ] || { echo "no updater key at $signing_key" >&2; exit 1; }
# <file>.sig next to the file. The signer reads the variable as the key itself, a path goes with -f
sign() {
  rm -f "$1.sig"
  case $signing_key in
    /*) TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$signing_password pnpm --silent tauri signer sign --app-version "$version" -f "$signing_key" "$1" ;;
    *) TAURI_SIGNING_PRIVATE_KEY=$signing_key TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$signing_password pnpm --silent tauri signer sign --app-version "$version" "$1" ;;
  esac </dev/null >/dev/null
  [ -f "$1.sig" ] || { echo "no $1.sig after signing" >&2; exit 1; }
}
