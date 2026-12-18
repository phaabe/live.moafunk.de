<script setup lang="ts">
import { computed, ref } from 'vue';
import { BaseButton } from '@shared/components';
import type { BookedTime, Playlist, PlaylistSlot } from '../../api';
import { episodeDay } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import WeekGrid from './WeekGrid.vue';
import { blockStart, targetText, variantColor, variantsOf } from './variants';
import {
  DAYS,
  addDays,
  blockTime,
  clock,
  countText,
  dateText,
  playsInWeek,
  timesIn,
  weekBlocks,
  type Block,
} from './weekPlan';

// Flow screen `playlist-when` (rev 123): one week of this playlist. Its times
// colored by what they play, the other playlists and shows quiet in grey (a
// switch hides them), a show that cuts in bright. Every block and every free
// hour is a button: its own time opens Change, a free hour Book, a grey block
// Taken by. On phones a row of day buttons and the day as a list.

const props = defineProps<{
  playlist: Playlist;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** Booked shows of the shown week (and the day before). */
  shows: BookedTime[];
  showsError: boolean;
  monday: string;
  thisWeek: string;
  /** Berlin now. */
  berlin: { date: string; minute: number };
  canChange: boolean;
}>();
const emit = defineEmits<{
  week: [by: number | null];
  add: [];
  change: [slot: PlaylistSlot, date: string];
  book: [date: string, from: number, to: number, free: { from: number; to: number }];
  taken: [b: Block, date: string];
}>();

const id = computed(() => props.playlist.id);
const others = ref(true);
const today = computed(() =>
  props.monday === props.thisWeek ? Math.floor(props.berlin.minute / 1440) : -1
);
const range = (monday: string) => {
  const [a, b] = [dateText(monday).slice(3), dateText(addDays(monday, 6)).slice(3)];
  return a.slice(-3) === b.slice(-3) ? `${a.split(' ')[0]}–${b}` : `${a}–${b}`;
};

type Kind = 'own' | 'other' | 'show' | 'free';
interface Item {
  key: string;
  kind: Kind;
  from: number;
  to: number;
  block: Block;
  /** A show that cuts into a time of this playlist. */
  hot?: boolean;
  /** The first hour of a free stretch: the phone list shows one line per stretch. */
  first?: boolean;
}

const bare = computed(() => weekBlocks(props.monday, props.slots, []));
const blocks = computed(() => weekBlocks(props.monday, props.slots, props.shows));
const mine = (b: Block) => b.slot?.playlist_id === id.value;
const cutsIn = (b: Block) =>
  bare.value[b.day].some((x) => mine(x) && x.from < b.to && x.to > b.from);

function itemsOf(day: Block[]): Item[] {
  return day.flatMap((b): Item[] => {
    const key = `${b.day}-${b.from}`;
    if (b.kind === 'standard') {
      // One button per hour, so a click books that hour.
      const hours: Item[] = [];
      for (let h = Math.floor(b.from / 60); h * 60 < b.to; h++) {
        const from = Math.max(b.from, h * 60);
        hours.push({
          key: `${key}-${h}`,
          kind: 'free',
          from,
          to: Math.min(b.to, h * 60 + 60),
          block: b,
          first: !hours.length,
        });
      }
      return hours;
    }
    const kind: Kind = b.kind === 'show' ? 'show' : mine(b) ? 'own' : 'other';
    if (kind !== 'own' && !others.value && !(kind === 'show' && cutsIn(b))) return [];
    return [{ key, kind, from: b.from, to: b.to, block: b, hot: kind === 'show' && cutsIn(b) }];
  });
}
const days = computed(() =>
  blocks.value.map((day, i) => ({
    name: DAYS[i],
    date: episodeDay(addDays(props.monday, i)).slice(3),
    items: itemsOf(day),
  }))
);
const own = computed(() => days.value.flatMap((d) => d.items.filter((x) => x.kind === 'own')));

const day = ref(Math.max(today.value, 0));

// ---------- texts ----------
const nameOf = (b: Block) =>
  b.show
    ? (b.show.name ?? 'Show')
    : (props.playlists.find((p) => p.id === b.slot?.playlist_id)?.name ?? '');
