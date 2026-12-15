<script setup lang="ts">
import { computed, ref } from 'vue';
import type { PastEpisode, SeriesOverviewItem, UpcomingEpisode } from '../../api';
import { episodeDay } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import EpisodeIcon from '../episode/EpisodeIcon.vue';
import ShowCover from './ShowCover.vue';
import { hostsOf, isMine, timeRange } from './dashboard';

// Dashboard card "Episodes" (#1049, flow rev 100): all hosts' episodes, Past
// (the default) or Upcoming, three at a time with arrows, so the card keeps
// one height. A row: a block with the date and time, the Show cover at full
// row height, the Show with its mode icon in front (Book Slot's icons) and a
// Yours tag on own episodes, the hosts under it; on the right the SoundCloud
// state ("Upcoming" before the broadcast). No status tag: the tab says it.
// Own episodes open the episode (white, chevron); other hosts' ones open it
// read-only (gray, eye icon).
// Row text stays "18.10. · 12:00–14:00 · Live · Brunchtime · Yours · lena | Upcoming".

type Tab = 'past' | 'upcoming';

interface Row extends UpcomingEpisode {
  soundcloud?: PastEpisode['soundcloud'];
}

type SoundcloudState = 'none' | 'private' | 'public' | 'upcoming';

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

/** What the row shows next to the SoundCloud icon, and the words for screen readers. */
const SOUNDCLOUD: Record<SoundcloudState, readonly [string, string]> = {
  none: ['Not uploaded', ' to SoundCloud'],
  private: ['Private', ' on SoundCloud'],
  public: ['Public', ' on SoundCloud'],
  upcoming: ['Upcoming', ''],
};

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

const cover = (e: Row) => props.covers.get(e.series_slug);

/** "18.10." from "So 18.10.": the block has no room for the weekday. */
const dayMonth = (e: Row) => episodeDay(e.date).split(' ')[1];

/** "phil, robi, richard" and the number left out (2). */
function hostLine(e: Row): { names: string; more: number } {
  const hosts = hostsOf(e);
  return {
    names: hosts.slice(0, HOSTS_SHOWN).join(', '),
    more: Math.max(0, hosts.length - HOSTS_SHOWN),
  };
}

const soundcloudState = (e: Row): SoundcloudState =>
  tab.value === 'upcoming' ? 'upcoming' : (e.soundcloud ?? 'none');
const soundcloud = (e: Row) => SOUNDCLOUD[soundcloudState(e)];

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
                <span class="row-date"
                  ><b>{{ dayMonth(e) }}</b
                  ><template v-if="timeRange(e)"
                    ><span class="sep"> · </span><small>{{ timeRange(e) }}</small></template
                  ></span
                >
                <span class="row-cover">
                  <ShowCover
                    :url="cover(e)?.cover_url"
                    :srcset="cover(e)?.cover_srcset"
                    sizes="88px"
                  />
                </span>
                <span class="row-body">
                  <span class="row-line"
                    ><BoardIcon :name="e.mode === 'live' ? 'live' : 'cassette'" /><span class="sep">
                      · {{ e.mode_label }} · </span
                    ><span class="row-title">{{ e.show_name }}</span
                    ><span v-if="mine(e)" class="yours"
                      ><span class="sep"> · </span>Yours</span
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
                <span :class="['sc-state', `sc-${soundcloudState(e)}`]"
                  ><EpisodeIcon name="soundcloud" :size="16" />{{ soundcloud(e)[0]
                  }}<span v-if="soundcloud(e)[1]" class="sep">{{ soundcloud(e)[1] }}</span></span
                >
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
  /* Mode icon (18px) and its gap: the hosts line starts under the Show name. */
  --line-indent: 28px;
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

/* Flush to the card's left edge: the date block and the cover start the row. */
.host-page .episodes-card .board-row {
  height: 100%;
  flex-wrap: nowrap;
  gap: 16px;
  padding: 0 var(--spacing-md) 0 0;
  border: 0;
  border-radius: 0;
  background: transparent;
}

