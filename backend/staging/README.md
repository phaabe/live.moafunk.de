# Staging

Staging runs images from the `staging` branch at https://staging.live.moafunk.de before a release reaches `main` and production. It has its own Hetzner server (`cx23`, Ubuntu 24.04, `nbg1`) and shares nothing with the production box.

## Rules

- Staging never reaches production data or real accounts. `staging.sh` checks this before `setup` and before every `up`:
  - own SQLite DB (empty, or a scrubbed copy of production, see `seed-db`)
  - own R2 buckets (`unheard-artists-staging`, `moafunk-staging`) with a token that can only reach them. `check-r2` proves it: the token must list the staging buckets and get 403 from `unheard-artists-prod`, `unheard-artists-dev` and `moafunk-prod`.
  - own Liquidsoap and Icecast on this box (harbor 8005, Icecast 8010, as in production) with own passwords
  - own AzuraCast on this box for the playlists (`AZURACAST_URL=http://azuracast`, `PLAYLIST_URL=http://127.0.0.1:8100/radio`), never another host. nginx does not serve it.
  - own SoundCloud test account (`SOUNDCLOUD_ACCOUNT`, never the station account `radio-moafunk`) on the station's SoundCloud app. The app has one redirect URI, production's (`SOUNDCLOUD_REDIRECT_URI`). Production sends staging logins (state `staging.…`) on to staging (`SOUNDCLOUD_FORWARD_URL=https://staging.live.moafunk.de/api/soundcloud/callback` in production's `.env`). The backend refuses a login of another account. Recordings upload by themselves (`SOUNDCLOUD_AUTO_UPLOAD=true`). Before each upload old tracks are deleted: with the new one only the newest 10 stay (`SOUNDCLOUD_KEEP_TRACKS=10`), and more go while the account has no upload time left (a Free account has 2 hours, and SoundCloud refuses every upload when they are used up).
  - Telegram only through the test bot @moafunktestbot (`TELEGRAM_BOT_TOKEN` must start with its id `8880403786:`) and the staging test group (`TELEGRAM_LIVE_CHAT_ID` and `TELEGRAM_ANNOUNCE_CHAT_ID` both `-1005857809589`: the live chat and the on-air message). No `TELEGRAM_ADMIN_CHAT_ID`: staging sends no technical alerts.
  - Instagram announcements post only to the test account: `INSTAGRAM_ACCOUNT=dev` with `INSTAGRAM_ACCESS_TOKEN_DEV` and `INSTAGRAM_BUSINESS_ACCOUNT_ID_DEV` from Secrets Manager. No `*_PROD` value.
  - no `GITHUB_DISPATCH_TOKEN` (it would start the production backup workflow), no `SOUNDCLOUD_ACCESS_TOKEN` or other `SOUNDCLOUD_*` setting, and no other `TELEGRAM_*`, `INSTAGRAM_*`, `FACEBOOK_*`, `OPENAI_*` or `RECOVERY_*` setting
- Secrets live in Bitwarden (`Moafunk STAGING_*` items, and the station's SoundCloud app in Secrets Manager). `push-secrets.sh` moves them to the box; nobody types or pastes them.
- The production box has no key for the staging box, and the staging box has no key for production.
- Start and stop staging only with `staging.sh`, never with `docker` by hand.

## Files

| File | Runs where | Purpose |
|------|------------|---------|
| `staging.sh` | staging box (`export-db`: production box) | setup, checks, deploy, DB copy |
| `push-secrets.sh` | your Mac | Bitwarden → `staging.sh install-env` over ssh |
| `docker-compose.staging.yml` | staging box | API, Liquidsoap, Icecast, AzuraCast |
| `staging.env.example`, `stream.env.example`, `azuracast.env.example` | staging box | templates `install-env` fills |
| `icecast.staging.xml`, `nginx-staging.conf` | staging box | Icecast config, nginx vhost |
| `staging.test.sh` | anywhere (CI) | proves every unsafe setting is refused and the DB copy is scrubbed |

## One-time setup

Add `-i <key>` to the `ssh`/`scp` commands below if your ssh config does not pick the key.

1. **Server** (hcloud project `live.moafunk.de`): `cx23` in `nbg1` with `ubuntu-24.04`, the SSH key `moafunk-key`, and a firewall `moafunk-staging` that allows only TCP 22, 80 and 443.
2. **DNS** (zone `moafunk.de`, Hetzner DNS): A record `staging.live` → the server's IPv4, TTL 300.
3. **Cloudflare R2** (account `4acacbddb37198e8eed490e4b7c752ee`):
   - create the buckets `unheard-artists-staging` and `moafunk-staging`
   - create an R2 API token with **Object Read & Write** for exactly these two buckets. Put its Access Key ID and Secret Access Key in Bitwarden right away, as `Moafunk STAGING_R2_ACCESS_KEY_ID` and `Moafunk STAGING_R2_SECRET_ACCESS_KEY` (password field). Cloudflare shows them only once.
   - CORS for the admin's audio player: `BUCKETS="unheard-artists-staging moafunk-staging" ORIGINS="https://staging.live.moafunk.de" ./backend/scripts/configure_r2_cors.sh`
4. **Copy the files** to the box (from the repo root):

   ```bash
   ssh root@<staging-ip> 'mkdir -p /opt/unheard-staging/icecast-web'
   scp backend/staging/{staging.sh,docker-compose.staging.yml,icecast.staging.xml,nginx-staging.conf,staging.env.example,stream.env.example,azuracast.env.example,ci-deploy.pub} \
     docs/stream-rework/prod/{moafunk.liq,icecast-kh.Dockerfile} root@<staging-ip>:/opt/unheard-staging/
   scp docs/stream-rework/prod/icecast-web/{status-json.xsl,xml2json.xslt} root@<staging-ip>:/opt/unheard-staging/icecast-web/
   ```

5. **Packages and Icecast image:** `ssh root@<staging-ip> /opt/unheard-staging/staging.sh setup`. The first run installs Docker, Compose, nginx, certbot, argon2 and sqlite3, builds the Icecast-KH image, then stops because the env files are missing.
6. **Secrets**, on your Mac. This creates the missing generated items in Bitwarden, then writes `.env`, `stream.env` and `azuracast.env` on the box (mode 600; the superadmin password is stored only as an argon2 hash):

   ```bash
   export BW_SESSION="$(bw unlock --raw)"
   BW_FOLDER="<your folder>" backend/staging/push-secrets.sh root@<staging-ip>
   ```

7. **Finish setup:** `ssh root@<staging-ip> /opt/unheard-staging/staging.sh setup` again. It checks both env files and the R2 token, writes `icecast.xml`, installs the nginx vhost and gets the TLS certificate once DNS points at the box. It is safe to run again at any time.
8. **Start:** `staging.sh up sha-<commit>` (see below), then log in as `staging-admin` (password in `Moafunk STAGING_SUPERADMIN_PASSWORD`) or `staging-host` (password in `Moafunk STAGING_HOST_PASSWORD`). `staging-host-2` has the same password, as a second host for co-host tests.

## Daily use

Every push to the `staging` branch builds an image `sha-<7 chars>` and deploys exactly that image here (`backend.yml`, job `deploy-staging`). Nobody needs to log in for that.

For release checks, stop the automatic deploys so the release candidate stays on staging:

```bash
/opt/unheard-staging/staging.sh hold "R1 release checks"   # CI builds go on, but are not deployed
/opt/unheard-staging/staging.sh unhold                     # after the production deploy
```

During a hold, `up` and `down` by hand refuse: a hand deploy in the middle of a release soak broke the r2 soak. `hold` and `unhold` refuse while a chaos test run holds staging (it removes its own hold). If you really must, prefix the command with `STAGING_IGNORE_HOLD=1`. Plain `docker compose` on the box bypasses all of this, so don't use it while staging is on hold.

By hand, on the box:

```bash
/opt/unheard-staging/staging.sh up sha-1234567   # checks env and R2, pulls, starts a fresh API (reads .env), waits for health and both mounts
/opt/unheard-staging/staging.sh status           # running tag, hold, containers, health
/opt/unheard-staging/staging.sh down             # stop (data stays)
```

The CI key (`ci-deploy.pub`, private part in Bitwarden Secrets Manager as `STAGING_DEPLOY_SSH_KEY`) may only run `staging.sh ci-deploy`: read the tag and hold, deploy one tag with its exact digest, or serve the chaos test show (below). `setup` installs it that way; `staging.sh install-ci-key` does only that step.

Staging keeps running (also after a reboot) until `down`.

`up` and `seed-db` create or reset four logins to the Bitwarden passwords: `staging-admin` (superadmin), `staging-host` and `staging-host-2` (hosts) for people, and `e2e-host` (host) only for the chaos test show. People never use `e2e-host`: one login has only one stream, so a soundcheck as the same user ends the test's live stream. Its password is only in Bitwarden Secrets Manager (`STAGING_E2E_HOST_PASSWORD`), where CI reads it. `staging.sh users` does only that. To change a password, change it in Bitwarden, run `push-secrets.sh`, then `staging.sh users`.

## Playlists (AzuraCast)

AzuraCast plays the playlists when no show is live. Hosts manage them in the admin (Playlists); the API drives AzuraCast through its API key. The key needs all rights (the admin's key): when the plan changes, the track that plays is the last one of its playlist. The API puts a jingle after it (off air without one: the silent filler) with a player command (`requests.push`), then drops the tracks AzuraCast's player has loaded ahead (`next_song.flush_and_skip`). AzuraCast allows player commands only to admins. Our Liquidsoap plays the live show first, else AzuraCast's stream (`PLAYLIST_URL`). Staging has no backup file (`PLAYLIST_BACKUP` is refused).

- `up` waits for AzuraCast and creates its station `moafunk_playlist` once: the admin and API key from `azuracast.env`, one FLAC mount `/radio`, and a silent fallback file. AzuraCast plays it when its queue is empty, so with "Nothing: off air" the empty hours are silent. The first start takes a few minutes.
- An admin turns the playlists on and off on the Config page (Playlists). Off also stops AzuraCast: the API writes `off` to `data/azuracast.switch`, and the systemd unit `moafunk-azuracast.path` runs `staging.sh azuracast-switch`. `staging.sh setup` installs the unit. During a chaos test run the switch waits until `e2e-unhold`. A deploy (`up`) starts AzuraCast for a moment and then stops it again.
- A chaos test run stops AzuraCast with its hold (`e2e-hold`) and starts it again with `e2e-unhold`, unless an admin turned the playlists off: the test hears its tone come back by loudness, so `/live.mp3` must be silent between show parts.
- Its web UI is not public. Open it through ssh: `ssh -L 8180:127.0.0.1:8180 root@<staging-ip>`, then http://localhost:8180, login `admin@staging.live.moafunk.de` with `Moafunk STAGING_AZURACAST_ADMIN_PASSWORD`. Change things in the admin of our app, not here: the API overwrites what it manages.
- Bitwarden: `Moafunk STAGING_AZURACAST_API_KEY` (`<16 hex>:<32 hex>`), `STAGING_AZURACAST_DB_PASSWORD`, `STAGING_AZURACAST_ADMIN_PASSWORD`. `push-secrets.sh` creates them.
- Tracks are stored once, in AzuraCast's folder `moafunk/library/<sha256>/`. Our database knows which playlist has which track; the API puts each file into the AzuraCast playlists that need it. A track that is in no playlist is deleted after 30 days. Playlists from before the track library are deleted on the first start of the new API (only staging had any).
- Its data is in the Docker volumes `unheard-staging_azuracast_stations` and `unheard-staging_azuracast_db`. `down` keeps them.

## Chaos test show

`e2e/` is a Playwright test that runs one live show and one pre-recorded set on staging, as `e2e-host` with a fake microphone (a 440 Hz tone). The live show must survive a 20 s network cut, a Liquidsoap restart and a page reload by itself: `/live.mp3` carries the tone again within 15 s each time, and the show ends in exactly one recording as long as its time on air, with its mp3 in the archive.

`tests/recording-reload.spec.ts` is a short live show with one page reload: its recording must have the audio from before and after the reload.

- It runs every night, and on each release PR into `main`, with no extra minutes on air (`e2e-release.yml` calls `e2e-staging.yml`). The release run first checks that staging runs exactly the image of the release commit (`staging.sh status` through the CI key), and stops if not. By hand: **Actions → TEST - Chaos show on staging → Run workflow**, with `duration` for a soak. The nightly run comes from `nightly.yml`, which starts this workflow on the `staging` branch. GitHub starts a workflow (schedule or by hand) only when its file is on `main`, then uses the file from the branch it names. So `nightly.yml` works once it is on `main`: with the next release, or a hotfix PR.
- It does not run on PRs into `staging` or after a staging deploy, so a merge never waits for it. PRs that change `e2e/` run only its typecheck and unit tests (`e2e-unit.yml`).
- A deploy waits while a test runs. The test holds staging from its start and removes only its own hold, so a release hold stays. The deploy retries every minute while a test holds staging (at most 175 minutes, then it fails). On a release hold it skips the image with a notice.
- Test runs share the concurrency group `staging-box`, so they never overlap. Deploys use their own group `staging-deploy`: GitHub keeps only one waiting job per group and cancels the older one, so a shared group used to drop deploys and test runs.
- The test deletes its episodes and Show. Their files stay in the staging buckets (no API removes them).
- A failed run keeps the Playwright trace and screenshots as a workflow artifact for 14 days.

For the test, the CI key may also run, on the box:

| Request | What it does |
|---------|--------------|
| `e2e-hold <run>` | holds staging, unless it is on hold already, and stops AzuraCast |
| `e2e-unhold <run>` | removes the hold, only if this run set it, and starts AzuraCast |
| `e2e-restart-liquidsoap` | restarts the Liquidsoap container |
| `e2e-restart-api` | restarts the API container, returns once `/health` answers |
| `e2e-restart-icecast` | restarts the Icecast container, returns once both mounts are back |
| `e2e-cut <1-60>` | resets the caller's own connections to ports 80 and 443 for that many seconds (`iptables`, removed by a `systemd-run` timer) |
| `e2e-recordings <show>` | status, length and archive flag of a test episode's recordings (read-only) |
| `e2e-cleanup` | deletes the `e2e-…` Shows of `e2e-host` (and of `staging-host`, from older runs) that have no episodes left (no API route deletes a Show) |
| `e2e-free-slot <date> <HH:MM> <HH:MM>` | moves every show that overlaps this slot to the day before, so the test can always book it. An end at or before the start is on the next day, as in the API, so the slot can pass midnight. This also moves copies of production shows and your own test shows. Only from yesterday to two days ahead |

Run it from your Mac (needs the CI key in `~/.config/moafunk-staging/ci_deploy_ed25519`, ffmpeg and Node):

```bash
cd e2e && npm ci && npx playwright install chromium
STAGING_E2E_HOST_PASSWORD="$(bws secret list --output json | jq -er 'map(select(.key=="STAGING_E2E_HOST_PASSWORD")) | .[0].value')" npx playwright test
```

After a change to `staging.sh`, copy it to the box (CI deploys only the image).

## A copy of production data

Production stays read-only. Run this on your Mac; the copy is scrubbed on the production box before it leaves, and scrubbed again on staging:

```bash
ssh root@178.104.160.103 'bash -s -- export-db' < backend/staging/staging.sh \
  | ssh root@<staging-ip> '/opt/unheard-staging/staging.sh seed-db -'
```

The copy has no sessions, no stored tokens (SoundCloud), no reset links or recovery emails, no pending uploads and no usable passwords. The scrub refuses the copy if a column that looks like a credential holds data it does not know about. Staging keeps its own settings (`app_settings`): its SoundCloud login, service switches and test settings stay, so a seed does not log staging out of SoundCloud. `seed-db` adds `staging-admin`, `staging-host`, `staging-host-2` and `e2e-host`. Other users you create by hand are gone after a seed. To test as a production user, reset that user's password in the staging admin. Files in the production buckets (artist images, recordings) are not copied, so older entries show no media on staging.

The copy also sets the next show id back to production's, so new shows get ids that staging used before. When the API starts, it would attach an old staging recording in `data/recordings-temp/` (`recording_<show>_<time>`) to the new show with that id. So `seed-db` moves everything in `data/recordings-temp/` to `data/recordings-temp-stale-<UTC time>/`. It never deletes them. Delete that folder by hand when you no longer need it.

## Tests

`bash backend/staging/staging.test.sh` checks the env rules, `install-env` and the DB scrub. It needs bash 3.2+ and python3, no Docker and no server. CI runs it on every change under `backend/staging/`.

## Removing staging

`staging.sh down`, then delete the server and the `moafunk-staging` firewall (hcloud), the DNS record, the two R2 buckets and their token, and the `Moafunk STAGING_*` Bitwarden items.
