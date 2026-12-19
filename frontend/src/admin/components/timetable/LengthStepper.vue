<script setup lang="ts">
import { computed } from 'vue';
import { clock } from '../playlists/weekPlan';
import { hoursText, spanText } from './plan';

// Length on Timetable · Premiere and · Playlist (flow rev 131): −, the
// length, +, then the times. `until` names the top step by its end.
const props = defineProps<{
  /** The steps in minutes, shortest first. */
  steps: number[];
  /** Start, minutes of the day. */
  from: number;
  until?: boolean;
  disabled?: boolean;
}>();
const length = defineModel<number>({ required: true });

const at = computed(() => Math.max(0, props.steps.indexOf(length.value)));
const top = computed(() => at.value === props.steps.length - 1);
const name = computed(() =>
  props.until && top.value ? `Until ${clock(props.from + length.value)}` : hoursText(length.value)
);
const step = (by: number) => (length.value = props.steps[at.value + by]);
</script>

<template>
  <div class="pl-field">
    <span class="label">Length</span>
    <div class="stepper" role="group" aria-label="Length">
      <button type="button" aria-label="Shorter" :disabled="disabled || at === 0" @click="step(-1)">
        −
      </button>
      <output
        ><b>{{ name }}</b> · {{ spanText(from, length) }}</output
      >
      <button type="button" aria-label="Longer" :disabled="disabled || top" @click="step(1)">
        +
      </button>
    </div>
  </div>
</template>

<style scoped>
.stepper {
  display: flex;
  align-items: center;
  gap: 8px;
}

.stepper button {
  flex: none;
  width: 44px;
  height: 44px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #141430;
  color: #fff;
  font: 700 20px var(--font-ui);
  cursor: pointer;
}

.stepper button:disabled {
  opacity: 0.4;
  cursor: default;
}

output {
  flex: 1;
  color: #c8c8d4;
  font: 14px var(--font-family);
  text-align: center;
}

output b {
  color: #fff;
}
</style>
