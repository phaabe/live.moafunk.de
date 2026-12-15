<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import {
  seriesApi,
  streamApi,
  type PastEpisode,
  type SeriesOverviewItem,
  type UpcomingEpisode,
} from '../api';
import { useAuthStore } from '../stores/auth';
import HostsCard from '../components/dashboard/HostsCard.vue';
import EpisodesCard from '../components/dashboard/EpisodesCard.vue';
import NextShowCard from '../components/dashboard/NextShowCard.vue';
import OnAirCard from '../components/dashboard/OnAirCard.vue';
import { airWindow, airsAt, byEpisodes, hostsOf, isMine } from '../components/dashboard/dashboard';

// Flow screen `dashboard` (host at /dashboard), redesign #1049: On air and My
// next show on top, all hosts' episodes (Past first, then Upcoming) and the
// list of hosts and admins. Every Show is on Shows (flow rev 87). The episode page
// shows the owner's screen or a read-only view.
// Colors by priority: red = on air, yellow = your next step, white = yours,
// gray = everything else.

const auth = useAuthStore();
const username = computed(() => auth.user?.username);

const upcoming = ref<UpcomingEpisode[]>([]);
const past = ref<PastEpisode[]>([]);
const shows = ref<SeriesOverviewItem[]>([]);
const upcomingError = ref<string | null>(null);
const pastError = ref<string | null>(null);
const episodesLoaded = ref(false);
/** The Shows loaded (stays false when they fail). */
const showsLoaded = ref(false);
const streamActive = ref(false);
/** Who sends the stream; unknown when the server does not say. */
const streamUser = ref<string | undefined>(undefined);
const listeners = ref<number | null>(null);
const now = ref(Date.now());

/** Each Show by slug: its cover for the episode cards. */
const bySlug = computed(() => new Map(shows.value.map((s) => [s.slug, s])));
const coverOf = (e: UpcomingEpisode | null) =>
  e ? (bySlug.value.get(e.series_slug)?.cover_url ?? null) : null;
const coverSrcsetOf = (e: UpcomingEpisode | null) =>
  e ? (bySlug.value.get(e.series_slug)?.cover_srcset ?? null) : null;

/** The episode on air: the stream is live and its time is now. */
const onAir = computed(
  () => (streamActive.value && upcoming.value.find((e) => airsAt(e, now.value))) || null
);
/** Its end is past. The list loads once, so the page drops these itself. */
const over = (e: UpcomingEpisode) => {
  const window = airWindow(e);
  return !!window && window.end !== null && window.end < now.value;
};
const notOnAir = computed(() => upcoming.value.filter((e) => e.id !== onAir.value?.id && !over(e)));
const nextEpisode = computed(() => notOnAir.value[0] ?? null);
const myNext = computed(
  () => notOnAir.value.find((e) => isMine(hostsOf(e), username.value)) ?? null
);
/** The host's own Shows, most episodes first, null until they load: My next show proposes the first. */
const myShows = computed(() =>
  showsLoaded.value
    ? byEpisodes(shows.value.filter((s) => isMine(hostsOf(s), username.value)))
    : null
);

function logError(what: string) {
  return (e: unknown) => console.error(`Failed to load ${what}:`, e);
}

async function loadEpisodes() {
  await Promise.all([
    seriesApi
      .upcoming()
      .then((r) => {
        upcoming.value = r.episodes;
        upcomingError.value = null;
      })
      .catch((e) => {
        logError('upcoming episodes')(e);
        upcomingError.value = 'Could not load the upcoming episodes.';
      }),
    seriesApi
      .past()
      .then((r) => {
        past.value = r.episodes;
        pastError.value = null;
      })
      .catch((e) => {
        logError('past episodes')(e);
        pastError.value = 'Could not load the past episodes.';
      }),
  ]);
  episodesLoaded.value = true;
}

