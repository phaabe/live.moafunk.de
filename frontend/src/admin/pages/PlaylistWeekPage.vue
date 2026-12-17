<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, seriesApi, type BookedTime } from '../api';
import { episodeDay } from '../episodeRow';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import PlaylistsHead from '../components/playlists/PlaylistsHead.vue';
import SlotDialog, { type SlotDraft } from '../components/playlists/SlotDialog.vue';
import {
  blockStart,
  listText,
  pickOf,
  slotLabel,
  variantsOf,
} from '../components/playlists/variants';
import {
  addDays,
  blockKey,
  blockTime,
  clock,
  mondayOf,
  slotDays,
  slotRepeats,
  weekBlocks,
  DAYS,
  type Block,
} from '../components/playlists/weekPlan';

// Flow screen `playlist-week` (rev 122): seven days with 24 hours. Planned
// playlists violet (variants blue, random striped), empty hours dashed
// (standard playlist), booked shows red. Blocks name what they play, a random
// one its pick. A click on a block shows it on the right. On phones one day as a list.

const HOUR = 28;
const { info, error, change, berlin, canChange } = usePlaylists();

const thisWeek = computed(() => mondayOf(berlin.value.date));
const weeks = ref(0);
const monday = computed(() => addDays(thisWeek.value, weeks.value * 7));
const today = computed(() => (weeks.value ? -1 : Math.floor(berlin.value.minute / 1440)));

// The booked shows of the week; without them the plan still shows.
const shows = ref<BookedTime[]>([]);
const showsError = ref(false);
watch(
  monday,
  async (from) => {
    shows.value = [];
    try {
      // One day more in front: a show can end after midnight.
      const { times } = await seriesApi.bookedTimes(addDays(from, -1), addDays(from, 6));
      if (from !== monday.value) return;
      shows.value = times;
      showsError.value = false;
    } catch (e) {
      console.error('Failed to load the booked shows:', e);
      showsError.value = true;
    }
  },
  { immediate: true }
);

const days = computed(() =>
  weekBlocks(monday.value, info.value?.slots ?? [], shows.value).map((blocks, i) => {
    const date = addDays(monday.value, i);
    return { name: DAYS[i], date: episodeDay(date).slice(3), blocks };
  })
);
const standard = computed(() => info.value?.playlists.find((p) => p.standard));
const playlistOf = (b: Block) =>
  b.slot ? info.value?.playlists.find((p) => p.id === b.slot!.playlist_id) : standard.value;
const nameOf = (b: Block) =>
  b.show
    ? (b.show.name ?? 'Show')
    : b.slot
      ? slotLabel(b.slot, playlistOf(b), blockStart(b, monday.value))
      : (standard.value?.name ?? '');
const KIND = computed(() => ({
  plan: 'Planned',
  standard: standard.value ? 'Standard' : 'Off air',
  show: 'Show',
}));
const labelOf = (b: Block) =>
  `${KIND.value[b.kind]}: ${nameOf(b) || 'nothing plays'}, ${DAYS[b.day]} ${blockTime(b)}`;

// ---------- selection ----------
const pickedKey = ref<string | null>(null);
const day = ref(0);
const all = computed(() => days.value.flatMap((d) => d.blocks));
const picked = computed(() => all.value.find((b) => blockKey(b) === pickedKey.value) ?? null);
const blockNow = () => {
  const minute = berlin.value.minute % 1440;
  return days.value[today.value]?.blocks.find((b) => b.from <= minute && minute < b.to);
};
/** This week starts with what plays now, another week with nothing. */
function selectStart() {
  const now = blockNow();
  day.value = Math.max(today.value, 0);
  pickedKey.value = now ? blockKey(now) : null;
}
watch([() => !!info.value, weeks], selectStart, { immediate: true });

function openDay(i: number) {
  day.value = i;
  pickedKey.value = null;
}

