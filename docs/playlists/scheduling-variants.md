# Week plan entries with variants: how they play in AzuraCast

Design only, 2026-12-17. No app code yet.

Words as in the shared concept: **track library**, **playlist**, **All tracks**
(own tracks plus the tracks of what it links), **variant**, **link**,
**week plan entry** ("entry"). New here:

- **Target**: what an entry plays. (a) a whole playlist, (b) one or more
  variants, all their tracks together, (c) one variant picked at random from
  chosen variants.
- **Occurrence**: one day's window of an entry. An entry for Mon–Fri 20:00–22:00
  has five occurrences a week.
- **Target playlist**: an AzuraCast playlist that we make for one target and
  fill with exactly its tracks.

AzuraCast version checked: 0.24.1 stable (build `f8b98eb`, 2026-11-19). This is
the image staging runs (`backend/staging/docker-compose.staging.yml`). I read
the PHP source inside the local trial container
`moafunk-azuracast-trial-azuracast-1`, which runs the same image. Paths below
are under `backend/src/` of AzuraCast.

## Recommendation in short

1. AzuraCast gets **one target playlist per distinct target**, not one per
   playlist and not one per variant. It holds each track of the target once.
   - (a) key `playlist:<id>`: All tracks of the playlist.
   - (b) key `variants:<id>,<id>` (sorted): the union of the variants' tracks.
   - (c) no own key. Each occurrence uses the target playlist of its picked
     variant, key `variants:<id>`.
2. Entries with the same key share one target playlist. Its schedule items are
   the weekly items of all those entries, as `wanted()` does today.
3. A random entry (c) gets **dated** schedule items, one per occurrence, on
   the picked variant's target playlist. We pick each occurrence ahead, for the
   next 7 days, and store the picks in our DB.
4. Files are stored once in the track library. One file sits in every target
   playlist that needs it (AzuraCast allows this).
5. The standard playlist is a target too: (a) or (b), never (c).
6. Clear AzuraCast's queue on any plan change, as today. Flush the tracks
   loaded ahead **only when a track of another target has just started**:
   `drop_left_over()` (PR 1239) with target names.

## 1. AzuraCast facts this design rests on

1. **A playlist is picked per track, not per block.** For each new track,
   `Radio/AutoDJ/QueueBuilder.php` `iteratePlaylistTypesToPlayByPriority()`
   walks the types in the order of `assemblePlaylistTypesToPlayByPriority()`:
   once per hour, once per X songs, once per X minutes, standard; scheduled
   before unscheduled in each type. In the first type that has due playlists,
   `weightedShuffle()` orders them by weight and the first that gives a track
   wins. So two scheduled playlists at the same time mix track by track. The
   chance per track goes by the weight of the playlist, not by its number of
   tracks. There is no "play all tracks of A, then B".
2. **An empty playlist falls through.** If no due playlist gives a track, the
   loop goes on to the next type, so an empty scheduled playlist hands over to
   the unscheduled standard playlist (same function).
3. **Shuffle is per AzuraCast playlist.** `getShuffledMediaIdFromPlaylist()`
   takes the next track from that playlist's own queue and resets the queue
   when it is empty: every track once per round. Two AzuraCast playlists keep
   two separate rounds. `StationPlaylist::$avoid_duplicates` is `true` by
   default, so `DuplicatePrevention` also checks the station's recent history.
4. **One file can be in many playlists.** `Entity/Repository/StationPlaylistMediaRepository.php`
   `setPlaylistsForMedia()` sets the full list of playlists for one file: it
   deletes the links not in the list and adds the new ones. Our
   `Station::set_playlists()` uses it through `PUT /files/batch` (`do: playlist`,
   `Controller/Api/Stations/Files/BatchAction.php` `doPlaylist()`).
5. **Playlist groups (new in 0.24.0).** A playlist with source `playlists`
   holds other playlists. `Entity/Repository/StationPlaylistRepository.php`
   `getPlaylistGroupQueue()`: order "random" is `ORDER BY RAND()` for each
   pick, weights are ignored; "shuffle" and "sequential" rotate the members.
   `StationPlaylistGroup::$play_full_cycle` lets a member play all its tracks
   before the next member. Members without own schedule items never join the
   general rotation (`assembleActivePlaylistsByType()`).
