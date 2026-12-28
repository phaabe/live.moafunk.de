<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { conflictNames, playlistsApi, type LibraryTrack } from '../api';
import { setLength } from '../episodeRow';
import { useFlash } from '../composables/useFlash';
import BoardIcon from '../components/BoardIcon.vue';
import PlaylistDialog from '../components/playlists/PlaylistDialog.vue';
import { usedInNames } from '../components/playlists/variants';
import { countText } from '../components/playlists/weekPlan';

// Flow screen `admin-track-library` (rev 122, admins only): every audio file
// of the playlists, stored once. Search, filter Not used, delete a track; a
// track still in playlists is deleted only after a warning that names them.

const flash = useFlash();
const query = ref('');
const unused = ref(false);
const tracks = ref<LibraryTrack[]>([]);
const page = ref({ page: 1, pages: 1, total: 0 });
const counts = ref<{ all: number; unused: number } | null>(null);
const error = ref<string | null>(null);
let latest = 0;

async function load(more = false) {
  const mine = ++latest;
  try {
    const next = more ? page.value.page + 1 : 1;
    const [list, all, none] = await Promise.all([
      playlistsApi.library(query.value.trim(), unused.value, next),
      playlistsApi.library('', false),
      playlistsApi.library('', true),
    ]);
    if (mine !== latest) return;
    tracks.value = more ? [...tracks.value, ...list.tracks] : list.tracks;
    page.value = list;
    counts.value = { all: all.total, unused: none.total };
    error.value = null;
  } catch (e) {
    console.error('Failed to load the track library:', e);
    error.value = 'Could not load the track library.';
  }
}
onMounted(() => load());
let searchTimer: ReturnType<typeof setTimeout> | undefined;
watch(query, () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => void load(), 250);
});
watch(unused, () => load());

// ---------- sort ----------
type Key = 'title' | 'artist' | 'used' | 'added' | 'plays' | 'length';
const COLUMNS: { key: Key; name: string }[] = [
  { key: 'title', name: 'Title' },
  { key: 'artist', name: 'Artist' },
  { key: 'used', name: 'Used in' },
  { key: 'added', name: 'Added' },
  { key: 'plays', name: 'Plays' },
  { key: 'length', name: 'Length' },
];
const sort = ref<{ key: Key; dir: number } | null>(null);
function sortBy(key: Key) {
  const on = sort.value?.key === key;
  sort.value = { key, dir: on ? -sort.value!.dir : key === 'plays' ? -1 : 1 };
}
const titleOf = (t: LibraryTrack) => t.title || t.file;
const usedText = (t: LibraryTrack) => usedInNames(t).join(', ') || 'Not used';
/** The Berlin date it was uploaded: "16.12.2026". */
const addedText = (t: LibraryTrack) =>
  new Date(`${t.added_at.replace(' ', 'T')}Z`).toLocaleDateString('de-DE', {
    timeZone: 'Europe/Berlin',
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
  });
const value = (t: LibraryTrack, key: Key): string | number =>
  ({
    title: titleOf(t),
    artist: t.artist ?? '',
    used: usedText(t),
    added: t.added_at,
    plays: t.plays,
    length: t.length,
  })[key];
const rows = computed(() => {
  const s = sort.value;
  if (!s) return tracks.value;
  return [...tracks.value].sort((a, b) => {
    const [x, y] = [value(a, s.key), value(b, s.key)];
    return (typeof x === 'number' ? x - (y as number) : String(x).localeCompare(String(y))) * s.dir;
  });
});

// ---------- delete ----------
const deleting = ref<LibraryTrack | null>(null);
/** The playlists that still have it; the server's names after a 409. */
const usedBy = ref<string[]>([]);
const deletingAll = ref(false);
const busy = ref(false);

function askDelete(t: LibraryTrack) {
  deleting.value = t;
  usedBy.value = usedInNames(t);
}
async function remove() {
  const t = deleting.value!;
  busy.value = true;
  try {
    await playlistsApi.deleteLibraryTrack(t.id, usedBy.value.length > 0);
    deleting.value = null;
    await load();
  } catch (e) {
    const names = conflictNames(e, 'playlists');
    // It came into a playlist meanwhile: warn, the next click deletes it everywhere.
    if (names) usedBy.value = names;
    else flash.error(e instanceof Error ? e.message : 'That did not work.', 8000);
  } finally {
    busy.value = false;
  }
}

