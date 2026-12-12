#!/usr/bin/env bash
# Downloads the screenshot baselines that a `record-screenshots` run of the CI workflow recorded
# and places them next to the tests that use them (apps/desktop/src/**/__screenshots__/).
# The baselines are recorded on the Linux CI image only (ADR-0013); docs/development.md describes the
# whole procedure. Runs in Git Bash on Windows and in bash on Linux.
# Usage: bash scripts/fetch-screenshots.sh <run-id>
set -euo pipefail

repo="mdg-labs/keel"
artifact="screenshot-baselines"

fail() {
  echo "fetch-screenshots: FAILED: $*" >&2
  exit 1
}

[ "$#" -eq 1 ] || fail "usage: bash scripts/fetch-screenshots.sh <run-id>"
run_id="$1"
case "$run_id" in
  '' | *[!0-9]*) fail "the run id must be a number, got '$run_id'" ;;
esac

command -v gh >/dev/null 2>&1 || fail "required tool 'gh' not found on PATH"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="$repo_root/apps/desktop"

download="$(mktemp -d)"
trap 'rm -rf -- "$download"' EXIT

gh run download "$run_id" -R "$repo" -n "$artifact" -D "$download" \
  || fail "could not download the '$artifact' artifact of run $run_id from $repo"

# The artifact holds the PNGs under their path relative to apps/desktop. Anything else in it, or a
# path that could leave that folder, is refused before a single file is copied.
files=()
while IFS= read -r -d '' file; do
  files+=("${file#"$download"/}")
done < <(find "$download" -type f -print0)

[ "${#files[@]}" -gt 0 ] || fail "the artifact of run $run_id contains no files"

for rel in "${files[@]}"; do
  case "$rel" in
    *..*) fail "unexpected path in the artifact: $rel" ;;
    src/*/__screenshots__/*.png) ;;
    *) fail "unexpected file in the artifact: $rel" ;;
  esac
done

for rel in "${files[@]}"; do
  mkdir -p "$target/$(dirname "$rel")"
  cp -f "$download/$rel" "$target/$rel"
  echo "fetched apps/desktop/$rel"
done

echo "fetch-screenshots: ${#files[@]} baseline(s) from run $run_id placed under apps/desktop/src. Review the PNGs before committing."
