<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import {
  playlistsApi,
  rerunsApi,
  seriesApi,
  type BookedTime,
  type RerunTime,
  type WeekRerun,
} from '../api';
import { episodeDay } from '../episodeRow';
import { kindText } from '../reruns';
import { useAuthStore } from '../stores/auth';
import { useFlash } from '../composables/useFlash';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import SlotDialog, { type SlotDraft, type TimeSave } from '../components/playlists/SlotDialog.vue';
import WeekGrid from '../components/playlists/WeekGrid.vue';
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

// Flow screen `schedule` (rev 124): everything on air in seven days with 24
// hours. Premieres light, reruns dashed, rerun times as dashed bands where no
// playlist is planned, planned playlists violet (variants blue, random
// striped), the standard playlist's empty hours dashed. The host's own
// premieres and reruns have a yellow outline. Four switches say what the week
// shows. A click on a block shows it on the right. On phones one day as a list.

const auth = useAuthStore();
const admin = computed(() => ['admin', 'superadmin'].includes(auth.user?.role ?? ''));
/** Without playlists on the server: no Playlist times switch, no playlist in the week. */
const withPlaylists = !!auth.user?.playlists;
const { info, error, change, berlin, canChange } = usePlaylists({ enabled: withPlaylists });
const flash = useFlash();

// ---------- what the week shows ----------
const FILTERS_KEY = 'schedule_filters';
interface Filters {
  premieres: boolean;
  reruns: boolean;
  playlists: boolean;
  mine: boolean;
}
function savedFilters(): Filters {
  const all = { premieres: true, reruns: true, playlists: true, mine: false };
  try {
    return { ...all, ...JSON.parse(localStorage.getItem(FILTERS_KEY) ?? '{}') };
  } catch {
    return all;
  }
}
const filters = ref(savedFilters());
watch(filters, (f) => localStorage.setItem(FILTERS_KEY, JSON.stringify(f)), { deep: true });
const playlistsShown = computed(() => withPlaylists && filters.value.playlists);

const thisWeek = computed(() => mondayOf(berlin.value.date));
const weeks = ref(0);
const monday = computed(() => addDays(thisWeek.value, weeks.value * 7));
const today = computed(() => (weeks.value ? -1 : Math.floor(berlin.value.minute / 1440)));

