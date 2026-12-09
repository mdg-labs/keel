#!/usr/bin/env bash
# The local gate: the same checks the `linux` CI job runs, in order, stopping at the first failure.
# Runs in Git Bash on Windows and in bash on Linux. Usage: bash scripts/gate.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

run_step() {
  local name="$1"
  shift
  echo "==> gate: $name"
  if ! "$@"; then
    echo "gate: FAILED at step '$name'" >&2
    exit 1
  fi
}

for tool in jq cargo pnpm; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "gate: FAILED: required tool '$tool' not found on PATH" >&2
    exit 1
  fi
done

workflow=".claude/workflow.json"
if ! bootstrap="$(jq -er '.bootstrap | select(type == "string" and length > 0)' "$workflow")"; then
  echo "gate: FAILED: no usable \"bootstrap\" command in $workflow" >&2
  exit 1
fi

run_step "bootstrap ($bootstrap)" bash -c "$bootstrap"
run_step "cargo fmt" cargo fmt --all --check
run_step "cargo clippy" cargo clippy --workspace --all-targets -- -D warnings
run_step "cargo test" cargo test --workspace
run_step "frontend check" pnpm --dir apps/desktop run check

echo "gate: all steps passed"
