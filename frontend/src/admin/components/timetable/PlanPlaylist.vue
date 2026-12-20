<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import type { Playlist, PlaylistSlot } from '../../api';
import { episodeDay } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import PatternCover from '../playlists/PatternCover.vue';
import type { SlotSave } from '../playlists/SlotDialog.vue';
import { variantColor } from '../playlists/variants';
import {
  addDays,
  clock,
  lengthText,
  mondayOf,
  nextDate,
  takenBy,
  DAYS,
} from '../playlists/weekPlan';
import LengthStepper from './LengthStepper.vue';
import { firstLength, lengths, spanText, type Draft, type PlanHour } from './plan';

// Flow screen `schedule-playlist` (rev 131, draft L1a): Length up to the free
// time ("Until 00:00"), the playlists as covers 2 per row, What plays (all
// tracks, one variant or a random one), Repeat as the four rhythm icons with
// the name next to them (No rhythm by default: only this day). A new time
// repeats this day and time only and starts when the current track ends; more
// days and Start are set on the playlist page. With `edit` the form starts
// with that time and keeps its days, its Start and a set of variants; Day
// and Start move it (rev 134), and the draft keeps it in step with the week.
// A new time has a draft too: a drag in the week moves and sizes it.
const props = defineProps<{
  hour: PlanHour;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** Berlin now, for the first date of every 2 or 4 weeks. */
  now: { date: string; minute: number };
  busy: boolean;
  readOnly: string | null;
  edit?: PlaylistSlot | null;
  /** A new time starts with the draft's length: it was set in the week. */
  keep?: boolean;
}>();
const emit = defineEmits<{
  cancel: [];
  length: [minutes: number];
  save: [slot: SlotSave];
  bad: [bad: boolean];
}>();
/** Edit mode: where the time will be; the page draws it in the week and drags it. */
const draft = defineModel<Draft | null>('draft', { default: null });

const edit = props.edit;
const own = ref(0);
const length = computed({
  get: () => draft.value?.length ?? own.value,
  set: (l) => (draft.value ? (draft.value = { ...draft.value, length: l }) : (own.value = l)),
});
const steps = computed(() => {
  const s = lengths(props.hour.until - props.hour.from, true);
  return length.value && !s.includes(length.value) ? [...s, length.value].sort((a, b) => a - b) : s;
});
if (!edit && !props.keep) length.value = firstLength(steps.value);
watch(length, (l) => emit('length', l), { immediate: true });

/** The clicked day moves; the time's other days stay (1 = Monday). */
const clickedDay = props.hour.day + 1;
const moveTo = (day: number, from: number) => {
  if (draft.value) draft.value = { ...draft.value, start: day * 1440 + from };
};
const QUARTERS = Array.from({ length: 96 }, (_, i) => i * 15);

const playlistId = ref(edit?.playlist_id ?? props.playlists[0]?.id);
const playlist = computed(() => props.playlists.find((p) => p.id === playlistId.value));
/** Variants together (set on the playlist page): kept until another choice. */
const kept = edit?.target === 'variants' && edit.variant_ids.length > 1 ? edit.variant_ids : null;
/** 'all', 'random', 'kept' or a variant id. */
const plays = ref<'all' | 'random' | 'kept' | number>(
  !edit || edit.target === 'all'
    ? 'all'
    : edit.target === 'random'
      ? 'random'
      : kept
        ? 'kept'
        : edit.variant_ids[0]
);
watch(playlistId, () => (plays.value = 'all'));
const variants = computed(() => playlist.value?.variants ?? []);
const keptName = computed(() =>
  kept && playlistId.value === edit?.playlist_id
    ? variants.value
        .filter((v) => kept.includes(v.id))
        .map((v) => v.name)
        .join(' + ')
    : ''
);

