<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import {
  rerunsApi,
  seriesApi,
  streamApi,
  type StreamStatus,
  type UpcomingEpisode,
  type WeekRerun,
} from '../api';
import { RERUN_USER, nowPlaying } from '../nowPlaying';
import { LISTEN_URL } from './dashboard/dashboard';
import BoardIcon from './BoardIcon.vue';

// Flow screen `now-playing` (rev 130): the nav's Now playing pill and the
// panel it opens. Same data as the Dashboard On air card. AzuraCast reports a
// new track up to 15 s late, so polling faster gains nothing.
const POLL_MS = 15_000;
/** Upcoming episodes reload every 20th poll (5 min), and when the stream starts or stops. */
const RELOAD_EVERY = 20;

const status = ref<StreamStatus | null>(null);
const upcoming = ref<UpcomingEpisode[]>([]);
const reruns = ref<WeekRerun[]>([]);
const trackStart = ref(0);
const now = ref(Date.now());
const open = ref(false);
const root = ref<HTMLElement | null>(null);
const pill = ref<HTMLButtonElement | null>(null);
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
let clockTimer: ReturnType<typeof setInterval> | null = null;
onMounted(() => {
  void pollSafe();
  pollTimer = setInterval(pollSafe, POLL_MS);
});

function close(focusPill = false) {
  open.value = false;
  if (focusPill) pill.value?.focus();
}
function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') close(true);
}
function onOutside(e: PointerEvent) {
  if (root.value && !root.value.contains(e.target as Node)) close();
}
// The panel's progress runs by the second while it is open; the pill needs only minutes.
watch(open, (isOpen) => {
  if (clockTimer) clearInterval(clockTimer);
  clockTimer = null;
  document.removeEventListener('keydown', onKey);
  document.removeEventListener('pointerdown', onOutside);
  if (!isOpen) return;
  now.value = Date.now();
  clockTimer = setInterval(() => (now.value = Date.now()), 1000);
  document.addEventListener('keydown', onKey);
  document.addEventListener('pointerdown', onOutside);
});
onUnmounted(() => {
  if (pollTimer) clearInterval(pollTimer);
  open.value = false;
  if (clockTimer) clearInterval(clockTimer);
  document.removeEventListener('keydown', onKey);
  document.removeEventListener('pointerdown', onOutside);
});
</script>

<template>
  <div ref="root" class="np">
    <button
      ref="pill"
      type="button"
      :class="['np-pill', view?.kind ?? 'none']"
      aria-label="Now playing"
      :aria-describedby="view ? 'np-pill-text' : undefined"
      aria-haspopup="dialog"
      :aria-expanded="open"
      @click="open = !open"
    >
      <span v-if="view?.kind === 'live'" class="np-dot" aria-hidden="true"></span>
      <BoardIcon v-else-if="view?.kind === 'rerun'" name="repeat" :size="14" />
      <BoardIcon v-else-if="view?.kind === 'playlist'" name="music" :size="14" />
      <span v-else-if="view?.kind === 'down'" class="np-warn" aria-hidden="true">!</span>
      <span v-else class="np-dot hollow" aria-hidden="true"></span>
      <span v-if="view" id="np-pill-text" class="np-text">
        <!-- The spaces keep the words apart for screen readers (aria-describedby). -->
        <span v-if="view.kind !== 'playlist'" class="np-tag">{{ view.tag }}</span
        >{{ ' '
        }}<span v-if="['live', 'rerun', 'playlist'].includes(view.kind)" class="np-title">{{
          view.title
        }}</span
        >{{ ' ' }}<span v-if="view.short" class="np-short">{{ view.short }}</span>
      </span>
    </button>

    <div
      v-if="open && view"
      :class="['np-panel', view.kind]"
      role="dialog"
      aria-label="Now playing"
    >
      <div class="np-head">
        <span :class="['pill', 'np-chip', view.kind]">{{ view.tag }}</span>
        <span class="np-when">{{ view.when }}</span>
      </div>
      <h2 class="np-name">{{ view.title }}</h2>
      <p v-if="view.sub" class="np-sub">{{ view.sub }}</p>
      <template v-if="view.progress">
        <div class="np-bar">
          <div class="np-fill" :style="{ width: `${view.progress.percent}%` }"></div>
        </div>
        <p class="np-times">
          <span>{{ view.progress.left }}</span
          ><span>{{ view.progress.right }}</span>
        </p>
      </template>
      <p v-if="view.next" class="np-next">{{ view.next }}</p>
      <div class="np-actions">
        <a v-if="view.listen" :href="LISTEN_URL" target="_blank" rel="noopener" class="np-listen"
          >Listen live</a
        >
        <router-link :to="{ name: 'schedule' }" class="np-link" @click="close()"
          >Timetable</router-link
        >
      </div>
    </div>
  </div>
</template>

<style scoped>
.np {
  position: relative;
  display: flex;
  min-width: 0;
}

