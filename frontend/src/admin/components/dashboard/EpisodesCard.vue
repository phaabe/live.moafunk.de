<script setup lang="ts">
import { computed, ref } from 'vue';
import type { PastEpisode, SeriesOverviewItem, UpcomingEpisode } from '../../api';
import type { SoundcloudState } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import EpisodeRow from '../EpisodeRow.vue';
import { hostsOf, isMine, timeRange } from './dashboard';

// Dashboard card "Episodes" (#1049, flow rev 100): all hosts' episodes, Past
// (the default) or Upcoming, three at a time with arrows, so the card keeps
// one height. A row (EpisodeRow): the Show's name, cover and hosts, a Yours
// tag on own episodes, the SoundCloud state ("Upcoming" before the
// broadcast). No status tag: the tab says it. Own episodes open the episode
// (white, chevron); other hosts' ones open it read-only (gray, eye icon).

type Tab = 'past' | 'upcoming';

interface Row extends UpcomingEpisode {
  soundcloud?: PastEpisode['soundcloud'];
}

const props = defineProps<{
  past: PastEpisode[];
  upcoming: UpcomingEpisode[];
  pastError: string | null;
  upcomingError: string | null;
  loaded: boolean;
  username: string | undefined;
  /** Each Show by slug: its cover, for episodes without their own. */
  covers: ReadonlyMap<string, SeriesOverviewItem>;
}>();

const TABS: { id: Tab; label: string }[] = [
  { id: 'past', label: 'Past' },
  { id: 'upcoming', label: 'Upcoming' },
];
/** Rows per page: the card keeps this height, the arrows page through the rest. */
const PAGE = 3;

const tab = ref<Tab>('past');
const tabEls = ref<HTMLButtonElement[]>([]);
const page = ref(0);

const all = computed<Row[]>(() => (tab.value === 'past' ? props.past : props.upcoming));
const pages = computed(() => Math.max(1, Math.ceil(all.value.length / PAGE)));
/** Clamped, so a reload with fewer episodes never leaves an empty page. */
const current = computed(() => Math.min(page.value, pages.value - 1));
const rows = computed(() => all.value.slice(current.value * PAGE, (current.value + 1) * PAGE));
/** "4–6 of 12" */
const range = computed(() => {
  const first = current.value * PAGE + 1;
  return `${first}–${first + rows.value.length - 1} of ${all.value.length}`;
});

function select(id: Tab) {
  tab.value = id;
  page.value = 0;
}

function go(step: -1 | 1) {
  page.value = Math.min(pages.value - 1, Math.max(0, current.value + step));
}
const error = computed(() => (tab.value === 'past' ? props.pastError : props.upcomingError));
const emptyText = computed(() =>
  tab.value === 'past' ? 'No past episodes.' : 'No upcoming episodes.'
);

function mine(e: Row): boolean {
  return isMine(hostsOf(e), props.username);
}

const cover = (e: Row) => (e.cover_url ? e : props.covers.get(e.series_slug));

const soundcloudState = (e: Row): SoundcloudState =>
  tab.value === 'upcoming' ? 'upcoming' : (e.soundcloud ?? 'none');

/** Arrow keys move between the tabs, as in any tab list. */
function onKey(event: KeyboardEvent) {
  if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
  const index = TABS.findIndex((t) => t.id === tab.value);
  const next = (index + (event.key === 'ArrowRight' ? 1 : TABS.length - 1)) % TABS.length;
  select(TABS[next].id);
  tabEls.value[next]?.focus();
}
</script>

