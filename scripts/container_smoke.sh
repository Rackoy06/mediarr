#!/bin/bash
# Builds the image and checks it with disposable data. Linux only, run as root from the
# repository (it hands the data folder to the container's user, 65532):
#
#   sudo bash scripts/container_smoke.sh
#
# Never point it at real data. It takes no path: it makes and removes its own folders.
# It talks only to the Docker daemon on the local socket, whatever context or host is
# configured, names what it creates after its own scratch folder, refuses to start if a
# name is taken, and removes only what carries this run's label.
# PORT (default 8967) must be free. Failure paths: scripts/container_smoke_test.sh.
set -u
cd "$(dirname "$0")/.." || exit 1
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }
SOCKET=/var/run/docker.sock
[ -S "$SOCKET" ] || { echo "no local Docker socket at $SOCKET"; exit 1; }
unset DOCKER_HOST DOCKER_CONTEXT DOCKER_TLS DOCKER_TLS_VERIFY DOCKER_CERT_PATH BUILDX_BUILDER

PORT=${PORT:-8967}
HEALTH_SECONDS=${HEALTH_SECONDS:-120}
# Started as a user, so that every capability can be dropped. The root start is checked apart.
HARD=(--user 65532:65532 --read-only --cap-drop ALL --security-opt no-new-privileges)
FAILED=0
CID=
BUILT=
DATA=$(mktemp -d /var/tmp/mediarr-smoke.XXXXXX) || exit 1
RUN=${DATA##*.}
IMAGE=mediarr-smoke:$RUN
NAME=mediarr-smoke-$RUN
LABEL=mediarr.smoke=$RUN
OTHER=
# An empty client configuration: no saved context, builder or registry login.
CLIENT=

docker_() { DOCKER_CONFIG="$CLIENT" docker --host "unix://$SOCKET" "$@"; }

cleanup() {
    local id
    if [ -n "$CLIENT" ]; then
        for id in $(docker_ ps -aq --filter "label=$LABEL"); do
            docker_ rm -f "$id" >/dev/null 2>&1
        done
        if [ -n "$BUILT" ] &&
            [ "$(docker_ image inspect "$IMAGE" --format '{{index .Config.Labels "mediarr.smoke"}}' 2>/dev/null)" = "$RUN" ]; then
            docker_ image rm "$IMAGE" >/dev/null 2>&1
        fi
    fi
    rm -rf -- "$DATA" ${OTHER:+"$OTHER"} ${CLIENT:+"$CLIENT"}
}
trap cleanup EXIT

OTHER=$(mktemp -d /var/tmp/mediarr-smoke-root.XXXXXX) || exit 1
CLIENT=$(mktemp -d /var/tmp/mediarr-smoke-client.XXXXXX) || exit 1

docker_ version >/dev/null 2>&1 || { echo "the local Docker daemon does not answer"; exit 1; }
if docker_ image inspect "$IMAGE" >/dev/null 2>&1 || docker_ container inspect "$NAME" >/dev/null 2>&1; then
    echo "refused: $IMAGE or $NAME already exists"
    exit 1
fi

check() { # description, command...
    local what=$1
    shift
    if "$@" >/dev/null 2>&1; then echo "ok   $what"; else echo "FAIL $what"; FAILED=1; fi
}
# Runs a one-off container and compares its exit code and a phrase of its output.
one_off() { # code, phrase, docker arguments...
    local code=$1 phrase=$2 output status
    shift 2
    output=$(DOCKER_CONFIG="$CLIENT" timeout 120 docker --host "unix://$SOCKET" run --rm --label "$LABEL" "${HARD[@]}" --network none "$@" 2>&1)
    status=$?
    [ "$status" = "$code" ] && grep -qF -- "$phrase" <<<"$output" && return 0
    echo "  got exit $status: $output" >&2
    return 1
}
one_off_check() {
    local what=$1
    shift
    if one_off "$@"; then echo "ok   $what"; else echo "FAIL $what"; FAILED=1; fi
}
# Starts the one server container and remembers its ID; everything after uses the ID.
serve() { # published address
    CID=$(docker_ run -d --name "$NAME" --label "$LABEL" "${HARD[@]}" -v "$DATA":/config -p "$1" "$IMAGE") &&
        [ -n "$CID" ] || { echo "FAIL could not start a container"; exit 1; }
}
get() { curl --connect-timeout 2 --max-time 3 -s "$@"; }
healthy() {
    local address deadline=$((SECONDS + HEALTH_SECONDS))
    address=$(docker_ port "$CID" 8967 | head -1)
    while [ "$SECONDS" -lt "$deadline" ]; do
        get -f "http://$address/api/v1/health" >/dev/null && return 0
        sleep 1
    done
    return 1
}
status_of() { get -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT$1"; }
is() { [ "$1" = "$2" ]; }
stops_within() { # seconds
    local start=$(date +%s)
    docker_ stop -t 30 "$CID" >/dev/null || return 1
    [ $(($(date +%s) - start)) -le "$1" ] && is "$(docker_ inspect "$CID" --format '{{.State.ExitCode}}')" 0
}
database() { sha256sum "$DATA/mediarr.db" | cut -d' ' -f1; }
# Reads the image's files, so that only an absent shell passes, not any failure to run one.
has_no_shell() {
    local id files
    id=$(docker_ create --label "$LABEL" "$IMAGE") || return 1
    files=$(set -o pipefail; docker_ export "$id" | tar -t) || return 1
    docker_ rm "$id" >/dev/null || return 1
    grep -qx 'usr/local/bin/mediarr' <<<"$files" || return 1
    ! grep -qE '(^|/)(sh|bash|dash|ash|zsh|busybox)$' <<<"$files"
}

DOCKER_BUILDKIT=1 docker_ build --label "$LABEL" -t "$IMAGE" . || { echo "FAIL build"; exit 1; }
BUILT=1
echo "ok   build"
check "starts as root, to switch user itself" is "$(docker_ image inspect "$IMAGE" --format '{{.Config.User}}')" 0:0
check "declares no volume" is "$(docker_ image inspect "$IMAGE" --format '{{len .Config.Volumes}}')" 0
check "has no shell" has_no_shell

chown 65532:65532 "$DATA"
chmod 700 "$DATA"
chmod 755 "$OTHER"
one_off_check "refuses without a mount" 1 "Nothing is mounted" "$IMAGE"
one_off_check "refuses init without a mount" 1 "Nothing is mounted" "$IMAGE" init
touch "$DATA/other-file"
one_off_check "refuses a folder of other files" 1 "holds files but no database" -v "$DATA":/config "$IMAGE"
rm -- "$DATA/other-file" "$DATA/mediarr.lock" 2>/dev/null
one_off_check "init" 0 "Created the database" -v "$DATA":/config "$IMAGE" init
made=$(database)
one_off_check "refuses a second init" 1 "already exists" -v "$DATA":/config "$IMAGE" init
one_off_check "refuses a folder owned by root" 1 "permission denied" -v "$OTHER":/config "$IMAGE" init
check "and leaves it empty" is "$(ls -A "$OTHER")" ""

serve "127.0.0.1:$PORT:8967"
check "serves on the fixed port" healthy
check "publishes to loopback only" is "$(ss -ltnH "sport = :$PORT" | awk '{print $4}')" "127.0.0.1:$PORT"
check "process is user 65532" grep -q '^65532 ' <(docker_ top "$CID" -o uid,pid)
check "page" is "$(status_of /)" 200
for path in session modules setup system diagnostics/database-check missing; do
    check "without sign-in, /api/v1/$path is 404" is "$(status_of "/api/v1/$path")" 404
done
for _ in $(seq 1 90); do
    health=$(docker_ inspect "$CID" --format '{{.State.Health.Status}}')
    [ "$health" != starting ] && break
    sleep 2
done
check "image health check passes" is "$health" healthy
check "stops cleanly" stops_within 10
docker_ start "$CID" >/dev/null
check "starts again" healthy
docker_ kill "$CID" >/dev/null
docker_ start "$CID" >/dev/null
check "starts after being killed" healthy
exec 3<>"/dev/tcp/127.0.0.1/$PORT"
printf 'GET /api/v1/health HTTP/1.1\r\n' >&3
sleep 2
check "stops with an unfinished request" stops_within 15
exec 3>&-
docker_ rm "$CID" >/dev/null

serve "127.0.0.1::8967"
check "serves on an automatic port" healthy
docker_ rm -f "$CID" >/dev/null
check "database unchanged by all of this" is "$(database)" "$made"

printf '{"version": 1, "modules": {"enabled": []}}' >"$DATA/settings.json"
chmod 644 "$DATA/settings.json"
one_off_check "accepts settings" 0 "settings are valid" -v "$DATA":/config "$IMAGE" config check
chmod 664 "$DATA/settings.json"
one_off_check "refuses group-writable settings" 2 "chmod go-w" -v "$DATA":/config "$IMAGE"
rm -- "$DATA/settings.json"
one_off_check "refuses sign-in on a published address" 2 "MEDIARR_DEV_SIGNIN needs" \
    -e MEDIARR_DEV_SIGNIN=1 -v "$DATA":/config "$IMAGE"

# As the README's compose file does it: started as root, with the default argument.
rm -- "$DATA"/mediarr.db* "$DATA/mediarr.lock"
# Back to how Docker makes a missing folder: empty and owned by root.
chown 0:0 "$DATA"
chmod 755 "$DATA"
CID=$(docker_ run -d --name "$NAME" --label "$LABEL" -e PUID=568 -e PGID=568 -v "$DATA":/config -p "127.0.0.1:$PORT:8967" "$IMAGE")
check "first start in an empty folder" healthy
check "process is user 568" grep -q '^568 ' <(docker_ top "$CID" -o uid,pid)
check "folder and database belong to 568" is "$(stat -c %u:%g "$DATA" "$DATA/mediarr.db" | tr '\n' ' ')" "568:568 568:568 "
docker_ rm -f "$CID" >/dev/null

[ "$FAILED" = 0 ] && echo "container smoke passed" || echo "container smoke FAILED"
exit "$FAILED"