/** Deletes every track no playlist uses, also those past the first page. */
async function removeAll() {
  busy.value = true;
  try {
    const first = await playlistsApi.library('', true, 1);
    const all = [...first.tracks];
    for (let p = 2; p <= first.pages; p++)
      all.push(...(await playlistsApi.library('', true, p)).tracks);
    for (const t of all.filter((x) => x.can_delete)) {
      // Without force: one that came into a playlist meanwhile stays.
      await playlistsApi.deleteLibraryTrack(t.id).catch((e) => {
        if (!conflictNames(e, 'playlists')) throw e;
      });
    }
    deletingAll.value = false;
  } catch (e) {
    flash.error(e instanceof Error ? e.message : 'That did not work.', 8000);
  } finally {
    busy.value = false;
    await load();
  }
}
</script>

<template>
  <div class="host-page library">
    <div>
      <h1 class="page-title">Track library</h1>
      <p class="pl-text">
        Every audio file is stored once. Playlists and variants only point to it.
      </p>
    </div>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>

    <section class="board-card">
      <div class="board-card-head">
        <span class="count">{{
          counts ? `${countText(counts.all, 'track')} · ${counts.unused} not used` : 'Loading…'
        }}</span>
      </div>
      <div class="tools">
        <label class="pl-field search" data-tour="lib-search"
          ><span class="label">Search title or artist</span
          ><input v-model="query" type="search" autocomplete="off"
        /></label>
        <div class="filter" role="group" aria-label="Show">
          <button
            type="button"
            :class="{ on: !unused }"
            :aria-pressed="!unused"
            @click="unused = false"
          >
            All
          </button>
          <button
            type="button"
            :class="{ on: unused }"
            :aria-pressed="unused"
            @click="unused = true"
          >
            Not used
          </button>
        </div>
        <BaseButton
          v-if="unused && counts?.unused"
          variant="secondary"
          class="quiet-danger"
          @click="deletingAll = true"
          ><BoardIcon name="trash" :size="16" />Delete all {{ counts.unused }}</BaseButton
        >
      </div>

      <p v-if="!tracks.length && counts" class="none">
        {{
          query.trim()
            ? 'No track found.'
            : unused
              ? 'Every track is in a playlist.'
              : 'No tracks yet.'
        }}
      </p>
      <table v-else-if="tracks.length" data-tour="lib-used">
        <thead>
          <tr>
            <th v-for="c in COLUMNS" :key="c.key" scope="col" :class="c.key">
              <button type="button" class="sort" @click="sortBy(c.key)">
                {{ c.name
                }}<span aria-hidden="true">{{
                  sort?.key === c.key ? (sort.dir > 0 ? '↑' : '↓') : ''
                }}</span>
              </button>
            </th>
            <th scope="col" class="last">Delete</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="t in rows" :key="t.id">
            <th scope="row" class="title">
              <span class="name">{{ titleOf(t) }}</span>
              <span class="narrow">{{ [t.artist, usedText(t)].filter(Boolean).join(' · ') }}</span>
            </th>
            <td class="artist">{{ t.artist }}</td>
            <td :class="['used', { not: !t.used_in.length }]">{{ usedText(t) }}</td>
            <td class="added">{{ addedText(t) }}</td>
            <td class="plays">{{ t.plays }}</td>
            <td class="length">{{ setLength(t.length) }}</td>
            <td class="last">
              <button
                v-if="t.can_delete"
                type="button"
                class="pl-icon-button"
                :aria-label="`Delete ${titleOf(t)}`"
                @click="askDelete(t)"
              >
                <BoardIcon name="trash" />
              </button>
            </td>
          </tr>
        </tbody>
      </table>
      <div v-if="page.page < page.pages" class="more">
        <BaseButton variant="secondary" class="block" @click="load(true)">Show more</BaseButton>
      </div>
      <p class="foot" data-tour="lib-delete">
        Admins and the uploader can delete a track. If playlists still have it, a warning names them
        first. Removing a track from a playlist never deletes it.
      </p>
    </section>

    <PlaylistDialog
      v-if="deleting"
      :title="`Delete ${titleOf(deleting)}?`"
      @close="deleting = null"
    >
      <p v-if="usedBy.length">
        It is still in these playlists: {{ usedBy.join(', ') }}. It leaves all of them and their
        variants, and stops playing there. This can't be undone.
      </p>
      <p v-else>This can't be undone.</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" data-focus @click="deleting = null">Keep it</BaseButton>
        <BaseButton variant="secondary" class="quiet-danger" :disabled="busy" @click="remove"
          ><BoardIcon name="trash" :size="16" />{{
            usedBy.length ? 'Delete everywhere' : 'Delete'
          }}</BaseButton
        >
      </div>
    </PlaylistDialog>

    <PlaylistDialog
      v-if="deletingAll && counts"
      :title="`Delete all ${counts.unused}?`"
      @close="deletingAll = false"
    >
      <p>{{ countText(counts.unused, 'track') }} that no playlist uses. This can't be undone.</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" data-focus @click="deletingAll = false"
          >Keep them</BaseButton
        >
        <BaseButton variant="secondary" class="quiet-danger" :disabled="busy" @click="removeAll"
          ><BoardIcon name="trash" :size="16" />Delete all</BaseButton
        >
      </div>
    </PlaylistDialog>
  </div>
