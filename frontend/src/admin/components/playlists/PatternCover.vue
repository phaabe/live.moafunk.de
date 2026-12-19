<script setup lang="ts">
import { computed } from 'vue';
import { COLS, ROWS, coverOf, coverPaths, nameSeed } from './cover';

// The cover of a playlist: a pattern made from its id (see cover.ts), so
// there is nothing to upload, a rename keeps it and it is the same on every
// page. The name is only for a playlist the page knows by name alone. The
// pattern fills any box; set the size from outside.
const props = defineProps<{ id?: number | null; name: string }>();

const cover = computed(() => coverOf(props.id ?? nameSeed(props.name)));
const paths = computed(() => coverPaths(cover.value));
/** Arcs and lines are drawn, triangles and dots filled. */
const stroked = computed(() => ['arcs', 'lines'].includes(cover.value.motif));
</script>

<template>
  <svg
    class="pattern-cover"
    :viewBox="`0 0 ${COLS} ${ROWS}`"
    preserveAspectRatio="xMidYMid slice"
    aria-hidden="true"
    focusable="false"
  >
    <rect :width="COLS" :height="ROWS" :fill="cover.colors[0]" />
    <path
      v-for="(d, i) in [paths.main, paths.accent]"
      :key="i"
      :d="d"
      :fill="stroked ? 'none' : cover.colors[i + 1]"
      :stroke="stroked ? cover.colors[i + 1] : 'none'"
      :stroke-width="cover.motif === 'arcs' ? 0.16 : 0.2"
      stroke-linecap="round"
    />
  </svg>
</template>

<style scoped>
.pattern-cover {
  flex: none;
  display: block;
}
</style>
