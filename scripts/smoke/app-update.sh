#!/usr/bin/env bash
# App updates (INF-05) end to end, on Linux: an AppImage of this version finds
# a newer one on a stand-in release, installs it over itself and starts again
# as it. Builds two debug AppImages with a key made for the run (several
# minutes the first time).
#
# The app runs on a private, invisible X server (Xvfb) with its own D-Bus, not
# on offscreen.sh's sway: Tauri's AppImages only start on X11. Needs Xvfb and
# dbus-run-session (Arch: xorg-server-xvfb, dbus), and ImageMagick's import
# for screenshots.
#
# Usage: scripts/smoke/app-update.sh [OUT_DIR]   (default target/smoke/app-update)
# SKIP_BUILD=1 uses OUT_DIR's AppImages from an earlier run.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${1:-$ROOT/target/smoke/app-update}"
NEW=99.0.0
PORT="${SMOKE_PORT:-1431}"
mkdir -p "$OUT/shots"
OUT="$(cd "$OUT" && pwd)"
for tool in Xvfb dbus-run-session; do
  command -v "$tool" >/dev/null || { echo "app-update: $tool isn't installed" >&2; exit 2; }
done

if [[ -z "${SKIP_BUILD:-}" ]]; then
  rm -f "$OUT/key" "$OUT/key.pub"
  cd "$ROOT/app"
  npx tauri signer generate --ci --password "" --write-keys "$OUT/key" >/dev/null
  export TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
  TAURI_SIGNING_PRIVATE_KEY="$(cat "$OUT/key")"
  version="$(node -p "require('./src-tauri/tauri.conf.json').version")"
  for v in "$version" "$NEW"; do
    npx tauri build --debug --bundles appimage --config src-tauri/tauri.updater.json \
      --config "{\"version\":\"$v\",\"plugins\":{\"updater\":{\"pubkey\":\"$(cat "$OUT/key.pub")\"}}}"
    bundle="$ROOT/target/debug/bundle/appimage/Chess Database_${v}_amd64.AppImage"
    name=new
    [[ "$v" == "$NEW" ]] || name=old
    cp "$bundle" "$OUT/$name.AppImage"
    cp "$bundle.sig" "$OUT/$name.AppImage.sig"
  done
fi

cp "$OUT/old.AppImage" "$OUT/app.AppImage"
node - "$OUT" "$NEW" "$PORT" >"$OUT/latest.json" <<'JS'
const [out, version, port] = process.argv.slice(2);
const signature = require("fs").readFileSync(`${out}/new.AppImage.sig`, "utf8").trim();
console.log(JSON.stringify({ version, platforms: { "linux-x86_64-appimage": { url: `http://127.0.0.1:${port}/new.AppImage`, signature } } }));
JS
rm -rf "$OUT/config"
mkdir "$OUT/config"
printf '{"welcomeDone": true}\n' >"$OUT/config/settings.json"

python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$OUT" >"$OUT/server.log" 2>&1 &
server=$!
app=""
xvfb=""
cleanup() {
  [[ -z "$app" ]] || kill -TERM -- "-$app" 2>/dev/null || true
  kill "$server" 2>/dev/null || true
  [[ -z "$xvfb" ]] || kill "$xvfb" 2>/dev/null || true
}
trap cleanup EXIT
rm -f "$OUT/display"
# Xvfb picks a free display and writes its number.
Xvfb -displayfd 3 -screen 0 1440x900x24 -nolisten tcp 3>"$OUT/display" 2>"$OUT/xvfb.log" &
xvfb=$!
for ((i = 0; i < 50; i++)); do [[ -s "$OUT/display" ]] && break; sleep 0.1; done
display=":$(cat "$OUT/display")"

log="$OUT/app.log"
: >"$log"
CHESSDB_SMOKE="$ROOT/scripts/smoke/app-update.js" CHESSDB_CONFIG_DIR="$OUT/config" \
  CHESSDB_UPDATE_URL="http://127.0.0.1:$PORT/latest.json" CHESSDB_UPDATE_PUBKEY="$(cat "$OUT/key.pub")" \
  APPIMAGE_EXTRACT_AND_RUN="${APPIMAGE_EXTRACT_AND_RUN:-}" NO_PROXY=127.0.0.1 no_proxy=127.0.0.1 \
  setsid env -u WAYLAND_DISPLAY DISPLAY="$display" dbus-run-session -- "$OUT/app.AppImage" >"$log" 2>&1 &
app=$!

seen=0
for ((i = 0; i < 240; i++)); do
  count=0
  while IFS= read -r line; do
    count=$((count + 1))
    ((count > seen)) || continue
    msg="${line#*\[smoke\] }"
    echo "  $msg"
    case "$msg" in
      shot:*) import -display "$display" -window root "$OUT/shots/${msg#shot:}.png" || true ;;
      FAILED*) exit 1 ;;
      done)
        grep -qF "running $NEW" "$log" || { echo "app-update: the old version still runs" >&2; exit 1; }
        cmp "$OUT/app.AppImage" "$OUT/new.AppImage"
        echo "app-update: passed"
        exit 0
        ;;
    esac
  done < <(grep -aF '[smoke]' "$log" || true)
  seen=$count
  sleep 0.5
done
echo "app-update: timed out (log: $log)" >&2
exit 1
