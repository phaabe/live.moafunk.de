<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { WAVE_PER_SECOND, waveColumns, type ShowWave } from './onAir';

// The show's waveform in the status bar: one 1 px column per pixel, the peak
// dim outside, the loudness bright inside, red where the sent audio clipped.
// It spans the time since going live; the first minute grows in from the left.

const props = defineProps<{ wave: ShowWave }>();

const MIN_SLOTS = 60 * WAVE_PER_SECOND;
const COLORS = {
  peak: '#55556e',
  loud: '#c8c8dc',
  clipPeak: '#ff5a4f',
  clipLoud: '#ffb3a8',
};

const canvas = ref<HTMLCanvasElement | null>(null);
let frame = 0;
let observer: ResizeObserver | null = null;

function draw() {
  frame = 0;
  const el = canvas.value;
  const g = el?.getContext('2d');
  if (!el || !g) return;
  const ratio = window.devicePixelRatio || 1;
  const w = el.clientWidth;
  const h = el.clientHeight;
  if (el.width !== Math.round(w * ratio) || el.height !== Math.round(h * ratio)) {
    el.width = Math.round(w * ratio);
    el.height = Math.round(h * ratio);
  }
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.clearRect(0, 0, w, h);
  const span = Math.max(MIN_SLOTS, props.wave.peak.length);
  const mid = h / 2;
  waveColumns(props.wave, Math.floor(w), span).forEach((c, x) => {
    if (!c) return;
    const ph = Math.max(1, c.peak * h);
    g.fillStyle = c.clip ? COLORS.clipPeak : COLORS.peak;
    g.fillRect(x, mid - ph / 2, 1, ph);
    const lh = Math.max(1, c.loud * h);
    g.fillStyle = c.clip ? COLORS.clipLoud : COLORS.loud;
    g.fillRect(x, mid - lh / 2, 1, lh);
  });
}

function schedule() {
  if (!frame) frame = requestAnimationFrame(draw);
}

// A new object each tenth (same arrays): not deep, 72 000 values for 2 h.
watch(() => props.wave, schedule);

onMounted(() => {
  schedule();
  if (typeof ResizeObserver !== 'undefined' && canvas.value) {
    observer = new ResizeObserver(schedule);
    observer.observe(canvas.value);
  }
});

onBeforeUnmount(() => {
  cancelAnimationFrame(frame);
  observer?.disconnect();
});
</script>

<template>
  <canvas ref="canvas" class="show-wave" aria-hidden="true"></canvas>
</template>

<style scoped>
.show-wave {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
</style>