/** The date its window starts on: a time after midnight began the day before. */
const startOf = (b: Block) => blockStart(b, props.monday);
const startDay = (b: Block) => dateText(startOf(b)).slice(0, 2);
const ownLabel = (s: PlaylistSlot, b: Block) =>
  `${startDay(b)} ${s.start}–${s.end} ${targetText(s, props.playlist)}`;
const freeLabel = (x: Item) => `+ ${DAYS[x.block.day]} ${clock(x.from)}`;
const begunBefore = (b: Block) => startOf(b) !== addDays(props.monday, b.day);
const RHYTHM = { 2: 'every 2 weeks', 4: 'every 4 weeks' } as Record<number, string>;
const hours = (m: number) => `${+(m / 60).toFixed(1)} h`;

/** Whole playlist violet, variants in their colors, random striped in the colors of its pool. */
function paint(s: PlaylistSlot): Record<string, string> {
  const colors = variantsOf(props.playlist, s.variant_ids).map((v) =>
    variantColor(props.playlist, v.id)
  );
  if (s.target === 'all' || !colors.length) return {};
  if (s.target === 'random') {
    const stripes = colors.map((c, i) => `${c} ${i * 6}px ${i * 6 + 6}px`).join(', ');
    return { background: `repeating-linear-gradient(135deg, ${stripes})` };
  }
  const step = 100 / colors.length;
  const bands = colors.map((c, i) => `${c} ${i * step}% ${(i + 1) * step}%`).join(', ');
  return { background: `linear-gradient(90deg, ${bands})` };
}

/** "3 times · 4 windows · 12 h this week" */
const counts = computed(() => {
  const time = own.value.reduce((n, x) => n + x.to - x.from, 0);
  const when =
    props.monday === props.thisWeek
      ? 'this week'
      : `in the week of ${dateText(props.monday).slice(3)}`;
  return `${countText(timesIn(props.monday, props.slots, id.value), 'time')} · ${countText(own.value.length, 'window')} · ${hours(time)} ${when}`;
});
const kindName = (s: PlaylistSlot) =>
  s.target === 'all'
    ? 'Whole playlist'
    : s.target === 'random'
      ? 'Random variant'
      : targetText(s, props.playlist);
/** The legend: times and hours of each kind in the week. */
const kinds = computed(() => {
  const list = new Map<string, { slot: PlaylistSlot; times: number; minutes: number }>();
  for (const s of props.slots.filter(
    (x) => x.playlist_id === id.value && playsInWeek(x, props.monday)
  )) {
    const k = list.get(kindName(s)) ?? { slot: s, times: 0, minutes: 0 };
    k.times += s.days.length;
    list.set(kindName(s), k);
  }
  for (const x of own.value) {
    const k = list.get(kindName(x.block.slot!));
    if (k) k.minutes += x.to - x.from;
  }
  return [...list].map(([name, k]) => ({ name, ...k }));
});
const planned = computed(() => props.slots.some((s) => s.playlist_id === id.value));
/** "Sa 19 Dec, 11:00–12:00: the live show Brunchtime plays instead." */
const cutLines = computed(() =>
  days.value.flatMap((d, i) =>
    d.items
      .filter((x) => x.hot)
      .map(
        (x) =>
          `${dateText(addDays(props.monday, i))}, ${blockTime(x.block)}: the live show ${nameOf(x.block)} plays instead.`
      )
  )
);

function click(x: Item) {
  const b = x.block;
  const date = addDays(props.monday, b.day);
  if (x.kind === 'own') emit('change', b.slot!, startOf(b));
  else if (x.kind === 'free')
    emit('book', date, x.from, Math.min(x.from + 120, b.to), { from: b.from, to: b.to });
  else emit('taken', b, b.show ? b.show.date : startOf(b));
}
</script>

