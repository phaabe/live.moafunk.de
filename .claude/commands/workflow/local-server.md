---
description: Start, stop or list the local server (backend + Vite) for a check by hand before a merge into staging.
argument-hint: up | down [--all] | status | clean
allowed-tools: Bash(scripts/local-server.sh:*), Bash(bash scripts/local-server.sh:*), Read
model: sonnet
---

# /workflow:local-server

Run `scripts/local-server.sh ${ARGUMENTS:-up}` from the repo root and report its output.

- **up**: builds the backend (shared cargo target, first build takes minutes),
  starts it on a fresh SQLite DB with two playlists, starts Vite, prints the URL.
  Login `dev` / `dev` (seeded only because the server runs with `APP_ENV=development`).
  Then open the printed URL in the browser pane (`preview_start` with `url`).
  Open `/admin/index.html` first: a bare `/admin/#/...` gives a 404 on the first load.
- **down**: stops this worktree's server and removes its state (DB, logs).
  `--all` stops every worktree's server.
- **status**: lists every local server with its worktree, branch, age and URL.
- **clean**: stops servers whose worktree is gone, whose process ended, or that
  run longer than `MOAFUNK_LOCAL_MAX_AGE_H` hours (default 12).

Logs and the DB are in the dir that `scripts/local-server.sh dir` prints.

Hooks do the cleanup on their own (`.claude/hooks/scripts/local-server-hook.sh`):
`clean` at session start, `down` at session end (not on `/clear`) and right
before a PR merge.

The backend runs outside the repo with a fixed env: no `.env` is read, R2 points
at `127.0.0.1:9`, AzuraCast is a local mock (`scripts/local-server-azuracast.mjs`,
nothing plays), Telegram and the SoundCloud upload are off. So nothing leaves
the machine.
