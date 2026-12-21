<script setup lang="ts">
import { ref, watch } from 'vue';
import type { BookedTime, Playlist, PlaylistSlot } from '../../api';
import { episodeDay } from '../../episodeRow';
import { clock, type Block, type SlotSave } from '../playlists/weekPlan';
import BoardIcon from '../BoardIcon.vue';
import EditPremiere from './EditPremiere.vue';
import EditRerun from './EditRerun.vue';
import PlanPlaylist from './PlanPlaylist.vue';
import PlanPremiere from './PlanPremiere.vue';
import PlanRerun from './PlanRerun.vue';
import { hoursText, type Draft, type PlanHour, type PlanKind } from './plan';

// Plan this hour on the Timetable (flow rev 131, draft A): the clicked full
// hour, how long it stays free, what plays there now, and three tiles. A
// tile opens its short form in the card; ‹ Back in the head brings the tiles
// back, Cancel at the bottom closes the card. A past hour, and a playlist for
// someone who may not add one, open read-only. Playlist has two steps (rev
// 137): All playlists, then the picked playlist's card; ‹ Back goes one step
// back. With `edit` the card changes that premiere, rerun or playlist time
// (rev 134): Edit premiere, Edit rerun or the playlist's card; Cancel, and
// ‹ Back from Edit premiere, Edit rerun or All playlists, leave it as it was.
// A new item is a draft too: the forms follow it when it is dragged in the week.
// With `only`, on a playlist's page, the card is that playlist's card at once.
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
  /** A premiere, rerun or playlist time to change instead of a free hour to plan. */
  edit?: Block | null;
  /** This Monday, and the week's premieres for a premiere's clash. */
  monday: string;
  booked: BookedTime[];
  /** The new item's length was set in the week: Premiere and Playlist keep it. */
  sized?: boolean;
  /** The playlist's id, on its own page: no tiles, no All playlists, no ‹ Back. */
  only?: number;
}>();
const emit = defineEmits<{
  /** What the mark in the week shows: the form's kind and length. */
  mark: [kind: PlanKind | null, minutes: number];
  rerun: [];
  /** A premiere was booked: the new episode. */
  booked: [id: number];
  slot: [slot: SlotSave];
  cancel: [];
  /** An edited premiere or rerun was saved. */
  saved: [];
  /** The edit's time may not be taken: the week shows it red. */
  bad: [bad: boolean];
  /** Remove in Edit playlist time. */
  remove: [];
  /** The other weekdays of a playlist time with a rhythm (0 = Monday). */
  copies: [days: number[]];
}>();
/** Edit mode: where the item will be. */
const draft = defineModel<Draft | null>('draft', { default: null });
const EDIT_TITLE = { show: 'Edit episode time', rerun: 'Edit replay', plan: 'Edit playlist time' };

const kind = ref<PlanKind | null>(props.edit || props.only ? 'playlist' : null);
const length = ref(60);
watch(
  [kind, length],
  ([k, l]) => emit('mark', k, k ? l : Math.min(60, props.hour.until - props.hour.from)),
  { immediate: true }
);
// A form that leaves takes its red with it.
watch(kind, () => emit('bad', false));
/** Playlist: All playlists shows, not the playlist's card. */
const list = ref(!props.edit && !props.only);
const twoSteps = !props.edit || props.edit.kind === 'plan';
function open(k: PlanKind) {
  length.value = 60;
  list.value = true;
  kind.value = k;
}
function back() {
  if (twoSteps && kind.value === 'playlist' && !list.value) list.value = true;
  else if (props.edit) emit('cancel');
  else kind.value = null;
}

const TILES = [
  { kind: 'premiere', icon: 'mic', name: 'Episode', hint: 'Book a new episode of a Show' },
  { kind: 'rerun', icon: 'repeat', name: 'Replay', hint: 'Play an episode again' },
  { kind: 'playlist', icon: 'music', name: 'Playlist', hint: 'Plan a playlist time' },
] as const;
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
      <button v-if="kind && !only" type="button" class="head-btn" @click="back">‹ Back</button>
      <h2 class="board-card-title">
        {{ edit ? EDIT_TITLE[edit.kind as keyof typeof EDIT_TITLE] : 'Plan this hour' }}
      </h2>
    </div>
    <div class="pl-col plan-body">
      <EditPremiere
        v-if="edit?.show && draft"
        v-model:draft="draft"
        :show="edit.show"
        :monday="monday"
        :booked="booked"
        :now="now"
        @cancel="emit('cancel')"
        @saved="emit('saved')"
        @bad="emit('bad', $event)"
      />
      <EditRerun
        v-else-if="edit?.rerun && draft"
        v-model:draft="draft"
        :rerun="edit.rerun"
        :monday="monday"
        :now="now"
        @cancel="emit('cancel')"
        @saved="emit('saved')"
        @bad="emit('bad', $event)"
      />
      <template v-else>
        <div v-if="!edit && !(kind === 'playlist' && !list)" :class="{ ro: past }">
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
              <i><BoardIcon :name="t.icon" :size="16" /></i
              ><span
                ><b>{{ t.name }}</b
                ><small :id="`tile-${t.kind}`">{{ t.hint }}</small></span
              >
            </button>
          </div>
        </template>
        <PlanPremiere
          v-else-if="kind === 'premiere'"
          v-model:draft="draft"
          :hour="hour"
          :keep="sized"
          :read-only="readOnly('premiere')"
          @length="length = $event"
          @cancel="emit('cancel')"
          @booked="emit('booked', $event)"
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
          v-model:draft="draft"
          v-model:list="list"
          :hour="hour"
          :playlists="playlists"
          :slots="slots"
          :now="now"
          :busy="busy"
          :edit="edit?.slot"
          :keep="sized"
          :only="only"
          :read-only="readOnly('playlist')"
          @length="length = $event"
          @cancel="emit('cancel')"
          @save="emit('slot', $event)"
          @bad="emit('bad', $event)"
          @remove="emit('remove')"
          @copies="emit('copies', $event)"
        />
      </template>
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

.head-btn {
  flex: none;
  min-height: 32px;
  white-space: nowrap;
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
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  width: 30px;
  height: 22px;
  border-radius: 4px;
}

.premiere i {
  background: var(--color-show);
  color: var(--color-show-text);
}

.rerun i {
  border: 1px solid var(--color-show);
  background: var(--color-replay-bg);
  color: var(--color-replay-text);
}

.playlist i {
  background: #463790;
  color: #fff;
}
</style>
