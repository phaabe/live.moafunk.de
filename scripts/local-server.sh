#!/usr/bin/env bash
# Local server for a check by hand before a merge into staging: the real
# backend on a fresh SQLite DB plus Vite. One server per worktree.
#
#   scripts/local-server.sh up            build, start, print the URL (login dev / dev)
#   scripts/local-server.sh down [--all]  stop this worktree's server (or every one)
#   scripts/local-server.sh status        list every local server
#   scripts/local-server.sh clean         stop servers whose worktree is gone, whose
#                                         process ended, or that run longer than
#                                         MOAFUNK_LOCAL_MAX_AGE_H hours (default 12)
#   scripts/local-server.sh dir           print this worktree's state dir (logs, DB)
#   --quiet                               print nothing (for hooks)
#
# The backend runs outside the repo with a fixed env, so no .env is read. R2
# points at 127.0.0.1:9, where nothing listens; AzuraCast is a local mock
# (scripts/local-server-azuracast.mjs), so playlist times can be changed. Telegram
# and the SoundCloud upload are off. APP_ENV=development seeds the dev / dev login.
#
# Env: MOAFUNK_LOCAL_STATE (state root), MOAFUNK_LOCAL_TARGET (cargo target,
# shared by all worktrees), MOAFUNK_LOCAL_MAX_AGE_H.
set -euo pipefail
shopt -s nullglob

STATE_ROOT="${MOAFUNK_LOCAL_STATE:-${XDG_STATE_HOME:-$HOME/.local/state}/moafunk-local}"
SERVERS="$STATE_ROOT/servers"
MAX_AGE_H="${MOAFUNK_LOCAL_MAX_AGE_H:-12}"
API_FIRST=8011
WEB_FIRST=3010
AZ_FIRST=9011
QUIET=0
DIR=""

say() { if [[ "$QUIET" != 1 ]]; then printf '%s\n' "$*"; fi; }
die() {
  printf 'local-server: %s\n' "$*" >&2
  exit 1
}

repo_root() { git rev-parse --show-toplevel 2>/dev/null || die "not in a git checkout"; }
entry_of() { printf '%s/%s' "$SERVERS" "$(printf '%s' "$1" | cksum | cut -d' ' -f1)"; }
field() { cat "$1/$2" 2>/dev/null || true; }

