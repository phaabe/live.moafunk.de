<script setup lang="ts">
import { computed } from 'vue';
import { FormInput } from '@shared/components';
import { hhmm, lengthBetween, parseHhmm } from '../bookSlot';
import { timeError, type SeriesDraft } from '../seriesDraft';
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

/** `every`: the show airs every n-th week; the icon fills those of four week rows. */
const REPEATS = [
  { value: 'none', label: 'No fixed rhythm', every: 0 },
  { value: 'fourweekly', label: 'Every 4 weeks', every: 4 },
  { value: 'biweekly', label: 'Every 2 weeks', every: 2 },
  { value: 'weekly', label: 'Every week', every: 1 },
] as const;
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

function pickRepeat(value: SeriesDraft['repeatRule']) {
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
    <div class="repeats" role="group" aria-label="Repeats">
      <button
        v-for="r in REPEATS"
        :key="r.value"
        type="button"
        class="tile"
        :class="{ on: draft.repeatRule === r.value, free: !r.every }"
        :aria-pressed="draft.repeatRule === r.value"
        @click="pickRepeat(r.value)"
      >
        <span class="icon" aria-hidden="true">
          <svg viewBox="0 0 28 28">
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
        </span>
        <span class="tile-label">{{ r.label }}</span>
      </button>
    </div>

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

.tile.on,
.day.on {
  border-color: var(--color-primary);
  background: rgb(255 236 68 / 10%);
  color: var(--color-primary);
}

/* ---------- repeat tiles: 2×2, icon left of the label ---------- */
.repeats {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--spacing-sm);
}

.tile {
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 76px;
  padding: 14px;
  border-radius: var(--radius-lg);
  font-size: 1rem;
  font-weight: 700;
  text-align: left;
}

.icon {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 48px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
}

.tile.on .icon {
  border-color: var(--color-primary);
  background: rgb(255 236 68 / 14%);
}

.icon svg {
  width: 28px;
  height: 28px;
}

.icon rect {
  fill: currentColor;
  opacity: 0.22;
}

.icon rect.air {
  opacity: 1;
}

.free .icon rect {
  fill: none;
  stroke: currentColor;
  stroke-width: 1.5;
  stroke-dasharray: 3 2;
  opacity: 0.9;
}

.tile-label {
  min-width: 0;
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

  .tile {
    gap: 10px;
    padding: 10px;
  }

  .icon {
    width: 36px;
    height: 36px;
  }

  .icon svg {
    width: 22px;
    height: 22px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .day {
    transition: none;
  }
}
</style>
