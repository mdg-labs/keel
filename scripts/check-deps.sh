#!/usr/bin/env bash
# Enforces the adapter dependency rule (ARCHITECTURE.md section 2, ADR-0004): among the workspace's own
# crates, adapter crates depend on keel-core only, never on keel-domain, keel-store or keel-index.
# Third-party crates are not checked. Reads `cargo metadata`, so it covers keel-cli and keel-mcp as
# soon as they join the workspace. Runs in Git Bash on Windows and in bash on Linux.
# Usage: bash scripts/check-deps.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

adapters='["keel-desktop","keel-cli","keel-mcp"]'
forbidden='["keel-domain","keel-store","keel-index"]'

fail() {
  echo "check-deps: FAILED: $*" >&2
  exit 1
}

for tool in jq cargo; do
  command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found on PATH"
done

metadata="$(cargo metadata --format-version 1 --no-deps)" || fail "cargo metadata failed"

# The rule is only checked when keel-desktop, the one adapter that exists today, was actually read.
present="$(jq -er --argjson adapters "$adapters" \
  '[.packages[] | select(.name as $n | $adapters | index($n)) | .name] | join(" ")' \
  <<<"$metadata" | tr -d '\r')" || fail "could not read the package list from cargo metadata"
case " $present " in
  *" keel-desktop "*) ;;
  *) fail "adapter crate keel-desktop not found in cargo metadata (adapters found: '${present}')" ;;
esac

violations="$(jq -er --argjson adapters "$adapters" --argjson forbidden "$forbidden" '
  [.packages[]
    | select(.name as $n | $adapters | index($n))
    | .name as $adapter
    | .dependencies[]
    | select(.name as $d | $forbidden | index($d))
    | "\($adapter) depends on \(.name)"]
  | join("\n")' <<<"$metadata" | tr -d '\r')" || fail "could not evaluate the dependency rule"

if [[ -n "$violations" ]]; then
  echo "$violations" >&2
  fail "adapter crates may depend on keel-core only, not on keel-domain, keel-store or keel-index (checked: ${present})"
fi

echo "check-deps: ok (adapters checked: ${present})"
