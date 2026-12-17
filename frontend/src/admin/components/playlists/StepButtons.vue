<script setup lang="ts">
import BoardIcon from '../BoardIcon.vue';

// − value + for a number in steps. The slot shows the value.
const props = defineProps<{
  value: number;
  min: number;
  max: number;
  step: number;
  /** Names of the two buttons for screen readers. */
  less: string;
  more: string;
  disabled?: boolean;
}>();
const emit = defineEmits<{ change: [value: number] }>();

const by = (sign: number) =>
  emit('change', Math.min(props.max, Math.max(props.min, props.value + sign * props.step)));
</script>

<template>
  <span class="steps">
    <button type="button" :aria-label="less" :disabled="disabled || value <= min" @click="by(-1)">
      <BoardIcon name="minus" :size="16" />
    </button>
    <span class="value" aria-live="polite"><slot /></span>
    <button type="button" :aria-label="more" :disabled="disabled || value >= max" @click="by(1)">
      <BoardIcon name="plus" :size="16" />
    </button>
  </span>
</template>

<style scoped>
.steps {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.value {
  min-width: 40px;
  color: #fff;
  font: 700 16px var(--font-family);
  text-align: center;
}

button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  padding: 0;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: #eee;
  cursor: pointer;
}

button:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}
</style>
