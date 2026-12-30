#!/usr/bin/env bash
# End-to-end run on a fresh database: reset, migrate, seed, start `bauherr serve` with the fake forge, the fake
# OIDC provider and a second server with OIDC on, run Playwright with the given arguments, stop what was started.
# Usage (repo root; binary built with `--features fake-forge`, `bun run build` done): scripts/e2e.sh [playwright args]
# Env, all optional: DATABASE_URL, E2E_DB_RESET (command that empties the database; default: psql drops the public
# schema), BAUHERR_BIN (target/debug/bauherr), WEB_DIST (web/dist), PORT (3411), E2E_OIDC_PORT (3412),
# FAKE_OIDC_PORT (4411), E2E_DIR (keys and logs; default: a new temp folder), E2E_EMAIL, E2E_PASSWORD_FILE,
# E2E_WORKERS (1), E2E_RETRIES (0), E2E_FAKE_FORGE (1; 0 starts the servers without the fake forge: perf.spec.ts
# instead of perf-load.spec.ts, no @fake-forge tests).
set -uo pipefail
cd "$(dirname "$0")/.."

port=${PORT:-3411}
oidc_port=${E2E_OIDC_PORT:-3412}
idp_port=${FAKE_OIDC_PORT:-4411}
bin=$(realpath "${BAUHERR_BIN:-target/debug/bauherr}")
dir=${E2E_DIR:-$(mktemp -d)}
mkdir -p "$dir"
log=$dir/app.log
: > "$log"

export DATABASE_URL=${DATABASE_URL:-postgres://bauherr:bauherr@127.0.0.1:5432/bauherr_e2e}
export WEB_DIST=${WEB_DIST:-web/dist}
export E2E_EMAIL=${E2E_EMAIL:-e2e@example.com}
export E2E_PASSWORD_FILE=${E2E_PASSWORD_FILE:-$dir/password}
export SECRET_KEY_FILE=$dir/secret-key ENCRYPTION_KEY_FILE=$dir/encryption-key
fake=${E2E_FAKE_FORGE:-1}
[ "$fake" = 1 ] || fake=
export BAUHERR_E2E_FAKE_FORGE=${fake:-0} LOGIN_IP_MAX_ATTEMPTS=1000
for file in "$E2E_PASSWORD_FILE" "$SECRET_KEY_FILE" "$ENCRYPTION_KEY_FILE" "$dir/oidc-secret"; do
  [ -s "$file" ] || (umask 077 && openssl rand -hex 24 > "$file")
done

pids=()
stop() {
  [ ${#pids[@]} -eq 0 ] || kill "${pids[@]}" 2> /dev/null
  wait
}
trap stop EXIT
trap 'exit 143' INT TERM

up() { # up <pid> <url>: the process we started answers
  for _ in $(seq 1 60); do
    kill -0 "$1" 2> /dev/null || { echo "process for $2 stopped, see $log"; return 1; }
    curl --silent --max-time 5 -o /dev/null "$2" && return 0
    sleep 1
  done
  echo "no answer from $2, see $log"
  return 1
}

if [ -n "${E2E_DB_RESET:-}" ]; then eval "$E2E_DB_RESET"; else
  psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -q -c 'DROP SCHEMA public CASCADE; CREATE SCHEMA public;'
fi || exit 1
"$bin" migrate || exit 1
OIDC_ISSUER=http://localhost:$idp_port "$bin" seed e2e || exit 1

PORT=$port PUBLIC_URL=http://localhost:$port "$bin" serve >> "$log" 2>&1 &
pids+=($!)
up $! "http://localhost:$port/api/health" || exit 1

OIDC_CLIENT_SECRET=$(cat "$dir/oidc-secret") FAKE_OIDC_PORT=$idp_port bun web/e2e/fake-oidc.ts >> "$log" 2>&1 &
pids+=($!)
up $! "http://localhost:$idp_port/.well-known/openid-configuration" || exit 1

PORT=$oidc_port PUBLIC_URL=http://localhost:$oidc_port BAUHERR_E2E_OIDC_INSECURE=1 \
  OIDC_ISSUER=http://localhost:$idp_port OIDC_CLIENT_ID=bauherr OIDC_CLIENT_SECRET_FILE=$dir/oidc-secret \
  OIDC_ROLE_CLAIM=resource_access.bauherr.roles OIDC_PRODUCT_OWNER_ROLE=product-owner \
  "$bin" serve >> "$log" 2>&1 &
pids+=($!)
up $! "http://localhost:$oidc_port/api/health" || exit 1

(cd web && BASE_URL=http://localhost:$port E2E_OIDC=http://localhost:$oidc_port E2E_FAKE_FORGE=$fake \
  bunx playwright test "$@")
