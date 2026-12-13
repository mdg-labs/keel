#!/usr/bin/env bash
# Builds the description editor spike (one production build per candidate, plus the harness alone
# and the page with all three), starts the server for the page (port 1548), starts the spike's
# Tauri shell with a WebView2 DevTools port, runs measure.mjs against it, and stops exactly the two
# process trees it started. Windows only (WebView2); run from Git Bash:
#
#   bash spikes/description-editor/run.sh dev|prod [test ...]
#
# `dev` serves the page with the Vite dev server, so React runs in development mode and Strict
# Mode double-invokes effects; `prod` serves the production build with `vite preview`. Tests are
# the ones named in measure.mjs; none means all.
set -euo pipefail

mode="${1:?usage: run.sh dev|prod [test ...]}"
shift
case "$mode" in dev | prod) ;; *) echo "mode must be dev or prod" >&2; exit 2 ;; esac

here="$(cd "$(dirname "$0")" && pwd)"
devtools_port=9548

pnpm --dir "$here" install --frozen-lockfile
pnpm --dir "$here" run typecheck
for candidate in none tiptap codemirror textarea all; do
  CANDIDATE="$candidate" pnpm --dir "$here" exec vite build --logLevel warn
done
cargo build --manifest-path "$here/src-tauri/Cargo.toml"

server_pid=""
shell_pid=""
stop() {
  # $! is the Git Bash pid; taskkill needs the Windows pid, which MSYS exposes under /proc.
  for pid in "$shell_pid" "$server_pid"; do
    if [ -n "$pid" ] && [ -e "/proc/$pid/winpid" ]; then
      taskkill //PID "$(cat "/proc/$pid/winpid")" //T //F > /dev/null || echo "could not stop pid $pid" >&2
    fi
  done
}
trap stop EXIT

if [ "$mode" = dev ]; then
  pnpm --dir "$here" exec vite > "$here/dist-all/server.log" 2>&1 &
else
  pnpm --dir "$here" exec vite preview > "$here/dist-all/server.log" 2>&1 &
fi
server_pid=$!

deadline=$((SECONDS + 60))
until curl -fs "http://localhost:1548/" > /dev/null; do
  if ((SECONDS > deadline)); then
    echo "the $mode server did not come up on port 1548" >&2
    exit 1
  fi
  sleep 1
done

WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$devtools_port" \
  "$here/src-tauri/target/debug/keel-description-editor-spike.exe" &
shell_pid=$!

deadline=$((SECONDS + 60))
until pages="$(curl -fs "http://127.0.0.1:$devtools_port/json/list")" && grep -q "localhost:1548" <<< "$pages"; do
  if ((SECONDS > deadline)); then
    echo "spike page did not come up on DevTools port $devtools_port" >&2
    exit 1
  fi
  sleep 1
done

node "$here/measure.mjs" "$devtools_port" "http://localhost:1548/" "$@"