const head = computed(
  () =>
    ({
      plan: 'Planned playlist',
      standard: standard.value ? 'Standard playlist' : 'Off air',
      show: 'Booked show',
    })[picked.value?.kind ?? 'plan']
);
/** Random: the pool, and the pick for the picked block's time. */
const pool = computed(() => {
  const b = picked.value;
  if (b?.slot?.target !== 'random') return null;
  const p = playlistOf(b);
  const pick = pickOf(b.slot, p, blockStart(b, monday.value));
  return {
    from: listText(
      variantsOf(p, b.slot.variant_ids).map((v) => v.name),
      'or'
    ),
    now: pick && `${pick.name} · picked 7 days ahead`,
  };
});
const plays = computed(() => {
  const b = picked.value;
  if (!b) return '';
  return b.slot
    ? `${slotDays(b.slot)} · ${b.slot.start}–${b.slot.end}`
    : `${DAYS[b.day]} · ${blockTime(b)}`;
});

// ---------- changes ----------
const draft = ref<SlotDraft | null>(null);
const busy = ref(false);

async function save(slot: Parameters<typeof playlistsApi.saveSlot>[0]) {
  busy.value = true;
  if (await change(() => playlistsApi.saveSlot(slot))) draft.value = null;
  busy.value = false;
}
async function remove(id: number) {
  busy.value = true;
  await change(() => playlistsApi.removeSlot(id));
  busy.value = false;
}
/** "Plan this time": an empty hour of the week becomes a new time. */
function planTime(b: Block) {
  draft.value = { days: [b.day + 1], start: clock(b.from), end: clock(b.to) };
}
</script>

