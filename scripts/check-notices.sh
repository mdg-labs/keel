#!/usr/bin/env bash
# Regenerates the license notices the installer ships (THIRD_PARTY_LICENSES_RUST.txt and
# THIRD_PARTY_LICENSES_NPM.txt) from the dependency trees of Cargo.lock and
# apps/desktop/pnpm-lock.yaml and the Rust toolchain's license files, and fails when the result
# differs from the files in the git index. This is also the command that regenerates them: run it,
# review and stage the rewritten files, run it again. It reads the installed frontend dependencies,
# so run
# `pnpm --dir apps/desktop install --frozen-lockfile` first. Runs in Git Bash on Windows and in bash
# on Linux. Usage: bash scripts/check-notices.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

notices=(THIRD_PARTY_LICENSES_RUST.txt THIRD_PARTY_LICENSES_NPM.txt)
# The programs the installer ships are built for Windows only, whatever this runs on.
target=x86_64-pc-windows-msvc

fail() {
  echo "check-notices: FAILED: $*" >&2
  exit 1
}

for tool in cargo git node pnpm rustc; do
  command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found on PATH"
done

# An untracked file has no committed version to compare with, and `git diff` reports no change.
git ls-files --error-unmatch -- "${notices[@]}" >/dev/null 2>&1 ||
  fail "${notices[*]} are not tracked by git; generate them with this script and commit them"

tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT

# Proc macros run in the compiler and are not linked into a program, and the dependencies of those
# follow the host; without them the tree is the same on Windows and Linux.
cargo tree --locked --target "$target" --edges normal,no-proc-macro --prefix none --format '{p}' \
  -p keel-desktop -p keel-cli -p keel-mcp >"$tmp/cargo-tree.txt" || fail "cargo tree failed"
cargo metadata --locked --format-version 1 >"$tmp/cargo-metadata.json" ||
  fail "cargo metadata failed"
pnpm --dir apps/desktop licenses list --json --prod >"$tmp/pnpm-prod.json" ||
  fail "pnpm licenses list --prod failed"
pnpm --dir apps/desktop licenses list --json --dev >"$tmp/pnpm-dev.json" ||
  fail "pnpm licenses list --dev failed"
sysroot="$(rustc --print sysroot)" || fail "rustc --print sysroot failed"

# The generator writes into the temporary folder, so a failed run leaves the committed files
# untouched.
node scripts/generate-notices.mjs "$tmp" "$tmp" "$sysroot" || fail "the notices generator failed"
for file in "${notices[@]}"; do
  [[ -s "$tmp/$file" ]] || fail "the notices generator wrote no $file"
  cp -- "$tmp/$file" "$file"
done

if ! git diff --stat --exit-code -- "${notices[@]}"; then
  fail "the license notices were stale and have been regenerated; review and commit them"
fi

echo "check-notices: ok (${notices[*]} are current)"
