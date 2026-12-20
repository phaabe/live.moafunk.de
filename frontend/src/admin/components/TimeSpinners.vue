<script lang="ts">
/** Length steps in minutes and their names (also Book Slot's bottom bar). */
export const LENGTHS: readonly [number, string][] = [
  [30, '30 min'],
  [60, '60 min'],
  [90, '90 min'],
  [120, '2 h'],
  [180, '3 h'],
  [240, '4 h'],
  [480, '8 h'],
];
</script>

<script setup lang="ts">
import { computed, watch } from 'vue';
import { lengthText } from '../bookSlot';

// Start and Length as two spinners without a box (flow rev 54, 58), for New
// Show, the Show form and Book Slot. Start reads HH : MM AM/PM: the hour
// moves by one hour (11 AM up is 12 PM), the minutes by a quarter. Length
// steps through LENGTHS. Both are minutes; a start wraps within the day.

const props = defineProps<{
  start: number;
  length: number;
  /** Start above Length, left-aligned (Book Slot's Calendar), not side by side. */
  stacked?: boolean;
  /** Length goes on to 12 h and 24 h (playlists). */
  long?: boolean;
  /** Only Start (Book Slot's Calendar: Length is in its bottom bar). */
  noLength?: boolean;
}>();
const emit = defineEmits<{ change: [start: number, length: number] }>();

const lengths = computed(() =>
  props.long ? [...LENGTHS, [720, '12 h'] as const, [1440, '24 h'] as const] : LENGTHS
);
const DAY = 24 * 60;
const pad = (n: number) => String(n).padStart(2, '0');

// The arrows read the latest value, so fast clicks between two renders all count.
let cur = { start: props.start, length: props.length };
watch(
  () => [props.start, props.length] as const,
  ([start, length]) => (cur = { start, length })
);
function set(start: number, length: number) {
  cur = { start: ((start % DAY) + DAY) % DAY, length };
  emit('change', cur.start, cur.length);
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

const moveStart = (by: number) => set(cur.start + by, cur.length);
function turnMinute(next: (minute: number) => number) {
  const minute = cur.start % 60;
  set(cur.start - minute + next(minute), cur.length);
}
function stepLength(longer: boolean) {
  const l = cur.length;
  const list = lengths.value;
  const to = longer ? list.find(([m]) => m > l) : [...list].reverse().find(([m]) => m < l);
  if (to) set(cur.start, to[0]);
}

const startParts = computed<SpinPart[]>(() => {
  const hour = Math.floor(props.start / 60);
  const minute = props.start % 60;
  const h12 = ((hour + 11) % 12) + 1;
  const flip = () => moveStart(Math.floor(cur.start / 60) < 12 ? 720 : -720);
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
  const l = props.length;
  const list = lengths.value;
  return {
    label: 'Length',
    text: list.find(([m]) => m === l)?.[1] ?? lengthText(l),
    now: l,
    up: () => stepLength(true),
    down: () => stepLength(false),
    canUp: l < list[list.length - 1][0],
    canDown: l > list[0][0],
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
  <div class="when" :class="{ stacked }">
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
            <button type="button" class="arrow" tabindex="-1" aria-hidden="true" @click="p.down">
              <svg viewBox="0 0 24 24"><path d="m6 9 6 6 6-6" /></svg>
            </button>
          </div>
        </template>
      </div>
    </div>
    <div v-if="!noLength" class="spin-field">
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

<style scoped>
/* Two spinners in one row, centred, no box. */
.when {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: var(--spacing-md) 48px;
}

.when.stacked {
  flex-direction: column;
  justify-content: flex-start;
  gap: var(--spacing-lg);
}

.spin-field {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--spacing-xs);
}

.stacked .spin-field {
  align-items: flex-start;
}

.label {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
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
  border-radius: var(--radius-md);
  background: transparent;
  color: var(--color-text-muted);
  font-family: var(--font-family);
  cursor: pointer;
}

.arrow:hover:not(:disabled) {
  color: var(--color-primary);
}

.arrow:disabled {
  opacity: 0.35;
  cursor: default;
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

/* Keeps Start and Length in one row from 375 px; narrower screens wrap. */
@media (max-width: 480px) {
  .when {
    column-gap: 24px;
  }

  .value,
  .colon {
    font-size: 1.9rem;
  }
}
</style>
