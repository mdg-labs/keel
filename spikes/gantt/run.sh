#!/usr/bin/env bash
# Builds the Gantt spike, serves the production build with `vite preview` (port 1547), starts the
# spike's Tauri shell with a WebView2 DevTools port, runs measure.mjs against it, and stops exactly
# the two process trees it started. Windows only (WebView2); run from Git Bash:
#
#   bash spikes/gantt/run.sh [test ...]      tests as in measure.mjs; none means all
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
devtools_port=9547

pnpm --dir "$here" install --frozen-lockfile
pnpm --dir "$here" run build
cargo build --manifest-path "$here/src-tauri/Cargo.toml"

preview_pid=""
shell_pid=""
stop() {
  # $! is the Git Bash pid; taskkill needs the Windows pid, which MSYS exposes under /proc.
  for pid in "$shell_pid" "$preview_pid"; do
    if [ -n "$pid" ] && [ -e "/proc/$pid/winpid" ]; then
      taskkill //PID "$(cat "/proc/$pid/winpid")" //T //F > /dev/null || echo "could not stop pid $pid" >&2
    fi
  done
}
trap stop EXIT

pnpm --dir "$here" exec vite preview > "$here/dist/preview.log" 2>&1 &
preview_pid=$!
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$devtools_port" \
  "$here/src-tauri/target/debug/keel-gantt-spike.exe" &
shell_pid=$!

deadline=$((SECONDS + 60))
until pages="$(curl -fs "http://127.0.0.1:$devtools_port/json/list")" && grep -q "localhost:1547" <<< "$pages"; do
  if ((SECONDS > deadline)); then
    echo "spike page did not come up on DevTools port $devtools_port" >&2
    exit 1
  fi
  sleep 1
done

node "$here/measure.mjs" "$devtools_port" "$@"