<template>
  <div class="host-page">
    <PlaylistsHead text="Says which playlist plays when. A live show always goes first." />
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <div v-if="info" class="cols">
      <section class="board-card week" data-tour="pl-week">
        <div class="board-card-head week-head">
          <h2 class="board-card-title">
            {{ episodeDay(monday).slice(3) }}–{{ episodeDay(addDays(monday, 6)).slice(3) }}
          </h2>
          <div class="pager">
            <button type="button" class="small" aria-label="Previous week" @click="weeks--">
              <BoardIcon name="back" :size="16" />
            </button>
            <button type="button" class="small" @click="weeks = 0">This week</button>
            <button type="button" class="small" aria-label="Next week" @click="weeks++">
              <BoardIcon name="chevron" :size="16" />
            </button>
          </div>
        </div>
        <p v-if="showsError" class="field-error shows-error">Could not load the booked shows.</p>

        <!-- Desktop: the week as a grid. -->
        <div class="grid">
          <span></span>
          <span v-for="(d, i) in days" :key="d.name" :class="['day-head', { today: i === today }]"
            ><b>{{ d.name }}</b> {{ d.date }}</span
          >
          <div class="hours" aria-hidden="true">
            <span v-for="h in 11" :key="h" :style="{ top: `${h * 2 * HOUR - 9}px` }">{{
              String(h * 2).padStart(2, '0')
            }}</span>
          </div>
          <div
            v-for="(d, i) in days"
            :key="`c${d.name}`"
            class="day-col"
            :style="{ height: `${24 * HOUR}px` }"
          >
            <button
              v-for="b in d.blocks"
              :key="blockKey(b)"
              type="button"
              :class="['block', b.kind, b.slot?.target, { tight: b.to - b.from < 120 }]"
              :style="{
                top: `${(b.from / 60) * HOUR + 1}px`,
                height: `${((b.to - b.from) / 60) * HOUR - 2}px`,
              }"
              :aria-label="labelOf(b)"
              :aria-pressed="blockKey(b) === pickedKey"
              @click="pickedKey = blockKey(b)"
            >
              <span>{{ nameOf(b) }}</span
              ><small v-if="b.to - b.from >= 90">{{ blockTime(b) }}</small>
            </button>
            <span
              v-if="i === today"
              class="now-line"
              :style="{ top: `${((berlin.minute % 1440) / 60) * HOUR}px` }"
              aria-hidden="true"
            ></span>
          </div>
        </div>

        <!-- Phones: one day as a list. -->
        <div class="one-day">
          <div class="chips" role="group" aria-label="Day">
            <button
              v-for="(d, i) in days"
              :key="d.name"
              type="button"
              :class="['chip', { on: i === day }]"
              :aria-pressed="i === day"
              :aria-label="`${d.name} ${d.date}`"
              @click="openDay(i)"
            >
              {{ d.name }}<small>{{ d.date.slice(0, 2) }}</small>
            </button>
          </div>
          <button
            v-for="b in days[day].blocks"
            :key="blockKey(b)"
            type="button"
            :class="['line', b.kind, b.slot?.target]"
            :aria-label="labelOf(b)"
            :aria-pressed="blockKey(b) === pickedKey"
            @click="pickedKey = blockKey(b)"
          >
            <span class="line-time">{{ blockTime(b) }}</span
            ><b>{{ nameOf(b) }}</b
            ><small>{{ KIND[b.kind] }}</small>
          </button>
        </div>

        <div class="legend">
          <span><i class="plan"></i>Whole playlist</span>
          <span><i class="plan variants"></i>Variants</span>
          <span><i class="plan random"></i>Random variant</span>
          <span
            ><i class="standard"></i>Empty hours:
            {{ standard ? 'standard playlist' : 'off air' }}</span
          >
          <span><i class="show"></i>Booked show</span>
        </div>
      </section>

      <div class="side">
        <BaseButton
          data-tour="pl-add"
          :disabled="!canChange || !info.playlists.length"
          @click="draft = { days: today < 0 ? [] : [today + 1] }"
          ><BoardIcon name="plus" :size="16" />Add to the week</BaseButton
        >
        <section class="board-card" aria-live="polite">
          <div class="board-card-head">
            <h2 class="board-card-title">{{ head }}</h2>
          </div>
          <div class="pl-col">
            <p v-if="!picked" class="pl-text">Pick a block to see it here.</p>
            <template v-else>
              <p class="picked-name">
                {{
                  (picked.slot ? slotLabel(picked.slot, playlistOf(picked)) : nameOf(picked)) ||
                  'Nothing plays'
                }}
              </p>
              <dl class="pl-facts">
                <div>
                  <dt>Plays</dt>
                  <dd>{{ plays }}</dd>
                </div>
                <template v-if="picked.slot">
                  <template v-if="pool">
                    <div>
                      <dt>Picks from</dt>
                      <dd>{{ pool.from }}</dd>
                    </div>
                    <div v-if="pool.now">
                      <dt>Now</dt>
                      <dd>{{ pool.now }}</dd>
                    </div>
                  </template>
                  <div>
                    <dt>Repeats</dt>
                    <dd>{{ slotRepeats(picked.slot) }}</dd>
                  </div>
                  <div>
                    <dt>Start</dt>
                    <dd>
                      {{
                        picked.slot.cut
                          ? 'On time, cuts the current track'
                          : 'When the current track ends'
                      }}
                    </dd>
                  </div>
                </template>
              </dl>
              <div v-if="picked.slot" class="two">
                <BaseButton variant="secondary" :disabled="!canChange" @click="draft = picked.slot"
                  ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
                >
                <BaseButton
                  variant="secondary"
                  :disabled="!canChange || busy"
                  @click="remove(picked.slot.id)"
                  ><BoardIcon name="close" :size="16" />Remove</BaseButton
                >
              </div>
              <template v-else-if="picked.kind === 'standard'">
                <p class="pl-text">
                  {{
                    standard
                      ? 'Plays because nothing is planned.'
                      : 'Nothing is planned, so the station is off air.'
                  }}
                </p>
                <BaseButton
                  variant="secondary"
                  :disabled="!canChange || !info.playlists.length"
                  @click="planTime(picked)"
                  ><BoardIcon name="plus" :size="16" />Plan this time</BaseButton
                >
              </template>
              <BaseButton
                v-else-if="picked.show?.id"
                variant="secondary"
                @click="$router.push(`/shows/${picked.show.id}`)"
                ><BoardIcon name="eye" :size="16" />Open episode</BaseButton
              >
            </template>
          </div>
        </section>
      </div>
    </div>
    <SlotDialog
      v-if="draft && info"
      :draft="draft"
      :playlists="info.playlists"
      :slots="info.slots"
      :week="monday"
      :busy="busy"
      @close="draft = null"
      @save="save"
    />
  </div>
</template>

<style scoped>
.cols > .week {
  flex: 999 1 600px;
  min-width: 0;
}

