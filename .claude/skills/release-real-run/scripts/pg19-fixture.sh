#!/usr/bin/env bash
# Start or stop a disposable PostgreSQL 19 cluster that passes
# scripts/release/integration_recovery_fixture.py: TCP-only on loopback, trust auth,
# PGDATA at the same absolute path inside and outside the container, and PG19 clients
# copied out for the host (the host's own pg_dump is older).
#   pg19-fixture.sh up <new-dir> <port>   prints the exports to eval
#   pg19-fixture.sh down <dir>            removes the container; delete <dir> yourself
set -euo pipefail

action=${1:?up or down}
mkdir -p "${2:?directory}"
root=$(cd "$2" && pwd -P)
name=mike-release-fixture-$(printf '%s' "$root" | cksum | cut -d' ' -f1)

if [ "$action" = down ]; then
    docker rm -f "$name" >/dev/null
    exit 0
fi

port=${3:?port}
image=${MIKE_FIXTURE_IMAGE:-$(docker inspect mike-test-pg --format '{{.Config.Image}}')}
pg=/usr/lib/postgresql/19/bin
data=$root/data
client=$root/client
mkdir -p "$client/bin" "$client/lib" "$data"
chmod 700 "$root" "$data"
mount=(--user "$(id -u):$(id -g)" -v /etc/passwd:/etc/passwd:ro -v "$data:$data")

docker run --rm "${mount[@]}" --entrypoint "$pg/initdb" "$image" \
    -D "$data" -U postgres --auth=trust --no-sync >/dev/null
docker run -d --name "$name" --network host "${mount[@]}" --entrypoint "$pg/postgres" "$image" \
    -D "$data" -h 127.0.0.1 -p "$port" -k '' \
    -c shared_preload_libraries=pg_stat_statements -c autovacuum_max_parallel_workers=4 >/dev/null

for _ in $(seq 1 60); do
    grep -q ready "$data/postmaster.pid" 2>/dev/null && break
    docker exec "$name" true
done
grep -q ready "$data/postmaster.pid"

for tool in psql pg_dump pg_restore; do
    docker cp -q -L "$name:$pg/$tool" "$client/bin/$tool"
done
docker exec "$name" sh -c "ldd $pg/psql $pg/pg_dump $pg/pg_restore" |
    awk 'index($0, "=> /") {print $3}' | sort -u |
    grep -Ev '/(libc|libm|libdl|libpthread|librt|ld-linux[^/]*)\.' |
    while read -r library; do
        docker cp -q -L "$name:$library" "$client/lib/$(basename "$library")"
    done
chmod -R go-w "$client"

cat <<OUT
export MIKE_TEST_ADMIN_URL='postgres://postgres@127.0.0.1:$port/postgres?sslmode=disable'
export MIKE_RECOVERY_TEST_PGDATA='$data'
export MIKE_RECOVERY_TEST_TOOL_DIR='$client/bin'
export MIKE_RECOVERY_TEST_LIBRARY_PATH='$client/lib'
OUT
