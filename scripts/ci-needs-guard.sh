#!/usr/bin/env bash
# Fail-closed gate: the `verify-bundle` CI job must not declare `needs:`.
#
# Usage: scripts/ci-needs-guard.sh <workflow.yml>
#
# Exit 0 -> the caller must fail, and the reason is printed:
#             * the job declares `needs:`, or
#             * the job could not be located in the file at all.
#           A renamed, moved, quoted, re-indented or CRLF-rewritten job must be
#           a loud failure, not a silently disarmed attestation gate.
# Exit 1 -> clean (job present, no `needs:`).
set -euo pipefail

file="${1:?usage: ci-needs-guard.sh <workflow.yml>}"

if [[ ! -f "$file" ]]; then
  echo "cannot check the verify-bundle job: $file does not exist"
  exit 0
fi

# One pass over the file. CR is stripped so a CRLF checkout cannot hide the
# job or its keys. Only an explicit "clean" verdict passes.
verdict="$(awk '
  { gsub(/\r/, "") }
  /^  "?verify-bundle"?:/ { seen = 1; in_job = 1; next }
  in_job && /^  [A-Za-z0-9_-]+:/ { in_job = 0 }
  in_job && /^    needs:/ { found = 1 }
  END { print (!seen ? "missing" : found ? "needs" : "clean") }
' "$file" || true)"

case "$verdict" in
  clean) exit 1 ;;
  needs) echo "CI job verify-bundle must not use needs: (a failed format check must not skip this attestation)" ;;
  *) echo "CI job verify-bundle is not defined in $file (renamed or moved?); the needs: guard cannot be evaluated" ;;
esac
