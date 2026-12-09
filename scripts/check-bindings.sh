#!/usr/bin/env bash
# Regenerates the TypeScript bindings (apps/desktop/src/lib/bindings.gen.ts) from the Tauri commands
# and events in apps/desktop/src-tauri (tauri-specta, ADR-0008), and fails when the result differs
# from the file in the git index. This is also the command that regenerates them: run it, review
# and stage the rewritten file, run it again. Runs in Git Bash on Windows and in bash on Linux.
# Usage: bash scripts/check-bindings.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

bindings="apps/desktop/src/lib/bindings.gen.ts"

fail() {
  echo "check-bindings: FAILED: $*" >&2
  exit 1
}

for tool in cargo git; do
  command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found on PATH"
done

# An untracked file has no committed version to compare with, and `git diff` reports no change.
git ls-files --error-unmatch -- "$bindings" >/dev/null 2>&1 ||
  fail "$bindings is not tracked by git; generate it with this script and commit it"

tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
generated="$tmp/bindings.gen.ts"

# The generator writes into a temporary file, so a failed run leaves the committed file untouched.
# A filter that matches no test exits 0 without writing anything, which the size check catches.
KEEL_BINDINGS_OUT="$generated" cargo test -p keel-desktop --lib -- --ignored --exact \
  tests::export_bindings || fail "the binding generator failed"
[[ -s "$generated" ]] || fail "the binding generator wrote nothing"

cp -- "$generated" "$bindings"

if ! git diff --exit-code -- "$bindings"; then
  fail "$bindings was stale and has been regenerated; review and commit it"
fi

echo "check-bindings: ok ($bindings is current)"
