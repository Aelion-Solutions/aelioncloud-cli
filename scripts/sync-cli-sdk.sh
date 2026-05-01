#!/usr/bin/env bash
set -euo pipefail

REPO="${AELION_CLOUD_REPO:-}"
REF=""
SOURCE_PATH="shared/sdk/cli"
WORKTREE=0
BUILD=0
KEEP_TEMP=0
METADATA_FILE="schemas/cli-sdk/source.json"
REPORT_FILE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --repo)
      REPO="$2"
      shift 2
      ;;
    --ref)
      REF="$2"
      shift 2
      ;;
    --source-path)
      SOURCE_PATH="$2"
      shift 2
      ;;
    --worktree)
      WORKTREE=1
      shift
      ;;
    --build)
      BUILD=1
      shift
      ;;
    --keep-temp)
      KEEP_TEMP=1
      shift
      ;;
    --metadata-file)
      METADATA_FILE="$2"
      shift 2
      ;;
    --report-file)
      REPORT_FILE="$2"
      shift 2
      ;;
    *)
      echo "unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

if [[ -z "$REPO" ]]; then
  echo "missing --repo. Pass a git clone URL or local path, or set AELION_CLOUD_REPO." >&2
  exit 1
fi

if [[ "$WORKTREE" -eq 1 && -n "$REF" ]]; then
  echo "do not combine --worktree with --ref; worktree mode always uses the current local working tree" >&2
  exit 1
fi

if [[ "$WORKTREE" -eq 0 && -z "$REF" ]]; then
  echo "[sync-cli-sdk] warning: no --ref was provided; metadata will record HEAD. For committed schema updates, prefer a pinned tag or commit SHA." >&2
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
SCHEMA_DIR="$REPO_ROOT/schemas/cli-sdk"
mkdir -p "$SCHEMA_DIR"
REPORT_PATH=""
if [[ -n "$REPORT_FILE" ]]; then
  REPORT_PATH="$REPO_ROOT/$REPORT_FILE"
fi

TEMP_DIR=""
cleanup() {
  if [[ "$KEEP_TEMP" -eq 0 && -n "$TEMP_DIR" && -d "$TEMP_DIR" ]]; then
    rm -rf "$TEMP_DIR"
  fi
}
trap cleanup EXIT

if [[ "$WORKTREE" -eq 1 ]]; then
  SOURCE_REPO_ROOT="$(cd "$REPO" && pwd)"
  SOURCE_DIR="$SOURCE_REPO_ROOT/$SOURCE_PATH"
  if [[ ! -d "$SOURCE_DIR" ]]; then
    echo "schema source path not found in worktree repo: $SOURCE_PATH" >&2
    exit 1
  fi

  echo "[sync-cli-sdk] Using worktree source from $SOURCE_REPO_ROOT"
  RESOLVED_REF="$(git -C "$SOURCE_REPO_ROOT" rev-parse HEAD)"
  REF_VALUE="WORKTREE"
  REPO_VALUE="$SOURCE_REPO_ROOT"
else
  TEMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t aelion-cli-sdk)"
  echo "[sync-cli-sdk] Cloning $REPO"
  git clone --quiet "$REPO" "$TEMP_DIR"

  if [[ -n "$REF" ]]; then
    echo "[sync-cli-sdk] Checking out ref $REF"
    git -C "$TEMP_DIR" checkout --quiet "$REF"
  fi

  SOURCE_DIR="$TEMP_DIR/$SOURCE_PATH"
  if [[ ! -d "$SOURCE_DIR" ]]; then
    echo "schema source path not found in cloned repo: $SOURCE_PATH" >&2
    exit 1
  fi

  RESOLVED_REF="$(git -C "$TEMP_DIR" rev-parse HEAD)"
  REF_VALUE="${REF:-HEAD}"
  REPO_VALUE="$REPO"
fi

shopt -s nullglob
SCHEMA_FILES=("$SOURCE_DIR"/*.schema.json)
shopt -u nullglob
if [[ ${#SCHEMA_FILES[@]} -eq 0 ]]; then
  echo "no schema files found in $SOURCE_PATH" >&2
  exit 1
fi

python3 - <<'PY' "$SCHEMA_DIR" "$SOURCE_DIR" "$REPO_ROOT/$METADATA_FILE" "$REPO_VALUE" "$REF_VALUE" "$RESOLVED_REF" "$SOURCE_PATH" "$REPORT_PATH"
import hashlib
import json
import shutil
import sys
from datetime import datetime, timezone
from pathlib import Path

schema_dir = Path(sys.argv[1])
source_dir = Path(sys.argv[2])
metadata_path = Path(sys.argv[3])
repo = sys.argv[4]
ref = sys.argv[5]
resolved_ref = sys.argv[6]
source_path = sys.argv[7]
report_path = Path(sys.argv[8]) if sys.argv[8] else None

def digest(path: Path) -> str:
  return hashlib.sha256(path.read_bytes()).hexdigest()

before = {path.name: digest(path) for path in schema_dir.glob('*.schema.json')}
source = {path.name: digest(path) for path in source_dir.glob('*.schema.json')}

added = sorted(name for name in source if name not in before)
changed = sorted(name for name in source if name in before and source[name] != before[name])
removed = sorted(name for name in before if name not in source)
unchanged = sorted(name for name in source if name in before and source[name] == before[name])

for name in removed:
  (schema_dir / name).unlink()

for name in added + changed:
  shutil.copy2(source_dir / name, schema_dir / name)

metadata_path.write_text(json.dumps({
  'repo': repo,
  'ref': ref,
  'resolvedRef': resolved_ref,
  'sourcePath': source_path,
  'syncedAtUtc': datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace('+00:00', 'Z'),
}, indent=2) + '\n')

lines = [
  '# CLI SDK Schema Sync Report',
  '',
  f'- Repo: {repo}',
  f'- Ref: {ref}',
  f'- Resolved ref: {resolved_ref}',
  f'- Source path: {source_path}',
  '',
]

for title, items in [('Added', added), ('Changed', changed), ('Removed', removed), ('Unchanged', unchanged)]:
  lines.append(f'## {title}')
  lines.append('')
  if items:
    lines.extend(f'- {item}' for item in items)
  else:
    lines.append('_None._')
  lines.append('')

report = '\n'.join(lines) + '\n'

print(f'[sync-cli-sdk] Copying schema snapshots into {schema_dir}')
print(f'[sync-cli-sdk] Summary: +{len(added)} ~{len(changed)} -{len(removed)} ={len(unchanged)}')

if report_path is not None:
  report_path.parent.mkdir(parents=True, exist_ok=True)
  report_path.write_text(report)
  print(f'[sync-cli-sdk] Wrote sync report to {report_path}')
PY

echo "[sync-cli-sdk] Schema sync complete"

if [[ "$BUILD" -eq 1 ]]; then
  echo "[sync-cli-sdk] Running cargo build"
  (cd "$REPO_ROOT" && cargo build)
fi