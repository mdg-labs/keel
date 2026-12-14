#!/usr/bin/env bash
# Fails when a production npm dependency of apps/desktop has a license outside the allow-list below
# (CLAUDE.md invariant 5: compatible with MIT distribution, no GPL or AGPL; ADR-0010). Like
# deny.toml for Rust, only licenses on the list pass: GPL, AGPL and LGPL fail, and so does a
# license pnpm cannot determine ("Unknown", "SEE LICENSE IN ...") or any other unlisted string.
# Runs in Git Bash on Windows and in bash on Linux.
# Usage: bash scripts/check-npm-licenses.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

# License strings exactly as pnpm reports them. The same permissive set as deny.toml.
allowed_licenses=(
  MIT
  Apache-2.0
  BSD-2-Clause
  BSD-3-Clause
  ISC
  Unicode-3.0
  Zlib
  # File-level copyleft: modifications to MPL-covered files must stay MPL, which does not reach
  # the rest of the app.
  MPL-2.0
  # SIL Open Font License, for the bundled fonts (@fontsource-variable/*). It allows bundling and
  # redistributing the fonts with any software; its conditions bind only the fonts themselves.
  OFL-1.1
  # BSD Zero Clause: a permissive license with no conditions, compatible with MIT distribution.
  # tslib carries it (a dependency of @dnd-kit/utilities and @dnd-kit/accessibility).
  0BSD
  # @tauri-apps/api: an SPDX choice of two licenses that are both on this list.
  "Apache-2.0 OR MIT"
  # @tauri-apps/plugin-opener: the same choice of two licenses, written in the other order.
  "MIT OR Apache-2.0"
)

# Packages exempt from the check, each with the reason it is acceptable, as a JSON array of
# {"name": "<package>", "reason": "<why>"} objects.
allow='[
  {"name": "isbot", "reason": "Unlicense (public domain dedication), a transitive dependency of @tanstack/react-router; a per-package exception decided by the maintainer, the allowed license list stays as it is."}
]'

fail() {
  echo "check-npm-licenses: FAILED: $*" >&2
  exit 1
}

for tool in jq pnpm; do
  command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found on PATH"
done

report="$(pnpm --dir apps/desktop licenses list --json --prod)" || fail "pnpm licenses list failed"

# pnpm prints an object keyed by license, each value a list of packages. An empty or differently
# shaped report is an unreadable input, not a pass.
total="$(jq -er '
  if type == "object" and all(.[]; type == "array") then [.[] | length] | add // 0
  else error("unexpected pnpm licenses output") end' <<<"$report" | tr -d '\r')" ||
  fail "could not parse the pnpm licenses output"
if [[ "$total" -lt 1 ]]; then
  fail "pnpm reported no production dependencies for apps/desktop"
fi

violations="$(jq -er --argjson allow "$allow" '
  ($ARGS.positional) as $licenses
  | [to_entries[]
    | .key as $license
    | select($licenses | index($license) | not)
    | .value[]
    | select(.name as $n | ($allow | map(.name) | index($n)) | not)
    | "\(.name)@\(.versions | join(",")) (\($license))"]
  | join("\n")' --args "${allowed_licenses[@]}" <<<"$report" | tr -d '\r')" ||
  fail "could not evaluate the license policy"

if [[ -n "$violations" ]]; then
  echo "$violations" >&2
  fail "production dependencies in apps/desktop with a license outside the allow-list" \
    "(${allowed_licenses[*]})"
fi

echo "check-npm-licenses: ok ($total production packages checked)"
