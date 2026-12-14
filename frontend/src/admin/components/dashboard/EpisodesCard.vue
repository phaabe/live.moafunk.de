<script setup lang="ts">
import { computed, ref } from 'vue';
import type { EpisodeStatus, PastEpisode, SeriesOverviewItem, UpcomingEpisode } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import DateChip from '../DateChip.vue';
import EpisodeIcon from '../episode/EpisodeIcon.vue';
import ShowCover from './ShowCover.vue';
import { hostsOf, isMine, timeRange } from './dashboard';

// Dashboard card "Episodes" (#1049, flow rev 86): all hosts' episodes, Past
// (the default) or Upcoming, three at a time with arrows, so the card keeps
// one height. A row: the Show cover with the date on its corner, the time, the
// Show with a mode icon, the hosts; on the right the status and, for past
// episodes, the SoundCloud state. Own episodes open the episode (white,
// chevron); other hosts' ones open it read-only (gray, eye icon).
// Row text stays "So 25.10. · 12:00–14:00 · Brunchtime · Live · lena | Upcoming".

type Tab = 'past' | 'upcoming';

interface Row extends UpcomingEpisode {
  status: EpisodeStatus;
  soundcloud?: PastEpisode['soundcloud'];
}

const props = defineProps<{
  past: PastEpisode[];
  upcoming: UpcomingEpisode[];
  pastError: string | null;
  upcomingError: string | null;
  loaded: boolean;
  username: string | undefined;
  /** Each Show by slug: a row shows its Show's cover. */
  covers: ReadonlyMap<string, SeriesOverviewItem>;
}>();

const TABS: { id: Tab; label: string }[] = [
  { id: 'past', label: 'Past' },
  { id: 'upcoming', label: 'Upcoming' },
];
/** Rows per page: the card keeps this height, the arrows page through the rest. */
const PAGE = 3;
/** More hosts than this read "phil, robi, richard +2". */
const HOSTS_SHOWN = 3;

const STATUS: Record<EpisodeStatus, string> = {
  upcoming: 'Upcoming',
  wrapup_open: 'Wrap-up open',
  finished: 'Finished',
};
/** What the row shows next to the SoundCloud icon, and the words for screen readers. */
const SOUNDCLOUD = {
  none: ['Not uploaded', ' to SoundCloud'],
  private: ['Private', ' on SoundCloud'],
  public: ['Public', ' on SoundCloud'],
} as const;

const tab = ref<Tab>('past');
const tabEls = ref<HTMLButtonElement[]>([]);
const page = ref(0);

const all = computed<Row[]>(() =>
  tab.value === 'past' ? props.past : props.upcoming.map((e) => ({ ...e, status: 'upcoming' }))
);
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

const cover = (e: Row) => props.covers.get(e.series_slug);

/** "phil, robi, richard" and the number left out (2). */
function hostLine(e: Row): { names: string; more: number } {
  const hosts = hostsOf(e);
  return {
    names: hosts.slice(0, HOSTS_SHOWN).join(', '),
    more: Math.max(0, hosts.length - HOSTS_SHOWN),
  };
}

const soundcloud = (e: Row) => SOUNDCLOUD[e.soundcloud ?? 'none'];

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
            <router-link :to="`/shows/${e.id}`" :class="['board-row', { mine: mine(e) }]">
              <span class="row-main">
                <span class="row-cover">
                  <ShowCover
                    :url="cover(e)?.cover_url"
                    :srcset="cover(e)?.cover_srcset"
                    sizes="64px"
                  />
                  <DateChip :date="e.date" :tone="mine(e) ? 'mine' : ''" />
                </span>
                <span class="row-body">
                  <span v-if="timeRange(e)" class="row-time"
                    ><span class="sep"> · </span>{{ timeRange(e) }}</span
                  >
                  <span class="row-line"
                    ><span class="sep"> · </span><span class="row-title">{{ e.show_name }}</span
                    ><BoardIcon :name="e.mode === 'live' ? 'mic' : 'disc'" :size="16" /><span
                      class="sep"
                    >
                      · {{ e.mode_label }}</span
                    ></span
                  >
                  <span class="row-host" :title="hostsOf(e).join(', ')"
                    ><span class="sep"> · </span>{{ hostLine(e).names
                    }}<span v-if="hostLine(e).more" class="more">
                      +{{ hostLine(e).more }}</span
                    ></span
                  >
                </span>
              </span>
              <span class="row-tags">
                <span :class="['tag', `tag-${e.status}`]">{{ STATUS[e.status] }}</span>
                <template v-if="tab === 'past'">
                  <span class="sep"> · </span>
                  <span :class="['sc-state', `sc-${e.soundcloud ?? 'none'}`]"
                    ><EpisodeIcon name="soundcloud" :size="16" />{{ soundcloud(e)[0]
                    }}<span class="sep">{{ soundcloud(e)[1] }}</span></span
                  >
                </template>
              </span>
              <BoardIcon
                :name="mine(e) ? 'chevron' : 'eye'"
                :class="['row-icon', { 'read-only': !mine(e) }]"
              />
            </router-link>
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
  inset: 0 0 auto;
  border-top: 1px solid #1e1e34;
}

