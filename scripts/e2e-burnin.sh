#!/usr/bin/env bash
# Burn in the given e2e specs (3 workers like the e2e-fake job, no retries: a flake must fail here): 3 passes, each on
# a fresh database with fresh servers. Usage (repo root, the env of scripts/e2e.sh): scripts/e2e-burnin.sh e2e/a.spec.ts [...]
set -euo pipefail
cd "$(dirname "$0")/.."

for pass in 1 2 3; do
  echo "::group::burn-in pass $pass/3"
  E2E_WORKERS=3 E2E_RETRIES=0 scripts/e2e.sh "$@" --pass-with-no-tests --reporter=line
  echo "::endgroup::"
done