<template>
  <section class="board-card when" data-tour="pl-when-week" aria-label="When it plays">
    <div class="board-card-head when-head">
      <h2 class="board-card-title"><BoardIcon name="clock" :size="16" />When it plays</h2>
      <span class="head-text">{{ counts }}</span>
      <div class="tools">
        <span class="pager">
          <button type="button" class="small" aria-label="Previous week" @click="emit('week', -1)">
            <BoardIcon name="back" :size="16" />
          </button>
          <button
            type="button"
            class="small"
            :aria-pressed="monday === thisWeek"
            @click="emit('week', null)"
          >
            This week · {{ range(thisWeek) }}
          </button>
          <button type="button" class="small" aria-label="Next week" @click="emit('week', 1)">
            <BoardIcon name="chevron" :size="16" />
          </button>
        </span>
        <label class="others"
          ><input v-model="others" type="checkbox" />Other playlists and shows</label
        >
        <router-link :to="{ name: 'playlist-week' }" class="pl-link"
          ><span>Week plan</span><BoardIcon name="chevron" :size="14"
        /></router-link>
        <BaseButton data-tour="pl-when-add" :disabled="!canChange" @click="emit('add')"
          ><BoardIcon name="plus" :size="16" />Add time</BaseButton
        >
      </div>
    </div>
    <p v-if="showsError" class="field-error shows-error">Could not load the booked shows.</p>

    <WeekGrid
      :days="days"
      :today="today"
      :now="berlin.minute % 1440"
      :day="day"
      :item-key="(x) => x.key"
      @day="day = $event"
    >
      <template #default="{ item: x, style }">
        <button
          v-if="x.kind === 'own'"
          type="button"
          :class="['block', 'own', x.block.slot!.target, { once: x.block.slot!.every === 0 }]"
          :style="{ ...style, ...paint(x.block.slot!) }"
          :aria-label="ownLabel(x.block.slot!, x.block)"
          :disabled="!canChange"
          @click="click(x)"
        >
          <template v-if="begunBefore(x.block)"
            ><small>until {{ clock(x.to) }}</small></template
          >
          <template v-else
            ><span>{{ targetText(x.block.slot!, playlist) }}</span
            ><small>{{ blockTime(x.block) }}</small
            ><small v-if="RHYTHM[x.block.slot!.every]">{{
              RHYTHM[x.block.slot!.every]
            }}</small></template
          >
        </button>
        <button
          v-else-if="x.kind === 'free'"
          type="button"
          class="free"
          :style="style"
          :aria-label="freeLabel(x)"
          :disabled="!canChange"
          @click="click(x)"
        >
          + {{ clock(x.from) }}
        </button>
        <button
          v-else
          type="button"
          :class="['block', x.kind, { hot: x.hot }]"
          :style="style"
          :title="`${nameOf(x.block)} ${blockTime(x.block)}`"
          :disabled="!canChange"
          @click="click(x)"
        >
          {{ nameOf(x.block) }}
        </button>
      </template>
      <template #line="{ item: x }">
        <button
          v-if="x.kind === 'own'"
          type="button"
          class="line own"
          :aria-label="ownLabel(x.block.slot!, x.block)"
          :disabled="!canChange"
          @click="click(x)"
        >
          <span class="line-time">{{ blockTime(x.block) }}</span
          ><b>{{ targetText(x.block.slot!, playlist) }}</b>
        </button>
        <button
          v-else-if="x.kind === 'free' && x.first"
          type="button"
          class="line free-line"
          :aria-label="freeLabel(x)"
          :disabled="!canChange"
          @click="click(x)"
        >
          <span class="line-time">{{ blockTime(x.block) }}</span
          ><b>+ {{ clock(x.from) }}</b>
        </button>
        <button
          v-else-if="x.kind !== 'free'"
          type="button"
          :class="['line', x.kind, { hot: x.hot }]"
          :aria-label="nameOf(x.block)"
          :disabled="!canChange"
          @click="click(x)"
        >
          <span class="line-time">{{ blockTime(x.block) }}</span
          >{{ nameOf(x.block) }}
        </button>
      </template>
    </WeekGrid>

    <div class="foot">
      <p v-if="!planned" class="pl-text">
        {{ playlist.name }} is not planned yet. Click a free spot or Add time.
      </p>
      <div class="legend">
        <span v-for="k in kinds" :key="k.name"
          ><i :class="['own', k.slot.target]" :style="paint(k.slot)"></i>{{ k.name
          }}<b>{{ k.times }}× · {{ hours(k.minutes) }}</b></span
        >
        <span><i class="show hot"></i>Live show cuts in</span>
        <template v-if="others">
          <span><i class="other"></i>Other playlists</span>
          <span><i class="show"></i>Other shows</span>
        </template>
      </div>
      <p class="pl-text">
        Click a {{ playlist.name }} time to change it, a free spot to book one, a grey block to see
        your options.
      </p>
      <p v-for="line in cutLines" :key="line" class="cut-line">{{ line }}</p>
    </div>
  </section>
