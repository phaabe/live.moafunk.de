<script setup lang="ts">
import { computed } from 'vue';
import type { PlaylistStatus, UpcomingEpisode } from '../../api';
import { setLength } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import CardAction from './CardAction.vue';
import ShowCover from './ShowCover.vue';
import PatternCover from '../playlists/PatternCover.vue';
import { trackName } from '../playlists/weekPlan';
import {
  LISTEN_URL,
  airWindow,
  clockParts,
  dayAndTime,
  dayLabel,
  hostsOf,
  isMine,
  progressOf,
  timeRange,
} from './dashboard';

// Dashboard card "On air" (#1049, flow rev 97): one layout in every state.
// The cover on the left, a tag, the Show name with its mode icon, the hosts
// and the time; count tiles under it. Red is for on air only: a little
// red in the header when nothing is on air, the whole card while live.
// States: live (an episode now), live outside any episode, the next episode
// of any host (Up next), its start passed and nobody live (Late), nothing booked.
// With nobody live the header says which playlist track plays; with nothing
// booked either, the playlist fills the card. Violet is for playlists.
const props = defineProps<{
  /** The stream is live. */
  active: boolean;
  /** The episode on air, when the stream is live and an episode airs now. */
  episode: UpcomingEpisode | null;
  /** The next episode of any host, for the card when nothing is on air. */
  next: UpcomingEpisode | null;
  /** The cover of the episode the card shows: on air, else next. */
  coverUrl: string | null;
  coverSrcset?: string | null;
  /** The latest past episode, for the card when nothing is booked. */
  last?: UpcomingEpisode | null;
  lastCoverUrl?: string | null;
  lastCoverSrcset?: string | null;
  username: string | undefined;
  /** Who sends the stream; unknown when the server does not say. */
  streamUser?: string;
  /** What the playlists do with nobody live; unset without playlists. */
  playlist?: PlaylistStatus | null;
  /** When the playlist's track started, in ms since the epoch. */
  trackStart?: number;
  /** The clock, in ms since the epoch. */
  now: number;
}>();

type Tile = { value: string; label: string; dim?: boolean };

const pad = (n: number) => String(n).padStart(2, '0');

/** live | unscheduled | next | late | none */
const state = computed(() => {
  if (props.active) return props.episode ? 'live' : 'unscheduled';
  if (!props.next) return 'none';
  const window = airWindow(props.next);
  return window && window.start <= props.now ? 'late' : 'next';
});

/** The episode the card shows: on air, else next (Up next or Late). */
const shown = computed(() => (props.active ? props.episode : props.next));
const hosts = computed(() => (shown.value ? hostsOf(shown.value) : []));
const yours = computed(() => isMine(hosts.value, props.username));
/** The host who went live with the episode on air (a co-host who did not keeps Listen live). */
const wentLive = computed(
  () => yours.value && (!props.streamUser || props.streamUser === props.username)
);
const tag = computed(
  () =>
    ({
      live: { text: 'On air now', tone: 'live' },
      next: { text: 'Up next', tone: 'next' },
      late: { text: 'Late', tone: 'late' },
    })[state.value as 'live' | 'next' | 'late']
);
/** Up next and Late: "Today · 12:00–14:00" or "So 25.10. · 12:00–14:00"; live: "18:00–20:00". */
/** Day and time, each kept on one line. */
const when = computed<string[]>(() => {
  const e = shown.value;
  if (!e) return [];
  const time = timeRange(e);
  if (props.active) return time ? [time] : [];
  const day = dayLabel(e.date, props.now);
  return time ? [day, time] : [day];
});
const progress = computed(() =>
  state.value === 'live' && props.episode ? progressOf(props.episode, props.now) : null
);
/** Live with a start and an end: the progress bar shows the time, so the line under the hosts goes. */
const showProgress = computed(() => !!progress.value && progress.value.percent !== null);

/** Days, hours, minutes and seconds; leading zero tiles are gray. */
function countTiles(ms: number): Tile[] {
  const p = clockParts(ms);
  const values = [p.days, p.hours, p.minutes, p.seconds];
  const labels = ['Days', 'Hours', 'Min', 'Sec'];
  let leading = true;
  return values.map((v, i) => {
    if (v > 0) leading = false;
    return { value: pad(v), label: labels[i], dim: leading && i < 3 };
  });
}

