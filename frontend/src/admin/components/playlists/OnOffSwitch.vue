<script setup lang="ts">
// An On / Off switch that works at once. `label` names it for screen readers.
defineProps<{ label: string; on: boolean; disabled?: boolean }>();
defineEmits<{ toggle: [] }>();
</script>

<template>
  <button
    type="button"
    role="switch"
    class="on-off"
    :aria-checked="on"
    :aria-label="label"
    :disabled="disabled"
    @click="$emit('toggle')"
  >
    {{ on ? 'On' : 'Off' }}<span class="track"><span class="knob"></span></span>
  </button>
</template>

<style scoped>
.on-off {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 44px;
  padding: 0;
  border: 0;
  background: none;
  color: #c8c8d4;
  font: 700 13px var(--font-family);
  cursor: pointer;
}

.on-off:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.track {
  flex: none;
  box-sizing: border-box;
  width: 46px;
  height: 26px;
  padding: 3px;
  border-radius: 13px;
  background: #3a3a54;
}

.knob {
  display: block;
  width: 20px;
  height: 20px;
  border-radius: 50%;
  background: #c8c8d4;
  transition: transform var(--transition-fast);
}

.on-off[aria-checked='true'] .track {
  background: var(--color-primary);
}

.on-off[aria-checked='true'] .knob {
  background: #000;
  transform: translateX(20px);
}
</style>
