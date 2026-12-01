#!/usr/bin/env bash
# Shared GitNexus reindex helper — the single place the "fresh index, clean tree"
# guarantee lives. Runs ONE synchronous `gitnexus analyze --skip-agents-md
# --skip-skills`, then self-heals any GitNexus-managed tracked doc it may have
# dirtied (plus untracked flat skill copies, see below), and maintains a `.stale`
# marker so a failed reindex is never silent.
#
# Usage:   gitnexus-reindex.sh [reason]
# Env:     GN_WAIT=1   wait for an in-progress reindex to finish, then run anyway
#                      (used by the synchronous ensure-fresh gate)
#          GN_REPO_ROOT=<path>  override repo-root detection
#
# Callers that want background behaviour invoke this with `( ... ) & disown`.
set -uo pipefail

REASON="${1:-manual}"
REPO_ROOT="${GN_REPO_ROOT:-$(git rev-parse --show-toplevel 2>/dev/null || true)}"
[ -z "$REPO_ROOT" ] && exit 0

GITNEXUS_DIR="$REPO_ROOT/.gitnexus"
REPO_NAME="$(basename "$REPO_ROOT")"
LOG_DIR="$GITNEXUS_DIR/logs"
mkdir -p "$LOG_DIR"
LOG_FILE="$LOG_DIR/${REPO_NAME}.log"
LOCKFILE="$GITNEXUS_DIR/.analyze.lock"
DEBOUNCE_FILE="$GITNEXUS_DIR/.last-analyze-ts"
STALE_MARKER="$GITNEXUS_DIR/.stale"

log() { echo "[$(date -Is 2>/dev/null || date)] $*" >>"$LOG_FILE"; }

lock_alive() { [ -f "$LOCKFILE" ] && kill -0 "$(cat "$LOCKFILE" 2>/dev/null)" 2>/dev/null; }

# If another reindex is running, either wait for it (GN_WAIT) or skip (debounced path).
if lock_alive; then
  if [ "${GN_WAIT:-0}" = "1" ]; then
    log "reindex ($REASON): waiting for in-progress analyze"
    for _ in $(seq 1 180); do lock_alive || break; sleep 1; done
  else
    exit 0
  fi
fi

mkdir -p "$GITNEXUS_DIR"
echo $$ >"$LOCKFILE"
date +%s >"$DEBOUNCE_FILE"
trap 'rm -f "$LOCKFILE"' EXIT

cd "$REPO_ROOT" || exit 0

# Snapshot managed paths that were ALREADY dirty, so we never clobber real edits.
MANAGED="CLAUDE.md AGENTS.md .claude/skills/gitnexus"
before="$(git status --porcelain -- $MANAGED 2>/dev/null)"

# --skip-agents-md: leave the managed block in CLAUDE.md / AGENTS.md alone.
# --skip-skills:    since 1.6, --skip-agents-md no longer covers skills; without this
#                   GitNexus writes its bundled skills to .claude/skills/gitnexus-<name>/
#                   (also set in .gitnexusrc, so manual runs honour it).
# Never --skills (that generates community skill files).
log "reindex ($REASON): analyze --skip-agents-md --skip-skills"
npx --yes gitnexus analyze --skip-agents-md --skip-skills >>"$LOG_FILE" 2>&1
rc=$?
log "reindex ($REASON): analyze exited rc=$rc"

# Self-heal: restore ONLY managed paths that analyze itself newly dirtied.
for p in $MANAGED; do
  git status --porcelain -- "$p" 2>/dev/null | grep -q . || continue   # still clean → skip
  printf '%s\n' "$before" | grep -qF -- "$p" && continue               # was dirty before → leave it
  git restore -- "$p" 2>>"$LOG_FILE" || git checkout -- "$p" 2>>"$LOG_FILE"
  log "reindex ($REASON): self-heal restored $p"
done

# Self-heal: remove untracked flat copies (.claude/skills/<name>/) of the skills we
# keep, edited, under .claude/skills/gitnexus/<name>/. GitNexus >= 1.6 installs its
# bundled versions there; they would show up as duplicate skills and as untracked
# files. Only exact name matches are removed, and only if nothing in them is tracked
# (e.g. the project's own .claude/skills/gitnexus-pr-review/ is never touched).
for d in .claude/skills/gitnexus/*/; do
  [ -d "$d" ] || continue
  flat=".claude/skills/$(basename "$d")"
  [ -d "$flat" ] || continue
  [ -n "$(git ls-files -- "$flat" 2>/dev/null)" ] && continue          # tracked → leave it
  rm -rf -- "$flat" && log "reindex ($REASON): self-heal removed untracked $flat/"
done

# Never silently stale: marker on failure, cleared on success.
if [ "$rc" -ne 0 ]; then
  echo "analyze rc=$rc reason=$REASON @ $(date -Is 2>/dev/null || date)" >"$STALE_MARKER"
else
  rm -f "$STALE_MARKER"
fi

exit "$rc"