// The premieres and reruns of the week; without them the playlists still show.
const shows = ref<BookedTime[]>([]);
const reruns = ref<WeekRerun[]>([]);
const rerunTimes = ref<RerunTime[]>([]);
const showsError = ref(false);
const rerunsError = ref(false);
async function loadReruns(from: string) {
  try {
    const week = await rerunsApi.week(addDays(from, -1), addDays(from, 6));
    if (from !== monday.value) return;
    reruns.value = week.reruns;
    rerunTimes.value = week.times;
    rerunsError.value = false;
  } catch (e) {
    console.error('Failed to load the reruns:', e);
    rerunsError.value = true;
  }
}
watch(
  monday,
  async (from) => {
    shows.value = [];
    reruns.value = [];
    void loadReruns(from);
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

const days = computed(() => {
  const f = filters.value;
  const ours = <T extends { mine?: boolean }>(list: T[]) =>
    f.mine ? list.filter((x) => x.mine) : list;
  const blocks = weekBlocks(
    monday.value,
    playlistsShown.value ? (info.value?.slots ?? []) : [],
    f.premieres ? ours(shows.value) : [],
    f.reruns ? ours(reruns.value) : [],
    f.reruns ? rerunTimes.value : []
  );
  return blocks.map((items, i) => {
    const date = addDays(monday.value, i);
    return {
      name: DAYS[i],
      date: episodeDay(date).slice(3),
      items: playlistsShown.value ? items : items.filter((b) => b.kind !== 'standard'),
    };
  });
});
const standard = computed(() => info.value?.playlists.find((p) => p.standard));
const playlistOf = (b: Block) =>
  b.slot ? info.value?.playlists.find((p) => p.id === b.slot!.playlist_id) : standard.value;
const nameOf = (b: Block) =>
  b.show
    ? (b.show.name ?? 'Show')
    : b.rerun
      ? b.rerun.name
      : b.time
        ? 'Rerun time'
        : b.slot
          ? slotLabel(b.slot, playlistOf(b), blockStart(b, monday.value))
          : (standard.value?.name ?? '');
const KIND = computed(() => ({
  plan: 'Planned',
  standard: standard.value ? 'Standard' : 'Off air',
  show: 'Premiere',
  rerun: 'Rerun',
  rerunTime: 'Rerun time',
}));
const labelOf = (b: Block) =>
  `${KIND.value[b.kind]}${b.time ? '' : `: ${nameOf(b) || 'nothing plays'}`}, ${DAYS[b.day]} ${blockTime(b)}`;
const mine = (b: Block) => !!(b.show?.mine || b.rerun?.mine);

// ---------- selection ----------
const pickedKey = ref<string | null>(null);
const day = ref(0);
const all = computed(() => days.value.flatMap((d) => d.items));
const picked = computed(() => all.value.find((b) => blockKey(b) === pickedKey.value) ?? null);
const blockNow = () => {
  const minute = berlin.value.minute % 1440;
  return days.value[today.value]?.items.find((b) => b.from <= minute && minute < b.to);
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
      show: 'Premiere',
      rerun: 'Rerun',
      rerunTime: 'Rerun time',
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
  const time = b.slot ?? b.time;
  return time
    ? `${slotDays(time)} · ${time.start}–${time.end}`
    : `${DAYS[b.day]} · ${blockTime(b)}`;
});
/** The name on the right: the episode for a premiere and a rerun. */
const pickedName = computed(() => {
  const b = picked.value;
  if (!b) return '';
  if (b.show) return b.show.title ?? nameOf(b);
  if (b.rerun) return b.rerun.title;
  if (b.time) return `${kindText(b.time.kind)} rerun time`;
  return (b.slot ? slotLabel(b.slot, playlistOf(b)) : nameOf(b)) || 'Nothing plays';
});
const firstAired = (r: WeekRerun) =>
  [episodeDay(r.first.date), r.first.start_time && `${r.first.start_time}–${r.first.end_time}`]
    .filter(Boolean)
    .join(' · ');
const episodeOf = (b: Block) => b.show?.id ?? b.rerun?.show_id;

// ---------- changes ----------
const draft = ref<SlotDraft | null>(null);
/** The rerun time the popup changes. */
const editing = ref<RerunTime | null>(null);
const busy = ref(false);

function close() {
  draft.value = null;
  editing.value = null;
}
async function save(slot: Parameters<typeof playlistsApi.saveSlot>[0]) {
  busy.value = true;
  if (await change(() => playlistsApi.saveSlot(slot))) close();
  busy.value = false;
}
async function remove(id: number) {
  busy.value = true;
  await change(() => playlistsApi.removeSlot(id));
  busy.value = false;
}
/** Admins: a rerun time is added, changed or removed; planned reruns stay. */
async function timeChange(run: () => Promise<{ times: RerunTime[] }>) {
  busy.value = true;
  try {
    rerunTimes.value = (await run()).times;
    close();
  } catch (e) {
    flash.error(e instanceof Error ? e.message : 'That did not work.', 8000);
  } finally {
    busy.value = false;
  }
}
const saveTime = ({ id, ...time }: TimeSave) =>
  timeChange(() => (id ? rerunsApi.changeTime(id, time) : rerunsApi.addTime(time)));
const removeTime = (id: number) => timeChange(() => rerunsApi.removeTime(id));
function editTime(time: RerunTime) {
  editing.value = time;
  draft.value = { days: time.days, start: time.start, end: time.end };
}
/** Add to the week: a playlist time, or for admins also a rerun time. */
const canAdd = computed(
  () => admin.value || (withPlaylists && canChange.value && !!info.value?.playlists.length)
);
/** "Plan this time": an empty hour of the week becomes a new time. */
function planTime(b: Block) {
  draft.value = {
    days: [b.day + 1],
    start: clock(b.from),
    end: clock(b.to),
    date: addDays(monday.value, b.day),
  };
}
</script>

<template>
  <div class="host-page">
    <header class="sched-head">
      <h1 class="page-title">Schedule</h1>
      <p class="pl-text">
        Everything on air: premieres, reruns and playlist times. A live show always goes first.
      </p>
      <div class="filters" role="group" aria-label="What the week shows" data-tour="schedule-shows">
        <label class="check"><input v-model="filters.premieres" type="checkbox" />Premieres</label>
        <label class="check"><input v-model="filters.reruns" type="checkbox" />Reruns</label>
        <label v-if="withPlaylists" class="check"
          ><input v-model="filters.playlists" type="checkbox" />Playlist times</label
        >
        <label class="check"><input v-model="filters.mine" type="checkbox" />Only mine</label>
      </div>
    </header>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <div v-if="info || !withPlaylists" class="cols">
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
        <p v-if="rerunsError" class="field-error shows-error">Could not load the reruns.</p>

        <WeekGrid
          :days="days"
          :today="today"
          :now="berlin.minute % 1440"
          :day="day"
          :item-key="blockKey"
          @day="openDay"
        >
          <template #default="{ item: b, style }">
            <button
              type="button"
              :class="[
                'block',
                b.kind,
                b.slot?.target,
                { tight: b.to - b.from < 120, mine: mine(b) },
              ]"
              :style="style"
              :aria-label="labelOf(b)"
              :aria-pressed="blockKey(b) === pickedKey"
              @click="pickedKey = blockKey(b)"
            >
              <span>{{ nameOf(b) }}</span
              ><small v-if="b.to - b.from >= 90">{{ blockTime(b) }}</small>
            </button>
          </template>
          <template #line="{ item: b }">
            <button
              type="button"
              :class="['line', b.kind, b.slot?.target, { mine: mine(b) }]"
              :aria-label="labelOf(b)"
              :aria-pressed="blockKey(b) === pickedKey"
              @click="pickedKey = blockKey(b)"
            >
              <span class="line-time">{{ blockTime(b) }}</span
              ><b>{{ nameOf(b) }}</b
              ><small>{{ KIND[b.kind] }}</small>
            </button>
          </template>
        </WeekGrid>

        <div class="legend">
          <span><i class="show"></i>Premiere</span>
          <span><i class="rerun"></i>Rerun</span>
          <span><i class="rerunTime"></i>Rerun time</span>
          <template v-if="withPlaylists">
            <span><i class="plan"></i>Whole playlist</span>
            <span><i class="plan variants"></i>Variants</span>
            <span><i class="plan random"></i>Random variant</span>
            <span
              ><i class="standard"></i>Empty hours:
              {{ standard ? 'standard playlist' : 'off air' }}</span
            >
          </template>
          <span><i class="yours"></i>Yours</span>
        </div>
      </section>

      <div class="side">
        <BaseButton
          v-if="canAdd"
          data-tour="pl-add"
          @click="draft = { days: today < 0 ? [] : [today + 1] }"
          ><BoardIcon name="plus" :size="16" />Add to the week</BaseButton
        >
        <section class="board-card" aria-live="polite">
          <div v-if="picked" class="board-card-head">
            <h2 class="board-card-title">{{ head }}</h2>
          </div>
          <div class="pl-col">
            <p v-if="!picked" class="pl-text">Pick a block to see it here.</p>
            <template v-else>
              <p class="picked-name">{{ pickedName }}</p>
              <dl class="pl-facts">
                <div>
                  <dt>Plays</dt>
                  <dd>{{ plays }}</dd>
                </div>
                <template v-if="picked.show">
                  <div v-if="picked.show.mode_label">
                    <dt>Mode</dt>
                    <dd>{{ picked.show.mode_label }}</dd>
                  </div>
                  <div v-if="picked.show.hosts?.length">
                    <dt>Hosts</dt>
                    <dd>{{ picked.show.hosts.join(', ') }}</dd>
                  </div>
                </template>
                <template v-else-if="picked.rerun">
                  <div>
                    <dt>Rerun</dt>
                    <dd>
                      {{ picked.rerun.number }} of {{ picked.rerun.total }} ·
                      {{ picked.rerun.set_by_host ? 'set by a host' : 'planned by the app' }}
                    </dd>
                  </div>
                  <div>
                    <dt>First aired</dt>
                    <dd>{{ firstAired(picked.rerun) }}</dd>
                  </div>
                </template>
                <div v-else-if="picked.time">
                  <dt>Kind</dt>
                  <dd>{{ kindText(picked.time.kind) }}</dd>
                </div>
                <template v-else-if="picked.slot">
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
              <template v-else-if="picked.time">
                <p class="pl-text">
                  A rerun plays here when one is planned. Else the playlist plays.
                </p>
                <div v-if="admin" class="two">
                  <BaseButton variant="secondary" @click="editTime(picked.time)"
                    ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
                  >
                  <BaseButton
                    variant="secondary"
                    :disabled="busy"
                    @click="removeTime(picked.time.id)"
                    ><BoardIcon name="close" :size="16" />Remove</BaseButton
                  >
                </div>
              </template>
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
                  :disabled="!canChange || !info?.playlists.length"
                  @click="planTime(picked)"
                  ><BoardIcon name="plus" :size="16" />Plan this time</BaseButton
                >
              </template>
              <template v-else-if="episodeOf(picked)">
                <BaseButton variant="secondary" @click="$router.push(`/shows/${episodeOf(picked)}`)"
                  ><BoardIcon name="eye" :size="16" />Open episode</BaseButton
                >
                <p v-if="picked.rerun" class="pl-text">Reruns change on their episode page.</p>
              </template>
            </template>
          </div>
        </section>
      </div>
    </div>
    <SlotDialog
      v-if="draft"
      :draft="draft"
      :playlists="info?.playlists ?? []"
      :slots="info?.slots ?? []"
      :week="monday"
      :now="berlin"
      :busy="busy"
      :rerun-time="admin"
      :time="editing"
      @close="close"
      @save="save"
      @save-time="saveTime"
      @remove-time="removeTime"
    />
  </div>
</template>

<style scoped>
.sched-head .pl-text {
  margin-top: 6px;
}

.filters {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 22px;
  margin-top: 14px;
}

.filters .check {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: #ddd;
  font-weight: 700;
  cursor: pointer;
}

.filters input {
  width: 18px;
  height: 18px;
  accent-color: var(--color-primary);
}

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

/* A premiere is light: the first play of an episode. */
.show {
  border: 1px solid #e8e8f4;
  background: #e8e8f4;
  color: #10101e;
}

.rerun {
  border: 1.5px dashed #7ea2ff;
  background: #121a36;
  color: #fff;
}

/* A rerun time: a dashed band; a rerun plays there when one is planned. */
.rerunTime {
  border: 1px dashed #7ea2ff;
  background: repeating-linear-gradient(135deg, #111124 0 6px, #141a30 6px 12px);
  color: #b8c8f0;
}

/* The host's own premieres and reruns. */
.mine,
.legend i.yours {
  outline: 2px solid var(--color-primary);
  outline-offset: -2px;
}

.legend i.yours {
  background: none;
}

.block[aria-pressed='true'],
.line[aria-pressed='true'] {
  outline: 2px solid #fff;
  outline-offset: -1px;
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
</style>
