<script setup lang="ts">
import { ref } from 'vue';

// The small Upcoming / Past switch at the top right of the Show page's
// episode card (flow rev 71). The page shows the Schedule card or the Past
// episodes card; each carries this switch in its head.

defineProps<{ modelValue: 'upcoming' | 'past' }>();
const emit = defineEmits<{ 'update:modelValue': [list: 'upcoming' | 'past'] }>();

const LISTS = [
  { id: 'upcoming', label: 'Upcoming' },
  { id: 'past', label: 'Past' },
] as const;

const root = ref<HTMLElement | null>(null);

defineExpose({
  /** The page swaps the card on a switch: this puts the keyboard back on the picked button. */
  focus: () => root.value?.querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus(),
});
</script>

<template>
  <div ref="root" class="list-switch" role="group" aria-label="Episodes">
    <button
      v-for="l in LISTS"
      :key="l.id"
      type="button"
      :class="{ on: modelValue === l.id }"
      :aria-pressed="modelValue === l.id"
      @click="emit('update:modelValue', l.id)"
    >
      {{ l.label }}
    </button>
  </div>
</template>

<style scoped>
.list-switch {
  display: inline-flex;
  flex: none;
  gap: 2px;
  padding: 2px;
  border: 1px solid #2a2a42;
  border-radius: 8px;
  background: #06060f;
}

button {
  min-height: 30px;
  padding: 0 12px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: #b0b0c4;
  font: 700 11px var(--font-family);
  letter-spacing: 0.1em;
  text-transform: uppercase;
  cursor: pointer;
}

button:hover {
  color: #fff;
}

button.on {
  background: #2a2a42;
  color: #fff;
}

button:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}
</style>
