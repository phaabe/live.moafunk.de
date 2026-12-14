<script setup lang="ts">
import { computed } from 'vue';
import { FormInput } from '@shared/components';
import { hhmm, lengthBetween, lengthText, parseHhmm } from '../bookSlot';
import { timeError, type SeriesDraft } from '../seriesDraft';

// Name, Description and rhythm of a Show, for New Show and the Show form.
// The rhythm (flow rev 49, 58): four repeat tiles in a 2×2 grid, a row of day
// buttons, then Time: Start and Length as two spinners in one row, centred.

const draft = defineModel<SeriesDraft>({ required: true });
const props = defineProps<{
  /** Only one part: `about` (Name, Description) or `rhythm`. Default: both. */
  part?: 'about' | 'rhythm';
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
const LENGTHS: readonly [number, string][] = [
  [30, '30 min'],
  [60, '60 min'],
  [90, '90 min'],
  [120, '2 h'],
  [180, '3 h'],
  [240, '4 h'],
  [480, '8 h'],
];
/** Picking a rhythm starts at 12:00 PM · 2 h. */
const DEFAULT_START = 12 * 60;
const DEFAULT_LENGTH = 120;
const DAY = 24 * 60;
const pad = (n: number) => String(n).padStart(2, '0');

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

interface SpinPart {
  label: string;
  text: string;
  now: number;
  up: () => void;
  down: () => void;
  canUp?: boolean;
  canDown?: boolean;
}

// The arrows read the live value, so fast clicks between two renders all count.
const moveStart = (by: number) => setTime(start.value + by, length.value);
function turnMinute(next: (minute: number) => number) {
  const minute = start.value % 60;
  setTime(start.value - minute + next(minute), length.value);
}
function stepLength(longer: boolean) {
  const l = length.value;
  const to = longer ? LENGTHS.find(([m]) => m > l) : [...LENGTHS].reverse().find(([m]) => m < l);
  if (to) setTime(start.value, to[0]);
}

/** HH : MM AM/PM. The hour moves by one hour (11 AM up is 12 PM), the minutes by a quarter. */
const startParts = computed<SpinPart[]>(() => {
  const hour = Math.floor(start.value / 60);
  const minute = start.value % 60;
  const h12 = ((hour + 11) % 12) + 1;
  const flip = () => moveStart(Math.floor(start.value / 60) < 12 ? 720 : -720);
  return [
    {
      label: 'Hour',
      text: pad(h12),
      now: h12,
      up: () => moveStart(60),
      down: () => moveStart(-60),
    },
    {
      label: 'Minutes',
      text: pad(minute),
      now: minute,
      up: () => turnMinute((m) => ((Math.floor(m / 15) + 1) % 4) * 15),
      down: () => turnMinute((m) => ((Math.ceil(m / 15) + 3) % 4) * 15),
    },
    {
      label: 'AM or PM',
      text: hour < 12 ? 'AM' : 'PM',
      now: hour < 12 ? 0 : 1,
      up: flip,
      down: flip,
    },
  ];
});

const lengthPart = computed<SpinPart>(() => {
  const l = length.value;
  return {
    label: 'Length',
    text: LENGTHS.find(([m]) => m === l)?.[1] ?? lengthText(l),
    now: l,
    up: () => stepLength(true),
    down: () => stepLength(false),
    canUp: l < LENGTHS[LENGTHS.length - 1][0],
    canDown: l > LENGTHS[0][0],
  };
});

/** Arrow keys on a focused part, as on a native spinner. */
function onKey(event: KeyboardEvent, part: SpinPart) {
  if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
  event.preventDefault();
  if (event.key === 'ArrowUp') part.up();
  else part.down();
}
</script>

<template>
  <FormInput v-if="showAbout" v-model="draft.name" label="Name" placeholder="Brunchtime" />
  <label v-if="showAbout" class="field">
    <span class="label">Description</span>
    <textarea
      v-model="draft.description"
      class="input"
      rows="3"
      placeholder="Sunday brunch sounds, every week from 12:00."
    ></textarea>
  </label>

  <div v-if="showRhythm" class="rhythm">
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
      <div class="when">
        <div class="spin-field">
          <span class="label">Start</span>
          <div class="spinner">
            <template v-for="(p, i) in startParts" :key="p.label">
              <span v-if="i === 1" class="colon" aria-hidden="true">:</span>
              <div
                class="spin"
                :class="{ period: i === 2 }"
                role="spinbutton"
                tabindex="0"
                :aria-label="p.label"
                :aria-valuenow="p.now"
                :aria-valuetext="p.text"
                @keydown="onKey($event, p)"
              >
                <button type="button" class="arrow" tabindex="-1" aria-hidden="true" @click="p.up">
                  <svg viewBox="0 0 24 24"><path d="m6 15 6-6 6 6" /></svg>
                </button>
                <span class="value">{{ p.text }}</span>
                <button
                  type="button"
                  class="arrow"
                  tabindex="-1"
                  aria-hidden="true"
                  @click="p.down"
                >
                  <svg viewBox="0 0 24 24"><path d="m6 9 6 6 6-6" /></svg>
                </button>
              </div>
            </template>
          </div>
        </div>
        <div class="spin-field">
          <span class="label">Length</span>
          <div class="spinner">
            <div
              class="spin length"
              role="spinbutton"
              tabindex="0"
              aria-label="Length"
              :aria-valuenow="lengthPart.now"
              :aria-valuetext="lengthPart.text"
              @keydown="onKey($event, lengthPart)"
            >
              <button
                type="button"
                class="arrow"
                tabindex="-1"
                aria-hidden="true"
                :disabled="!lengthPart.canUp"
                @click="lengthPart.up"
              >
                <svg viewBox="0 0 24 24"><path d="m6 15 6-6 6 6" /></svg>
              </button>
              <span class="value">{{ lengthPart.text }}</span>
              <button
                type="button"
                class="arrow"
                tabindex="-1"
                aria-hidden="true"
                :disabled="!lengthPart.canDown"
                @click="lengthPart.down"
              >
                <svg viewBox="0 0 24 24"><path d="m6 9 6 6 6-6" /></svg>
              </button>
            </div>
          </div>
        </div>
      </div>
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

.field {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
}

.label {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.input {
  background-color: var(--color-surface-alt);
  border: 1px solid var(--color-border-light);
  border-radius: var(--radius-md);
  color: var(--color-text);
  font-family: var(--font-family);
  padding: var(--spacing-sm) var(--spacing-md);
}

.input:focus {
  outline: none;
  border-color: var(--color-primary);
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

/* ---------- start and length: two spinners in one row, centred, no box ---------- */
.when {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: var(--spacing-md) 48px;
}

.spin-field {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--spacing-xs);
}

.spinner {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.spin {
  display: flex;
  flex-direction: column;
  align-items: center;
  min-width: 2.4ch;
  border-radius: var(--radius-sm);
  outline: none;
}

.spin:focus-visible {
  box-shadow: 0 0 0 2px var(--color-primary);
}

.spin.period {
  margin-left: 8px;
}

.spin.length {
  min-width: 7ch;
}

.value {
  padding: 0 4px;
  font: 700 2.4rem/1.1 var(--font-family);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.colon {
  font: 700 2.4rem/1 var(--font-family);
  color: var(--color-text-muted);
}

.arrow {
  display: flex;
  justify-content: center;
  width: 100%;
  padding: 2px 0;
  border: 0;
  background: transparent;
  color: var(--color-text-muted);
}

.arrow:hover:not(:disabled) {
  color: var(--color-primary);
}

.arrow svg {
  width: 24px;
  height: 24px;
  fill: none;
  stroke: currentColor;
  stroke-width: 2.5;
  stroke-linecap: round;
  stroke-linejoin: round;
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

  /* Keeps Start and Length in one row from 375 px; narrower screens wrap. */
  .when {
    column-gap: 24px;
  }

  .value,
  .colon {
    font-size: 1.9rem;
  }
}

@media (prefers-reduced-motion: reduce) {
  .day {
    transition: none;
  }
}
</style>
