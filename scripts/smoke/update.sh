#!/usr/bin/env bash
# Runs update.js (NET-16) with what it needs, all on this machine and gone
# afterwards: a chess-server with an empty data folder, one user and one
# database, and chess-net's stand-in Lichess. Usage: update.sh [out-dir]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${1:-$ROOT/target/smoke/update-$(date +%Y%m%d-%H%M%S)}"
mkdir -p "$OUT"
cd "$ROOT"
cargo build -q -p chess-server
cargo build -q -p chess-net --example lichess_standin
LICHESS=127.0.0.1:18432 HOST=127.0.0.1:18433
# Only what this script starts is stopped.
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
CHESS_SERVER_PASSWORD="smoke password 1" target/debug/chess-server admin create tester --data "$OUT/server"
target/debug/chess-server serve --data "$OUT/server" --bind "$HOST" >"$OUT/server.log" 2>&1 &
target/debug/examples/lichess_standin "${LICHESS#*:}" >"$OUT/lichess.log" 2>&1 &
python3 -I - "http://$HOST" <<'PY'
import http.cookiejar, json, sys, time, urllib.request
url = sys.argv[1]
web = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
def post(path, body, csrf=""):
    headers = {"Content-Type": "application/json", "X-CSRF-Token": csrf, "Origin": url}
    return json.load(web.open(urllib.request.Request(url + path, json.dumps(body).encode(), headers)))
for left in range(100, 0, -1):
    try:
        me = post("/api/login", {"username": "tester", "password": "smoke password 1"})
        break
    except urllib.error.URLError:
        if left == 1: raise
        time.sleep(0.1)
post("/api/databases", {"name": "Team", "visibility": "private"}, me["csrfToken"])
PY
sed -e "s|__SERVER__|http://$HOST|g" -e "s|__HOST__|$HOST|g" scripts/smoke/update.js >"$OUT/update.js"
export CHESSDB_LICHESS_URL="http://$LICHESS" CHESSDB_BROWSER=approve
scripts/smoke/run.sh "$OUT/update.js" "$OUT"