# The pid runs and is still our process (a pid can be reused).
alive() {
  [[ -n "$1" ]] && kill -0 "$1" 2>/dev/null && [[ "$(ps -p "$1" -o command=)" == *"$2"* ]]
}
running() {
  alive "$(field "$1" backend.pid)" unheard-backend && alive "$(field "$1" vite.pid)" vite &&
    alive "$(field "$1" azuracast.pid)" local-server-azuracast
}
starting() { alive "$(field "$1" up.pid)" local-server; }
# Free, and not kept by another server that is still building.
port_free() {
  local dir
  for dir in "$SERVERS"/*; do
    [[ "$dir" == "$DIR" ]] && continue
    [[ "$(field "$dir" api_port)" != "$1" && "$(field "$dir" web_port)" != "$1" &&
      "$(field "$dir" az_port)" != "$1" ]] || return 1
  done
  ! lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1
}

stop_pid() {
  local pid="$1" pattern="$2" i
  alive "$pid" "$pattern" || return 0
  kill "$pid" 2>/dev/null || true
  for i in 1 2 3 4 5 6 7 8 9 10; do
    alive "$pid" "$pattern" || return 0
    sleep 0.5
  done
  kill -9 "$pid" 2>/dev/null || true
}

stop_entry() {
  local dir="$1"
  [[ "$dir" == "$SERVERS"/* ]] || die "refusing to remove $dir"
  stop_pid "$(field "$dir" backend.pid)" unheard-backend
  stop_pid "$(field "$dir" vite.pid)" vite
  stop_pid "$(field "$dir" azuracast.pid)" local-server-azuracast
  rm -rf "$dir"
}

url_of() { printf 'http://localhost:%s/admin/index.html#/timetable' "$(field "$1" web_port)"; }

wait_port() {
  local pid="$1" port="$2" secs="$3" i=0
  while ((i < secs)); do
    lsof -nP -iTCP:"$port" -sTCP:LISTEN >/dev/null 2>&1 && return 0
    kill -0 "$pid" 2>/dev/null || return 1
    sleep 1
    i=$((i + 1))
  done
  return 1
}

# ---------- up ----------
LOCKED=0
UP_OK=0
on_up_exit() {
  if [[ "$LOCKED" == 1 ]]; then rmdir "$STATE_ROOT/build.lock" 2>/dev/null || true; fi
  if [[ "$UP_OK" != 1 && -n "$DIR" ]]; then
    printf 'local-server: start failed; logs were in %s\n' "$DIR" >&2
    tail -n 20 "$DIR/azuracast.log" "$DIR/backend.log" "$DIR/vite.log" >&2 2>/dev/null || true
    stop_entry "$DIR"
  fi
}

build_backend() {
  local root="$1" target="${MOAFUNK_LOCAL_TARGET:-$STATE_ROOT/target}" lock="$STATE_ROOT/build.lock" told=0
  # One build at a time: worktrees share the target, and each copies its binary out.
  until mkdir "$lock" 2>/dev/null; do
    if [[ -n "$(find "$lock" -maxdepth 0 -mmin +30 2>/dev/null)" ]]; then
      rmdir "$lock" 2>/dev/null || true
      continue
    fi
    if [[ "$told" == 0 ]]; then
      say "Waiting for another worktree's build..."
      told=1
    fi
    sleep 2
  done
  LOCKED=1
  say "Building the backend (first build takes a few minutes)..."
  (cd "$root/backend" && CARGO_TARGET_DIR="$target" cargo build --quiet --bin unheard-backend)
  cp "$target/debug/unheard-backend" "$DIR/bin/"
  rmdir "$lock"
  LOCKED=0
}

start_azuracast() {
  local root="$1"
  PORT="$AZ_PORT" nohup node "$root/scripts/local-server-azuracast.mjs" \
    >"$DIR/azuracast.log" 2>&1 </dev/null &
  echo $! >"$DIR/azuracast.pid"
  disown $!
  wait_port "$!" "$AZ_PORT" 15 || die "AzuraCast mock did not start on :$AZ_PORT"
}

start_backend() {
  (
    cd "$DIR"
    # R2_ACCOUNT_ID ends up as https://<id>.r2.cloudflarestorage.com: this one
    # makes the host 127.0.0.1:9, so no upload leaves the machine.
    # The superadmin hash is a dummy: nobody logs in as localadmin.
    # shellcheck disable=SC2016
    exec nohup env -i HOME="$HOME" PATH="$PATH" \
      HOST=127.0.0.1 PORT="$API_PORT" APP_ENV=development RUST_LOG=warn \
      SECRET_KEY="local-server-$(date +%s)-not-a-real-secret-key" \
      SUPERADMIN_USERNAME=localadmin \
      SUPERADMIN_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$bG9jYWw$bm90LWEtcmVhbC1oYXNo' \
      DATABASE_URL="sqlite:./data/local.db?mode=rwc" \
      R2_ACCOUNT_ID=127.0.0.1:9/local R2_ACCESS_KEY_ID=local R2_SECRET_ACCESS_KEY=local \
      AZURACAST_URL="http://127.0.0.1:$AZ_PORT" AZURACAST_API_KEY=local \
      TELEGRAM_ENABLED=false SOUNDCLOUD_AUTO_UPLOAD=false \
      "$DIR/bin/unheard-backend"
  ) >"$DIR/backend.log" 2>&1 </dev/null &
  echo $! >"$DIR/backend.pid"
  disown $!
  wait_port "$!" "$API_PORT" 60 || die "backend did not start on :$API_PORT"
}

# Two playlists, so the Timetable's Playlist card has something to pick, and
# every help tour seen, so no tour covers the page on a fresh DB.
seed() {
  local root="$1" api="http://127.0.0.1:$API_PORT" jar="$DIR/cookies" name keys
  curl -sf -c "$jar" -o /dev/null -H 'content-type: application/json' \
    -d '{"username":"dev","password":"dev"}' "$api/api/auth/login" || die "dev login failed"
  for name in Dub House; do
    curl -sf -b "$jar" -o /dev/null -H 'content-type: application/json' \
      -d "{\"name\":\"$name\"}" "$api/api/playlists" || die "could not create playlist $name"
  done
  keys="$(awk '/^export const TOURS/,/^};/' "$root/frontend/src/admin/tour/tours.ts" |
    sed -nE "s/^  '?([a-z][a-z0-9:-]*)'?: \{.*/\"\1\"/p" | paste -sd, -)"
  curl -sf -b "$jar" -o /dev/null -H 'content-type: application/json' \
    -d "[$keys]" "$api/api/tours/seen" ||
    say "Could not mark the help tours as seen: they open on the first visit."
}

start_vite() {
  local root="$1"
  cat >"$DIR/vite.config.ts" <<EOF
// Generated by scripts/local-server.sh: the repo's config on :$WEB_PORT, proxied to :$API_PORT.
import base from '$root/frontend/vite.config.ts';

export default (env: { mode: string; command: string }) => {
  const c = (base as unknown as (e: typeof env) => any)(env);
  c.server.port = $WEB_PORT;
  c.server.strictPort = true;
  for (const p of Object.values(c.server.proxy) as { target: string }[])
    p.target = p.target.replace(':8000', ':$API_PORT');
  return c;
};
EOF
  (cd "$root/frontend" && exec nohup "$root/frontend/node_modules/.bin/vite" --config "$DIR/vite.config.ts") \
    >"$DIR/vite.log" 2>&1 </dev/null &
  echo $! >"$DIR/vite.pid"
  disown $!
  wait_port "$!" "$WEB_PORT" 60 || die "vite did not start on :$WEB_PORT"
}