.host-page .episodes-card .board-row {
  height: 100%;
  flex-wrap: nowrap;
  gap: 16px;
  padding: 12px var(--spacing-md) 12px 22px;
  border: 0;
  border-radius: 0;
  background: transparent;
}

.host-page .episodes-card a.board-row:hover {
  background: #151530;
}

.host-page .episodes-card .row-main {
  gap: 16px;
}

/* The cover with the date as a sticker on its corner. */
.row-cover {
  position: relative;
  flex: none;
  width: 64px;
  height: 64px;
}

.row-cover .cover {
  width: 64px;
  height: 64px;
  border-radius: var(--radius-lg);
}

.host-page .episodes-card .row-cover .date-chip {
  position: absolute;
  left: -8px;
  bottom: -6px;
  width: auto;
  height: auto;
  padding: 2px 5px;
  border: 1px solid #2a2a42;
  border-radius: 6px;
  background: var(--color-surface-alt);
  color: #d0d0dc;
  line-height: 1.1;
}

.host-page .episodes-card :deep(.row-cover .date-chip small) {
  font-size: 10px;
}

.host-page .episodes-card :deep(.row-cover .date-chip b) {
  font-size: 12px;
}

/* Yours: a white sticker. */
.host-page .episodes-card .row-cover .date-chip.mine {
  border-color: #fff;
  background: #fff;
  color: #000;
}

.host-page .episodes-card :deep(.row-cover .date-chip.mine small) {
  color: #333;
}

.host-page .episodes-card .row-body {
  flex-direction: column;
  flex-wrap: nowrap;
  align-items: stretch;
  gap: 3px;
}

.host-page .episodes-card .row-time {
  font-size: 12px;
  letter-spacing: 0.06em;
  color: #a0a0b4;
}

.row-line {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  color: #d0d0dc;
}

.row-line svg {
  flex: none;
}

.host-page .episodes-card .row-title {
  overflow: hidden;
  font-size: 17px;
  color: inherit;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.host-page .episodes-card .row-host {
  overflow: hidden;
  font-weight: 400;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.row-host .more {
  color: #8e8ea4;
}

/* Priority colors: yours white, others gray. */
.host-page .episodes-card .board-row.mine .row-time,
.host-page .episodes-card .board-row.mine .row-line,
.host-page .episodes-card .board-row.mine .row-host,
.host-page .episodes-card .row-icon {
  color: #fff;
}

.host-page .episodes-card .row-icon.read-only {
  color: #8e8ea4;
}

.host-page .episodes-card .row-tags {
  flex-direction: column;
  flex-wrap: nowrap;
  align-items: flex-end;
  gap: 6px;
}

/* Status: wrap-up open yellow, finished green, upcoming gray. */
.host-page .episodes-card .tag {
  border-color: #4a4a60;
  background: transparent;
  color: #b0b0c4;
}

.host-page .episodes-card .tag-wrapup_open {
  border-color: var(--color-primary);
  color: var(--color-primary);
}

.host-page .episodes-card .tag-finished {
  border-color: var(--color-success);
  color: var(--color-success);
}

/* SoundCloud: not uploaded red, private yellow, public green. */
.sc-state {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  white-space: nowrap;
}

.sc-none {
  color: var(--color-error);
}

.sc-private {
  color: var(--color-primary);
}

.sc-public {
  color: var(--color-success);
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
  /* Room for both tags under the row text, so every page keeps one height. */
  .episodes-card {
    --row-h: 144px;
  }

  /* Tags go under the row text, lined up with it. */
  .host-page .episodes-card .board-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-areas:
      'main icon'
      'tags icon';
    align-content: center;
    row-gap: 8px;
  }

  .host-page .episodes-card .row-main {
    grid-area: main;
  }

  /* Status, then the SoundCloud state under it, as on wide screens. */
  .host-page .episodes-card .row-tags {
    grid-area: tags;
    align-items: flex-start;
    margin-left: 80px;
  }

  .host-page .episodes-card .row-icon {
    grid-area: icon;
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
