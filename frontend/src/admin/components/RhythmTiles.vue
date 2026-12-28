<script setup lang="ts">
import { computed } from 'vue';

// The rhythm tiles of the show form (flow rev 49, 58): a 2×2 grid, each tile
// with an icon of four week rows that fills the weeks it airs. Also in the
// playlist popups (flow rev 123). `every`: 0 = no fixed rhythm, else every
// n-th week.

export type Every = 0 | 1 | 2 | 4;

const every = defineModel<Every>({ required: true });
const props = defineProps<{
  /** Only these tiles, e.g. [2, 4]; default all four. */
  only?: Every[];
  /** The group's name for screen readers. */
  label?: string;
}>();

const TILES: { every: Every; label: string }[] = [
  { every: 0, label: 'No fixed rhythm' },
  { every: 4, label: 'Every 4 weeks' },
  { every: 2, label: 'Every 2 weeks' },
  { every: 1, label: 'Every week' },
];
// `only` also sets the order.
const tiles = computed(() =>
  props.only ? props.only.flatMap((e) => TILES.filter((t) => t.every === e)) : TILES
);
</script>

<template>
  <div class="repeats" role="group" :aria-label="label ?? 'Repeats'">
    <button
      v-for="t in tiles"
      :key="t.every"
      type="button"
      class="tile"
      :class="{ on: every === t.every, free: !t.every }"
      :aria-pressed="every === t.every"
      @click="every = t.every"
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
            :class="{ air: t.every && (w - 1) % t.every === 0 }"
          />
        </svg>
      </span>
      <span class="tile-label">{{ t.label }}</span>
    </button>
  </div>
</template>

<style scoped>
button {
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font-family: var(--font-family);
  cursor: pointer;
}

.tile.on {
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

@media (max-width: 480px) {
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
</style>