6. **AzuraCast plans ahead.** `Radio/AutoDJ/Queue.php` `buildQueue()` keeps
   `max(autodj_queue_length, 2)` tracks queued, default 3
   (`StationBackendConfiguration::DEFAULT_QUEUE_LENGTH`). Each queued track is
   picked for its expected start time. `Scheduler::applyScheduleStartTolerance()`
   lets a block start up to 15 s early (`SCHEDULE_START_TOLERANCE_SECONDS`).
7. **What a plan change removes.** `Queue::isQueueRowStillValid()` drops a
   queued track that is not yet sent to Liquidsoap when its own playlist is off
   or no longer scheduled at its start time. A track of the unscheduled
   standard playlist stays valid when a scheduled block starts. That is why
   `clear_queue()` exists. Tracks already sent to Liquidsoap stay in any case
   (the "loaded ahead" tracks, see the flush below).
8. **Dated items.** `Scheduler::shouldPlayInSchedulePeriod()` checks the day of
   the week and `start_date`/`end_date` on the day the window **starts**. So one
   item with `start_date = end_date = D` from 22:00 to 02:00 covers D 22:00 to
   D+1 02:00. A 24-hour window still needs two halves (start = end means "play
   once", `shouldSchedulePlayNow()`), as `Slot::schedule_items()` does today.
9. **Now playing names the playlist that gave the track.**
   `QueueBuilder::makeQueueFromApi()` sets the queue row's playlist to the
   songs playlist. Group members add `playlist_chain`.

## 2. Options per mode

| Option | (a) whole playlist | (b) n variants together | (c) one random variant |
|---|---|---|---|
| O1: one AzuraCast playlist per variant (and per playlist), entry's items on each | With links: own and linked playlists mix by weight (fact 1), a small linked variant repeats often | Mix by weight, not by track: 5 tracks next to 50 play 10× as often each. A track in two variants plays twice per round | Not possible without our poller moving items |
| O2: one AzuraCast group per entry, variants as members | Works, but extra layer | "random" picks a member per track, unweighted (fact 5): same skew as O1 | "shuffle" + full cycle plays variant X, then Y in the same block. No "one variant per occurrence" |
| O3: one target playlist per distinct target, exactly its tracks (recommended) | Exact: All tracks once, one shuffle round | Exact union, each track once | Dated items on the picked variant's target playlist (fact 8) |
| O4: our poller swaps the files of one playlist at the start | Needs our API at every start | same | same, and races the 3 tracks AzuraCast planned ahead (fact 6) |

Why O3:

- It is the only option where "all their tracks together" means one shuffle
  over the union, with each track once.
- Only one scheduled playlist is due at any time (entries cannot overlap,
  `Slot::taken_by()`), so weights never matter.
- AzuraCast keeps the plan alone while our API restarts (the rule in the
  module doc of `playlists.rs`). O4 breaks it.
- Groups are two months old in AzuraCast and do not give the union. Not needed.

Costs of O3:

- More AzuraCast playlists: one per distinct target in use (likely under 30).
- File links: a change of tracks, links or variants rewrites the playlist list
  of the changed files (fact 4).
- The shuffle round is per target. A track in "Dub" and in "Dub · Night" can
  play in both on the same day. Duplicate prevention by time (fact 3) softens
  this.

## 3. The random variant (c)

**When the pick happens.** Once per occurrence. The sync keeps a pick for every
occurrence that is running or starts within the next 7 days. A new or changed
entry gets its picks at once.

Why ahead: AzuraCast plans up to 3 tracks ahead and starts up to 15 s early
(fact 6). The dated item must be in AzuraCast before it plans the first track
of the occurrence. Back-to-back occurrences (an entry 00:00–24:00 every day)
leave no gap to swap in. With a week of picks in AzuraCast, the plan also runs
on if our API is down for days.

**How.** Random among the entry's chosen variants that have at least one track.
Not the same variant as the previous occurrence of this entry, when there are
two or more (decision 3).

**Where it is stored.** A new table, for the data-model session:
`playlist_slot_picks(slot_id, starts_on, variant_id)`, primary key
`(slot_id, starts_on)`. `starts_on` is the Berlin date the window starts.
`ON DELETE CASCADE` with the entry and with the variant. The poller deletes
picks of past occurrences, as it deletes entries that are over.

**When a pick changes.** A stored pick is never rolled again, with three
exceptions: its variant leaves the entry, is deleted, or has no tracks left.
Then the sync picks again. If that occurrence runs now, this is a change of
what plays now (clear the queue; `drop_left_over()` flushes, section 4).

**After an API restart.** Picks come from the DB, so nothing is rolled again.
AzuraCast still has the dated items in any case. `pushed` starts empty, so the
first sync compares everything once, as today.

**What people see.**

- Admin week strip: each occurrence in the next 7 days shows its picked
  variant ("Night · random"). Later ones show "random: Night / Day / Dub".
- Admin On air card: playlist and variant of the track that plays now.
- Listeners: only the playlist name (decision 5).
- `on_stream()` gets the AzuraCast playlist name. We map it to the target,
  then to the playlist name and variant names.

## 4. Shuffle, jingles, on-time cut, flush, standard

**Shuffle and order.** A target takes shuffle from its playlist. Variants of
one playlist (decision 1) all use that playlist's setting. A mix playlist
uses its own setting, also for the tracks of the variants it links. Without
shuffle, the order is the playlist's track order cut down to the target's
tracks. Linked tracks come after the own tracks, in the linked playlist's
order (decision 9).

**Jingles.** `sync_jingles()` stays as it is. `on` becomes the playlist of the
running occurrence (in all three modes, the playlist the target belongs to),
else the standard playlist. Jingles follow the planned playlist, not a linked
one. The one shared jingles playlist keeps counting the minutes across a change
of target, as today.

**On-time cut.** `cut_on_time()` compares the playlist name in now playing with
the name of the **target playlist of the running occurrence** (for (c): the
picked variant's). The size check reads the size of that target playlist. The
two-skips rule stays until the flush is proven on staging.

**Loaded-ahead flush.** PR 1239 (`db3e7ca` on staging, after this branch's
base) added `Station::flush()` (`next_song.flush_and_skip`, which also skips
the track that plays now) and `drop_left_over()`. Each poll, it flushes only
when the track that has just started (within `REPORT_SECS`) is from a playlist
that is neither on now nor on in `REPORT_SECS` (`on_now()`), and not the
jingles. This already fits the targets:

- `on_now()` returns the **target** of now and of soon: the running
  occurrence's target (for (c) the picked variant's), else the standard
  target. `is_left_over()` compares with the target names.
- The 7-day window rolls on every day and changes `wanted()`, but the target
  of now does not change, so nothing is flushed.
- The empty check (`size(p.id).0 == 0`) reads the size of the target.
- `clear_queue()`: on any change of `wanted()`, as today. Also when the target
  that plays now loses a track: a queued track stays valid in AzuraCast when
  only its membership changes (fact 7). Not the flush.
- An entry marked "On time" starts with `cut_on_time()`, which now flushes too.

**The standard playlist.** Yes, it can be a variant set. It is a target like
the others, key `playlist:<id>` or `variants:…`, with no schedule items and
always on. Not (c): the standard has no occurrences to pick for, and a daily
pick would need our poller to swap files (O4). "Nothing: off air" stays: no
standard target is enabled.

**Unused target playlists.** A target that no entry and no standard uses is
turned off at the next sync and deleted later. Deleting it must never delete
files: today `Station::delete()` also deletes the folder `moafunk/<id>`. With
the track library, files belong to the library, not to a playlist.

## 5. Changes in `playlists.rs`

- New `Target` (`Playlist(id)` / `Variants(ids)`) with `key()`, and a pure
  `tracks(target)`: All tracks, or the union of the variants, each track once.
- `Slot` gets the target mode and variant ids (schema from the data-model
  session).
- New pure `occurrences(slot, from, to)`, built on `windows()`, and
  `Slot::dated_items(date)`: like `schedule_items()` with
  `start_date = end_date = date` (24 h: two halves, the second one dated the
  next day).
- New pure `pick(choices, previous, rng)`.
- `wanted()` returns one entry per target key: weekly items of (a)/(b)
  entries, dated items of (c) picks, the standard target with no items,
  unused targets off.
- `sync()`:
  1. Fill missing picks for the 7-day window (DB).
  2. Create missing target playlists; keep the map in `az_targets(az_id, key,
     name)` (data-model doc). Names: `playlist:<id>` = the playlist name,
     `variants:<ids>` = `<playlist> · v<ids>`.
  3. PUT each changed playlist, as today.
  4. File links: for each changed target, compare its tracks with what
     AzuraCast has. Send `files/batch` per group of files with the same
     playlist list. Library files only: jingles are never library tracks
     and stay with `sync_jingles()`, never in the same `files/batch` call.
  5. `sync_jingles()` with the playlist of the running occurrence.
  6. `clear_queue()` on change. The flush stays with `drop_left_over()`.
- `running()` also returns the occurrence's target (the pick for (c)).
- `cut_on_time()`: target name and size of the running occurrence.
- `on_now()`, `on_stream()` and `cut_on_time()`: map the AzuraCast name to
  the target, then to the playlist (and variant).
- `count_plays()`: plays count per track for all playlists together (Anton).
  New table `track_plays(song_id PRIMARY KEY, plays)` replaces
  `playlist_plays`. It adds 1 per history row that has any playlist, so it
  needs no name map.
- `poll_playlists()`: known = target playlists + jingles. Sizes by target.
- `poll()`: also deletes picks of past occurrences.
- `Station::delete()`: split "delete playlist" from "delete files".

## 6. Tests

In the style of `backend/src/playlists_tests.rs` (fake AzuraCast), plus pure
unit tests:

- Pure: the same variants in any order give the same key; the union holds a
  track in two variants once; own + linked tracks once.
- Two entries with the same target make one AzuraCast playlist with both
  items.
- (b): the target playlist has exactly the union of the tracks.
- A mix playlist that links variants of two playlists: one target with its
  own tracks and the linked ones, shuffle and jingles of the mix.
- (c): dated items only on the picked variant's target, one per occurrence in
  the next 7 days; an overnight window is one item; 24 h are two halves, the
  second dated the next day.
- Pick: never an empty variant; not twice in a row with two or more; one
  variant is always picked.
- Restart: a new `AppState` on the same DB sends the same picks.
- Editing out the picked variant: a new pick. If it runs now: the queue is
  cleared, and `drop_left_over()` flushes once a track of the old target
  starts; if not: no flush.
- The target that plays now loses a track: `clear_queue()`, no flush.
- File links: one `files/batch` per group of library files; no jingle file in
  it.
- The window rolls on by a day: items change, no flush, no skip.
- `on_stream()` shows the playlist and the picked variant.
- `count_plays()` counts a track once per start, whatever target played it.
- Jingle minutes follow the playlist of a running (c) entry.
- `cut_on_time()` skips while another target plays and not while the picked
  variant's target plays.
- Standard as a variant set: one target with the union, no items, on. No
  standard: off air, as today.
- Deleting a target playlist sends no file delete.
- By hand on staging: a random entry with two variants over two days. Check the
  dated items in AzuraCast and the history.

## 7. Decisions (Anton, 2026-12-17)

All defaults below are accepted. Number 1 has his addition.

1. (b) and (c) choose variants of **one playlist only**. To mix playlists, a
   host makes a **mix playlist**:
   1. Create a new playlist, for example "Evening mix".
   2. Link variants of several other playlists into it.
   3. Plan the mix playlist as a whole (a). Its All tracks are its own tracks
      plus the tracks of the linked variants, so one shuffle round runs across
      all of them.

   This needs nothing new in AzuraCast: the mix is target `playlist:<mix id>`.
   Shuffle, order and jingles come from the mix playlist, not from the
   linked playlists. Plays count per track for all playlists together.
2. Random pick **per occurrence** (one day's window of the entry).
3. **Never the same variant twice in a row** when there are two or more.
4. **No "pick again" button** in the first version.
5. Listeners see **only the playlist name**. Admins see the variant.
6. The standard can be a variant set **(b), not (c)**.
7. Picks are made **7 days ahead**. It is also how long the plan runs on
   without our API.
8. A track in two targets has two shuffle rounds and can play in both on one
   day: **accepted** (duplicate prevention by time helps).
9. A target that does not shuffle plays in **the playlist's order, linked
   tracks after the own ones**.
10. An entry whose variants all have no tracks: **the standard plays**
    (AzuraCast falls through), and the strip shows a warning.

## What I could not check

- I read the AzuraCast source in the running 0.24.1 image, not on GitHub. It is
  the same build as staging, so I took it as the reference.
- No trial run of dated items or of one file in many playlists. I may not
  change the trial stack. The behaviour comes from the source only.
- The flush fix (PR 1239) landed after I started. Section 4 now builds on its
  merged code (`db3e7ca`), which I read in git, not on staging.
- The Liquidsoap side ("loads up to 2 tracks ahead") is from the brief, not
  from the source.
- Whether `DELETE /queue/<id>` (our `clear_queue()`) uses up shuffle places in
  AzuraCast: not checked.