</template>

<style scoped>
.when-head {
  flex-wrap: wrap;
}

.board-card-title svg {
  color: #b7a3ff;
}

.head-text {
  color: #c8c8d4;
  font-size: 14px;
}

.tools {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  margin-left: auto;
}

.pager {
  display: flex;
  gap: 6px;
}

.small {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 44px;
  height: 40px;
  padding: 0 12px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: none;
  color: #eee;
  font: 700 13px var(--font-ui);
  cursor: pointer;
}

.small:hover,
.small[aria-pressed='true'] {
  background: #151530;
}

.others {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-height: 40px;
  color: #c8c8d4;
  font-size: 14px;
  cursor: pointer;
}

.others input {
  width: 18px;
  height: 18px;
  margin: 0;
  accent-color: var(--color-primary);
}

.shows-error {
  padding: 12px 16px 0;
}

.block,
.free {
  position: absolute;
  right: 3px;
  left: 3px;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  padding: 3px 6px;
  overflow: hidden;
  border: 0;
  border-radius: 5px;
  font: 500 11px/15px var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.block:disabled,
.free:disabled,
.line:disabled {
  cursor: default;
}

.block span {
  overflow-wrap: anywhere;
  font-weight: 700;
}

.block small {
  font: inherit;
  white-space: nowrap;
}

.own {
  background: #6a4fe0;
  color: #fff;
}

.own.variants,
.own.random {
  color: #000;
}

.own.random span,
.own.random small {
  padding: 0 4px;
  border-radius: 3px;
  background: #0f0f23;
  color: #fff;
}

.own.once {
  box-shadow: inset 0 0 0 2px #0f0f23;
  outline: 2px dashed #fff;
  outline-offset: -2px;
}

.other {
  background: #1a1a30;
  box-shadow: inset 3px 0 0 #3a3a5a;
  color: #8e8ea6;
}

.show {
  background: repeating-linear-gradient(135deg, #1d1d36 0 4px, #16162b 4px 8px);
  box-shadow: inset 0 0 0 1px #2e2e4a;
  color: #8e8ea6;
}

.show.hot {
  z-index: 1;
  background: repeating-linear-gradient(135deg, #4a4a66 0 4px, #24243a 4px 8px);
  box-shadow: inset 0 0 0 1px #8e8ea6;
  color: #fff;
  font-weight: 700;
}

.free {
  justify-content: center;
  border-radius: 4px;
  background: transparent;
  color: transparent;
  font-weight: 700;
}

.free:hover:not(:disabled),
.free:focus-visible {
  outline: 1px dashed var(--color-primary);
  outline-offset: -1px;
  background: rgb(255 236 68 / 8%);
  color: var(--color-primary);
}

.line {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 52px;
  padding: 6px 12px;
  border: 0;
  border-radius: var(--radius-lg);
  font: 15px var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.line-time {
  flex: none;
  width: 96px;
  font: 700 13px var(--font-family);
}

.free-line {
  border: 1px dashed #5c5c78;
  background: none;
  color: #d0d0dc;
}

.foot {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 16px;
  border-top: 1px solid #2a2a42;
}

.legend {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 18px;
  color: #c8c8d4;
  font-size: 13px;
}

.legend span {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.legend i {
  flex: none;
  width: 14px;
  height: 14px;
  border-radius: 3px;
}

.legend b {
  color: #fff;
  font: 700 13px var(--font-family);
}

.cut-line {
  padding: 8px 12px;
  border: 1px solid #4a4a66;
  border-radius: var(--radius-lg);
  background: #14142a;
  color: #e4e4ee;
  font-size: 14px;
}
</style>