</template>

<style scoped>
.library {
  width: 100%;
  max-width: 1100px;
  margin: 0 auto;
}

.count {
  color: #c8c8d4;
  font-weight: 700;
}

.tools {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 12px 16px;
  padding: 16px;
  border-top: 1px solid #2a2a42;
}

.search {
  flex: 1 1 260px;
}

.filter {
  display: flex;
  gap: 4px;
  padding: 4px;
  border: 1px solid #34344c;
  border-radius: 10px;
  background: #06060f;
}

.filter button {
  height: 36px;
  padding: 0 14px;
  border: 0;
  border-radius: 7px;
  background: none;
  color: #a8a8bc;
  font: 700 14px var(--font-ui);
  cursor: pointer;
}

.filter button.on {
  background: #1d1d36;
  color: var(--color-primary);
  box-shadow: inset 0 0 0 1px var(--color-primary);
}

.none {
  margin: 0;
  padding: 20px 16px;
  border-top: 1px solid #2a2a42;
  color: #a8a8bc;
  text-align: center;
}

table {
  width: 100%;
  border-top: 1px solid #2a2a42;
  border-spacing: 0;
  font-size: 15px;
}

th,
td {
  padding: 6px 12px;
  border-bottom: 1px solid #1e1e34;
  font-weight: 400;
  text-align: left;
}

thead th {
  padding: 0 12px;
  border-bottom-color: #2a2a42;
  color: #a8a8bc;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  white-space: nowrap;
}

th:first-child {
  padding-left: 16px;
}

.sort {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 40px;
  padding: 0;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  letter-spacing: inherit;
  text-transform: inherit;
  cursor: pointer;
}

.name {
  display: block;
  overflow-wrap: anywhere;
  color: #fff;
  font-weight: 700;
}

.narrow {
  display: none;
  color: #a0a0b4;
  font-size: 13px;
}

.artist,
.added {
  color: #c8c8d4;
  font-size: 14px;
}

.used {
  color: #d3c5ff;
  font-size: 14px;
}

.used.not {
  color: #8e8ea4;
}

td.plays,
td.length {
  color: #d0d0dc;
  font: 700 14px var(--font-family);
  text-align: right;
}

thead .plays,
thead .length {
  text-align: right;
}

.last {
  width: 52px;
  height: 52px;
  padding-left: 0;
  text-align: right;
}

thead .last {
  height: auto;
  font-size: 0;
}

.more {
  padding: 12px 16px;
}

.foot {
  margin: 0;
  padding: 12px 16px;
  border-top: 1px solid #1e1e34;
  color: #b0b0c4;
  font-size: var(--font-size-sm);
}

@media (max-width: 760px) {
  .artist,
  .used,
  .added,
  .plays {
    display: none;
  }

  .narrow {
    display: block;
  }

  th,
  td {
    padding-right: 8px;
    padding-left: 8px;
  }
}
</style>