.cols > .side {
  flex: 1 1 280px;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.week-head {
  flex-wrap: wrap;
}

.pager {
  display: flex;
  gap: 10px;
}

.small {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 44px;
  height: 36px;
  padding: 0 12px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: none;
  color: #eee;
  font: 700 13px var(--font-ui);
  cursor: pointer;
}

.small:hover {
  background: #151530;
}

.shows-error {
  padding: 12px 16px 0;
}

.grid {
  display: grid;
  grid-template-columns: 40px repeat(7, minmax(0, 1fr));
}

.day-head {
  padding: 10px 4px;
  border-bottom: 1px solid #2a2a42;
  border-left: 1px solid #1e1e34;
  color: #c8c8d4;
  font: 13px var(--font-family);
  text-align: center;
}

.grid > span:first-child {
  border-bottom: 1px solid #2a2a42;
}

.day-head.today {
  color: var(--color-primary);
}

.hours,
.day-col {
  position: relative;
}

.hours span {
  position: absolute;
  right: 8px;
  color: #a0a0b4;
  font: 700 12px/18px var(--font-family);
}

.day-col {
  border-left: 1px solid #1e1e34;
}

.block {
  position: absolute;
  right: 3px;
  left: 3px;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  padding: 6px 7px;
  overflow: hidden;
  border-radius: 6px;
  font-family: var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.block.tight {
  padding-block: 2px;
}

.block span {
  overflow-wrap: anywhere;
  font-size: 13px;
  font-weight: 700;
  line-height: 1.2;
}

.block small {
  font: 700 11px/1.3 var(--font-family);
}

.plan {
  border: 1px solid #463790;
  background: #463790;
  color: #fff;
}

.plan.variants {
  border-color: #7ea2ff;
  background: #1c2b5c;
}

.plan.random {
  border-color: #7ea2ff;
  background: repeating-linear-gradient(135deg, #2a2160 0 8px, #1c2b5c 8px 16px);
}

.standard {
  border: 1px dashed #5c5c78;
  background: repeating-linear-gradient(135deg, #17172c 0 6px, #111124 6px 12px);
  color: #d0d0dc;
}

.show {
  border: 1px solid var(--color-error);
  background: #3a1418;
  color: #fff;
}

.block[aria-pressed='true'],
.line[aria-pressed='true'] {
  outline: 2px solid #fff;
  outline-offset: -1px;
}

.now-line {
  position: absolute;
  right: 0;
  left: 0;
  height: 2px;
  background: var(--color-primary);
  pointer-events: none;
}

.one-day {
  display: none;
  flex-direction: column;
  gap: 12px;
  padding: 12px 16px 16px;
}

.chips {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 5px;
}

.chip {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  min-width: 0;
  min-height: 52px;
  padding: 0;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: #c8c8d4;
  font: 700 14px var(--font-ui);
  cursor: pointer;
}

.chip.on {
  border-color: var(--color-primary);
  background: rgba(255, 236, 68, 0.1);
  color: var(--color-primary);
}

.chip small {
  font: 700 11px var(--font-family);
}

.line {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 52px;
  padding: 6px 12px;
  border-radius: var(--radius-lg);
  font-family: var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.line-time {
  flex: none;
  width: 96px;
  font: 700 13px var(--font-family);
}

.line b {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
  font-size: 16px;
}

.line small {
  font-size: 13px;
}

.legend {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 20px;
  padding: 12px 16px;
  border-top: 1px solid #2a2a42;
  color: #c8c8d4;
  font-size: 13px;
}

.legend span {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.legend i {
  width: 18px;
  height: 14px;
  border-radius: 3px;
}

.legend i.random {
  background: repeating-linear-gradient(135deg, #2a2160 0 3px, #1c2b5c 3px 6px);
}

.picked-name {
  margin: 0;
  overflow-wrap: anywhere;
  color: #fff;
  font: 700 24px/1.15 var(--font-family);
}

.two {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

.host-page .two .base-button {
  padding: 0 8px;
}

@media (max-width: 760px) {
  .grid {
    display: none;
  }

  .one-day {
    display: flex;
  }
}
</style>
