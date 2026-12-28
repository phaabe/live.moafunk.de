# Trial: AzuraCast as playlist source

Question: can AzuraCast fill the time when no show is live, without live shows
depending on it? This runs on a laptop only. Nothing here is deployed.

```text
Studio ──> API ─────────────┐ live first
                            ├─> our Liquidsoap ──> our Icecast ──> listeners
AzuraCast (playlists) ──────┤ otherwise
backup file ────────────────┘ if AzuraCast is gone
```

Liquidsoap runs `../prod/moafunk.liq`, the file production uses. `PLAYLIST_URL`
and `PLAYLIST_BACKUP` turn on its playlist chain.

## Run

Needs Docker, `ffmpeg` and Python 3.10+. Build the Icecast image once:

```bash
docker build -f ../prod/icecast-kh.Dockerfile -t moafunk/icecast-kh:ci ../prod
```

```bash
python3 setup.py
```

```bash
python3 trial.py
```

`trial.py` plays tones and listens like a real listener. It needs about 25
minutes; `python3 trial.py live drop` runs only these two checks.

- Listeners: http://localhost:18010/live.mp3
- AzuraCast: http://localhost:18080 (login in `docker-compose.yml`)

Remove everything:

```bash
docker compose down -v
```

## What we learned

Run on 2026-12-16 with AzuraCast 0.24.1 and Liquidsoap 2.4.4.

| Check | Result |
|---|---|
| Show starts over the playlist | Heard after 14 s. The harbor input buffers about 12 s. |
| Show ends | Playlist back after 15 s, no silence |
| Host stalls for 25 s | Playlist fills in, then the show returns |
| AzuraCast is killed during a show | Show plays on. Later the backup file plays. |
| AzuraCast starts again | Playlist back after 15 s |
| AzuraCast freezes | No gap, but only with `buffer()` (see below) |
| Soundcheck | Not heard on the public stream |
| Two playlists, weights 6 and 2 | Both play |
| Schedule set through the API | Starts when the current track ends |
| Schedule with `interrupt` | Starts 5 s late, in the middle of a 10 minute track |
| Memory | AzuraCast 750 MB, Liquidsoap 126 MB, Icecast 7 MB |

- **`buffer()` around the playlist input is required.** Without it, a frozen
  AzuraCast stops the public stream for 10 s, even during a live show.
  `self_sync=false` does not fix this.
- **Upload a fallback file to AzuraCast.** With an empty queue it plays a spoken
  error message to listeners.
- **`interrupt` goes back to the old track.** It plays one track of the new
  playlist, returns to the old one, and cuts in again a minute later. With
  `merge` it plays the whole new playlist once before it returns.
- After a show, listeners can hear up to 10 s of old playlist audio from the
  buffer when AzuraCast died during the show.
- `backend/src/stream_system_tests.rs` reaches this stack, but two of its three
  tests expect silence when no show is live. They need a new expectation.

Not tested: a real browser and the Studio, iPhones, HLS, real music, days of
running, the memory of the production server.
