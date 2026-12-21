<script setup lang="ts">
// A small − value + box, as high as a button, its name small over the value
// (flow rev 147: Time and Length on Timetable · Playlist time, Length on
// Timetable · Premiere).
defineProps<{
  /** The group's name for screen readers, e.g. Length. */
  name: string;
  /** The name over the value; it can differ from `name` ("Until"). */
  label: string;
  value: string;
  lessLabel: string;
  moreLabel: string;
  lessOff?: boolean;
  moreOff?: boolean;
}>();
const emit = defineEmits<{ less: []; more: [] }>();
</script>

<template>
  <div class="step-box" role="group" :aria-label="name">
    <button type="button" :aria-label="lessLabel" :disabled="lessOff" @click="emit('less')">
      −
    </button>
    <output aria-live="polite"
      ><span class="label">{{ label }}</span
      ><b>{{ value }}</b></output
    >
    <button type="button" :aria-label="moreLabel" :disabled="moreOff" @click="emit('more')">
      +
    </button>
  </div>
</template>

<style scoped>
.step-box {
  display: flex;
  align-items: center;
  min-width: 0;
  height: 44px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #141430;
}

.step-box button {
  flex: none;
  width: 44px;
  height: 100%;
  border: 0;
  background: none;
  color: #fff;
  font: 700 20px var(--font-ui);
  cursor: pointer;
}

.step-box button:hover:not(:disabled) {
  color: var(--color-primary);
}

.step-box button:disabled {
  cursor: not-allowed;
  opacity: 0.4;
}

output {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  min-width: 0;
  line-height: 1.15;
}

.label {
  color: #a8a8bc;
  font: 700 10px var(--font-family);
  letter-spacing: 0.12em;
  text-transform: uppercase;
}

b {
  max-width: 100%;
  overflow: hidden;
  color: #fff;
  font: 700 16px var(--font-family);
  white-space: nowrap;
  text-overflow: ellipsis;
}
</style>
