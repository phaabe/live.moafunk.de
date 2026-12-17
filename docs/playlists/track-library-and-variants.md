# Playlists: track library, variants and links

Design only. No code yet. Covers "avoid duplicates" and "adding tracks".
Scheduling in AzuraCast (how the target modes play) and the UI are designed in
two other docs. Where this doc depends on them, it says so.

Words:

- **Track library**: every audio file is stored once on the station.
- **Playlist**: its **All tracks** = its own tracks + the tracks of what it links.
- **Variant**: a named subset of one playlist's All tracks.
- **Link**: a playlist includes another playlist or variant, read-only.
- **Week plan entry** target: `all` (whole playlist), `variants` (one or more
  variants, all their tracks together), `random` (one variant picked at random
  from the chosen ones).

## What we have today (staging only)

- No track table. AzuraCast is the only place that knows the tracks.
- One of our playlists = one AzuraCast playlist (`playlists.id` is AzuraCast's id).
- Uploads go to `moafunk/<playlist_id>/<user>-<uuid>/<file>`. The uploader is
  read from the path (`Track::added_by`). The same file in two playlists is two files.
- Order: `playlists.track_order`, a JSON list of AzuraCast media ids.
- Plays: `playlist_plays (playlist_id, song_id)`, matched by the playlist **name**
  that AzuraCast's history reports.
- Release `r8` (production) has no playlists. Only staging and local have data.

## AzuraCast facts this design uses

Checked in the AzuraCast source at tag `0.24.1` (the image staging runs):

| Fact | Where |
|------|-------|
| `unique_id` is random (`bin2hex(random_bytes(12))`), not a file hash | `Entity/StationMedia.php` |
| `song_id` is a hash of the "artist - title" text, not of the bytes | `Entity/Song.php` `getSongHash`, `StationMediaRepository::loadFromFile` |
| No file hash is stored anywhere | `StationMedia.php` columns |
| `PUT /files/batch` `do: playlist` **replaces** all playlists of each file (except folder-based ones). New members of a shuffled playlist get a random weight, of a sequential one the highest + 1 | `Files/BatchAction::doPlaylist`, `StationPlaylistMediaRepository::setPlaylistsForMedia` |
| `do: move` (`currentDirectory`, `directory`, `files`/`dirs`) moves files and keeps the media id and its playlists | `BatchAction::doMove` |
| `do: delete` deletes files and dirs | `BatchAction::doDelete` |
| Upload answers `Status::created()` without the media id. `currentDirectory` is read only when the last chunk is in | `Files/FlowUploadAction` |
| Upload to a path that exists overwrites that media record | `MediaProcessor::processAndUpload` |
| `PUT /file/{id}` writes the tags into the file, so the bytes change (we do this in `keep_capitals`) | `FilesController::editAction` → `writeToFile` |
| `GET /files/list?searchPhrase=` takes `playlist:<id>`, `special:duplicates` (same `song_id`), `special:unassigned` (in no playlist); text matches title, artist, path | `Api/Traits/HasMediaSearch`, `Files/ListAction` |
| History rows give the playlist **name** only (no id) and `song.id` = `song_id` (no media id) | `Entity/Api/NowPlaying/SongHistory.php` |
| Upload chunks left in the station temp dir are deleted after 2 days | `Sync/Task/CleanupStorageTask` |

Not checked: how often `CleanupStorageTask` runs; whether AzuraCast limits the
number of files per directory (we use one dir per file, see below).

## 1. SQLite schema

Foreign keys are on (sqlx default; the `playlist_slots` cascade already relies on it).

```sql
-- The library: one row per audio file on the station.
CREATE TABLE library_tracks (
    id INTEGER PRIMARY KEY,               -- AzuraCast media id
    sha256 TEXT NOT NULL UNIQUE,          -- hex, of the bytes as uploaded
    size INTEGER NOT NULL,
    path TEXT NOT NULL UNIQUE,            -- moafunk/library/<sha256>/<file>
    title TEXT, artist TEXT,
    length REAL NOT NULL,
    song_id TEXT NOT NULL,                -- AzuraCast's, for plays
    added_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    added_at TEXT NOT NULL DEFAULT (datetime('now')),
    unused_since TEXT,                    -- set when no playlist has it any more
    az_playlists TEXT NOT NULL DEFAULT '[]'  -- AzuraCast playlist ids last sent, sorted
);

-- A playlist's own tracks, in the host's order. Replaces playlists.track_order.
CREATE TABLE playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL REFERENCES library_tracks(id),
    position INTEGER NOT NULL,
    added_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    added_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (playlist_id, track_id)
);

CREATE TABLE playlist_variants (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    name TEXT NOT NULL COLLATE NOCASE,
    created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (playlist_id, name),
    UNIQUE (id, playlist_id)              -- target of the composite keys below
);

CREATE TABLE variant_tracks (
    variant_id INTEGER NOT NULL REFERENCES playlist_variants(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL REFERENCES library_tracks(id),
    PRIMARY KEY (variant_id, track_id)
);

-- playlist_id includes source (whole playlist) or one of its variants.
CREATE TABLE playlist_links (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    source_playlist_id INTEGER NOT NULL REFERENCES playlists(id),
    source_variant_id INTEGER,            -- NULL = the whole playlist
    position INTEGER NOT NULL,
    added_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    added_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK (playlist_id <> source_playlist_id),
    FOREIGN KEY (source_variant_id, source_playlist_id)
        REFERENCES playlist_variants(id, playlist_id)
);
-- NULLs are distinct in UNIQUE, so the whole-playlist link needs an expression.
CREATE UNIQUE INDEX playlist_links_once
    ON playlist_links (playlist_id, source_playlist_id, IFNULL(source_variant_id, 0));

-- Week plan entries: what they play.
ALTER TABLE playlist_slots ADD COLUMN target TEXT NOT NULL DEFAULT 'all'
    CHECK (target IN ('all', 'variants', 'random'));
ALTER TABLE playlist_slots ADD COLUMN az_id INTEGER;         -- see section 3
-- SQLite cannot ADD COLUMN ... UNIQUE.
CREATE UNIQUE INDEX playlist_slots_az_id ON playlist_slots (az_id);
CREATE TABLE playlist_slot_variants (
    slot_id INTEGER NOT NULL REFERENCES playlist_slots(id) ON DELETE CASCADE,
    playlist_id INTEGER NOT NULL,
    variant_id INTEGER NOT NULL,
    PRIMARY KEY (slot_id, variant_id),
    FOREIGN KEY (variant_id, playlist_id) REFERENCES playlist_variants(id, playlist_id)
);
```

Keys without `ON DELETE` are checked at the end of each statement. So deleting
a playlist or variant that another playlist links, or that an entry plans,
fails; deleting a playlist with its own entries works (entries and their
variant rows go in the same cascade). The `ALTER`s need the same "column
exists?" guard as the other `ALTER`s in `db.rs`.

Rules the app checks (in one transaction, under the existing `Playlists::lock()`):

| Rule | How |
|------|-----|
| A variant track is in its playlist's All tracks | Checked on `PUT` of variant tracks (400 lists the bad ids). After any change of tracks or links, `prune_variants()` deletes variant tracks that left All tracks, also in playlists that link the changed one. |
| No link cycles | Before insert: walk the links from the source (`source_playlist_id`, also for a variant link). If it reaches `playlist_id`, 409 "X already includes this playlist". |
| Entry variants belong to the entry's playlist | Composite key + app sets `playlist_id` = the entry's. `variants`: 1+ rows, `random`: 2+ rows, `all`: none. |
| One track once per All tracks | Resolution is a set. A track that is own and also linked shows once, as own. |

All tracks is resolved in Rust from the small tables (few playlists, some
thousand tracks): own tracks in `position` order, then each link in `position`
order with the source's All tracks (or the variant's tracks in that order).
First place wins. A variant has no own order: it keeps All tracks order.