const tiles = computed<Tile[]>(() => {
  const window = props.next ? airWindow(props.next) : null;
  switch (state.value) {
    case 'live': {
      const start = props.episode ? airWindow(props.episode)?.start : undefined;
      if (start === undefined) return [];
      const p = clockParts(props.now - start);
      return [
        { value: pad(p.days * 24 + p.hours), label: 'Hours' },
        { value: pad(p.minutes), label: 'Min' },
        { value: pad(p.seconds), label: 'Sec' },
      ];
    }
    case 'next':
      return window ? countTiles(window.start - props.now) : [];
    case 'late':
      return window ? countTiles(props.now - window.start) : [];
    default:
      return [];
  }
});
const timerLabel = computed(
  () =>
    ({
      live: 'Time on air',
      unscheduled: '',
      next: 'Time until the show',
      late: 'Time since the show should have started',
      none: '',
    })[state.value]
);
/** The playlist track on the stream; none while a show is live or the playlists are down. */
const track = computed(() => {
  const p = props.playlist;
  if (props.active || !p || p.state === 'down' || !p.title) return null;
  const duration = p.duration ?? 0;
  const elapsed = Math.floor((props.now - (props.trackStart ?? props.now)) / 1000);
  return {
    title: p.title,
    from: [p.artist, `from ${p.playlist}`].filter(Boolean).join(' · '),
    playlist: p.playlist ?? '',
    playlistId: p.playlist_id,
    next: p.next ? ` Next track: ${trackName(p.next)}` : '',
    duration,
    elapsed: Math.min(duration, Math.max(0, elapsed)),
  };
});
const playlistsDown = computed(() => !props.active && props.playlist?.state === 'down');
const percent = computed(() =>
  track.value?.duration ? Math.round((track.value.elapsed / track.value.duration) * 100) : 0
);
const lastLine = computed(() =>
  props.last ? [dayAndTime(props.last), ...hostsOf(props.last)].join(' · ') : ''
);
</script>

