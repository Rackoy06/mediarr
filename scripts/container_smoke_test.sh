#!/bin/bash
# Failure paths of container_smoke.sh, with a stand-in for Docker. Linux only, as root
# (the script under test requires it) and with a local Docker socket present. No real
# container or image is created: every docker command goes to the stand-in.
#
#   sudo bash scripts/container_smoke_test.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }
work=$(mktemp -d /tmp/mediarr-fake.XXXXXX) || exit 1
listener=
trap '[ -n "$listener" ] && kill "$listener" 2>/dev/null; rm -rf -- "$work"' EXIT
mkdir "$work/bin"
cat >"$work/bin/docker" <<'FAKE'
#!/bin/bash
echo "env=${DOCKER_HOST-}${DOCKER_CONTEXT-}${BUILDX_BUILDER-} $*" >>"$FAKE_LOG"
shift 2 # --host unix://...
case "$1 ${2-}" in
"version "*) exit 0 ;;
"image inspect")
    [ "$FAKE" = image-taken ] && exit 0
    grep -q ' build ' "$FAKE_LOG" || exit 1
    case "$*" in
    *Config.Labels*) sed -n 's/.* build --label mediarr.smoke=\([^ ]*\) .*/\1/p' "$FAKE_LOG" ;;
    *Config.User*) echo 0:0 ;;
    *) echo 0 ;;
    esac ;;
"container inspect") [ "$FAKE" = name-taken ] ;;
"build "*) [ "$FAKE" != build-fails ] ;;
"create "*) echo made-by-create ;;
"export "*)
    [ "$FAKE" = export-fails ] && exit 1
    d=$(mktemp -d)
    mkdir -p "$d/usr/local/bin" "$d/usr/bin"
    touch "$d/usr/local/bin/mediarr"
    [ "$FAKE" = has-shell ] && touch "$d/usr/bin/sh"
    tar -C "$d" -cf - usr
    rm -rf -- "$d" ;;
"ps "*) echo labelled-one ;;
"run -d")
    [ "$FAKE" = start-fails ] && { echo "Conflict. The container name is already in use" >&2; exit 125; }
    echo server-id ;;
"port "*) echo "$FAKE_ADDRESS" ;;
"inspect "*) case "$*" in *Health*) echo healthy ;; *) echo 0 ;; esac ;;
esac
FAKE
chmod +x "$work/bin/docker"

failed=0
expect() { # description, command...
    local what=$1
    shift
    if "$@"; then echo "ok   $what"; else echo "FAIL $what"; failed=1; fi
}
run() { # mode
    : >"$work/log"
    FAKE=$1 FAKE_LOG=$work/log FAKE_ADDRESS=${FAKE_ADDRESS:-127.0.0.1:1} \
        DOCKER_HOST=tcp://192.0.2.1:2375 DOCKER_CONTEXT=elsewhere BUILDX_BUILDER=elsewhere \
        HEALTH_SECONDS=${HEALTH_SECONDS:-1} PATH="$work/bin:$PATH" \
        timeout 300 bash "$here/container_smoke.sh" >"$work/out" 2>&1
    status=$?
}
logged() { grep -qE -- "$1" "$work/log"; }
absent() { ! logged "$1"; }
said() { grep -qF -- "$1" "$work/out"; }
leftovers() { find /var/tmp -maxdepth 1 -name 'mediarr-smoke*' | wc -l; }
before=$(leftovers)
changes=' (build|create|start|stop|kill|rm|image rm)( |$)|run -d'

for mode in image-taken name-taken; do
    run "$mode"
    expect "$mode: refuses" [ "$status" = 1 ]
    expect "$mode: says why" said "already exists"
    # Its cleanup may only ever remove by its own label.
    expect "$mode: builds, starts and stops nothing" absent ' (build|create|start|stop|kill|image rm)( |$)|run '
done

run build-fails
expect "build failure: fails" [ "$status" = 1 ]
expect "build failure: removes no image" absent ' image rm '

run start-fails
expect "start failure: fails" [ "$status" = 1 ]
expect "start failure: never touches the name" absent ' unix:[^ ]+ (start|stop|kill|rm|rm -f) mediarr-smoke'
expect "start failure: goes no further" absent ' (port|stop|kill|top) '

run has-shell
expect "a shell in the image is reported" said "FAIL has no shell"
run export-fails
expect "an unreadable image is not called shell-free" said "FAIL has no shell"
run plain
expect "an image without a shell passes" said "ok   has no shell"
expect "every command names the local socket" bash -c "! grep -qv -- '--host unix:///var/run/docker.sock' '$work/log'"
expect "no remote setting is inherited" bash -c "! grep -qv '^env= ' '$work/log'"
expect "containers are removed by label" logged ' ps -aq --filter label=mediarr.smoke='
expect "only listed or own IDs are removed" bash -c "! grep -E ' rm ' '$work/log' | grep -vE ' rm (-f )?(labelled-one|server-id|made-by-create)\$| image rm mediarr-smoke:' | grep -q ."

# A server that accepts connections and never answers must not hold the script.
python3 -c 'import socket,time
s=socket.socket(); s.bind(("127.0.0.1",0)); s.listen(64); print(s.getsockname()[1],flush=True); time.sleep(600)' >"$work/port" &
listener=$!
for _ in $(seq 50); do [ -s "$work/port" ] && break; sleep 0.1; done
start=$SECONDS
FAKE_ADDRESS=127.0.0.1:$(cat "$work/port") HEALTH_SECONDS=5 run plain
took=$((SECONDS - start))
expect "a silent server is given up on" said "FAIL serves on the fixed port"
expect "and in bounded time (${took}s)" [ "$took" -lt 60 ]
expect "nothing is left in /var/tmp" [ "$(leftovers)" = "$before" ]

[ "$failed" = 0 ] && echo "failure paths passed" || echo "failure paths FAILED"
exit "$failed"
