#!/usr/bin/env bash
set -euo pipefail

FALLBACK="${1:?usage: resolve_version.sh <X.Y.Z>}"
MAJOR_MINOR="$(printf '%s' "$FALLBACK" | sed -E 's/^v?([0-9]+\.[0-9]+).*/\1/')"

if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "$FALLBACK"
  exit 0
fi

if [ "$(git rev-parse --is-shallow-repository 2>/dev/null || echo true)" = "true" ]; then
  echo "$FALLBACK"
  exit 0
fi

BASE_TAG="v${MAJOR_MINOR}.0"
if git rev-parse --verify --quiet "refs/tags/${BASE_TAG}" >/dev/null 2>&1; then
  PATCH="$(git rev-list --count "refs/tags/${BASE_TAG}..HEAD")"
else
  PATCH="$(git rev-list --count HEAD)"
fi

echo "${MAJOR_MINOR}.${PATCH}"
