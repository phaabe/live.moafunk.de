<script setup lang="ts">
import { computed } from 'vue';
import { FormInput } from '@shared/components';
import { hhmm, lengthBetween, parseHhmm } from '../bookSlot';
import { timeError, type SeriesDraft } from '../seriesDraft';
import RhythmTiles, { type Every } from './RhythmTiles.vue';
import TimeSpinners from './TimeSpinners.vue';

// Name and rhythm of a Show, for New Show and the Show form.
// The rhythm (flow rev 49, 58): four repeat tiles in a 2×2 grid, a row of day
// buttons, then Time: Start and Length as two spinners in one row, centred.

const draft = defineModel<SeriesDraft>({ required: true });
const props = defineProps<{
  /** Only one part: `about` (Name) or `rhythm`. Default: both. */
  part?: 'about' | 'rhythm';
  /** Shown at Name, e.g. after a click on the grey button. */
  nameError?: string;
}>();
const showAbout = computed(() => props.part !== 'rhythm');
const showRhythm = computed(() => props.part !== 'about');

/** The repeat rule of each tile: the show airs every n-th week. */
type Rule = SeriesDraft['repeatRule'];
const RULES: Record<Every, Rule> = { 0: 'none', 4: 'fourweekly', 2: 'biweekly', 1: 'weekly' };
const EVERY: Record<Rule, Every> = { none: 0, fourweekly: 4, biweekly: 2, weekly: 1 };
const every = computed<Every>({
  get: () => EVERY[draft.value.repeatRule],
  set: (e) => pickRepeat(RULES[e]),
});
const DAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
/** Picking a rhythm starts at 12:00 PM · 2 h. */
const DEFAULT_START = 12 * 60;
const DEFAULT_LENGTH = 120;
const DAY = 24 * 60;

const fixedRhythm = computed(() => draft.value.repeatRule !== 'none');
const error = computed(() => timeError(draft.value));

// The draft keeps start and end ("HH:MM"); the spinners show start and length.
const start = computed(() => parseHhmm(draft.value.startTime) ?? DEFAULT_START);
const length = computed(() => {
  const s = parseHhmm(draft.value.startTime);
  const e = parseHhmm(draft.value.endTime);
  return s === null || e === null ? DEFAULT_LENGTH : lengthBetween(s, e);
});

function setTime(startMinute: number, minutes: number) {
  const m = ((startMinute % DAY) + DAY) % DAY;
  draft.value.startTime = hhmm(m);
  draft.value.endTime = hhmm(m + minutes);
}

function pickRepeat(value: Rule) {
  draft.value.repeatRule = value;
  if (value !== 'none' && parseHhmm(draft.value.startTime) === null) {
    setTime(DEFAULT_START, DEFAULT_LENGTH);
  }
}
</script>

<template>
  <FormInput
    v-if="showAbout"
    v-model="draft.name"
    label="Name"
    placeholder="Brunchtime"
    :error="nameError"
  />

  <div v-if="showRhythm" data-tour="rhythm" class="rhythm">
    <h2 class="section-title">Rhythm</h2>
    <RhythmTiles v-model="every" />

    <template v-if="fixedRhythm">
      <h2 class="part-title">Day</h2>
      <div class="days" role="group" aria-label="Day">
        <button
          v-for="(day, i) in DAYS"
          :key="day"
          type="button"
          class="day"
          :class="{ on: draft.weekday === i + 1 }"
          :aria-pressed="draft.weekday === i + 1"
          :aria-label="day"
          @click="draft.weekday = i + 1"
        >
          {{ draft.weekday === i + 1 ? day : day.slice(0, 2) }}
        </button>
      </div>

      <h2 class="part-title">Time</h2>
      <TimeSpinners :start="start" :length="length" @change="setTime" />
    </template>
    <p v-if="error" class="field-error">{{ error }}</p>
  </div>
</template>

<style scoped>
.section-title {
  font-size: var(--font-size-lg);
  margin: var(--spacing-md) 0 0;
}

/* Day and Time: with the gap of .rhythm, 24 px between the parts and 8 px
   from a heading to its row. */
.part-title {
  margin: var(--spacing-md) 0 0;
  font: 600 var(--font-size-xs) var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--color-text-muted);
}

.rhythm {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-sm);
  min-width: 0;
}

button {
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font-family: var(--font-family);
  cursor: pointer;
}

button:disabled {
  opacity: 0.35;
  cursor: default;
}

.day.on {
  border-color: var(--color-primary);
  background: rgb(255 236 68 / 10%);
  color: var(--color-primary);
}

/* ---------- days: the picked one is wider and bigger ---------- */
.days {
  display: flex;
  align-items: center;
  gap: 6px;
}

.day {
  /* Never narrower than the label; the space left goes 1 : 3 to the picked day. */
  flex: 1 0 auto;
  min-height: 52px;
  padding: 0 4px;
  font-size: 0.95rem;
  font-weight: 700;
  white-space: nowrap;
  transition:
    flex-grow 0.15s,
    min-height 0.15s;
}

.day.on {
  flex: 3 0 auto;
  min-height: 68px;
  padding: 0 12px;
  border-width: 2px;
  font-size: 1.2rem;
}

.field-error {
  color: var(--color-error);
  font-size: var(--font-size-sm);
  margin: 0;
}

/* Phones: "Wednesday" and six short days fit in one row from 375 px; a
   narrower screen scrolls the row. */
@media (max-width: 480px) {
  .days {
    gap: 4px;
    overflow-x: auto;
  }

  .day {
    padding: 0 2px;
  }

  .day.on {
    padding: 0 8px;
    font-size: 1rem;
  }
}

@media (prefers-reduced-motion: reduce) {
  .day {
    transition: none;
  }
}
</style>