<template>
  <section class="board-card episodes-card">
    <div class="board-card-head">
      <h2 id="dashboard-episodes-title" class="board-card-title">
        <BoardIcon name="calendar" />Episodes
      </h2>
      <div class="tabs" role="tablist" aria-labelledby="dashboard-episodes-title" @keydown="onKey">
        <button
          v-for="t in TABS"
          :id="`dashboard-tab-${t.id}`"
          :key="t.id"
          ref="tabEls"
          type="button"
          role="tab"
          :class="['tab', { on: tab === t.id }]"
          :aria-selected="tab === t.id"
          aria-controls="dashboard-episodes"
          :tabindex="tab === t.id ? 0 : -1"
          @click="select(t.id)"
        >
          {{ t.label }}
        </button>
      </div>
    </div>
    <div id="dashboard-episodes" role="tabpanel" :aria-labelledby="`dashboard-tab-${tab}`">
      <div class="panel-rows">
        <p v-if="error" class="empty field-error" role="alert">{{ error }}</p>
        <p v-else-if="loaded && !rows.length" class="empty">{{ emptyText }}</p>
        <ul :class="['episodes', 'board-rows', tab]">
          <li v-for="e in rows" :key="e.id">
            <EpisodeRow
              :to="`/shows/${e.id}`"
              :date="e.date"
              :time="timeRange(e)"
              :cover-url="cover(e)?.cover_url"
              :cover-srcset="cover(e)?.cover_srcset"
              :mode="e.mode"
              :mode-label="e.mode_label"
              :title="e.show_name"
              :hosts="hostsOf(e)"
              :soundcloud="soundcloudState(e)"
              :read-only="!mine(e)"
              :yours="mine(e)"
              :reruns="e.reruns"
            />
          </li>
        </ul>
      </div>
      <div class="pager">
        <span class="pager-range" aria-live="polite">{{ rows.length ? range : '' }}</span>
        <button
          type="button"
          class="pager-button"
          aria-label="Previous episodes"
          :disabled="current === 0"
          @click="go(-1)"
        >
          <BoardIcon name="back" />
        </button>
        <button
          type="button"
          class="pager-button"
          aria-label="Next episodes"
          :disabled="current >= pages - 1"
          @click="go(1)"
        >
          <BoardIcon name="chevron" />
        </button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.episodes-card {
  /* EpisodeRow's height: three slots keep the card's height. */
  --row-h: 88px;
  container-type: inline-size;
}

.host-page .episodes-card .board-card-head {
  flex-wrap: wrap;
  gap: 10px;
  min-height: 52px;
  padding-top: 8px;
  padding-bottom: 8px;
}

.tabs {
  display: inline-flex;
  gap: 4px;
  margin-left: auto;
  padding: 3px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
  background: #06060f;
}

.tab {
  min-height: 44px;
  padding: 0 16px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: #b0b0c4;
  font: 700 12px var(--font-family);
  letter-spacing: 0.1em;
  text-transform: uppercase;
  cursor: pointer;
}

.tab:hover {
  color: #fff;
}

.tab.on {
  background: #2a2a42;
  color: #fff;
}

.tab:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

/* One height for every page and both tabs: three row slots, empty ones too. */
.panel-rows {
  min-height: calc(3 * var(--row-h));
}

/* One divided list, no boxes. */
.episodes {
  display: grid;
  /* 1fr: empty slots take the height of the tallest row. */
  grid-template-rows: repeat(3, minmax(var(--row-h), 1fr));
  gap: 0;
}

.episodes:empty {
  display: none;
}

/* Divider drawn over the row, so it adds no height and both tabs stay equal. */
.episodes > li {
  position: relative;
}

.episodes > li + li::before {
  content: '';
  position: absolute;
  z-index: 1;
  inset: 0 0 auto;
  border-top: 1px solid #1e1e34;
}

.pager {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px var(--spacing-md);
  border-top: 1px solid #1e1e34;
}

.pager-range {
  margin-right: auto;
  font: 700 13px var(--font-family);
  color: #a0a0b4;
  font-variant-numeric: tabular-nums;
}

.pager-button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border: 1px solid #4a4a60;
  border-radius: var(--radius-lg);
  background: transparent;
  color: #fff;
  cursor: pointer;
}

.pager-button:hover:not(:disabled) {
  border-color: #6a6a84;
}

.pager-button:disabled {
  border-color: #2a2a42;
  color: #4a4a60;
  cursor: default;
}

.pager-button:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

@media (max-width: 640px) {
  .episodes-card {
    --row-h: 72px;
  }

  .host-page .episodes-card .board-card-head {
    flex-direction: column;
    align-items: stretch;
  }

  .tabs {
    display: flex;
    margin-left: 0;
  }

  .tab {
    flex: 1;
  }
}
</style>
