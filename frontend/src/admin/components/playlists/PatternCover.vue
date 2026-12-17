<script setup lang="ts">
import { computed } from 'vue';

// The cover of a playlist: a pattern made from its name, so there is nothing
// to upload and it is the same on every page. Set the size from outside.
const props = defineProps<{ name: string }>();

const SHADES = [
  ['#5b3fc4', '#2a1d63', '#8f79e6'],
  ['#463790', '#1d1548', '#6f56cf'],
  ['#6f56cf', '#31256d', '#a796ea'],
];

const background = computed(() => {
  let hash = 7;
  for (const c of props.name) hash = (hash * 31 + c.codePointAt(0)!) >>> 0;
  const [a, b, light] = SHADES[Math.floor(hash / 5) % SHADES.length];
  return [
    `repeating-linear-gradient(135deg, ${a} 0 18px, ${b} 18px 36px)`,
    `repeating-linear-gradient(90deg, ${a} 0 14px, ${b} 14px 28px)`,
    `repeating-radial-gradient(circle at 30% 110%, ${light} 0 10px, ${a} 10px 26px)`,
    `radial-gradient(circle, ${light} 0 5px, transparent 6px) 0 0 / 24px 24px, ${b}`,
    `repeating-conic-gradient(${a} 0 25%, ${b} 0 50%) 0 0 / 40px 40px`,
  ][hash % 5];
});
</script>

<template>
  <span class="pattern-cover" :style="{ background }" aria-hidden="true"></span>
</template>

<style scoped>
.pattern-cover {
  flex: none;
  display: block;
}
</style>
