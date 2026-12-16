<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import type { ShowDetail } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import CalendarChoices from './CalendarChoices.vue';

// Add to calendar in the episode heading (flow rev 112–115): a small menu with
// the three ways to add this episode; the episode's hosts also get the link to
// subscribe to all their episodes. A second click, Escape or a click outside closes it.
defineProps<{
  show: ShowDetail;
  /** One of the episode's hosts: the menu also offers All your episodes. */
  subscribe?: boolean;
}>();

const open = ref(false);
const root = ref<HTMLElement | null>(null);
const menu = ref<HTMLElement | null>(null);
/** Moves the menu sideways so it stays on screen wherever the button wraps to. */
const shift = ref(0);

function outside(e: MouseEvent) {
  if (root.value && !root.value.contains(e.target as Node)) open.value = false;
}
function escape(e: KeyboardEvent) {
  if (e.key === 'Escape') open.value = false;
}
function listen(on: boolean) {
  if (on) {
    document.addEventListener('click', outside);
    document.addEventListener('keydown', escape);
  } else {
    document.removeEventListener('click', outside);
    document.removeEventListener('keydown', escape);
  }
}
watch(open, async (on) => {
  listen(on);
  shift.value = 0;
  if (!on) return;
  await nextTick();
  const box = menu.value?.getBoundingClientRect();
  if (!box) return;
  const edge = 8;
  const width = document.documentElement.clientWidth;
  if (box.right > width - edge) shift.value = width - edge - box.right;
  if (box.left + shift.value < edge) shift.value = edge - box.left;
});
onBeforeUnmount(() => listen(false));
</script>

<template>
  <div ref="root" class="add-cal">
    <BaseButton
      variant="secondary"
      size="sm"
      class="add-cal-btn"
      :aria-expanded="open"
      @click="open = !open"
      ><BoardIcon name="calendar-plus" :size="16" />Add to calendar</BaseButton
    >
    <div
      v-if="open"
      ref="menu"
      class="cal-menu"
      :style="shift ? { transform: `translateX(${shift}px)` } : undefined"
    >
      <h2 class="cal-title">This episode</h2>
      <CalendarChoices :show="show" @picked="open = false" />
      <p class="cal-note">A copy: a later change does not reach it.</p>
      <template v-if="subscribe">
        <hr />
        <h2 class="cal-title">All your episodes</h2>
        <p class="cal-note first">Moved and cancelled episodes update by themselves.</p>
        <router-link class="cal-btn" :to="{ path: '/profile', hash: '#calendar' }"
          >Subscribe to all your episodes</router-link
        >
      </template>
    </div>
  </div>
</template>

<style scoped src="./calendar.css"></style>
<style scoped>
.add-cal {
  position: relative;
}

.cal-menu {
  position: absolute;
  z-index: 20;
  top: calc(100% + 6px);
  left: 0;
  width: max-content;
  max-width: min(calc(100vw - 16px), 420px);
  padding: 14px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
  box-shadow: var(--shadow-lg);
}

hr {
  margin: 14px 0;
  border: 0;
  border-top: 1px solid var(--color-border);
}

.cal-note.first {
  margin: 0 0 8px;
}

/* Phones: one line next to the pills (the text column is about 190px wide);
   .add-cal raises it over host.css (.host-page button.base-button). The menu
   hangs from the heading card's edges (EpisodeHeading .ep-head), under the button. */
@media (max-width: 640px) {
  .add-cal .add-cal-btn {
    padding-inline: 12px;
  }

  .add-cal {
    position: static;
  }

  .cal-menu {
    top: auto;
    left: 8px;
    right: 8px;
    width: auto;
    margin-top: 6px;
  }
}
</style>
