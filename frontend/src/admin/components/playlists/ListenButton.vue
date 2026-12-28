<script setup lang="ts">
import BoardIcon from '../BoardIcon.vue';
import { hearing, listen } from './listen';

// Plays one track or jingle in this browser only; a second click stops it.
defineProps<{ track: { id: number; title: string } }>();
</script>

<template>
  <button
    type="button"
    class="listen-button"
    :aria-label="`${hearing === track.id ? 'Stop' : 'Listen to'} ${track.title}`"
    @click="listen(track.id)"
  >
    <BoardIcon :name="hearing === track.id ? 'pause' : 'play'" :size="18" />
  </button>
</template>

<style scoped>
.listen-button {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  padding: 0;
  border: 0;
  background: none;
  color: var(--color-primary);
  cursor: pointer;
}
</style>
