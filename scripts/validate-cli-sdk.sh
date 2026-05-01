#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
SCHEMA_DIR="$REPO_ROOT/schemas/cli-sdk"
METADATA_FILE="$SCHEMA_DIR/source.json"

required_schemas=(
  "CliApiErrorEnvelope.schema.json"
  "CliLoginRequest.schema.json"
  "CliLoginResponse.schema.json"
  "CliUser.schema.json"
  "CliServer.schema.json"
  "CliNode.schema.json"
  "CliNodeHealth.schema.json"
  "CliPublicHealth.schema.json"
  "CliDetailedHealth.schema.json"
)

if [[ ! -d "$SCHEMA_DIR" ]]; then
  echo "schema directory missing: $SCHEMA_DIR" >&2
  exit 1
fi

for schema in "${required_schemas[@]}"; do
  if [[ ! -f "$SCHEMA_DIR/$schema" ]]; then
    echo "required CLI SDK schema missing: $SCHEMA_DIR/$schema" >&2
    exit 1
  fi
done

if [[ ! -f "$METADATA_FILE" ]]; then
  echo "CLI SDK metadata missing: $METADATA_FILE" >&2
  exit 1
fi

python3 - <<'PY' "$METADATA_FILE"
import json
import re
import sys
from pathlib import Path

metadata_path = Path(sys.argv[1])
data = json.loads(metadata_path.read_text())

if not data.get("repo"):
    raise SystemExit("CLI SDK metadata is missing the repo field.")

if not data.get("sourcePath"):
    raise SystemExit("CLI SDK metadata is missing the sourcePath field.")

resolved_ref = data.get("resolvedRef", "")
if not re.fullmatch(r"[0-9a-f]{40}", resolved_ref):
    raise SystemExit("CLI SDK metadata must contain a 40-character resolvedRef commit SHA.")

ref = data.get("ref")
if not ref:
    raise SystemExit("CLI SDK metadata is missing the ref field.")

if ref in {"HEAD", "WORKTREE"}:
  raise SystemExit("CLI SDK metadata uses ref=HEAD or ref=WORKTREE. Re-sync with an explicit tag or commit SHA before committing.")
PY

echo "[validate-cli-sdk] Vendored CLI SDK schemas and metadata look valid."