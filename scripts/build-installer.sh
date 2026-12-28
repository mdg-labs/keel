#!/usr/bin/env bash
# Builds the app and its installers with `keel` and `keel-mcp` next to the app, all from the working
# tree and in the release profile. The two programs are Tauri sidecars that only
# apps/desktop/src-tauri/tauri.installer.conf.json names: Tauri requires a sidecar to exist whenever
# the desktop crate compiles, so `tauri dev`, clippy and the tests need none of them. Needs the
# installed frontend dependencies. Runs in Git Bash on Windows and in bash on Linux.
# Arguments are passed on to `tauri build`, after the installer configuration. A leading `build` is
# dropped, so tauri-action can run this script as its `tauriScript` (.github/workflows/release.yml).
# Usage: bash scripts/build-installer.sh [build] [tauri build arguments]
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

if [[ "${1-}" == "build" ]]; then
  shift
fi

fail() {
  echo "build-installer: FAILED: $*" >&2
  exit 1
}

for tool in cargo rustc pnpm; do
  command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found on PATH"
done

# Tauri finds a sidecar by the target triple in its file name and installs it without the triple.
triple="$(rustc -vV | sed -n 's/^host: //p')"
[[ -n "$triple" ]] || fail "rustc -vV names no host"
suffix=""
if [[ "$triple" == *-windows-* ]]; then
  suffix=".exe"
fi

cargo build --release --locked -p keel-cli -p keel-mcp

sidecars=apps/desktop/src-tauri/binaries
mkdir -p "$sidecars"
for program in keel keel-mcp; do
  cp -- "${CARGO_TARGET_DIR:-target}/release/$program$suffix" "$sidecars/$program-$triple$suffix"
done

pnpm --dir apps/desktop tauri build --config src-tauri/tauri.installer.conf.json "$@"
