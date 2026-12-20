#!/usr/bin/env bash
# Hooks for scripts/local-server.sh, so no local test server is left behind.
#
#   session-start  stop servers whose worktree is gone, whose process ended or
#                  that are too old (scripts/local-server.sh clean)
#   session-end    stop this worktree's server (not on /clear: the work goes on)
#   pre-merge      PreToolUse for Bash: before `gh pr merge`, stop this
#                  worktree's server; the check by hand is done by then
#
# stdin → hook JSON. Never blocks: always exit 0.
set -uo pipefail

SCRIPT="${CLAUDE_PROJECT_DIR:-.}/scripts/local-server.sh"
[[ -x "$SCRIPT" ]] || exit 0
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
INPUT="$(cat 2>/dev/null || true)"

case "${1:-}" in
  session-start)
    "$SCRIPT" clean --quiet >/dev/null 2>&1
    ;;
  session-end)
    reason=$(printf '%s' "$INPUT" | jq -r '.reason // empty' 2>/dev/null)
    [[ "$reason" == clear ]] || "$SCRIPT" down --quiet >/dev/null 2>&1
    ;;
  pre-merge)
    cmd=$(printf '%s' "$INPUT" | jq -r '.tool_input.command // .toolInput.command // empty' 2>/dev/null)
    if [[ "$cmd" =~ (^|[\;\&\|[:space:]])gh[[:space:]]+pr[[:space:]]+merge([[:space:]]|$) ]] &&
      [[ -d "$("$SCRIPT" dir 2>/dev/null)" ]]; then
      "$SCRIPT" down >&2
    fi
    ;;
esac
exit 0
