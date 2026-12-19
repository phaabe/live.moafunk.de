<script setup lang="ts">
import { ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import type { Playlist, PlaylistSlot } from '../../api';
import { episodeDay } from '../../episodeRow';
import type { SlotSave } from '../playlists/SlotDialog.vue';
import { clock } from '../playlists/weekPlan';
import PlanPlaylist from './PlanPlaylist.vue';
import PlanPremiere from './PlanPremiere.vue';
import PlanRerun from './PlanRerun.vue';
import { hoursText, type PlanHour, type PlanKind } from './plan';

// Plan this hour on the Timetable (flow rev 131, draft A): the clicked full
// hour, how long it stays free, what plays there now, and three tiles. A
// tile opens its short form in the card; ‹ Back in the head brings the tiles
// back, Cancel at the bottom closes the card. A past hour, and a playlist for
// someone who may not add one, open read-only.
const props = defineProps<{
  hour: PlanHour;
  past: boolean;
  /** The grey line: what plays in this hour now. */
  nowPlays: string;
  /** May add a playlist time. */
  canAddPlaylist: boolean;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  now: { date: string; minute: number };
  busy: boolean;
}>();
const emit = defineEmits<{
  /** What the mark in the week shows: the form's kind and length. */
  mark: [kind: PlanKind | null, minutes: number];
  rerun: [];
  slot: [slot: SlotSave];
  cancel: [];
}>();

const router = useRouter();
const kind = ref<PlanKind | null>(null);
/** The Show Premiere has picked, for Book Slot ›. */
const slug = ref<string | null>(null);
const length = ref(60);
watch(
  [kind, length],
  ([k, l]) => emit('mark', k, k ? l : Math.min(60, props.hour.until - props.hour.from)),
  { immediate: true }
);
function open(k: PlanKind) {
  length.value = 60;
  kind.value = k;
}

const TILES: { kind: PlanKind; name: string; hint: string }[] = [
  { kind: 'premiere', name: 'Premiere', hint: 'Book an episode of a Show' },
  { kind: 'rerun', name: 'Rerun', hint: 'Play an episode again' },
  { kind: 'playlist', name: 'Playlist', hint: 'Plan a playlist time' },
];
const OVER = 'This hour is over.';
const readOnly = (k: PlanKind) =>
  props.past
    ? OVER
    : k === 'playlist' && !props.canAddPlaylist
      ? 'Only people who may change playlists can add one.'
      : null;
</script>

<template>
  <div class="plan-hour">
    <div class="board-card-head">
      <button v-if="kind" type="button" class="head-btn" @click="kind = null">‹ Back</button>
      <h2 class="board-card-title">Plan this hour</h2>
      <button
        v-if="kind === 'premiere' && slug && !past"
        type="button"
        class="head-btn book-slot"
        @click="router.push({ path: `/shows/${slug}/book`, query: { date: hour.date } })"
      >
        Book Slot ›
      </button>
    </div>
    <div class="pl-col plan-body">
      <div :class="{ ro: past }">
        <p class="when">{{ episodeDay(hour.date) }} · {{ clock(hour.from) }}</p>
        <p class="free">
          Free until {{ clock(hour.until) }} · {{ hoursText(hour.until - hour.from) }}
        </p>
      </div>
      <template v-if="!kind">
        <p class="pl-text">{{ nowPlays }}</p>
        <div class="tiles">
          <button
            v-for="t in TILES"
            :key="t.kind"
            type="button"
            :class="['tile', t.kind, { ro: readOnly(t.kind) }]"
            :aria-label="t.name"
            :aria-describedby="`tile-${t.kind}`"
            @click="open(t.kind)"
          >
            <i aria-hidden="true"></i
            ><span
              ><b>{{ t.name }}</b
              ><small :id="`tile-${t.kind}`">{{ t.hint }}</small></span
            >
          </button>
        </div>
      </template>
      <PlanPremiere
        v-else-if="kind === 'premiere'"
        v-model:slug="slug"
        :hour="hour"
        :read-only="readOnly('premiere')"
        @length="length = $event"
        @cancel="emit('cancel')"
      />
      <PlanRerun
        v-else-if="kind === 'rerun'"
        :hour="hour"
        :read-only="readOnly('rerun')"
        @length="length = $event"
        @cancel="emit('cancel')"
        @saved="emit('rerun')"
      />
      <PlanPlaylist
        v-else
        :hour="hour"
        :playlists="playlists"
        :slots="slots"
        :now="now"
        :busy="busy"
        :read-only="readOnly('playlist')"
        @length="length = $event"
        @cancel="emit('cancel')"
        @save="emit('slot', $event)"
      />
    </div>
  </div>
</template>

<style scoped>
.plan-hour {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-height: 0;
}

.plan-body {
  flex: 1 1 auto;
  min-height: 0;
}

.board-card-head {
  justify-content: flex-start;
  gap: 10px;
}

/* Book Slot › sits on the right. */
.book-slot {
  margin-left: auto;
}

.head-btn {
  min-height: 32px;
  padding: 0 10px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: none;
  color: #eee;
  font: 700 13px var(--font-ui);
  cursor: pointer;
}

.when {
  margin: 0;
  color: #fff;
  font: 700 24px/1.15 var(--font-family);
}

.free {
  margin: 4px 0 0;
  color: #c8c8d4;
  font-size: 13px;
}

.ro {
  opacity: 0.55;
}

.tiles {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.tile {
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 72px;
  padding: 12px 16px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
  background: #141430;
  color: #eee;
  font-family: var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.tile:hover {
  border-color: #44445e;
}

.tile span {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.tile b {
  font-size: 15px;
}

.tile small {
  color: #c8c8d4;
  font-size: 12px;
}

/* The swatch of each kind, as in the legend. */
.tile i {
  flex: none;
  width: 22px;
  height: 16px;
  border-radius: 4px;
}

.premiere i {
  background: #e8e8f4;
}

.rerun i {
  border: 1.5px dashed #7ea2ff;
  background: #121a36;
}

.playlist i {
  background: #463790;
}
</style>
