#!/usr/bin/env bash
# Manual browser check of the generated JS shim (not run in CI).
#
# Generates the shim and the modules (`browser_fixture` in tests/shim.rs and
# tests/litmus.rs),
# serves them with the pages of this directory on 127.0.0.1, opens each
# page in headless Chrome and Firefox (whichever are installed; override
# with CHROME=... FIREFOX=...), and prints what each page reports to /log.
# Browser profiles live in a temporary directory that is removed at exit.
# Chrome runs with --no-sandbox by default (its sandbox aborts in some
# containers; the pages are local): set CHROME_FLAGS to change that.
# BROWSERS="chrome firefox" selects the browsers.
#
# usage: cg-wasm/tests/browser/run.sh [page ...]
#   default pages: guard.html, setup.html?m=..., big.html?m=..., worker.html,
#   listen.html
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/onuri-browser.XXXXXX")
server=
cleanup() {
  if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; fi
  pkill -f -- "$work/profile-" 2>/dev/null || true
  sleep 0.5
  rm -rf "$work" 2>/dev/null || true
}
trap 'status=$?; cleanup; exit $status' EXIT

ONURI_BROWSER_OUT="$work" cargo test -q --manifest-path "$root/Cargo.toml" \
  -p cg-wasm --test shim browser_fixture -- --ignored --exact >/dev/null
ONURI_BROWSER_OUT="$work" cargo test -q --manifest-path "$root/Cargo.toml" \
  -p cg-wasm --test litmus browser_fixture -- --ignored --exact >/dev/null
cp "$here"/*.html "$here"/*.js "$work"/

log="$work/log.txt"
: > "$log"
cat > "$work/serve.py" <<'PY'
import functools, http.server, socketserver, sys
root, log = sys.argv[1], sys.argv[2]
class H(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map,
                      ".mjs": "text/javascript", ".js": "text/javascript",
                      ".wasm": "application/wasm"}
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        with open(log, "a") as f:
            f.write(body.replace("\n", " ") + "\n")
        self.send_response(204)
        self.end_headers()
s = socketserver.TCPServer(("127.0.0.1", 0), functools.partial(H, directory=root))
print(s.server_address[1], flush=True)
s.serve_forever()
PY
python3 "$work/serve.py" "$work" "$log" > "$work/port" 2> "$work/server.log" &
server=$!
for _ in $(seq 50); do [ -s "$work/port" ] && break; sleep 0.1; done
port=$(cat "$work/port")

pages=("$@")
if [ ${#pages[@]} -eq 0 ]; then
  pages=(guard.html "setup.html?m=subclass" "setup.html?m=freeze" "setup.html?m=pe"
    "setup.html?m=lockdown" "setup.html?m=lockedfn" "big.html?m=hooks" "big.html?m=nc"
    worker.html listen.html)
fi

CHROME=${CHROME:-$(command -v google-chrome || command -v chromium || true)}
FIREFOX=${FIREFOX:-$(command -v firefox || true)}

open_page() { # browser page
  local name=$1 page=$2 prof n pid
  prof=$(mktemp -d "$work/profile-$name.XXXXXX")
  n=$(wc -l < "$log")
  case $name in
    # shellcheck disable=SC2086
    chrome) "$CHROME" --headless=new --no-first-run --disable-gpu ${CHROME_FLAGS---no-sandbox} \
              --user-data-dir="$prof" \
              "http://127.0.0.1:$port/$page" > /dev/null 2> "$prof.err" & ;;
    firefox) "$FIREFOX" --headless --no-remote --profile "$prof" \
              "http://127.0.0.1:$port/$page" > /dev/null 2> "$prof.err" & ;;
  esac
  pid=$!
  for _ in $(seq 300); do [ "$(wc -l < "$log")" -gt "$n" ] && break; sleep 0.1; done
  sleep 0.5
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  # the browser's helper processes carry the profile path
  pkill -f -- "$prof" 2>/dev/null || true
  sleep 0.5
  rm -rf "$prof" 2>/dev/null || true
  if [ "$(wc -l < "$log")" -gt "$n" ]; then
    tail -n +"$((n + 1))" "$log" | sed "s|^|[$name] $page: |"
  else
    echo "[$name] $page: (no report within 30 s; browser stderr follows)"
    tail -n 5 "$prof.err" | sed "s|^|    |"
  fi
}

for b in ${BROWSERS:-chrome firefox}; do
  if [ $b = chrome ]; then bin=$CHROME; else bin=$FIREFOX; fi
  if [ -z "$bin" ]; then echo "[$b] not installed, skipped"; continue; fi
  echo "[$b] $("$bin" --version 2>/dev/null)"
  for p in "${pages[@]}"; do open_page "$b" "$p"; done
done