/* Red = a show on air, dashed red = a rerun, violet = a playlist, amber = the backup track. */
.np-pill {
  display: inline-flex;
  align-items: center;
  gap: var(--spacing-sm);
  height: 34px;
  max-width: 300px;
  min-width: 34px;
  padding: 0 12px;
  border: 1px solid var(--color-border-light);
  border-radius: var(--radius-full);
  background: transparent;
  color: var(--color-text);
  font-family: var(--font-ui);
  font-size: var(--font-size-sm);
  white-space: nowrap;
  cursor: pointer;
}
.np-pill:hover {
  background: var(--color-surface-alt);
}
.np-pill.live {
  background: rgba(239, 68, 68, 0.15);
  border-color: rgba(239, 68, 68, 0.7);
}
.np-pill.rerun {
  border-style: dashed;
  border-color: rgba(239, 68, 68, 0.7);
  color: #fca5a5;
}
.np-pill.playlist {
  background: var(--color-playlist-bg);
  border-color: rgba(139, 108, 240, 0.6);
  color: var(--color-playlist-text);
}
.np-pill.down {
  background: var(--color-warning-bg);
  border-color: rgba(245, 158, 11, 0.6);
}

.np-text {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
  min-width: 0;
  overflow: hidden;
}
.np-tag {
  font-size: var(--font-size-xs);
  font-weight: var(--font-weight-bold);
  letter-spacing: 0.08em;
  text-transform: uppercase;
}
.live .np-tag,
.rerun .np-tag {
  color: #fca5a5;
}
.off .np-tag {
  color: #aaa;
}
.down .np-tag {
  color: #fcd34d;
}
.np-title {
  max-width: 130px;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--color-text);
  font-weight: 600;
}
.np-short {
  max-width: 100px;
  overflow: hidden;
  text-overflow: ellipsis;
  color: #aaa;
  font-size: var(--font-size-xs);
  font-variant-numeric: tabular-nums;
}
.playlist .np-short {
  color: var(--color-playlist-text);
}

.np-dot {
  width: 8px;
  height: 8px;
  flex: none;
  border-radius: 50%;
  background: var(--color-error);
  animation: np-pulse 1.6s ease-in-out infinite;
}
.np-dot.hollow {
  border: 2px solid #777;
  background: none;
  animation: none;
}
.np-warn {
  color: #fbbf24;
  font-weight: var(--font-weight-bold);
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

.np-panel {
  position: absolute;
  top: calc(100% + 12px);
  right: 0;
  z-index: calc(var(--z-dropdown) + 2);
  width: 360px;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-md);
  padding: var(--spacing-lg);
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.6);
  font-family: var(--font-ui);
}
.np-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: var(--spacing-sm);
}
.np-chip {
  padding: 4px 10px;
  border-radius: var(--radius-full);
  font-size: var(--font-size-xs);
  font-weight: var(--font-weight-bold);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  border: 1px solid #3a3a3a;
  color: #aaa;
}
.np-chip.live {
  background: rgba(239, 68, 68, 0.15);
  border-color: transparent;
  color: #fca5a5;
}
.np-chip.rerun {
  border: 1px dashed rgba(239, 68, 68, 0.7);
  color: #fca5a5;
}
.np-chip.playlist {
  background: var(--color-playlist-bg);
  border-color: transparent;
  color: var(--color-playlist-text);
}
.np-chip.down {
  background: var(--color-warning-bg);
  border-color: transparent;
  color: #fcd34d;
}
.np-when,
.np-times,
.np-sub,
.np-next {
  color: #aaa;
  font-size: var(--font-size-sm);
}
.np-name {
  margin: 0;
  font-family: var(--font-family);
  font-size: var(--font-size-lg);
  color: #fff;
}
.np-sub,
.np-next,
.np-times {
  margin: 0;
}
.np-name + .np-sub {
  margin-top: calc(-1 * var(--spacing-sm));
}
.np-bar {
  height: 4px;
  border-radius: 2px;
  background: var(--color-border);
  overflow: hidden;
}
.np-fill {
  height: 100%;
  background: var(--color-error);
}
.np-panel.playlist .np-fill {
  background: var(--color-playlist);
}
.np-times {
  display: flex;
  justify-content: space-between;
  margin-top: calc(-1 * var(--spacing-sm));
  font-size: var(--font-size-xs);
  font-variant-numeric: tabular-nums;
}
.np-actions {
  display: flex;
  gap: var(--spacing-sm);
}
.np-listen,
.np-link {
  display: inline-flex;
  align-items: center;
  min-height: 40px;
  padding: 0 var(--spacing-md);
  border-radius: var(--radius-lg);
  font-size: var(--font-size-sm);
  text-decoration: none;
}
.np-listen {
  background: var(--color-primary);
  color: var(--color-primary-text);
  font-weight: var(--font-weight-bold);
}
.np-link {
  border: 1px solid var(--color-border-light);
  color: var(--color-text);
}

/* Narrow desktops keep the tag; phones keep the tag or the track title. */
@media (max-width: 1180px) {
  .np-title,
  .np-short {
    display: none;
  }
  .playlist .np-title {
    display: inline;
  }
}
@media (max-width: 768px) {
  .np-panel {
    position: fixed;
    top: 64px;
    left: var(--spacing-sm);
    right: var(--spacing-sm);
    width: auto;
  }
}
</style>
