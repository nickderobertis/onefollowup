#!/usr/bin/env bash
# Install the oneharness CLI that .github/ci-tool-versions pins (`oneharness-cli`) into
# target/oneharness, where the crate's domain-export test runs the real CLI from. Idempotent:
# an install already at the pin is kept. Quiet on success; on failure, the error and what to do.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
version="$(sed -n 's/^oneharness-cli=//p' .github/ci-tool-versions)"
if [ -z "$version" ]; then
  echo "setup-oneharness: no oneharness-cli=<version> line in .github/ci-tool-versions" >&2
  exit 1
fi
command -v uv >/dev/null 2>&1 || {
  echo "setup-oneharness: uv not found — install it (https://docs.astral.sh/uv/), then rerun \`just setup-oneharness\`" >&2
  exit 1
}
venv=target/oneharness
if [ "$("$venv/bin/oneharness" --version 2>/dev/null || true)" = "oneharness $version" ]; then
  exit 0
fi
log="$(mktemp "${TMPDIR:-/tmp}/setup-oneharness.XXXXXXXX")"
trap 'rm -f "$log"' EXIT
if ! { uv venv --quiet --clear "$venv" && uv pip install --quiet --python "$venv/bin/python" "oneharness-cli==$version"; } >"$log" 2>&1; then
  cat "$log" >&2
  echo "setup-oneharness: installing oneharness-cli==$version failed (above); fix it, then rerun \`just setup-oneharness\`" >&2
  exit 1
fi
