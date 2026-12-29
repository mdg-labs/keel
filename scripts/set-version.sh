#!/usr/bin/env bash
# Sets the version of the app (tauri.conf.json), the frontend package (package.json) and every
# workspace crate (its Cargo.toml and its entry in Cargo.lock). All new contents are made and
# checked before the first file is written, and a failure after that puts the old contents back.
# Runs in Git Bash on Windows and in bash on Linux. Usage: bash scripts/set-version.sh <version>
set -euo pipefail

# The places a version is kept in, and the form it has. Sourcing it moves to the repository root.
# shellcheck source=scripts/check-versions.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/check-versions.sh"

fail() {
  echo "set-version: FAILED: $*" >&2
  exit 1
}

[[ $# -eq 1 ]] || fail "usage: bash scripts/set-version.sh <version>"
version="$1"
valid_version "$version" ||
  fail "'$version' is not a version MAJOR.MINOR.PATCH (at most 255.255.65535), without a leading v"

for tool in cargo jq; do
  command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found on PATH"
done

crates="$(workspace_crates)" || fail "could not list the workspace crates"
names=""
manifests=()
while read -r crate manifest; do
  names+="$crate "
  manifests+=("$manifest")
done <<<"$crates"
files=("$app_config" "$frontend_package" "${manifests[@]}" Cargo.lock)

tmp="$(mktemp -d)"
writing=0
finish() {
  if ((writing)); then
    local file
    for file in "${files[@]}"; do
      cmp -s -- "$tmp/old/$file" "$file" || cp -- "$tmp/old/$file" "$file" ||
        echo "set-version: could not put $file back; run: git restore -- $file" >&2
    done
  fi
  rm -rf -- "$tmp"
}
trap finish EXIT

for file in "${files[@]}"; do
  [[ -f "$file" && -w "$file" ]] || fail "$file is missing or cannot be written; nothing was changed"
  mkdir -p "$(dirname "$tmp/old/$file")" "$(dirname "$tmp/new/$file")"
  cp -- "$file" "$tmp/old/$file"
done

for file in "$app_config" "$frontend_package"; do
  # The top-level key is the one indented by two spaces; the rest of the file stays as it is.
  awk -v version="$version" '
    /^  "version": "/ { sub(/"version": "[^"]*"/, "\"version\": \"" version "\""); n++ }
    { print }
    END { exit n != 1 }' "$file" >"$tmp/new/$file" ||
    fail "$file has no single top-level version line; nothing was changed"
  [[ "$(json_version "$tmp/new/$file")" == "$version" ]] ||
    fail "the version of $file could not be set; nothing was changed"
done

for file in "${manifests[@]}"; do
  awk -v version="$version" '
    /^\[/ { section = $0 }
    section == "[package]" && /^version = "/ { $0 = "version = \"" version "\""; n++ }
    { print }
    END { exit n != 1 }' "$file" >"$tmp/new/$file" ||
    fail "$file has no single version in [package]; nothing was changed"
done

# Only the workspace crates' own entries change, so this needs no registry and resolves nothing.
awk -v version="$version" -v names="$names" '
  BEGIN { total = split(names, list, " "); for (i in list) wanted["name = \"" list[i] "\""] = 1 }
  after_name && /^version = "/ { $0 = "version = \"" version "\""; n++ }
  { after_name = ($0 in wanted); print }
  END { exit n != total }' Cargo.lock >"$tmp/new/Cargo.lock" ||
  fail "Cargo.lock does not record every workspace crate once; nothing was changed"

writing=1
for file in "${files[@]}"; do
  cp -- "$tmp/new/$file" "$file" || fail "could not write $file; the old contents are put back"
done
check_versions || fail "the written versions do not agree; the old contents are put back"
writing=0

echo "set-version: Keel is now at $version; review the diff, run bash scripts/gate.sh and commit"
