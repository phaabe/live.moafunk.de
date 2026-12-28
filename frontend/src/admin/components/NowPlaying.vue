<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import {
  rerunsApi,
  seriesApi,
  streamApi,
  type StreamStatus,
  type UpcomingEpisode,
  type WeekRerun,
} from '../api';
import { RERUN_USER, nowPlaying, type NowKind } from '../nowPlaying';
import BoardIcon from './BoardIcon.vue';
import { LISTEN_URL } from './dashboard/dashboard';

// Flow screen `now-playing` (rev 145): the Now playing bar at the bottom of
// every admin page. Not clickable; only its Listen live icon is a link. Same
// data as the Dashboard On air card. AzuraCast reports a new track up to 15 s late, so polling faster gains nothing.
const POLL_MS = 15_000;
/** The icon of each kind on the Timetable. */
const TAG_ICON: Partial<Record<NowKind, 'mic' | 'repeat' | 'music'>> = {
  live: 'mic',
  rerun: 'repeat',
  playlist: 'music',
};
/** Upcoming episodes reload every 20th poll (5 min), and when the stream starts or stops. */
const RELOAD_EVERY = 20;
/** The bar's height. Pages and the Feedback button read it from `--now-bar-h` to make room. */
const BAR_H = '52px';

const status = ref<StreamStatus | null>(null);
const upcoming = ref<UpcomingEpisode[]>([]);
const reruns = ref<WeekRerun[]>([]);
const trackStart = ref(0);
const now = ref(Date.now());
let polls = 0;

const view = computed(() =>
  status.value
    ? nowPlaying({
        status: status.value,
        upcoming: upcoming.value,
        reruns: reruns.value,
        trackStart: trackStart.value,
        now: now.value,
      })
    : null
);

/** The bar's time: "0:42 on air", "2:10 / 5:40", or "Playlists down". */
const clock = computed(() => {
  const v = view.value;
  if (!v) return '';
  if (v.progress) {
    return v.kind === 'playlist' ? `${v.progress.left} / ${v.progress.right}` : v.progress.left;
  }
  if (v.kind === 'live' && v.short) return `${v.short} on air`;
  return v.kind === 'down' ? v.short : '';
});

const berlinToday = () => new Date().toLocaleDateString('sv-SE', { timeZone: 'Europe/Berlin' });

async function poll() {
  const s = await streamApi.status();
  const flip = !status.value || s.active !== status.value.active || s.user !== status.value.user;
  const reload = flip || polls % RELOAD_EVERY === 0;
  polls++;
  // Names first, so a starting show never flashes as "Live on moafunk".
  await Promise.all([
    reload && seriesApi.upcoming().then((r) => (upcoming.value = r.episodes)),
    reload &&
      s.active &&
      s.user === RERUN_USER &&
      rerunsApi.week(berlinToday(), berlinToday()).then((r) => (reruns.value = r.reruns)),
  ]);
  now.value = Date.now();
  trackStart.value = now.value - (s.playlist?.elapsed ?? 0) * 1000;
  status.value = s;
}
const pollSafe = () => poll().catch((e) => console.error('Failed to load now playing:', e));

let pollTimer: ReturnType<typeof setInterval> | null = null;
onMounted(() => {
  document.documentElement.style.setProperty('--now-bar-h', BAR_H);
  void pollSafe();
  pollTimer = setInterval(pollSafe, POLL_MS);
});

onUnmounted(() => {
  document.documentElement.style.removeProperty('--now-bar-h');
  if (pollTimer) clearInterval(pollTimer);
});
</script>

<template>
  <footer :class="['np-bar', view?.kind ?? 'none']">
    <span class="sr-only">Now playing</span>
    <div
      v-if="view?.progress"
      class="np-line"
      :style="{ width: `${view.progress.percent}%` }"
      aria-hidden="true"
    ></div>
    <span v-if="view" class="np-text">
      <!-- The spaces keep the words apart for screen readers. -->
      <span class="np-left"
        ><span v-if="view.kind === 'live'" class="np-dot" aria-hidden="true"></span
        ><span :class="['np-tag', view.kind]"
          ><BoardIcon v-if="TAG_ICON[view.kind]" :name="TAG_ICON[view.kind]!" :size="12" />{{
            view.tag
          }}</span
        >{{ ' '
        }}<span v-if="view.kind === 'playlist' && view.when" class="np-list">{{
          view.when
        }}</span></span
      >{{ ' '
      }}<span class="np-mid"
        ><strong v-if="['live', 'rerun', 'playlist'].includes(view.kind)" class="np-title">{{
          view.title
        }}</strong
        >{{ ' ' }}<span v-if="view.sub" class="np-sub">{{ view.sub }}</span
        >{{ ' ' }}<span v-if="clock" class="np-clock">{{ clock }}</span></span
      >{{ ' '
      }}<span :class="['np-right', { listen: view.listen }]"
        ><template v-if="view.next"
          ><span class="np-sep" aria-hidden="true"></span>{{ ' '
          }}<span class="np-next">{{ view.next }}</span></template
        ></span
      >
    </span>
    <a
      v-if="view?.listen"
      :href="LISTEN_URL"
      target="_blank"
      rel="noopener"
      class="np-listen"
      title="Listen live"
      ><BoardIcon name="headphones" /><span class="sr-only">Listen live</span></a
    >
  </footer>
