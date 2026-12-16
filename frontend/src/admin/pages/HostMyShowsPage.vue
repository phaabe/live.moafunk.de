<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { RouterLink, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { seriesApi, type Series, type SeriesOverviewItem, type UpcomingEpisode } from '../api';
import { useAuthStore } from '../stores/auth';
import BoardIcon from '../components/BoardIcon.vue';
import MyShowCard from '../components/my-show/MyShowCard.vue';
import OtherShows from '../components/my-show/OtherShows.vue';
import { hostsOf, isMine } from '../components/dashboard/dashboard';

// Flow screen `my-shows` (host at /shows), "Shows" since flow rev 87, in two
// parts. My Shows: the Shows the host owns or co-hosts, three per row (two on
// narrow screens, one on phones), also when there is only one, so a card
// keeps its size. Cards only read: a Show is edited on its Show page. Each
// card says how many episodes were already on air (flow rev 105).
// No visible page title: the nav says Shows. A yellow New show sits in the
// My Shows row. A host without a Show gets one full-width yellow Create Show
// box (a link with a line that says why) instead of the list, and no New show.
// Other Shows: every other Show as a tile, four per row. A Show is listed
// once: one the host hosts is under My Shows only.
// UNHEARD is parked, so it has no card here.

const router = useRouter();
const auth = useAuthStore();

const shows = ref<Series[]>([]);
/** All hosts' upcoming episodes, by date and start time; null when they could not load. */
const upcoming = ref<UpcomingEpisode[] | null>(null);
const loaded = ref(false);
const error = ref<string | null>(null);
/** Every Show of every host, for Other Shows. */
const allShows = ref<SeriesOverviewItem[]>([]);
const othersError = ref<string | null>(null);
/** Loaded without error and the host has no Show. */
const noShow = computed(() => loaded.value && !error.value && shows.value.length === 0);

/** Not by the slugs of My Shows: a failed My Shows list must not move the host's Shows here. */
const others = computed(() =>
  allShows.value.filter((s) => !isMine(hostsOf(s), auth.user?.username))
);

/** Episodes on air per Show, from the overview; empty when it could not load. */
const finished = computed(() => new Map(allShows.value.map((s) => [s.slug, s.finished_episodes])));

/** A Show's next episode; null when none is booked, undefined when the episodes could not load. */
const nextOf = (slug: string) =>
  upcoming.value ? (upcoming.value.find((e) => e.series_slug === slug) ?? null) : undefined;

onMounted(async () => {
  // The cards still show without the episodes; their Next episode says "Could not load".
  const [list, episodes, overview] = await Promise.allSettled([
    seriesApi.list(),
    seriesApi.upcoming(),
    seriesApi.overview(),
  ]);
  if (list.status === 'fulfilled') {
    shows.value = list.value.series;
  } else {
    console.error('Failed to load shows:', list.reason);
    error.value = 'Could not load your shows.';
  }
  if (episodes.status === 'fulfilled') upcoming.value = episodes.value.episodes;
  else console.error('Failed to load upcoming episodes:', episodes.reason);
  if (overview.status === 'fulfilled') {
    allShows.value = overview.value.series;
  } else {
    console.error('Failed to load all shows:', overview.reason);
    othersError.value = 'Could not load the shows.';
  }
  loaded.value = true;
});
</script>

<template>
  <div class="shows-page host-page">
    <h1 class="sr-only">Shows</h1>

    <section class="shows-section" data-tour="my-shows">
      <div class="section-head my-head">
        <h2 class="section-title">My Shows</h2>
        <BaseButton v-if="loaded && !noShow" data-tour="new-show" @click="router.push('/shows/new')"
          ><BoardIcon name="plus" :size="16" />New show</BaseButton
        >
      </div>
      <p v-if="error" class="field-error" role="alert">{{ error }}</p>
      <RouterLink v-else-if="noShow" to="/shows/new" class="create-show">
        <span class="create-icon"><BoardIcon name="plus" :size="24" /></span>
        <span class="create-text">
          <strong>Create Show</strong>
          <small
            >You have no show yet. Create your show first, then you can book its episodes.</small
          >
        </span>
        <BoardIcon name="chevron" :size="24" />
      </RouterLink>
      <div v-else class="show-grid">
        <MyShowCard
          v-for="show in shows"
          :key="show.slug"
          :show="show"
          :next="nextOf(show.slug)"
          :episodes="finished.get(show.slug)"
          compact
        />
      </div>
    </section>

    <section class="shows-section" data-tour="other-shows">
      <div class="section-head">
        <h2 class="section-title">Other Shows</h2>
        <span class="section-sub">Most episodes first</span>
      </div>
      <OtherShows :shows="others" :error="othersError" :loaded="loaded" />
    </section>
  </div>
</template>

<style scoped>
/* The nav says Shows: the heading is for screen readers only. */
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

.shows-section {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-md);
}

/* A thin line between My Shows and Other Shows. */
.shows-section + .shows-section {
  padding-top: var(--spacing-lg);
  border-top: 1px solid #2a2a42;
}

.section-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 4px var(--spacing-md);
}

/* The button is taller than the title: center them. */
.my-head {
  align-items: center;
}

/* Like a card title, one step bigger: it heads a part of the page. */
.section-title {
  margin: 0;
  font-family: var(--font-family);
  font-size: 15px;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: #ddd;
}

.section-sub {
  font: 600 12px var(--font-ui);
  color: #a0a0b4;
}

/* A yellow box across the page, like an alert you can click: the page's one step. */
.create-show {
  display: flex;
  align-items: center;
  gap: 18px;
  padding: 22px 24px;
  border-radius: var(--radius-lg);
  background: var(--color-primary);
  color: var(--color-primary-text);
  text-decoration: none;
}

.create-show:hover {
  background: var(--color-primary-hover);
}

.create-show:focus-visible {
  outline: 2px solid #fff;
  outline-offset: 3px;
}

.create-icon {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 48px;
  border-radius: 50%;
  background: #000;
  color: var(--color-primary);
}

.create-text {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.create-text strong {
  font: 700 20px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.create-text small {
  font: 500 15px var(--font-ui);
  color: #3d3800;
}

/* Always three columns, so one card is as wide as one of three; two on narrow
   screens, one per row on phones. Cards in a row share a height. */
.show-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 24px;
}

@media (max-width: 1000px) {
  .show-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 640px) {
  .create-show {
    gap: 14px;
    padding: 18px 16px;
  }

  .show-grid {
    grid-template-columns: minmax(0, 1fr);
    gap: 16px;
  }
}
</style>