Who may do what (hosts = show creators, as today):

| Action | Who |
|--------|-----|
| Upload, add from library, add a link, make a variant, edit variant tracks | every host |
| Remove an own track from a playlist | who added it, the playlist's creator, admins |
| Remove a link | who added it, the playlist's creator, admins |
| Rename / delete a variant | its creator, the playlist's creator, admins |
| Delete a library file | admins; the uploader too while it is unused |
| Delete a playlist | as today; refused while another playlist links it |
| Delete a variant | refused while a link or a week plan entry uses it |

## 2. No duplicates

**Identity: sha256 of the bytes as uploaded.** AzuraCast has no file hash
(`unique_id` is random, `song_id` is the tag text). We never hash the stored
file again: `keep_capitals` writes tags into it and changes the bytes.

Hashing the upload: the app sends parts one after another (`addTrack` awaits
each part). The server keeps `upload id → (next part, Sha256 state, user)` in
memory and hashes each part before it passes it on. A part out of order, or
after an API restart, gets 409 "Upload again". Entries expire after 1 hour.

The last part:

1. Finish the hash. Look it up in `library_tracks`.
2. **Known**: do not pass the last part on (AzuraCast drops the chunks after 2
   days). Add the known track to the playlist. Answer `{added: true, reused: true, track_id}`.