.host-page .episodes-card a.board-row:hover {
  background: #151530;
}

.host-page .episodes-card .row-main {
  align-self: stretch;
  gap: 0;
}

/* The date big, the time under it, in the card's own dark color. */
.row-date {
  flex: none;
  align-self: stretch;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 5px;
  width: var(--row-h);
  box-sizing: border-box;
  border-right: 1px solid #2a2a42;
  background: var(--color-surface);
  color: #fff;
  font-family: var(--font-family);
  line-height: 1;
}

.row-date b {
  font-size: 22px;
}

.row-date small {
  font-size: 11px;
  font-weight: 700;
  white-space: nowrap;
}

/* Right after the date block, at full row height. */
.row-cover {
  flex: none;
  align-self: center;
  width: var(--row-h);
  height: var(--row-h);
}

.row-cover .cover {
  width: 100%;
  height: 100%;
  border-radius: 0;
}

.host-page .episodes-card .row-body {
  flex-direction: column;
  flex-wrap: nowrap;
  align-items: stretch;
  gap: 4px;
  margin-left: 16px;
}

.row-line {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  color: #a0a0b4;
}

.row-line svg {
  flex: none;
}

.host-page .episodes-card .row-title {
  overflow: hidden;
  font-size: 18px;
  color: #d0d0dc;
  white-space: nowrap;
  text-overflow: ellipsis;
}

/* The host's own episode: a yellow outline, not a filled (next step) yellow. */
.yours {
  flex: none;
  padding: 2px 8px;
  border: 1px solid var(--color-primary);
  border-radius: 6px;
  color: var(--color-primary);
  font:
    700 11px system-ui,
    sans-serif;
  letter-spacing: 0.04em;
  text-transform: uppercase;
}

.host-page .episodes-card .row-host {
  overflow: hidden;
  padding-left: var(--line-indent);
  font-weight: 400;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.row-host .more {
  color: #8e8ea4;
}

/* Priority colors: yours white, others gray. */
.host-page .episodes-card .board-row.mine .row-line,
.host-page .episodes-card .board-row.mine .row-title,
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

/* SoundCloud: not uploaded red, private blue, public green, upcoming gray. */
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
  color: var(--color-waiting-text);
}

.sc-public {
  color: var(--color-success);
}

.sc-upcoming {
  color: #b0b0c4;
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
  /* A smaller date block and cover. One grid for the whole row, so the name
     keeps its width: Yours goes before the hosts, the SoundCloud state under them. */
  .episodes-card {
    --row-h: 72px;
  }

  .host-page .episodes-card .board-row {
    display: grid;
    grid-template-columns: 60px var(--row-h) 12px 18px 10px auto minmax(0, 1fr) auto;
    grid-template-rows: auto auto auto;
    grid-template-areas:
      'date cover . mode . title title icon'
      'date cover . . . yours host icon'
      'date cover . . . tags tags icon';
    align-content: center;
    column-gap: 0;
    row-gap: 3px;
    padding-right: 12px;
  }

  /* Their parts join the row's grid. */
  .host-page .episodes-card .row-main,
  .host-page .episodes-card .row-body,
  .row-line {
    display: contents;
  }

  .row-date {
    grid-area: date;
    width: 60px;
  }

  .row-date b {
    font-size: 15px;
  }

  .row-date small {
    font-size: 10px;
    white-space: normal;
    text-align: center;
  }

  .row-cover {
    grid-area: cover;
  }

  .row-line svg {
    grid-area: mode;
    align-self: center;
  }

  .host-page .episodes-card .row-title {
    grid-area: title;
    font-size: 16px;
  }

  .yours {
    grid-area: yours;
    justify-self: start;
    margin-right: 8px;
  }

  .host-page .episodes-card .row-host {
    grid-area: host;
    padding-left: 0;
  }

  .host-page .episodes-card .row-tags {
    grid-area: tags;
    align-self: center;
    align-items: flex-start;
    margin-left: 0;
  }

  .host-page .episodes-card .row-icon {
    grid-area: icon;
    align-self: center;
    margin-left: 8px;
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