</template>

<style scoped>
/* The colors of the Timetable: pink = a show, dark pink = a replay, violet = a playlist.
   The red dot = a show on air now. Amber = the backup track. */
.np-bar {
  position: fixed;
  left: 0;
  right: 0;
  bottom: 0;
  /* Under the phone menu and its overlay. */
  z-index: calc(var(--z-dropdown) - 2);
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
  height: 52px;
  box-sizing: border-box;
  /* The nav bar's content lane: --page-width in the middle, at least --spacing-lg at the sides. */
  --np-side: max(var(--spacing-lg), calc((100% - var(--page-width)) / 2));
  padding: 0 var(--np-side);
  background: #0b0b1c;
  border-top: 1px solid var(--color-border);
  font-family: var(--font-ui);
  font-size: var(--font-size-sm);
  color: var(--color-text);
}
.np-line {
  position: absolute;
  left: 0;
  top: -1px;
  height: 2px;
  background: var(--color-show);
}
.playlist .np-line {
  background: var(--color-playlist);
}

.np-text {
  display: grid;
  flex: 1;
  /* Left: the tag. Middle: name, artist and time, centered in the bar. Right: the next item. */
  grid-template-columns: minmax(0, 1fr) minmax(0, auto) minmax(0, 1fr);
  align-items: center;
  column-gap: var(--spacing-md);
  min-width: 0;
  white-space: nowrap;
}
.np-left,
.np-mid,
.np-right {
  display: flex;
  align-items: center;
  gap: var(--spacing-md);
  min-width: 0;
}
.np-right {
  justify-content: flex-end;
}
/* Room for the Listen live icon, which sits on top of the bar's right end. */
.np-right.listen {
  padding-right: calc(36px + var(--spacing-sm));
}
.np-tag {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex: none;
  height: 26px;
  padding: 0 10px;
  box-sizing: border-box;
  border: 1px solid #3a3a3a;
  border-radius: var(--radius-full);
  color: #aaa;
  font-size: var(--font-size-xs);
  font-weight: var(--font-weight-bold);
  letter-spacing: 0.08em;
  text-transform: uppercase;
}
.np-tag.live {
  background: var(--color-show);
  border-color: transparent;
  color: var(--color-show-text);
}
.np-tag.rerun {
  background: var(--color-replay-bg);
  border-color: var(--color-show);
  color: var(--color-replay-text);
}
.np-tag.playlist {
  background: #463790;
  border-color: transparent;
  color: #fff;
}
.np-tag.down {
  background: var(--color-warning-bg);
  border-color: transparent;
  color: #fcd34d;
}
.np-dot {
  width: 8px;
  height: 8px;
  flex: none;
  margin-right: calc(10px - var(--spacing-md));
  border-radius: 50%;
  background: var(--color-error);
  animation: np-pulse 1.6s ease-in-out infinite;
}
@keyframes np-pulse {
  50% {
    box-shadow: 0 0 0 4px rgba(239, 68, 68, 0.25);
  }
}
@media (prefers-reduced-motion: reduce) {
  .np-dot {
    animation: none;
  }
}
.np-list {
  flex: none;
  color: var(--color-playlist-text);
}
.np-title {
  max-width: 280px;
  overflow: hidden;
  text-overflow: ellipsis;
  color: #fff;
  font-size: var(--font-size-md);
}
.np-sub,
.np-next {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  color: #aaa;
}
.np-clock {
  flex: none;
  color: #aaa;
  font-variant-numeric: tabular-nums;
}
.np-next {
  max-width: 320px;
  white-space: nowrap;
}
.np-sep {
  flex: none;
  width: 1px;
  height: 16px;
  background: var(--color-border-light);
}

.np-listen {
  position: absolute;
  top: 50%;
  right: var(--np-side);
  transform: translateY(-50%);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 36px;
  height: 36px;
  box-sizing: border-box;
  border: 1px solid var(--color-border-light);
  border-radius: 50%;
  color: var(--color-text);
}
.np-listen:hover,
.np-listen:focus-visible {
  border-color: var(--color-primary);
  color: var(--color-primary);
}
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

/* Phones keep the tag, the name and the Listen icon, in one row without the centered middle. */
@media (max-width: 768px) {
  .np-text {
    display: flex;
    gap: var(--spacing-md);
  }
  .np-list,
  .np-sub,
  .np-clock,
  .np-sep,
  .np-next {
    display: none;
  }
}
</style>
