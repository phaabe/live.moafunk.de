<script setup lang="ts">
import { computed, useId } from 'vue';

// Input gain fader of the Studio and On Air (50..400 %), on a log scale:
// 100 % sits in the middle with a mark, the steps are fine below it and grow
// above it. Reset sets it back to 100 %.

const props = withDefaults(
  defineProps<{
    /** The gain, 0.5..4 (1 = as it comes in). */
    modelValue: number;
    /** The value only: no fader, no Reset. */
    readOnly?: boolean;
  }>(),
  { readOnly: false }
);
const emit = defineEmits<{ 'update:modelValue': [gain: number] }>();

const id = useId();
const pct = computed(() => Math.round(props.modelValue * 100));

// Fader position −100..100: 0.5 at the left end, 1 in the middle, 4 at the right end.
const position = computed(() => {
  const octaves = Math.log2(Math.min(4, Math.max(0.5, props.modelValue)));
  return Math.round(octaves < 0 ? octaves * 100 : octaves * 50);
});
function onInput(event: Event) {
  const p = Number((event.target as HTMLInputElement).value);
  emit('update:modelValue', 2 ** (p < 0 ? p / 100 : p / 50));
}
</script>

<template>
  <div class="gain-fader">
    <div class="head">
      <label :for="readOnly ? undefined : id" class="label">Input gain</label>
      <span class="value">{{ pct }} %</span>
      <button v-if="!readOnly" type="button" class="reset" @click="emit('update:modelValue', 1)">
        Reset
      </button>
    </div>
    <div v-if="!readOnly" class="track">
      <span class="mid" aria-hidden="true"></span>
      <input
        :id="id"
        type="range"
        min="-100"
        max="100"
        step="1"
        :value="position"
        :aria-valuetext="`${pct} %`"
        @input="onInput"
      />
    </div>
  </div>
</template>

<style scoped>
.gain-fader {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.label {
  margin-right: auto;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.value {
  font: 700 13px var(--font-family);
}

.reset {
  padding: 2px 8px;
  border: 1px solid color-mix(in srgb, currentColor 40%, transparent);
  border-radius: var(--radius-md);
  background: transparent;
  color: inherit;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.06em;
  text-transform: uppercase;
  cursor: pointer;
}

.track {
  position: relative;
}

/* The 100 % mark: the thumb's centre sits on it at 100 %. */
.mid {
  position: absolute;
  top: 50%;
  left: 50%;
  width: 2px;
  height: 18px;
  border-radius: 1px;
  background: currentColor;
  opacity: 0.5;
  transform: translate(-50%, -50%);
  pointer-events: none;
}

.track input {
  position: relative;
  display: block;
  width: 100%;
  height: 28px;
  margin: 0;
  accent-color: var(--color-primary);
}
</style>
