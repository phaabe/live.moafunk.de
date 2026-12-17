<script setup lang="ts">
import { computed } from 'vue';
import type { PlaylistsInfo } from '../../api';
import { episodeDay } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import { blockStart, slotLabel } from './variants';
import { blockTime, clock, mondayOf, weekBlocks, type Block } from './weekPlan';

// Today from 00 to 24: which playlist plays when, with a line at now. Booked
// shows are on the week plan; here it is only about the playlists.
const props = defineProps<{ info: PlaylistsInfo; berlin: { date: string; minute: number } }>();

const DAY = 24 * 60;
const minute = computed(() => props.berlin.minute % DAY);
const blocks = computed(
  () =>
    weekBlocks(mondayOf(props.berlin.date), props.info.slots, [])[
      Math.floor(props.berlin.minute / DAY)
    ]
);
const nameOf = (b: Block) => {
  const p = props.info.playlists.find((x) => (b.slot ? x.id === b.slot.playlist_id : x.standard));
  if (b.slot) return slotLabel(b.slot, p, blockStart(b, mondayOf(props.berlin.date)));
  return p?.name ?? 'Off air';
};
const isNow = (b: Block) => b.from <= minute.value && minute.value < b.to;
const share = (m: number) => `${(m / DAY) * 100}%`;

/** The hours under the bar; one too close to the last is left out. */
const marks = computed(() => {
  const all = [0, ...blocks.value.map((b) => b.to)];
  const out: number[] = [];
  for (const m of all) if (!out.length || m - out[out.length - 1] >= 60) out.push(m);
  if (out[out.length - 1] !== DAY) out[out.length - 1] = DAY;
  return out.map((m) => ({
    at: m,
    text: m === DAY ? '24' : m % 60 ? clock(m) : clock(m).slice(0, 2),
  }));
});
</script>

<template>
  <div class="today" data-tour="pl-today">
    <div class="today-head">
      <span class="pl-label">Today · {{ episodeDay(berlin.date) }} · now {{ clock(minute) }}</span>
      <router-link :to="{ name: 'playlist-week' }" class="pl-link"
        ><span>Week plan</span><BoardIcon name="chevron" :size="14"
      /></router-link>
    </div>
    <div class="bar">
      <span
        v-for="b in blocks"
        :key="b.from"
        :class="['part', b.kind, { now: b.kind === 'plan' && isNow(b), short: b.to - b.from < 90 }]"
        :style="{ left: share(b.from), width: share(b.to - b.from) }"
        :title="`${nameOf(b)} ${blockTime(b)}`"
        ><span>{{ nameOf(b) }}</span></span
      >
      <span class="line" :style="{ left: share(minute) }" aria-hidden="true"></span>
    </div>
    <div class="marks" aria-hidden="true">
      <span v-for="m in marks" :key="m.at" :style="{ left: share(m.at) }">{{ m.text }}</span>
    </div>
  </div>
</template>

<style scoped>
.today {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 14px 20px 12px;
  border-top: 1px solid #2a2350;
}

.today-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 4px 16px;
}

.bar {
  position: relative;
  height: 34px;
}

.part {
  position: absolute;
  top: 0;
  height: 100%;
  padding: 0 1px;
}

.part > span {
  display: block;
  height: 100%;
  padding: 0 8px;
  overflow: hidden;
  border: 1px dashed #5c5c78;
  border-radius: 6px;
  background: repeating-linear-gradient(135deg, #17172c 0 6px, #111124 6px 12px);
  color: #d0d0dc;
  font-size: 13px;
  font-weight: 700;
  line-height: 32px;
  white-space: nowrap;
  text-overflow: ellipsis;
}

/* No room for a name: without the side spaces the part keeps its true width. */
.part.short,
.part.short > span {
  box-sizing: border-box;
  padding: 0;
  font-size: 0;
}

.part.plan > span {
  border: 1px solid #463790;
  background: #463790;
  color: #fff;
}

.part.plan.now > span {
  border-color: #a796ea;
  background: #5b3fc4;
}

.line {
  position: absolute;
  top: -4px;
  width: 2px;
  height: 42px;
  background: #fff;
}

.marks {
  position: relative;
  height: 16px;
}

.marks span {
  position: absolute;
  color: #a0a0b4;
  font: 700 11px/16px var(--font-family);
  transform: translateX(-50%);
}

.marks span:first-child {
  transform: none;
}

.marks span:last-child {
  transform: translateX(-100%);
}
</style>