cmd_up() {
  local root i
  root="$(repo_root)"
  [[ -f "$root/backend/Cargo.toml" && -f "$root/frontend/vite.config.ts" ]] ||
    die "$root is not a live.moafunk.de checkout"
  DIR="$(entry_of "$root")"
  if running "$DIR"; then
    UP_OK=1
    say "Already running: $(url_of "$DIR")  (login dev / dev)"
    return 0
  fi
  starting "$DIR" && die "another 'up' is starting this worktree's server"
  cmd_clean
  [[ -d "$DIR" ]] && stop_entry "$DIR"
  trap on_up_exit EXIT
  mkdir -p "$DIR/bin" "$DIR/data"

  # dotenvy reads the first .env in the run dir or above it.
  i="$DIR"
  while [[ "$i" != / ]]; do
    [[ ! -e "$i/.env" ]] || die "$i/.env would be read by the backend; move it or set MOAFUNK_LOCAL_STATE"
    i="$(dirname "$i")"
  done

  echo $$ >"$DIR/up.pid"
  printf '%s' "$root" >"$DIR/root"
  git -C "$root" rev-parse --abbrev-ref HEAD >"$DIR/branch" 2>/dev/null || true
  date +%s >"$DIR/started"

  API_PORT=""
  for i in $(seq 0 49); do
    if port_free $((API_FIRST + i)) && port_free $((WEB_FIRST + i)) && port_free $((AZ_FIRST + i)); then
      API_PORT=$((API_FIRST + i))
      WEB_PORT=$((WEB_FIRST + i))
      AZ_PORT=$((AZ_FIRST + i))
      break
    fi
  done
  [[ -n "$API_PORT" ]] || die "no free port pair from :$API_FIRST/:$WEB_FIRST"
  echo "$API_PORT" >"$DIR/api_port"
  echo "$WEB_PORT" >"$DIR/web_port"
  echo "$AZ_PORT" >"$DIR/az_port"

  build_backend "$root"
  if [[ ! -d "$root/frontend/node_modules" ]]; then
    say "Installing frontend packages..."
    npm --prefix "$root/frontend" ci --silent
  fi
  start_azuracast "$root"
  start_backend
  seed "$root"
  start_vite "$root"
  rm -f "$DIR/up.pid"
  UP_OK=1
  say "Local server: $(url_of "$DIR")  (login dev / dev)"
  say "Stop it with: scripts/local-server.sh down"
}

# ---------- down / status / clean ----------
cmd_down() {
  local dir root
  if [[ "${1:-}" == --all ]]; then
    for dir in "$SERVERS"/*; do
      root="$(field "$dir" root)"
      stop_entry "$dir"
      say "Stopped ${root:-$dir}"
    done
    return 0
  fi
  root="$(repo_root)"
  dir="$(entry_of "$root")"
  if [[ ! -d "$dir" ]]; then
    say "No local server for $root"
    return 0
  fi
  stop_entry "$dir"
  say "Stopped the local server for $root"
}

age_h() {
  local started
  started="$(field "$1" started)"
  echo $((($(date +%s) - ${started:-0}) / 3600))
}

cmd_status() {
  local dir state root any=0
  for dir in "$SERVERS"/*; do
    any=1
    root="$(field "$dir" root)"
    if running "$dir"; then
      state="running $(url_of "$dir")"
    elif starting "$dir"; then
      state="starting"
    else
      state="stopped"
    fi
    [[ -d "$root" ]] || state="$state, worktree gone"
    printf '%s (%s), %sh: %s\n' "$root" "$(field "$dir" branch)" "$(age_h "$dir")" "$state"
  done
  [[ "$any" == 1 ]] || echo "No local servers."
}

cmd_clean() {
  local dir root why lock="$STATE_ROOT/build.lock"
  for dir in "$SERVERS"/*; do
    starting "$dir" && continue
    root="$(field "$dir" root)"
    why=""
    if [[ -z "$root" || ! -d "$root" ]]; then
      why="worktree gone"
    elif ! running "$dir"; then
      why="process ended"
    elif (($(age_h "$dir") >= MAX_AGE_H)); then
      why="older than ${MAX_AGE_H}h"
    fi
    [[ -n "$why" ]] || continue
    stop_entry "$dir"
    say "Stopped ${root:-$dir} ($why)"
  done
  if [[ -n "$(find "$lock" -maxdepth 0 -mmin +30 2>/dev/null)" ]]; then
    rmdir "$lock" 2>/dev/null || true
  fi
}

# ---------- main ----------
cmd="${1:-}"
[[ $# -gt 0 ]] && shift
args=()
for a in "$@"; do
  if [[ "$a" == --quiet ]]; then QUIET=1; else args+=("$a"); fi
done
mkdir -p "$SERVERS"

case "$cmd" in
  up) cmd_up ;;
  down) cmd_down "${args[@]+"${args[@]}"}" ;;
  status) cmd_status ;;
  clean) cmd_clean ;;
  dir) entry_of "$(repo_root)" && echo ;;
  *)
    sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'
    [[ -z "$cmd" || "$cmd" == -h || "$cmd" == --help ]] || exit 2
    ;;
esac
