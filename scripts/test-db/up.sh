#!/usr/bin/env bash
# Starts the test database (docker-compose.yml beside this) and waits until it answers.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PORT="${MIKE_TEST_DB_PORT:-6667}"

compose=(-f "${SCRIPT_DIR}/docker-compose.yml")
# Docker Desktop runs containers in a virtual machine, whose network is not this machine's.
if [[ "$(uname -s)" == Linux && "$(docker info --format '{{.OperatingSystem}}')" != "Docker Desktop" ]]; then
    compose+=(-f "${SCRIPT_DIR}/docker-compose.linux.yml")
    export MIKE_TEST_DB_LISTEN=127.0.0.1
fi

docker compose "${compose[@]}" up -d
# Over TCP: while the image sets itself up its first server answers on the socket only.
for _ in $(seq 1 60); do
    if docker exec mike-test-pg pg_isready -h 127.0.0.1 -U postgres -d postgres >/dev/null 2>&1; then
        echo "test db ready: postgres://postgres:postgres@127.0.0.1:${PORT}/postgres"
        exit 0
    fi
    sleep 1
done
echo "test db did not become healthy within 60s" >&2
exit 1
