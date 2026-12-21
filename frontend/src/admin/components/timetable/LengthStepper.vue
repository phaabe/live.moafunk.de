<script setup lang="ts">
import { computed } from 'vue';
import { clock } from '../playlists/weekPlan';
import { hoursText } from './plan';
import StepBox from './StepBox.vue';

// Length on Timetable · Premiere and · Playlist time (flow rev 147): the
// small box −, Length over the value, +. With `until` the top step is the
// free time: the box then reads Until over its end.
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
const end = computed(() => props.until && top.value);
const step = (by: number) => (length.value = props.steps[at.value + by]);
</script>

<template>
  <StepBox
    name="Length"
    :label="end ? 'Until' : 'Length'"
    :value="end ? clock(from + length) : hoursText(length)"
    less-label="Shorter"
    more-label="Longer"
    :less-off="disabled || at === 0"
    :more-off="disabled || top"
    @less="step(-1)"
    @more="step(1)"
  />
</template>
