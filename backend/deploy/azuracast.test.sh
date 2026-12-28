#!/usr/bin/env bash
# Tests for azuracast.sh with stubbed docker, curl and systemctl. No server:
#   bash backend/deploy/azuracast.test.sh
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
export APP_DIR="$TMP/app" ETC_DIR="$TMP/etc" LOG="$TMP/log" SYSTEMD_DIR="$TMP/systemd"
BOX="$APP_DIR/azuracast"
export SWITCH="$APP_DIR/data/azuracast.switch"
mkdir -p "$BOX" "$ETC_DIR" "$SYSTEMD_DIR" "$APP_DIR/data" "$TMP/bin"
cp "$HERE/azuracast.sh" "$HERE/../staging/staging.sh" "$HERE/../../docs/stream-rework/prod/moafunk.liq" \
  "$HERE/../docker-compose.prod.yml" "$BOX/"
echo old >"$APP_DIR/docker-compose.prod.yml"
echo old >"$ETC_DIR/moafunk.liq"
printf 'HARBOR_PORT=8005\nHARBOR_LIVE_PASSWORD=live\n' >"$ETC_DIR/stream.env"
printf 'SECRET_KEY="a=b"\nSTREAM_OUTPUT=icecast' >"$APP_DIR/.env" # no newline at the end
: >"$LOG"

cat >"$TMP/bin/curl" <<'EOF'
#!/usr/bin/env bash
case "$*" in
  *api/stream/status*) echo "{\"active\":${FAKE_ACTIVE:-false}}" ;;
  *8180/api/status*) echo '{"online": true}' ;;
  *8000/metrics*) echo "moafunk_busy{work=\"finalize\"} ${FAKE_BUSY:-0}" ;;
  *"-X PUT"*) printf 401 ;;
  *) printf 200 ;;
esac
EOF
cat >"$TMP/bin/docker" <<'EOF'
#!/usr/bin/env bash
echo "docker $*" >>"$LOG"
[[ "$*" != *--check* ]] || exit "${FAKE_CHECK:-0}"
# An admin turns the playlists on again while AzuraCast stops.
[[ "$*" != *"stop azuracast" || -z "${FAKE_FLIP:-}" ]] || printf on >"$SWITCH"
EOF
# The station exists.
printf '#!/usr/bin/env bash\necho exists\n' >"$TMP/bin/python3"
printf '#!/usr/bin/env bash\necho "systemctl $*" >>"$LOG"\n' >"$TMP/bin/systemctl"
chmod +x "$TMP/bin/"*
export PATH="$TMP/bin:$PATH"

failures=0
check() { # name, then a command that must succeed
  local name="$1"
  shift
  if "$@"; then echo "ok   $name"; else
    echo "FAIL $name"
    failures=$((failures + 1))
  fi
}
run() { "$BOX/azuracast.sh" "$@" >"$TMP/out" 2>&1; }
refuses() { ! run "$@"; }
has() { grep -qxF -- "$2" "$1"; }
lacks() { ! grep -q -- "$2" "$1"; }
state() { cat "$APP_DIR/.env" "$ETC_DIR/stream.env" "$ETC_DIR/moafunk.liq" | cksum; }

KEY=0123456789abcdef:0123456789abcdef0123456789abcdef
PW=abcdefghijklmnopqrstuvwxyz
secrets() { printf 'AZURACAST_API_KEY=%s\nAZURACAST_DB_PASSWORD=%s\nAZURACAST_ADMIN_PASSWORD=%s\n' "$1" "$PW" "$PW"; }

before="$(state)"
check "start needs the secrets" refuses start
check "no new compose file without the secrets" has "$APP_DIR/docker-compose.prod.yml" old
secrets bad >"$TMP/in"
check "a bad key is refused" refuses install-env <"$TMP/in"
check "a refused key changes nothing" test "$before" == "$(state)"
secrets "$KEY" >"$TMP/in"
check "install-env" run install-env <"$TMP/in"
check "install-env again" run install-env <"$TMP/in"
check "one API key in .env" test "$(grep -c '^AZURACAST_API_KEY=' "$APP_DIR/.env")" == 1
check "the last line of .env stays whole" has "$APP_DIR/.env" STREAM_OUTPUT=icecast
check "other settings stay" has "$APP_DIR/.env" 'SECRET_KEY="a=b"'
check "playlists stay off until connect" lacks "$APP_DIR/.env" AZURACAST_URL
check "AzuraCast gets the same key" has "$ETC_DIR/azuracast.env" "INIT_ADMIN_API_KEY=$KEY"
check "no secret is printed" lacks "$TMP/out" "$KEY"

check "start" run start
check "start installs the compose file" cmp -s "$BOX/docker-compose.prod.yml" "$APP_DIR/docker-compose.prod.yml"
check "start watches the switch" has "$SYSTEMD_DIR/moafunk-azuracast.path" "PathChanged=$SWITCH"
check "a change runs the switch" has "$SYSTEMD_DIR/moafunk-azuracast.service" "ExecStart=$BOX/azuracast.sh switch"
check "the watcher starts at boot" has "$LOG" "systemctl enable moafunk-azuracast.path"

last() { grep -oE '(start|stop) azuracast$' "$LOG" | tail -1; }
printf off >"$SWITCH"
check "switch off" run switch
check "off stops AzuraCast" test "$(last)" == "stop azuracast"
check "start again" run start
check "start leaves it off" test "$(last)" == "stop azuracast"
printf on >"$SWITCH"
check "switch on" run switch
check "on starts AzuraCast" test "$(last)" == "start azuracast"
printf off >"$SWITCH"
export FAKE_FLIP=1
check "switch off, and on again meanwhile" run switch
check "the last change wins" test "$(last)" == "start azuracast"
unset FAKE_FLIP
: >"$LOG"

before="$(state)"
export FAKE_ACTIVE=true
check "connect refuses during a show" refuses connect
check "disconnect refuses during a show" refuses disconnect
export FAKE_ACTIVE=false FAKE_BUSY=1
check "connect refuses during a finalize" refuses connect
export FAKE_BUSY=0 FAKE_CHECK=1
check "connect refuses a broken moafunk.liq" refuses connect
export FAKE_CHECK=0
check "a refusal changes nothing" test "$before" == "$(state)"
check "a refusal restarts nothing" lacks "$LOG" restart

check "connect" run connect
check "connect sets the stream" has "$ETC_DIR/stream.env" PLAYLIST_URL=http://127.0.0.1:8100/radio
check "connect turns on the app" has "$APP_DIR/.env" AZURACAST_URL=http://azuracast
check "connect installs moafunk.liq" cmp -s "$BOX/moafunk.liq" "$ETC_DIR/moafunk.liq"
check "connect restarts Liquidsoap" has "$LOG" "systemctl restart liquidsoap"
check "connect restarts the API" has "$LOG" "docker restart unheard-api"
check "disconnect" run disconnect
check "disconnect takes it out of the stream" lacks "$ETC_DIR/stream.env" PLAYLIST_URL
check "disconnect turns off the app" lacks "$APP_DIR/.env" AZURACAST_URL

((failures == 0)) || { cat "$TMP/out"; echo "$failures failed"; exit 1; }
echo "all passed"
