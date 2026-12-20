#!/usr/bin/env bash
# Tests for local-server.sh: clean stops servers whose worktree is gone, whose
# process ended or that are too old, and keeps running and starting ones; down
# and status work on the state dir. No build and no real server: fake processes
# carry the names the script looks for. Also covers
# .claude/hooks/scripts/local-server-hook.sh. Runs with bash 3.2+:
#   bash scripts/local-server.test.sh
set -euo pipefail

SCRIPT="$(cd "$(dirname "$0")" && pwd)/local-server.sh"
TMP="$(mktemp -d)"
export MOAFUNK_LOCAL_STATE="$TMP/state"
export MOAFUNK_LOCAL_MAX_AGE_H=12
SERVERS="$MOAFUNK_LOCAL_STATE/servers"
failures=0
PIDS=()
cleanup() {
  local p
  for p in "${PIDS[@]+"${PIDS[@]}"}"; do kill -9 "$p" 2>/dev/null || true; done
  rm -rf "$TMP"
}
trap cleanup EXIT

check() {
  if [[ "$2" == "$3" ]]; then
    echo "ok   $1"
  else
    echo "FAIL $1: expected [$3], got [$2]"
    failures=$((failures + 1))
  fi
}

# Fake processes with the names the script checks.
mkdir -p "$TMP/bin" "$SERVERS"
for name in unheard-backend vite local-server-azuracast local-server; do
  printf '#!/bin/bash\nwhile :; do sleep 1; done\n' >"$TMP/bin/$name"
  chmod +x "$TMP/bin/$name"
done
# Not a child of this shell: the script's kill leaves no zombie here.
spawn() {
  local pid
  pid="$( ("$TMP/bin/$1" >/dev/null 2>&1 </dev/null & echo $!))"
  PIDS+=("$pid")
  echo "$pid"
}
runs() { if kill -0 "$1" 2>/dev/null; then echo yes; else echo no; fi; }
entry() { printf '%s/%s' "$SERVERS" "$(printf '%s' "$1" | cksum | cut -d' ' -f1)"; }
# entry ROOT AGE_SECONDS BACKEND_PID VITE_PID AZURACAST_PID [UP_PID]
make_entry() {
  local dir
  dir="$(entry "$1")"
  mkdir -p "$dir"
  printf '%s' "$1" >"$dir/root"
  echo test-branch >"$dir/branch"
  echo $(($(date +%s) - $2)) >"$dir/started"
  echo 8011 >"$dir/api_port"
  echo 3010 >"$dir/web_port"
  [[ -z "$3" ]] || echo "$3" >"$dir/backend.pid"
  [[ -z "$4" ]] || echo "$4" >"$dir/vite.pid"
  [[ -z "$5" ]] || echo "$5" >"$dir/azuracast.pid"
  [[ -z "${6:-}" ]] || echo "$6" >"$dir/up.pid"
}

mkdir -p "$TMP/wt" "$TMP/other" "$TMP/old" "$TMP/new"
git init -q "$TMP/wt"
WT="$(git -C "$TMP/wt" rev-parse --show-toplevel)"

live_b=$(spawn unheard-backend) live_v=$(spawn vite) live_a=$(spawn local-server-azuracast)
make_entry "$WT" 60 "$live_b" "$live_v" "$live_a"
gone_b=$(spawn unheard-backend) gone_v=$(spawn vite) gone_a=$(spawn local-server-azuracast)
make_entry "$TMP/missing" 60 "$gone_b" "$gone_v" "$gone_a"
ended_v=$(spawn vite) ended_a=$(spawn local-server-azuracast)
make_entry "$TMP/other" 60 999999 "$ended_v" "$ended_a"
old_b=$(spawn unheard-backend) old_v=$(spawn vite) old_a=$(spawn local-server-azuracast)
make_entry "$TMP/old" $((13 * 3600)) "$old_b" "$old_v" "$old_a"
up=$(spawn local-server)
make_entry "$TMP/new" 600 "" "" "" "$up"
mkdir "$MOAFUNK_LOCAL_STATE/build.lock"
touch -t "$(date -v-31M +%Y%m%d%H%M 2>/dev/null || date -d '-31 min' +%Y%m%d%H%M)" \
  "$MOAFUNK_LOCAL_STATE/build.lock"