3. **New**: pass the last part on with `currentDirectory = moafunk/library/<sha256>`.
   Find the media with `GET /files/list?currentDirectory=…&flushCache=true`
   (the upload answer has no id). Length 0 = no music: delete the dir, 400, as today.
   Insert `library_tracks` and `playlist_tracks`. `keep_capitals` as today.
4. Two uploads of the same file at once: the `UNIQUE (sha256)` insert of the
   second one fails; it deletes its own dir and reuses the first.

**Where files live:** `moafunk/library/<sha256>/<cleaned filename>`. One dir
per file, so the new media is easy to find and AzuraCast still takes the title
from the file name when there are no tags. Jingles stay where they are and stay
out of the library (own AzuraCast playlist, own sync, `sync_jingles` unchanged).

**Not caught:** the same music with other tags or another encoding. AzuraCast's
`special:duplicates` (same `song_id`) can show these as "maybe the same" to admins.
An audio fingerprint (Chromaprint) can come later.

**Deleting files:** removing a track from a playlist never deletes the file.
When a track is in no playlist any more, `unused_since` is set. The poller
deletes the file (`do: delete` on its dir) and the row 30 days later. Until
then any host finds it in the library search. Admins, and the uploader, can
delete an unused file at once. Admins can delete a used one with `?force=true`:
it leaves every playlist first.

## 3. Mapping to AzuraCast

| Our thing | AzuraCast playlist | Members |
|-----------|--------------------|---------|
| Playlist | one, as today (`playlists.id`) | All tracks (own + linked) |
| Week plan entry, target `all` | none: the playlist's own gets the schedule items, as today | — |
| Week plan entry, target `variants` or `random` | one per entry (`playlist_slots.az_id`), made on save, deleted with the entry | `variants`: union of the chosen variants. `random`: the tracks of the variant picked for the running window |
| Variant | none | — |
| Link | none: resolved into the members above | — |
| Jingles | as today (`Moafunk jingles`, `Moafunk jingles on air`) | as today |

Why one AzuraCast playlist per entry and none per variant: "all their tracks
together" is exact only in one AzuraCast playlist (two scheduled playlists mix
by weight, not by track). And every entry then has exactly one AzuraCast
playlist for its schedule items, whatever its target. **The scheduling doc
owns this choice** and how `random` picks (when, stored where). If it picks
per-variant AzuraCast playlists instead, add `playlist_variants.az_id`; the
membership sync below does not change.

**Membership sync** (new step in `sync()`, after the playlists):

1. Resolve the wanted members of every AzuraCast playlist above.
2. Turn it around: per library track, the sorted set of AzuraCast playlist ids.
3. Compare with `library_tracks.az_playlists`. Group the changed tracks by
   their new set. One `PUT /files/batch {do: playlist, playlists: set, files: paths}`
   per group (an empty set takes the file out of all). Save `az_playlists`.
4. For sequential playlists that changed, send the order (`set_order`, as today).
5. If the AzuraCast playlist that plays now lost a track or got a new pick,
   `clear_queue()` (the existing flush of the track loaded ahead).

`do: playlist` replaces all playlists of a file, so library files must never
be touched by the jingles sync and jingle files never by this one. Keeping
jingles out of the library gives that.

**Names and plays.** History and now playing give only the playlist name.
So every AzuraCast playlist name must be unique and map back to us:

- Playlist: its name (as today).
- Entry: `<playlist name> · <slot id>`, pushed in `wanted()` with the schedule items.
  `free_name` then refuses `·` in playlist names, so the two kinds never clash.

`count_plays` builds the name map from playlists and entries; plays still count
per `(playlist_id, song_id)`. A linked track counts for the playlist it played in.
`on_stream` maps the name back to show "Playlist · Variant". `cut_on_time`
compares with the name of the entry's AzuraCast playlist and checks its size,
not the playlist's.

## 4. Adding tracks: API

