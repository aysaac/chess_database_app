#!/usr/bin/env bash
# Makes the key pair that signs the app's updates (INF-05), once per project.
#
# The app only installs an update signed with the private key, which goes to
# the repository's Actions secrets (TAURI_SIGNING_PRIVATE_KEY) for the release
# workflow. The public one goes into app/src-tauri/tauri.conf.json: commit it.
#
# KEEP THE PRIVATE KEY'S FILE, backed up somewhere safe and never in the
# repository. Copies of the app out there only trust this key: without it, no
# update can reach them and everyone has to install by hand again. Anyone who
# has it can sign updates.
#
# Usage: scripts/setup-update-key.sh [KEY_FILE]
# (default ~/.tauri/chess-database.key; needs gh, logged in, and npm install in app/)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CONF="$ROOT/app/src-tauri/tauri.conf.json"
KEY="${1:-$HOME/.tauri/chess-database.key}"

if ! grep -q '"pubkey": ""' "$CONF"; then
  echo "setup-update-key: tauri.conf.json has a public key already. A new one would cut off" >&2
  echo "every installed copy from updates, so nothing was changed." >&2
  exit 1
fi
gh auth status >/dev/null 2>&1 || { echo "setup-update-key: log in first: gh auth login" >&2; exit 1; }

# A key from a run that stopped halfway is used again.
if [[ ! -f "$KEY" ]]; then
  mkdir -p "$(dirname "$KEY")"
  # No password: it would sit in the secrets next to the key.
  (umask 077; cd "$ROOT/app" && npx tauri signer generate --ci --password "" --write-keys "$KEY" >/dev/null)
fi
chmod 600 "$KEY"

(cd "$ROOT" && gh secret set TAURI_SIGNING_PRIVATE_KEY <"$KEY")
node - "$CONF" "$KEY.pub" <<'JS'
const fs = require("fs");
const [conf, pub] = process.argv.slice(2);
const key = fs.readFileSync(pub, "utf8").trim();
fs.writeFileSync(conf, fs.readFileSync(conf, "utf8").replace('"pubkey": ""', `"pubkey": "${key}"`));
JS

echo "Done. The private key is $KEY: back it up now."
echo "The public key is in app/src-tauri/tauri.conf.json: commit it and merge it before the next release."
