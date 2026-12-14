<script setup lang="ts">
import { computed } from 'vue';
import type { SeriesOverviewItem } from '../../api';
import ShowCover from '../dashboard/ShowCover.vue';
import { byEpisodes, episodeCount, hostsOf } from '../dashboard/dashboard';

// Shows page, part "Other Shows" (flow rev 87; before on the Dashboard,
// #1049): the other hosts' Shows as tiles with cover, hosts and finished
// episodes, most episodes first. A tile opens the Show's page, read-only.
const props = defineProps<{
  shows: SeriesOverviewItem[];
  error: string | null;
  loaded: boolean;
}>();

const tiles = computed(() => byEpisodes(props.shows).map((s) => ({ ...s, hosts: hostsOf(s) })));
</script>

<template>
  <p v-if="error" class="field-error" role="alert">{{ error }}</p>
  <p v-else-if="loaded && !tiles.length" class="empty">No other shows yet.</p>
  <ul v-else class="show-tiles">
    <li v-for="s in tiles" :key="s.slug">
      <router-link :to="`/shows/${s.slug}`" class="show-tile">
        <ShowCover
          :url="s.cover_url"
          :srcset="s.cover_srcset"
          sizes="(max-width: 640px) 50vw, 400px"
          class="tile-cover"
        />
        <span class="tile-name">{{ s.name }}</span>
        <span class="tile-meta"
          ><span class="tile-hosts">{{ s.hosts.join(', ') }}</span
          ><span class="sep"> · </span
          ><span class="tile-count">{{ episodeCount(s.finished_episodes) }}</span></span
        >
      </router-link>
    </li>
  </ul>
</template>

<style scoped>
/* Three per row, two on phones. */
.show-tiles {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 24px;
}

.show-tile {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  border-radius: 10px;
  color: #eee;
  text-decoration: none;
}

.show-tile:hover .tile-name {
  text-decoration: underline;
}

.show-tile:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 4px;
}

.tile-cover {
  width: 100%;
  aspect-ratio: 1;
  border-radius: 10px;
}

.tile-name {
  font-weight: 700;
  font-size: var(--font-size-md);
  color: #fff;
  overflow-wrap: anywhere;
}

.tile-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 4px 8px;
  font-size: var(--font-size-sm);
  color: #b0b0c4;
}

.tile-count {
  font: 700 13px var(--font-family);
  color: #d0d0dc;
}

@media (max-width: 640px) {
  .show-tiles {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
  }
}
</style>
