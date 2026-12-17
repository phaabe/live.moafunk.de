<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import type { PlaylistsInfo } from '../../api';
import { episodeDay, setLength } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import PatternCover from './PatternCover.vue';
import TodayBar from './TodayBar.vue';
import { slotLabel } from './variants';
import { slotNow, trackName, type Planned } from './weekPlan';

// The strip on top of Playlists: what listeners hear now, then today's plan.
// live (a show goes first), down (backup track), jingle, playing, or silent
// (off air: nothing planned and no standard, or no tracks).
const props = defineProps<{
  info: PlaylistsInfo;
  plan: Planned;
  elapsed: number;
  berlin: { date: string; minute: number };
  canChange: boolean;
}>();
const emit = defineEmits<{ skip: [] }>();

const state = computed(() => {
  const { info } = props;
  if (info.live) return 'live';
  if (info.state === 'down') return 'down';
  if (info.state === 'starting') return 'starting';
  if (!info.now) return 'silent';
  return info.now.jingle ? 'jingle' : 'playing';
});
const track = computed(() => props.info.now);
const hasTracks = computed(() => props.info.playlists.some((p) => p.tracks > 0));

/** "Dub", "Dub · Late night + Peak time", "Dub · random: Late night". Listeners see only "Dub". */
const from = computed(() => {
  const t = track.value;
  if (!t) return '';
  const run = slotNow(props.berlin, props.info.slots);
  const p = props.info.playlists.find((x) => x.name === t.playlist);
  if (run && p && run.slot.playlist_id === p.id && run.slot.target !== 'all') {
    if (run.slot.target === 'variants') return slotLabel(run.slot, p);
    return t.variant ? `${t.playlist} · random: ${t.variant}` : slotLabel(run.slot, p, run.date);
  }
  // The standard can play some of its variants together.
  return t.variant ? `${t.playlist} · ${t.variant.split(', ').join(' + ')}` : t.playlist;
});

/** After Dub: the next playlist of the plan. Its time may have come already while the last track still runs. */
const after = computed(() => {
  const { playlist, next } = props.plan;
  if (playlist && track.value && playlist.name !== track.value.playlist) {
    return `${playlist.name} · next`;
  }
  return next && `${next.playlist.name} · from ${next.from}`;
});
const nextShow = computed(() => {
  const show = props.info.next_show;
  return show && `${show.name} · ${episodeDay(show.date).slice(0, 2)} ${show.start_time}`;
});
const percent = computed(() =>
  track.value?.duration ? Math.round((props.elapsed / track.value.duration) * 100) : 0
);

/** The skipped track: the next one starts after a few seconds, until then the button waits. */
const skipped = ref<string | null>(null);
let giveUp: ReturnType<typeof setTimeout>;
function skip() {
  skipped.value = track.value?.song_id ?? null;
  clearTimeout(giveUp);
  giveUp = setTimeout(() => (skipped.value = null), 20_000);
  emit('skip');
}
watch(
  () => track.value?.song_id,
  () => (skipped.value = null)
);
</script>

<template>
  <section :class="['board-card', 'now-strip', state]" aria-label="Playing now" data-tour="pl-now">
    <div class="now">
      <template v-if="state === 'playing' && track">
        <PatternCover :name="track.playlist" class="cover" />
        <div class="main">
          <p class="tags">
            <span class="pl-tag playing"><BoardIcon name="music" :size="12" />Playing now</span
            ><span>from {{ from }}</span>
          </p>
          <p class="name">{{ trackName(track) }}</p>
          <div class="pl-progress">
            <span>{{ setLength(elapsed) }}</span>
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
        </div>
        <dl class="pl-facts">
          <div v-if="track.next">
            <dt>Next track</dt>
            <dd>{{ trackName(track.next) }}</dd>
          </div>
          <div v-if="after">
            <dt>After {{ track.playlist }}</dt>
            <dd>{{ after }}</dd>
          </div>
          <div v-if="nextShow">
            <dt>Next show</dt>
            <dd>{{ nextShow }}</dd>
          </div>
        </dl>
        <BaseButton
          variant="secondary"
          :disabled="!canChange"
          :loading="skipped !== null"
          @click="skip"
          ><BoardIcon v-if="skipped === null" name="skip" :size="16" />Skip track</BaseButton
        >
      </template>
      <template v-else>
        <span class="sign" aria-hidden="true"
          ><BoardIcon
            :name="
              state === 'live'
                ? 'broadcast'
                : state === 'down'
                  ? 'warn'
                  : state === 'jingle'
                    ? 'jingle'
                    : 'music'
            "
            :size="28"
        /></span>
        <div class="main">
          <template v-if="state === 'live'">
            <span class="pl-tag live">On air now</span>
            <p class="name">{{ info.live?.name ?? 'Live on moafunk' }}</p>
            <p class="line">
              A show is live, so no playlist plays.<template v-if="plan.playlist">
                After the show: {{ plan.playlist.name }}.</template
              >
            </p>
          </template>
          <template v-else-if="state === 'down'">
            <span class="pl-tag down">Playlists down</span>
            <p class="name">The backup track plays</p>
            <p class="line">
              Live shows still work. You can still see the playlists, but not change them.
            </p>
          </template>
          <template v-else-if="state === 'jingle' && track">
            <span class="pl-tag playing"><BoardIcon name="jingle" :size="12" />Jingle</span>
            <p class="name">{{ track.jingle }}</p>
            <p class="line">
              {{ track.playlist }} goes on after it.<template v-if="track.next">
                Next track: {{ trackName(track.next) }}</template
              >
            </p>
          </template>
          <p v-else-if="state === 'starting'" class="name">Loading…</p>
          <template v-else>
            <p class="name">Off air</p>
            <p class="line">
              {{
                !hasTracks
                  ? 'Add tracks to a playlist.'
                  : plan.playlist
                    ? `${plan.playlist.name} has no tracks.`
                    : 'Nothing is planned now.'
              }}
            </p>
          </template>
        </div>
      </template>
    </div>
    <TodayBar :info="info" :berlin="berlin" />
  </section>
</template>

<style scoped>
.host-page .now-strip {
  border-color: #43357f;
}

.host-page .now-strip.live {
  border-color: #5a2424;
}

.host-page .now-strip.down {
  border-color: #7a5512;
}

/* One height for every state, so a jingle does not move the page. */
.now {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px 20px;
  min-height: 120px;
  padding: 16px 20px;
}

.cover {
  width: 88px;
  height: 88px;
  border-radius: 10px;
}

.sign {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 56px;
  height: 56px;
  border-radius: 10px;
  background: #1d1548;
  color: #b7a3ff;
}

.live .sign {
  background: #1f0e12;
  color: var(--color-error);
}

.down .sign {
  background: var(--color-warning-bg);
  color: #fbbf24;
}

.jingle .sign {
  border-radius: 50%;
  background: #e4e4ee;
  color: #17123a;
}

.main {
  flex: 1 1 200px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
}

.main p {
  margin: 0;
}

.tags {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 10px;
  color: #c8c8d4;
  font-size: var(--font-size-sm);
}

.name {
  overflow-wrap: anywhere;
  color: #fff;
  font: 700 22px/1.2 var(--font-family);
}

.line {
  color: #c8c8d4;
  font-size: var(--font-size-sm);
}

.main .pl-progress {
  width: 100%;
  max-width: 440px;
}

.now .pl-facts {
  flex: 0 1 340px;
}

@media (max-width: 640px) {
  .now .pl-facts {
    flex: 1 1 100%;
  }

  .now .base-button {
    width: 100%;
  }
}
</style>