<template>
  <section :class="['board-card', 'on-air-card', { live: active }]">
    <div class="board-card-head">
      <h2 class="board-card-title">
        <span :class="['pulse', { off: !active }]" aria-hidden="true"></span>On air
      </h2>
      <span v-if="playlistsDown" class="air-state down"
        ><span class="pl-tag down">Playlists down</span>Backup track plays</span
      >
      <a
        v-else-if="track && shown"
        :href="LISTEN_URL"
        target="_blank"
        rel="noopener"
        class="air-state playlist"
        :aria-label="`Listen to the playlist: ${track.title}`"
        ><span class="pl-tag playing"><BoardIcon name="music" :size="12" />Playlist</span
        ><span class="air-track">{{ track.title }}</span
        ><BoardIcon name="headphones" :size="16"
      /></a>
      <span v-else class="air-state">{{
        active ? 'Live now' : track ? 'No live show' : 'Nothing live right now'
      }}</span>
    </div>
    <div class="board-card-body">
      <div class="air-top">
        <template v-if="shown">
          <ShowCover :url="coverUrl" :srcset="coverSrcset" sizes="150px" class="air-cover" />
          <div class="air-text">
            <p class="air-tags">
              <span v-if="tag" :class="['air-tag', tag.tone]">{{ tag.text }}</span
              ><span v-if="yours" class="air-tag plain">Yours</span>
            </p>
            <p class="air-name">
              {{ shown.show_name
              }}<BoardIcon :name="shown.mode === 'live' ? 'mic' : 'disc'" :size="18" /><span
                class="sep"
              >
                · {{ shown.mode_label }}</span
              >
            </p>
            <p class="air-hosts">{{ hosts.join(' · ') }}</p>
            <p v-if="when.length && (!active || !showProgress)" class="air-when">
              <template v-for="(part, i) in when" :key="part"
                ><template v-if="i"> · </template
                ><span class="air-when-part">{{ part }}</span></template
              >
            </p>
            <CardAction
              v-if="active && wentLive"
              :to="{ path: '/stream/on-air', query: { show: String(shown.id) } }"
              icon="broadcast"
              >Back to On Air</CardAction
            >
            <CardAction v-else-if="active" :href="LISTEN_URL" icon="headphones"
              >Listen live</CardAction
            >
          </div>
        </template>
        <template v-else-if="active">
          <span class="cover air-cover air-icon" aria-hidden="true"
            ><BoardIcon name="broadcast" :size="56"
          /></span>
          <div class="air-text">
            <p class="air-tags"><span class="air-tag live">On air now</span></p>
            <p class="air-name">Live on moafunk</p>
            <p class="air-hosts">Not in the schedule</p>
            <CardAction :href="LISTEN_URL" icon="headphones">Listen live</CardAction>
          </div>
        </template>
        <template v-else-if="track">
          <PatternCover :id="track.playlistId" :name="track.playlist" class="cover air-cover" />
          <div class="air-text">
            <p class="air-tags">
              <span class="pl-tag playing"><BoardIcon name="music" :size="12" />Playlist</span>
            </p>
            <p class="air-name">{{ track.title }}</p>
            <p class="air-hosts">{{ track.from }}</p>
            <CardAction :href="LISTEN_URL" icon="headphones">Listen live</CardAction>
          </div>
        </template>
        <template v-else>
          <span class="cover air-cover air-empty" aria-hidden="true"
            ><BoardIcon name="calendar" :size="48"
          /></span>
          <div class="air-text">
            <p class="air-tags"><span class="air-tag plain">Nothing booked</span></p>
            <p class="air-name quiet">No show booked yet</p>
            <p class="air-hosts">The next booked show appears here with a countdown.</p>
          </div>
        </template>
      </div>

      <div class="air-bottom">
        <p v-if="state === 'late'" class="air-late">Should be on air. Late by</p>
        <div
          v-if="tiles.length"
          :class="['air-tiles', state]"
          role="timer"
          :aria-label="timerLabel"
          :style="{ '--tiles': tiles.length }"
        >
          <span v-for="t in tiles" :key="t.label" :class="['air-tile', { dim: t.dim }]"
            ><span class="air-tile-value">{{ t.value }}</span
            ><span class="air-tile-label">{{ t.label }}</span></span
          >
        </div>
        <div v-if="showProgress && progress && episode" class="air-progress-row">
          <span>{{ episode.start_time }}</span>
          <div
            class="air-progress"
            role="progressbar"
            aria-label="Show progress"
            aria-valuemin="0"
            aria-valuemax="100"
            :aria-valuenow="progress.percent ?? 0"
          >
            <i :style="{ width: `${progress.percent}%` }"></i>
          </div>
          <span>{{ episode.end_time }}</span>
        </div>
        <template v-if="track && !shown">
          <div class="pl-progress">
            <span>{{ setLength(track.elapsed) }}</span>
            <div
              role="progressbar"
              aria-label="Track progress"
              aria-valuemin="0"
              aria-valuemax="100"
              :aria-valuenow="percent"
            >
              <i :style="{ width: `${percent}%` }"></i>
            </div>
            <span>{{ setLength(track.duration) }}</span>
          </div>
          <p class="air-note">No show booked yet.{{ track.next }}</p>
        </template>
        <template v-else-if="state === 'none' && last">
          <p class="air-last-label">Last on air</p>
          <div class="air-last">
            <ShowCover
              :url="lastCoverUrl"
              :srcset="lastCoverSrcset"
              sizes="56px"
              class="air-last-cover"
            />
            <div class="air-last-text">
              <p class="air-last-name">{{ last.show_name }}</p>
              <p class="air-last-line">{{ lastLine }}</p>
            </div>
          </div>
        </template>
      </div>
    </div>
  </section>
</template>

<style scoped>
.on-air-card {
  display: flex;
  flex-direction: column;
}

/* A little red when nothing is on air: the header says this is the On air card. */
.host-page .on-air-card {
  border-color: #3a1c1c;
}

.host-page .on-air-card .board-card-head {
  border-bottom-color: #3a1c1c;
  background: #140a0d;
}

.host-page .on-air-card .board-card-title {
  flex: none;
  color: #ffb3ab;
}

/* On a phone the long "Playlists down" goes under the title. */
.on-air-card .board-card-head:has(.down) {
  flex-wrap: wrap;
}

.host-page .on-air-card.live {
  border-color: #5a2424;
  background: #140a0d;
}

.air-state {
  font-size: 13px;
  color: #a8a8bc;
}

.live .air-state {
  color: #ffb3ab;
}

