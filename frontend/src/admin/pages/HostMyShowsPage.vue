<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { seriesApi, type Series, type UpcomingEpisode } from '../api';
import BoardIcon from '../components/BoardIcon.vue';
import MyShowCard from '../components/my-show/MyShowCard.vue';

// Flow screen `my-shows` (host at /shows), reworked as "My Show" (#1050).
// Every Show is a card half the page wide, also when there is only one, so a
// card keeps its size; phones show one per row. Cards only read: a Show is
// edited on its Show page. The Shows the host owns or co-hosts are listed.
// UNHEARD is parked, so it has no card here.

const router = useRouter();

const shows = ref<Series[]>([]);
/** All hosts' upcoming episodes, by date and start time; null when they could not load. */
const upcoming = ref<UpcomingEpisode[] | null>(null);
const loaded = ref(false);
const error = ref<string | null>(null);

const many = computed(() => shows.value.length > 1);

/** A Show's next episode; null when none is booked, undefined when the episodes could not load. */
const nextOf = (slug: string) =>
  upcoming.value ? (upcoming.value.find((e) => e.series_slug === slug) ?? null) : undefined;

onMounted(async () => {
  // The cards still show without the episodes; their Next episode says "Could not load".
  const [list, episodes] = await Promise.allSettled([seriesApi.list(), seriesApi.upcoming()]);
  if (list.status === 'fulfilled') {
    shows.value = list.value.series;
  } else {
    console.error('Failed to load shows:', list.reason);
    error.value = 'Could not load your shows.';
  }
  if (episodes.status === 'fulfilled') upcoming.value = episodes.value.episodes;
  else console.error('Failed to load upcoming episodes:', episodes.reason);
  loaded.value = true;
});
</script>

<template>
  <div class="my-show-page host-page">
    <div class="page-head">
      <h1 class="page-title">{{ many ? 'Your shows' : 'My Show' }}</h1>
      <BaseButton data-tour="new-show" variant="secondary" @click="router.push('/shows/new')"
        ><BoardIcon name="plus" :size="16" />New show</BaseButton
      >
    </div>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <section v-else-if="loaded && shows.length === 0" class="board-card">
      <p class="empty">You have no show yet. Create one, then book its episodes.</p>
    </section>
    <div v-else class="show-grid">
      <MyShowCard
        v-for="show in shows"
        :key="show.slug"
        :show="show"
        :next="nextOf(show.slug)"
        compact
        data-tour="show-card"
      />
    </div>
  </div>
</template>

<style scoped>
.page-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--spacing-md);
}

/* Always two columns, so one card is as wide as one of two; one per row on
   phones. Cards in a row share a height. */
.show-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 24px;
}

@media (max-width: 640px) {
  .show-grid {
    grid-template-columns: minmax(0, 1fr);
    gap: 16px;
  }
}
</style>