const RHYTHMS = [
  { every: 0, name: 'No rhythm' },
  { every: 1, name: '1 week' },
  { every: 2, name: '2 weeks' },
  { every: 4, name: '4 weeks' },
] as const;
const every = ref<0 | 1 | 2 | 4>(edit?.every ?? 0);
const rhythmName = computed(() => RHYTHMS.find((r) => r.every === every.value)!.name);
const day = computed(() => props.hour.day + 1);

const slot = computed<SlotSave>(() => {
  // A rhythm starts from the clicked date when it is still ahead, else from now.
  const after = props.hour.date > props.now.date ? { date: props.hour.date, minute: 0 } : props.now;
  return {
    ...(edit ? { id: edit.id } : {}),
    playlist_id: playlistId.value!,
    days: edit
      ? [...new Set(edit.days.map((d) => (d === clickedDay ? day.value : d)))]
      : [day.value],
    start: clock(props.hour.from),
    end: clock(props.hour.from + length.value),
    every: every.value,
    week:
      every.value === 1
        ? null
        : edit && every.value === edit.every
          ? edit.week
          : mondayOf(
              every.value === 0 ? props.hour.date : nextDate(day.value, props.hour.from, after)
            ),
    cut: edit?.cut ?? false,
    target: plays.value === 'all' ? 'all' : plays.value === 'random' ? 'random' : 'variants',
    variant_ids:
      plays.value === 'all'
        ? []
        : plays.value === 'random'
          ? variants.value.map((v) => v.id)
          : plays.value === 'kept'
            ? kept!
            : [plays.value],
  };
});
const clash = computed(() => {
  const taken = takenBy(slot.value, props.slots);
  if (!taken) return null;
  const name = props.playlists.find((p) => p.id === taken.slot.playlist_id)?.name;
  return `${taken.when} is taken by ${name}. Only one playlist can play at a time.`;
});
const ready = computed(() => !!playlist.value && !clash.value && !props.busy);
watch(clash, (c) => emit('bad', !!c), { immediate: true });
</script>

<template>
  <div :class="['plan-form', { ro: readOnly }]">
    <div v-if="edit" class="when-fields">
      <label class="pl-field">
        <span class="label">Day</span>
        <select
          class="input"
          :value="hour.day"
          @change="moveTo(Number(($event.target as HTMLSelectElement).value), hour.from)"
        >
          <option v-for="(d, i) in DAYS" :key="d" :value="i">
            {{ every ? d : episodeDay(addDays(hour.date, i - hour.day)) }}
          </option>
        </select>
      </label>
      <label class="pl-field">
        <span class="label">Start</span>
        <select
          class="input"
          :value="hour.from"
          @change="moveTo(hour.day, Number(($event.target as HTMLSelectElement).value))"
        >
          <option v-for="q in QUARTERS" :key="q" :value="q">{{ clock(q) }}</option>
          <option v-if="hour.from % 15" :value="hour.from">{{ clock(hour.from) }}</option>
        </select>
      </label>
    </div>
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
          v-if="keptName"
          type="button"
          role="radio"
          :aria-checked="plays === 'kept'"
          @click="plays = 'kept'"
        >
          {{ keptName }}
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
    <div class="bar">
      <p v-if="clash" class="clash" role="alert">
        <BoardIcon name="warn" /><span>{{ clash }}</span>
      </p>
      <p v-if="readOnly" class="pl-text">{{ readOnly }}</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
        <BaseButton v-if="!readOnly" :disabled="!ready" @click="emit('save', slot)"
          >{{ edit ? `Save · ${DAYS[hour.day]}` : 'Add ·' }}
          {{ spanText(hour.from, length) }}</BaseButton
        >
      </div>
    </div>
  </div>
</template>

<style scoped src="./planForm.css"></style>

<style scoped>
/* Day and Start side by side. */
.when-fields {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

/* Covers stay small: the list scrolls under What plays and Repeat. */
.covers {
  min-height: 96px;
}

.labels {
  display: flex;
  flex: none;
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
