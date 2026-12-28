#!/usr/bin/env bash
# AzuraCast on production: it plays the playlists when no show is live. Runs ON
# the production box, in one folder with staging.sh (its station setup is used
# here too), moafunk.liq and docker-compose.prod.yml. Runbook: docs/deployment.md, "Playlists".
#
#   azuracast.sh install-env   read AZURACAST_*=value lines on stdin, sent by
#                              push-azuracast-secrets.sh
#   azuracast.sh start         start AzuraCast, create the station and watch the admin switch
#                              "Playlists"; safe to repeat, listeners do not hear it yet
#   azuracast.sh switch        stop or start AzuraCast as that switch says (systemd runs it)
#   azuracast.sh connect       put it into the stream and turn on Playlists in the admin
#   azuracast.sh disconnect    rollback: undo connect and stop AzuraCast; it keeps its music
#
# connect and disconnect restart Liquidsoap and the API (listeners lose the
# stream for some seconds). They refuse while something is on air or uploading.
set -euo pipefail

APP_DIR="${APP_DIR:-/opt/unheard-backend}"
ETC_DIR="${ETC_DIR:-/etc/moafunk}"
API=http://127.0.0.1:8000
STAMP="$(date -u +%Y%m%d_%H%M%S)"
HERE="$(cd "$(dirname "$0")" && pwd)"
# setup_azuracast reads the API key from $STAGING_DIR/.env.
# shellcheck disable=SC2034  # staging.sh uses it
STAGING_DIR="$APP_DIR"
# shellcheck source=../staging/staging.sh
source "$HERE/staging.sh"

die() {
  echo "azuracast: $*" >&2
  exit 1
}

compose() {
  if docker compose version >/dev/null 2>&1; then
    docker compose -f "$APP_DIR/docker-compose.prod.yml" "$@"
  else
    docker-compose -f "$APP_DIR/docker-compose.prod.yml" "$@"
  fi
}

# Sets KEY in an env file, or removes it when the value is empty. Writes in
# place: the API container mounts .env as one file.
set_env() { # file key value
  local file="$1" rest
  [[ "$(env_value "$2" "$file")" != "$3" ]] || return 0
  cp -p "$file" "$file.bak-$STAMP-$2"
  rest="$(grep -v "^$2=" "$file" || true)"
  {
    printf '%s\n' "$rest"
    [[ -z "$3" ]] || printf '%s=%s\n' "$2" "$3"
  } >"$file"
}

# Puts a file of this folder in place and keeps the old one.
install_file() { # name target-folder
  ! cmp -s "$HERE/$1" "$2/$1" || return 0
  cp -p "$2/$1" "$2/$1.bak-$STAMP"
  cat "$HERE/$1" >"$2/$1"
}

off_air() {
  local status metrics
  status="$(curl -fsS -m 5 "$API/api/stream/status")" || die "the API does not answer"
  [[ "$status" == *'"active":false'* ]] || die "something is on air; nothing was changed"
  metrics="$(curl -fsS -m 5 "$API/metrics")" || die "the API metrics do not answer"
  ! grep -qE '^moafunk_busy\{[^}]*\} [1-9]' <<<"$metrics" ||
    die "a finalize or upload is running; nothing was changed"
}

code() { curl -s -o /dev/null -m 3 -w '%{http_code}' "$@" || true; }

restart_stream() {
  local i
  systemctl restart liquidsoap
  docker restart unheard-api >/dev/null
  # Liquidsoap can lose a harbor mount at start: without a password both must
  # answer 401.
  for ((i = 0; i < 30; i++)); do
    if [[ "$(code http://127.0.0.1:8010/live.mp3)$(code http://127.0.0.1:8010/test.mp3)" == 200200 &&
      "$(code -X PUT http://127.0.0.1:8005/live)$(code -X PUT http://127.0.0.1:8005/test)" == 401401 &&
      "$(code "$API/health")" == 200 ]]; then
      echo "stream and API are up"
      return 0
    fi
    sleep 2
  done
  die "the stream or the API is not up; run: azuracast.sh disconnect"
}

cmd_install_env() {
  local line api="" db="" admin=""
  while IFS= read -r line; do
    case "$line" in
      AZURACAST_API_KEY=*) api="${line#*=}" ;;
      AZURACAST_DB_PASSWORD=*) db="${line#*=}" ;;
      AZURACAST_ADMIN_PASSWORD=*) admin="${line#*=}" ;;
    esac
  done
  [[ "$api" =~ ^[0-9a-f]{16}:[0-9a-f]{32}$ ]] || die "AZURACAST_API_KEY must be <16 hex>:<32 hex>"
  [[ "$db" =~ ^[A-Za-z0-9]{20,}$ && "$admin" =~ ^[A-Za-z0-9]{20,}$ ]] ||
    die "the two passwords must be 20 or more letters and digits"
  umask 077
  printf 'MYSQL_PASSWORD=%s\nINIT_ADMIN_PASSWORD=%s\nINIT_ADMIN_API_KEY=%s\n' "$db" "$admin" "$api" \
    >"$ETC_DIR/azuracast.env"
  # Without AZURACAST_URL (connect sets it) the app still has no playlists.
  set_env "$APP_DIR/.env" AZURACAST_API_KEY "$api"
  echo "secrets installed. Next: azuracast.sh start"
}

cmd_start() {
  [[ -f "$ETC_DIR/azuracast.env" ]] || die "run push-azuracast-secrets.sh on your Mac first"
  # Only now: compose refuses every command while an env_file is missing.
  install_file docker-compose.prod.yml "$APP_DIR"
  compose up -d azuracast
  setup_azuracast
  install_azuracast_switch "$HERE/azuracast.sh switch"
  azuracast_switch
  echo "AzuraCast is set up. Next, only the first time: azuracast.sh connect"
}

cmd_connect() {
  off_air
  [[ "$(code "$PLAYLIST_URL")" == 200 ]] || die "AzuraCast does not play on $PLAYLIST_URL; run: azuracast.sh start"
  docker run --rm --env-file "$ETC_DIR/stream.env" -e PLAYLIST_URL="$PLAYLIST_URL" \
    -v "$HERE/moafunk.liq:/moafunk.liq:ro" savonet/liquidsoap:v2.4.4 liquidsoap --check /moafunk.liq ||
    die "moafunk.liq has an error; nothing was changed"
  install_file moafunk.liq "$ETC_DIR"
  set_env "$ETC_DIR/stream.env" PLAYLIST_URL "$PLAYLIST_URL"
  set_env "$APP_DIR/.env" AZURACAST_URL "$AZURACAST_URL"
  restart_stream
  echo "connected. Rollback: azuracast.sh disconnect"
}

cmd_disconnect() {
  off_air
  # Without PLAYLIST_URL moafunk.liq plays the live show, then silence.
  set_env "$ETC_DIR/stream.env" PLAYLIST_URL ""
  set_env "$APP_DIR/.env" AZURACAST_URL ""
  restart_stream
  compose stop azuracast
  echo "disconnected"
}

case "${1:-}" in
  install-env) cmd_install_env ;;
  start) cmd_start ;;
  switch) azuracast_switch ;;
  connect) cmd_connect ;;
  disconnect) cmd_disconnect ;;
  *) die "usage: azuracast.sh install-env | start | switch | connect | disconnect" ;;
esac