.air-state.down,
.air-state.playlist {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.air-state.down {
  color: #fbbf24;
}

.air-state.playlist {
  min-height: 24px;
  color: var(--color-playlist-text);
  text-decoration: none;
}

.air-state.playlist:hover .air-track {
  text-decoration: underline;
}

.air-state.playlist:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.air-state.playlist :deep(svg) {
  flex: none;
}

.air-track {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.air-note {
  margin: 0;
  font-size: 13px;
  color: #a8a8bc;
}

.pulse {
  flex: none;
  box-sizing: border-box;
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--color-error);
  box-shadow: 0 0 0 4px rgba(239, 68, 68, 0.25);
}

/* Nothing on air: a red ring, not the solid pulse. */
.pulse.off {
  border: 2px solid var(--color-error);
  background: none;
  box-shadow: none;
}

.board-card-body {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.air-top {
  display: flex;
  align-items: center;
  gap: 16px;
}

/* Smaller in a narrow column, so the title keeps room next to it. */
.air-cover {
  width: min(150px, 38%);
  aspect-ratio: 1;
}

.live .air-cover {
  background: #1f0e12;
}

.air-cover.air-icon {
  color: var(--color-error);
}

.air-cover.air-empty {
  border: 1px dashed #34344c;
  background: none;
}

.air-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
}

.air-text p {
  margin: 0;
  overflow-wrap: anywhere;
}

.air-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.air-tag {
  padding: 2px 8px;
  border: 1px solid #4a4a60;
  border-radius: 6px;
  color: #dcdce6;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.04em;
  text-transform: uppercase;
}

.air-tag.next {
  border-color: var(--color-waiting);
  background: var(--color-waiting-bg);
  color: var(--color-waiting-text);
}

.air-tag.live {
  border-color: var(--color-error);
  background: rgba(239, 68, 68, 0.2);
  color: #ffb3ab;
}

.air-tag.late {
  border-color: var(--color-warning);
  background: var(--color-warning-bg);
  color: var(--color-warning);
}

.air-name {
  font: 700 22px/1.1 var(--font-family);
  color: #fff;
}

.air-name.quiet {
  color: #dcdce6;
}

.air-name :deep(svg) {
  margin-left: 8px;
  vertical-align: -2px;
  color: #c8c8d4;
}

.live .air-name :deep(svg) {
  color: #ffb3ab;
}

.air-hosts {
  font-size: var(--font-size-sm);
  line-height: 1.4;
  color: #c8c8d4;
}

.air-when {
  font: 700 13px var(--font-family);
  color: #b0b0c4;
}

.air-when-part {
  white-space: nowrap;
}

.air-bottom {
  margin-top: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.air-late {
  margin: 0;
  font-size: 13px;
  color: var(--color-warning);
}

.air-tiles {
  display: grid;
  grid-template-columns: repeat(var(--tiles), minmax(0, 1fr));
  gap: 8px;
}

.air-tile {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
}

.air-tile-value {
  font: 700 2rem/1 var(--font-family);
  font-variant-numeric: tabular-nums;
  color: #fff;
}

.air-tile.dim .air-tile-value {
  color: #5c5c78;
}

.air-tile-label {
  font-size: 11px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--color-waiting-text);
}

.live .air-tile-label {
  color: #ffb3ab;
}

.air-tiles.late .air-tile-label {
  color: var(--color-warning);
}

.air-progress-row {
  display: flex;
  align-items: center;
  gap: 10px;
  font: 700 12px var(--font-family);
  color: #b0b0c4;
}

.air-progress {
  flex: 1;
  height: 6px;
  overflow: hidden;
  border-radius: 3px;
  background: #3a1c1c;
}

.air-progress i {
  display: block;
  height: 100%;
  background: var(--color-error);
}

.air-last-label {
  margin: 0;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #8e8ea4;
}

.air-last {
  display: flex;
  align-items: center;
  gap: 12px;
}

.air-last-cover {
  width: 56px;
  height: 56px;
}

.air-last-text {
  min-width: 0;
}

.air-last-text p {
  margin: 0;
  overflow-wrap: anywhere;
}

.air-last-name {
  font: 700 16px/1.15 var(--font-family);
  color: #fff;
}

.air-last-line {
  font: 700 13px var(--font-family);
  color: #b0b0c4;
}

@media (max-width: 640px) {
  .air-cover {
    width: 96px;
    height: 96px;
  }

  .air-name {
    font-size: 1.125rem;
  }

  .air-tile-value {
    font-size: 1.5rem;
  }
}
</style>