out="$(bash "$SCRIPT" clean)"
check "clean keeps a running server" "$([[ -d "$(entry "$WT")" ]] && echo kept)" kept
check "clean keeps a server that is starting" "$([[ -d "$(entry "$TMP/new")" ]] && echo kept)" kept
check "clean removes a server whose worktree is gone" "$([[ -d "$(entry "$TMP/missing")" ]] || echo gone)" gone
check "clean stops its processes" "$(runs "$gone_b") $(runs "$gone_v") $(runs "$gone_a")" "no no no"
check "clean removes a server whose process ended" "$([[ -d "$(entry "$TMP/other")" ]] || echo gone)" gone
check "clean stops the processes that still ran" "$(runs "$ended_v") $(runs "$ended_a")" "no no"
check "clean removes a server older than the max age" "$([[ -d "$(entry "$TMP/old")" ]] || echo gone)" gone
check "clean stops the old processes" "$(runs "$old_b") $(runs "$old_v") $(runs "$old_a")" "no no no"
check "clean removes a stale build lock" "$([[ -d "$MOAFUNK_LOCAL_STATE/build.lock" ]] || echo gone)" gone
check "clean says why" "$(printf '%s\n' "$out" | grep -c 'worktree gone\|process ended\|older than 12h')" 3
check "clean --quiet prints nothing" "$(bash "$SCRIPT" clean --quiet)" ""

status="$(bash "$SCRIPT" status)"
check "status shows the running server and its URL" \
  "$(printf '%s\n' "$status" | grep -c "^$WT (test-branch), 0h: running http://localhost:3010/admin/index.html#/timetable")" 1
check "status shows the starting server" "$(printf '%s\n' "$status" | grep -c "starting")" 1

check "dir prints this worktree's state dir" "$(cd "$WT" && bash "$SCRIPT" dir)" "$(entry "$WT")"
(cd "$WT" && bash "$SCRIPT" down --quiet)
check "down removes this worktree's server" "$([[ -d "$(entry "$WT")" ]] || echo gone)" gone
check "down stops its processes" "$(runs "$live_b") $(runs "$live_v") $(runs "$live_a")" "no no no"
check "down again says there is none" "$(cd "$WT" && bash "$SCRIPT" down)" "No local server for $WT"

bash "$SCRIPT" down --all --quiet
check "down --all removes every server" "$(bash "$SCRIPT" status)" "No local servers."

# The hooks, with this repo's script in the fake worktree.
HOOK="$(cd "$(dirname "$0")/.." && pwd)/.claude/hooks/scripts/local-server-hook.sh"
mkdir -p "$WT/scripts"
cp "$SCRIPT" "$WT/scripts/"
hook() { printf '%s' "$2" | CLAUDE_PROJECT_DIR="$WT" bash "$HOOK" "$1" 2>/dev/null; }
up_again() {
  make_entry "$WT" 60 "$(spawn unheard-backend)" "$(spawn vite)" "$(spawn local-server-azuracast)"
}
has_entry() { if [[ -d "$(entry "$WT")" ]]; then echo kept; else echo gone; fi; }

up_again
hook pre-merge '{"tool_input":{"command":"gh pr view 12"}}'
check "pre-merge ignores other gh commands" "$(has_entry)" kept
hook pre-merge '{"tool_input":{"command":"gh pr merge 12 --squash --delete-branch"}}'
check "pre-merge stops the server before the PR merge" "$(has_entry)" gone
up_again
hook session-end '{"reason":"clear"}'
check "session-end keeps the server on /clear" "$(has_entry)" kept
hook session-end '{"reason":"prompt_input_exit"}'
check "session-end stops the server" "$(has_entry)" gone
make_entry "$TMP/missing" 60 "$(spawn unheard-backend)" "$(spawn vite)" "$(spawn local-server-azuracast)"
hook session-start '{}'
check "session-start cleans stale servers" "$([[ -d "$(entry "$TMP/missing")" ]] || echo gone)" gone

if [[ "$failures" -gt 0 ]]; then
  echo "$failures failed"
  exit 1
fi
echo "all passed"
