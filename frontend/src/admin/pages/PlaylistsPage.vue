<script setup lang="ts">
import { computed, ref } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { playlistsApi, type Playlist } from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import NameDialog from '../components/playlists/NameDialog.vue';
import PlaylistCard from '../components/playlists/PlaylistCard.vue';
import { mondayOf, weekMinutes } from '../components/playlists/weekPlan';

// Flow screen `playlists` (rev 118, 132, 135): the music when no show is live.
// One playlist plays at a time, by the Timetable. One card per playlist, the
// size of a Show card, sorted by one of the card rows. What plays now is in
// the Now playing bar at the bottom.

const router = useRouter();
const { info, error, change, berlin, canChange } = usePlaylists();
const monday = computed(() => mondayOf(berlin.value.date));

const naming = ref(false);
const busy = ref(false);

type SortKey = 'tracks' | 'duration' | 'variants' | 'week' | 'updated';
const SORTS: { key: SortKey; label: string }[] = [
  { key: 'tracks', label: 'Tracks' },
  { key: 'duration', label: 'Duration' },
  { key: 'variants', label: 'Variants' },
  { key: 'week', label: 'This week' },
  { key: 'updated', label: 'Last updated' },
];
const sortKey = ref<SortKey>('updated');
const descending = ref(true);
function sortValue(p: Playlist, key: SortKey): number | string {
  if (key === 'tracks') return p.tracks;
  if (key === 'duration') return p.seconds;
  if (key === 'variants') return p.variants.length;
  if (key === 'week') return weekMinutes(monday.value, info.value?.slots ?? [], p.id).min;
  // SQLite's "2026-12-15 23:30:00" sorts as text.
  return p.updated_at;
}
/** By the picked row; same values by name. */
const sorted = computed(() => {
  const dir = descending.value ? -1 : 1;
  return [...(info.value?.playlists ?? [])].sort((a, b) => {
    const [x, y] = [sortValue(a, sortKey.value), sortValue(b, sortKey.value)];
    const by = typeof x === 'number' ? x - (y as number) : String(x).localeCompare(String(y));
    return by * dir || a.name.localeCompare(b.name);
  });
});

async function create(name: string) {
  let id = 0;
  busy.value = true;
  const ok = await change(async () => {
    id = (await playlistsApi.create(name)).id;
  });
  busy.value = false;
  if (ok) void router.push({ name: 'playlist', params: { id } });
}
</script>

<template>
  <div class="host-page">
    <h1 class="sr-only">Playlists</h1>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <template v-if="info">
      <section v-if="!info.playlists.length" class="board-card first">
        <span class="sign" aria-hidden="true"><BoardIcon name="music" :size="28" /></span>
        <div>
          <h2>No playlist yet</h2>
          <p class="pl-text">
            When no show is live, the station is off air. Make a playlist and add some tracks.
          </p>
        </div>
        <BaseButton :disabled="!canChange" data-tour="pl-new" @click="naming = true"
          ><BoardIcon name="plus" :size="16" />New playlist</BaseButton
        >
      </section>
      <section v-else class="all">
        <div class="all-head">
          <div>
            <h2>All playlists</h2>
            <p class="pl-text">
              The Timetable says which one plays. The standard playlist fills the empty hours.
            </p>
          </div>
          <div class="tools">
            <label class="sort"
              ><span class="label">Sort by</span
              ><select v-model="sortKey">
                <option v-for="s in SORTS" :key="s.key" :value="s.key">{{ s.label }}</option>
              </select></label
            >
            <BaseButton
              variant="secondary"
              class="dir"
              :aria-label="descending ? 'Descending' : 'Ascending'"
              :title="descending ? 'Descending' : 'Ascending'"
              @click="descending = !descending"
              ><BoardIcon name="next" :size="18" :class="descending ? 'down' : 'up'"
            /></BaseButton>
            <BaseButton :disabled="!canChange" data-tour="pl-new" @click="naming = true"
              ><BoardIcon name="plus" :size="16" />New playlist</BaseButton
            >
          </div>
        </div>
        <div class="grid">
          <PlaylistCard
            v-for="p in sorted"
            :key="p.id"
            :playlist="p"
            :slots="info.slots"
            :playing="!info.live && info.state === 'ok' && info.now?.playlist === p.name"
            :monday="monday"
          />
        </div>
      </section>
    </template>
    <NameDialog
      v-if="naming && info"
      :playlists="info.playlists"
      :busy="busy"
      @close="naming = false"
      @save="create"
    />
  </div>
</template>

<style scoped>
.first {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px 20px;
  padding: 24px 20px;
}

.host-page .first {
  border: 1px dashed #5c5c78;
}

.first > div {
  flex: 1 1 260px;
}

.first h2 {
  margin: 0 0 6px;
  color: #fff;
  font: 700 22px/1.2 var(--font-family);
}

.sign {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 56px;
  height: 56px;
  border-radius: 10px;
  background: #1d1548;
  color: #b7a3ff;
}

.all {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-md);
}

.all-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
}

.all-head > div {
  flex: 1 1 300px;
}

.all-head h2 {
  margin: 0 0 2px;
  color: #ddd;
  font: 700 15px/1.4 var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
}

/* Right, also on its own line under the heading. */
.tools {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 10px;
  margin-left: auto;
}

.sort {
  display: flex;
  align-items: center;
  gap: 10px;
}

.sort .label {
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #a8a8bc;
}

.sort select {
  height: 44px;
  padding: 0 12px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: #fff;
  color-scheme: dark;
  font: 700 15px var(--font-family);
}

.tools :deep(.base-button.dir) {
  width: 44px;
  height: 44px;
  padding: 0;
  justify-content: center;
}

.dir .down {
  transform: rotate(90deg);
}

.dir .up {
  transform: rotate(-90deg);
}

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

/* As the Show cards on Shows: three per row, two on narrow screens, one on phones. */
.grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 24px;
}

@media (max-width: 1000px) {
  .grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 640px) {
  .grid {
    grid-template-columns: minmax(0, 1fr);
    gap: 16px;
  }
}
</style>