| Method, path | Body | Who | What |
|--------------|------|-----|------|
| `GET /api/library/tracks?q=&unused=&page=` | — | host | Search title, artist, file name in `library_tracks`. Each row: track, `playlists` (names), `unused_since` |
| `GET /api/library/tracks?sha256=<hex>` | — | host | Optional pre-check before an upload (open question 3) |
| `POST /api/playlists/:id/tracks?upload=&filename=&part=&parts=&size=` | bytes | host | Upload, as today. Last part answers `{added, reused, track_id}` |
| `POST /api/playlists/:id/library-tracks` | `{track_ids: [..]}` | host | Add from the library. Already in All tracks: skipped, listed in the answer |
| `DELETE /api/playlists/:id/tracks/:track` | — | see rights | Removes the own track. Linked track: 409 "Comes from <link>. Remove the link." |
| `PUT /api/playlists/:id/order` | `{tracks: [..]}` | host | Own tracks only, as today |
| `POST /api/playlists/:id/links` | `{source_playlist_id, source_variant_id?}` | host | 409 on a cycle, a second same link, or itself |
| `PUT /api/playlists/:id/links/order` | `{links: [..]}` | host | Order of the link blocks |
| `DELETE /api/playlists/:id/links/:link` | — | see rights | Removes the link; then `prune_variants()` |
| `POST /api/playlists/:id/variants` | `{name, track_ids?}` | host | |
| `PUT /api/playlist-variants/:id` | `{name}` | see rights | |
| `PUT /api/playlist-variants/:id/tracks` | `{track_ids: [..]}` | host | Replaces the set; every id must be in All tracks |
| `DELETE /api/playlist-variants/:id` | — | see rights | 409 lists the links and entries that use it |
| `DELETE /api/library/tracks/:id?force=` | — | admin; uploader if unused | Deletes the file |
| `POST/PUT /api/playlist-slots` | today's body + `target`, `variant_ids` | host | Checks the count per target |

`GET /api/playlists/:id/tracks` reads our DB (no AzuraCast call) and gives All
tracks. Each row has `source`: `{own: true, added_by, can_remove}` or
`{link_id, from: "<playlist> · <variant>"}`, plus `variants: [ids]` and `plays`.

**Read-only rules for linked tracks:** no remove, no reorder one by one, no
edit of title. They can go into variants of the linking playlist. They leave
when the link goes or when the source drops them; variants lose them then too.

## 5. Migration from today's data

Production has no playlists, so this runs on staging and local machines only.
Recommended: **reset** (open question 1). If Anton wants to keep staging's
playlists, a one-time task in the poller (flag `library_migrated` in
`app_settings`, under the lock, safe to run again):

1. Create the tables.
2. For each playlist except the jingles: list its media (`tracks()`), stream
   each file (`/file/{id}/play`), sha256. (These are stored bytes. Two copies of
   one upload had the same `keep_capitals` change, so they still match.)
3. Group by sha256. Keeper = lowest media id. Insert `library_tracks`
   (`added_by` from the old path). Insert `playlist_tracks` for every playlist
   that had any copy, `position` from `track_order` (copies mapped to the keeper).
4. Move each keeper: `do: move` from its old dir to `moafunk/library/<sha256>`.
   Media id and playlists stay.
5. Run the membership sync: keepers join every playlist that had a copy.
   Only then delete the other copies and the empty `moafunk/<playlist_id>/` dirs.
   `clear_queue()`. So there is no gap on air.
6. Stop reading `playlists.track_order`; drop it in a later release.

"Ein Bier…" on staging becomes one library track in both playlists.

## 6. Open questions for Anton

| # | Question | Recommended default |
|---|----------|---------------------|
| 1 | Keep staging's playlists (migration task) or reset them? | Reset: production has none, and it saves the migration code. |
| 2 | How long does an unused file stay in the library? | 30 days, then the poller deletes it. |
| 3 | Pre-check in the browser (sha256 before upload, skip the upload if known)? | Not in the first version. The server catches duplicates; only the upload time is lost. |
| 4 | Delete a playlist that other playlists link? | Refuse and name them. |
| 5 | Delete a variant that a link or a week plan entry uses? | Refuse and name them. |
| 6 | Source host removes a track: linking playlists and their variants lose it silently? | Yes. That is what a link means. |
| 7 | Can link blocks sit between own tracks, or always after them? | After them. Most playlists shuffle anyway. |
| 8 | Plays of a linked track: count in the playlist where it played, or in the source? | Where it played. |
| 9 | Jingles in the library too? | No. They keep their own folder and sync. |
| 10 | Same music, other tags: show as "maybe the same" to admins? | Later, with `special:duplicates`; fingerprint after that. |
