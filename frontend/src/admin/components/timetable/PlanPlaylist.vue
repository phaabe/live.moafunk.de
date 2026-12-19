<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import type { Playlist, PlaylistSlot } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import PatternCover from '../playlists/PatternCover.vue';
import type { SlotSave } from '../playlists/SlotDialog.vue';
import { variantColor } from '../playlists/variants';
import { DAYS, clock, lengthText, mondayOf, nextDate, takenBy } from '../playlists/weekPlan';
import LengthStepper from './LengthStepper.vue';
import { firstLength, lengths, spanText, type PlanHour } from './plan';

// Flow screen `schedule-playlist` (rev 131, draft L1a): Length up to the free
// time ("Until 00:00"), the playlists as covers 2 per row, What plays (all
// tracks, one variant or a random one), Repeat as the four rhythm icons with
// the name next to them (No rhythm by default: only this day). It starts
// when the current track ends; Edit can change that later.
const props = defineProps<{
  hour: PlanHour;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** Berlin now, for the first date of every 2 or 4 weeks. */
  now: { date: string; minute: number };
  busy: boolean;
  readOnly: string | null;
}>();
const emit = defineEmits<{ back: []; length: [minutes: number]; save: [slot: SlotSave] }>();

const steps = computed(() => lengths(props.hour.until - props.hour.from, true));
const length = ref(firstLength(steps.value));
watch(length, (l) => emit('length', l), { immediate: true });

const playlistId = ref(props.playlists[0]?.id);
const playlist = computed(() => props.playlists.find((p) => p.id === playlistId.value));
/** 'all', 'random' or a variant id. */
const plays = ref<'all' | 'random' | number>('all');
watch(playlistId, () => (plays.value = 'all'));
const variants = computed(() => playlist.value?.variants ?? []);

const RHYTHMS = [
  { every: 0, name: 'No rhythm' },
  { every: 1, name: '1 week' },
  { every: 2, name: '2 weeks' },
  { every: 4, name: '4 weeks' },
] as const;
const every = ref<0 | 1 | 2 | 4>(0);
const rhythmName = computed(() => RHYTHMS.find((r) => r.every === every.value)!.name);
const day = computed(() => props.hour.day + 1);
const days = ref([day.value]);
function toggle(d: number) {
  days.value = days.value.includes(d) ? days.value.filter((x) => x !== d) : [...days.value, d];
}

const slot = computed<SlotSave>(() => {
  const start = clock(props.hour.from);
  const picked = every.value ? [...days.value].sort() : [day.value];
  // A rhythm starts from the clicked date when it is still ahead, else from now.
  const after = props.hour.date > props.now.date ? { date: props.hour.date, minute: 0 } : props.now;
  const firsts = picked
    .map((d) => nextDate(d, props.hour.from, after))
    .sort((a, b) => a.localeCompare(b));
  return {
    playlist_id: playlistId.value!,
    days: picked,
    start,
    end: clock(props.hour.from + length.value),
    every: every.value,
    week:
      every.value === 1
        ? null
        : mondayOf(every.value === 0 ? props.hour.date : (firsts[0] ?? props.hour.date)),
    cut: false,
    target: plays.value === 'all' ? 'all' : plays.value === 'random' ? 'random' : 'variants',
    variant_ids:
      plays.value === 'all'
        ? []
        : plays.value === 'random'
          ? variants.value.map((v) => v.id)
          : [plays.value],
  };
});
const clash = computed(() => {
  if (!slot.value.days.length) return null;
  const taken = takenBy(slot.value, props.slots);
  if (!taken) return null;
  const name = props.playlists.find((p) => p.id === taken.slot.playlist_id)?.name;
  return `${taken.when} is taken by ${name}. Only one playlist can play at a time.`;
});
const ready = computed(
  () => !!playlist.value && !!slot.value.days.length && !clash.value && !props.busy
);
</script>

