#!/usr/bin/env bash
# Fails when the app (apps/desktop/src-tauri/tauri.conf.json), the frontend package
# (apps/desktop/package.json) and the workspace crates (Cargo.toml and Cargo.lock) do not all have
# the same version, or when that version is not one a release can have. With a tag as argument it
# also fails unless the tag is `v<version>`. scripts/set-version.sh sets them all, and sources this
# file for the places a version is kept in. Runs in Git Bash on Windows and in bash on Linux.
# Usage: bash scripts/check-versions.sh [tag]
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

app_config=apps/desktop/src-tauri/tauri.conf.json
frontend_package=apps/desktop/package.json

# MAJOR.MINOR.PATCH, within what the MSI bundler takes: CI builds that installer too, and it has no
# pre-release or build part.
valid_version() {
  [[ "$1" =~ ^(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,4})$ ]] &&
    ((BASH_REMATCH[1] <= 255 && BASH_REMATCH[2] <= 255 && BASH_REMATCH[3] <= 65535))
}

# One line per workspace crate: its name and its manifest, relative to the repository root.
workspace_crates() {
  local metadata
  metadata="$(cargo metadata --format-version 1 --no-deps)" || return 1
  jq -er '.workspace_root as $root | .packages[]
    | "\(.name) \(.manifest_path | ltrimstr($root) | gsub("\\\\"; "/") | ltrimstr("/"))"' \
    <<<"$metadata" | tr -d '\r'
}

json_version() {
  jq -er '.version | strings' "$1" | tr -d '\r'
}

# The version in the [package] section of a crate's manifest.
toml_version() {
  awk '/^\[/ { section = $0 }
    section == "[package]" && /^version = "/ { split($0, part, "\""); print part[2] }' "$1"
}

# The version the lockfile $1 records for the workspace crate $2.
lock_version() {
  awk -v name="name = \"$2\"" '
    $0 == name { getline; split($0, part, "\""); print part[2] }' "$1"
}

check_versions() {
  local tag="${1-}" expected crates crate manifest found differs=0

  expected="$(json_version "$app_config")" || {
    echo "check-versions: FAILED: no version in $app_config" >&2
    return 1
  }
  if ! valid_version "$expected"; then
    echo "check-versions: FAILED: '$expected' in $app_config is not a version MAJOR.MINOR.PATCH (at most 255.255.65535)" >&2
    return 1
  fi

  differ() {
    echo "check-versions: $1 has version '$2', $app_config has '$expected'" >&2
    differs=1
  }

  found="$(json_version "$frontend_package")" || found=""
  [[ "$found" == "$expected" ]] || differ "$frontend_package" "$found"

  crates="$(workspace_crates)" || {
    echo "check-versions: FAILED: could not list the workspace crates" >&2
    return 1
  }
  while read -r crate manifest; do
    found="$(toml_version "$manifest")" || found=""
    [[ "$found" == "$expected" ]] || differ "$manifest" "$found"
    found="$(lock_version Cargo.lock "$crate")" || found=""
    [[ "$found" == "$expected" ]] || differ "Cargo.lock ($crate)" "$found"
  done <<<"$crates"

  if ((differs)); then
    echo "check-versions: FAILED: the versions differ; set them with: bash scripts/set-version.sh <version>" >&2
    return 1
  fi
  if [[ -n "$tag" && "$tag" != "v$expected" ]]; then
    echo "check-versions: FAILED: the tag '$tag' is not 'v$expected', the version in the tree" >&2
    return 1
  fi

  echo "check-versions: ok (version $expected)"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  for tool in cargo jq; do
    command -v "$tool" >/dev/null 2>&1 || {
      echo "check-versions: FAILED: required tool '$tool' not found on PATH" >&2
      exit 1
    }
  done
  check_versions "$@"
fi