/** For the covers (without them the cards show initials) and My next show's booking buttons. */
async function loadShows() {
  try {
    shows.value = (await seriesApi.overview()).series;
    showsLoaded.value = true;
  } catch (e) {
    logError('shows')(e);
  }
}

/** Listeners now, read only while the stream is live (null: unknown). */
async function loadListeners() {
  try {
    const metrics = await streamApi.metrics();
    listeners.value = metrics.online ? metrics.total_listeners : null;
  } catch {
    listeners.value = null;
  }
}

/** A stream that starts or stops moves episodes between the lists: reload them. */
async function loadStatus() {
  const status = await streamApi.status();
  const active = status.active;
  streamUser.value = status.user;
  const changed = active !== streamActive.value;
  streamActive.value = active;
  if (active) await loadListeners();
  else listeners.value = null;
  if (changed && episodesLoaded.value) await loadEpisodes();
}

let clockTimer: ReturnType<typeof setInterval> | null = null;
let pollTimer: ReturnType<typeof setInterval> | null = null;

onMounted(() => {
  void loadEpisodes();
  void loadShows();
  loadStatus().catch(logError('stream status'));
  clockTimer = setInterval(() => (now.value = Date.now()), 1000);
  pollTimer = setInterval(() => loadStatus().catch(logError('stream status')), 10000);
});

onUnmounted(() => {
  if (clockTimer) clearInterval(clockTimer);
  if (pollTimer) clearInterval(pollTimer);
  clockTimer = pollTimer = null;
});
</script>

<template>
  <div class="dashboard-page host-page">
    <h1 class="sr-only">Dashboard</h1>

    <div class="dash-cols">
      <div class="dash-main">
        <div class="dash-duo">
          <OnAirCard
            data-tour="on-air"
            :active="streamActive"
            :episode="onAir"
            :next="nextEpisode"
            :cover-url="coverOf(streamActive ? onAir : nextEpisode)"
            :cover-srcset="coverSrcsetOf(streamActive ? onAir : nextEpisode)"
            :last="past[0] ?? null"
            :last-cover-url="coverOf(past[0] ?? null)"
            :last-cover-srcset="coverSrcsetOf(past[0] ?? null)"
            :username="username"
            :stream-user="streamUser"
            :now="now"
            :listeners="listeners"
          />
          <NextShowCard
            data-tour="next-show"
            :episode="myNext"
            :cover-url="coverOf(myNext)"
            :cover-srcset="coverSrcsetOf(myNext)"
            :my-shows="myShows"
            :error="upcomingError"
            :loaded="episodesLoaded"
            :now="now"
          />
        </div>
        <EpisodesCard
          data-tour="episodes"
          :past="past"
          :upcoming="upcoming"
          :past-error="pastError"
          :upcoming-error="upcomingError"
          :loaded="episodesLoaded"
          :username="username"
          :covers="bySlug"
        />
      </div>
      <aside class="dash-side">
        <HostsCard data-tour="hosts" :username="username" />
      </aside>
    </div>
  </div>
</template>

<style scoped>
/* Yellow is for your next step only, so card icons stay gray. */
.dashboard-page :deep(.board-card-title svg) {
  color: #8e8ea4;
}

/* The nav says Dashboard: the heading is for screen readers only. */
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

.dash-cols {
  display: flex;
  flex-wrap: wrap;
  align-items: stretch;
  gap: var(--spacing-lg);
}

.dash-main {
  flex: 999 1 600px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.dash-side {
  flex: 1 1 320px;
  min-width: 0;
  display: flex;
}

.dash-duo {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
  gap: var(--spacing-lg);
}

/* Desktop: On air and My next show keep one height in every state. The
   tallest, My next show with two booking cards, fits; longer content grows. */
@media (min-width: 641px) {
  .dash-duo > .board-card {
    min-height: 19.5rem;
  }
}

@media (max-width: 640px) {
  .dash-cols,
  .dash-main,
  .dash-duo {
    gap: var(--spacing-md);
  }
}
</style>