<template>
  <div :class="['plan-form', { ro: readOnly }]">
    <LengthStepper v-model="length" :steps="steps" :from="hour.from" until :disabled="!!readOnly" />
    <h2 class="pl-label">Playlist</h2>
    <p v-if="!playlists.length" class="pl-text">There is no playlist yet.</p>
    <div class="list covers" role="radiogroup" aria-label="Playlist">
      <button
        v-for="p in playlists"
        :key="p.id"
        type="button"
        role="radio"
        class="cover-pick"
        :aria-checked="playlistId === p.id"
        :aria-label="p.name"
        @click="playlistId = p.id"
      >
        <PatternCover class="cover" :name="p.name" />
        <b>{{ p.name }}</b>
        <small>{{ lengthText(p.seconds) }}</small>
      </button>
    </div>
    <template v-if="variants.length">
      <h2 class="pl-label">What plays</h2>
      <div class="labels" role="radiogroup" aria-label="What plays">
        <button type="button" role="radio" :aria-checked="plays === 'all'" @click="plays = 'all'">
          All tracks · {{ playlist!.tracks }}
        </button>
        <button
          v-for="v in variants"
          :key="v.id"
          type="button"
          role="radio"
          :aria-checked="plays === v.id"
          @click="plays = v.id"
        >
          <i :style="{ background: variantColor(playlist!, v.id) }" aria-hidden="true"></i
          >{{ v.name }} · {{ v.tracks }}
        </button>
        <button
          v-if="variants.length > 1"
          type="button"
          role="radio"
          :aria-checked="plays === 'random'"
          @click="plays = 'random'"
        >
          Random variant
        </button>
      </div>
    </template>
    <h2 class="pl-label">Repeat</h2>
    <div class="rhythms">
      <div role="radiogroup" aria-label="Repeat">
        <button
          v-for="r in RHYTHMS"
          :key="r.every"
          type="button"
          role="radio"
          :class="{ free: !r.every }"
          :aria-checked="every === r.every"
          :aria-label="r.name"
          @click="every = r.every"
        >
          <svg viewBox="0 0 28 28" aria-hidden="true">
            <rect
              v-for="w in 4"
              :key="w"
              x="4"
              :y="(w - 1) * 7 + 1.5"
              width="20"
              height="5"
              rx="2"
              :class="{ air: r.every && (w - 1) % r.every === 0 }"
            />
          </svg>
        </button>
      </div>
      <span class="rhythm-name">{{ rhythmName }}</span>
    </div>
    <div v-if="every" class="days" role="group" aria-label="Day">
      <button
        v-for="(name, i) in DAYS"
        :key="name"
        type="button"
        :aria-pressed="days.includes(i + 1)"
        @click="toggle(i + 1)"
      >
        {{ name }}
      </button>
    </div>
    <div class="bar">
      <p v-if="clash" class="clash" role="alert">
        <BoardIcon name="warn" /><span>{{ clash }}</span>
      </p>
      <p v-if="readOnly" class="pl-text">{{ readOnly }}</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('back')">‹ Back</BaseButton>
        <BaseButton v-if="!readOnly" :disabled="!ready" @click="emit('save', slot)"
          >Add · {{ spanText(hour.from, length) }}</BaseButton
        >
      </div>
    </div>
  </div>
</template>

<style scoped src="./planForm.css"></style>

<style scoped>
/* Covers stay small: the list scrolls under What plays and Repeat. */
.covers {
  min-height: 96px;
}

.labels {
  display: flex;
  gap: 6px;
  overflow-x: auto;
  scrollbar-width: none;
}

.labels button {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  min-height: 34px;
  padding: 0 12px;
  border: 1px solid #34344c;
  border-radius: 999px;
  background: none;
  color: #e4e4ee;
  font: 700 13px var(--font-ui);
  cursor: pointer;
}

.labels button[aria-checked='true'] {
  border-color: var(--color-primary);
  color: var(--color-primary);
}

.labels i {
  width: 8px;
  height: 8px;
  border-radius: 50%;
}

.rhythms {
  display: flex;
  align-items: center;
  gap: 12px;
}

.rhythms > div {
  display: flex;
  gap: 6px;
}

.rhythms button {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  cursor: pointer;
}

.rhythms button[aria-checked='true'] {
  border: 2px solid var(--color-primary);
  background: rgb(255 236 68 / 10%);
}

.rhythms svg {
  width: 26px;
  height: 26px;
}

/* The week bars of the rhythm tiles: filled = weeks it plays. */
.rhythms rect {
  fill: none;
  stroke: #6c6c88;
  stroke-width: 1.2;
}

.rhythms rect.air {
  fill: var(--color-primary);
  stroke: var(--color-primary);
}

.rhythms button.free rect {
  stroke-dasharray: 2 2;
}

.rhythm-name {
  color: var(--color-primary);
  font: 700 14px var(--font-ui);
}

.days {
  display: flex;
  gap: 4px;
}

.days button {
  flex: 1;
  min-height: 40px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font: 700 13px var(--font-family);
  cursor: pointer;
}

.days button[aria-pressed='true'] {
  border: 2px solid var(--color-primary);
  background: rgb(255 236 68 / 10%);
  color: var(--color-primary);
}

.clash {
  display: flex;
  gap: 10px;
  padding: 10px 12px;
  border: 1px solid var(--color-warning);
  border-radius: var(--radius-lg);
  background: var(--color-warning-bg);
  color: #fbbf24;
  font-size: var(--font-size-sm);
}

.clash svg {
  flex: none;
}
</style>
