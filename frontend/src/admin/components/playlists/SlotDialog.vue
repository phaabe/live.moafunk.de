<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import type { Playlist, PlaylistSlot, RerunTime } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import RhythmTiles from '../RhythmTiles.vue';
import TimeSpinners from '../TimeSpinners.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import WhatPlays from './WhatPlays.vue';
import { listText, pickError, variantsOf } from './variants';
import {
  DAYS,
  addDays,
  clock,
  dateText,
  lengthOf,
  minutes,
  mondayOf,
  nextDate,
  slotDays,
  slotRepeats,
  takenBy,
} from './weekPlan';

/** What the popup starts with; `id` = change this time, `date` = the date that was clicked. */
export type SlotDraft = Partial<PlaylistSlot> & { date?: string };
export type SlotSave = Omit<PlaylistSlot, 'id' | 'picks'> & { id?: number };
export type TimeSave = Pick<RerunTime, 'days' | 'start' | 'end'> & { id?: number };

// Flow screen `playlist-slot` (rev 123): add a time to the week plan or change
// one. What plays: the whole playlist, variants together, or one random
// variant each time. Rhythm, Day and the Start and Length spinners are those
// of the show form. Two times with the same rhythm can never overlap on a
// date: Add stays grey and the line says who has it. A rarer time is no clash.
// Rev 124: on the Schedule admins choose first, Playlist or Rerun time. A
// rerun time is the same every week: only Day, Start and Length.
const props = defineProps<{
  draft: SlotDraft;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** Monday of the week that is shown: No fixed rhythm plays in it without a clicked date. */
  week: string;
  /** Berlin now, for the first date of every 2 or 4 weeks. */
  now: { date: string; minute: number };
  busy: boolean;
  /** On a playlist: a free hour ("Book Dub here?") or its own time ("Change this Dub time"). */
  mode?: 'book' | 'change';
  /** For "book": the free hours around the click, "10:00" to "12:00". */
  free?: { from: string; to: string };
  /** Admins on the Schedule: Playlist or Rerun time. */
  rerunTime?: boolean;
  /** The rerun time to change. */
  time?: RerunTime | null;
}>();
const emit = defineEmits<{
  close: [];
  save: [slot: SlotSave];
  remove: [id: number];
  saveTime: [time: TimeSave];
  removeTime: [id: number];
}>();

const kind = ref<'playlist' | 'rerun'>(
  props.time || !props.playlists.length ? 'rerun' : 'playlist'
);
const rerun = computed(() => kind.value === 'rerun');

const start = props.draft.start ?? '18:00';
const form = reactive({
  playlist_id: props.draft.playlist_id ?? props.playlists[0]?.id,
  days: [...(props.draft.days ?? [])],
  every: props.draft.every ?? 1,
  start: minutes(start),
  length: lengthOf(start, props.draft.end ?? '22:00'),
  cut: props.draft.cut ?? false,
  target: props.draft.target ?? 'all',
  variant_ids: [...(props.draft.variant_ids ?? [])],
});

const playlist = computed(() => props.playlists.find((p) => p.id === form.playlist_id));
// Another playlist has other variants: start again with the whole playlist.
watch(
  () => form.playlist_id,
  () => {
    form.target = 'all';
    form.variant_ids = [];
  }
);
const pickWrong = computed(() =>
  pickError(form.target, variantsOf(playlist.value, form.variant_ids).length)
);

const own = computed(() => props.playlists.find((p) => p.id === props.draft.playlist_id));
const title = computed(() =>
  props.time
    ? 'Edit rerun time'
    : props.mode === 'book'
      ? `Book ${own.value?.name} here?`
      : props.mode === 'change'
        ? `Change this ${own.value?.name} time`
        : props.draft.id
          ? 'Edit time'
          : 'Add to the week'
);
const lower = (s: string) => s[0].toLowerCase() + s.slice(1);
/** Under the title: the clicked date and the free hours, or the time as it is. */
const context = computed(() => {
  const d = props.draft;
  if (props.mode === 'book' && d.date && props.free) {
    const { from, to } = props.free;
    return `${dateText(d.date)} · ${from === to ? 'free all day' : `free from ${from} to ${to}`}`;
  }
  if (props.mode === 'change' && d.days && d.every !== undefined)
    return `${slotDays({ days: d.days })} · ${d.start}–${d.end} · ${lower(slotRepeats({ every: d.every, week: d.week ?? null }))}`;
  return null;
});

/** The clicked date, if it is still ahead: a rhythm starts there, else from now. */
const from = computed(() =>
  props.draft.date && props.draft.date > props.now.date
    ? { date: props.draft.date, minute: 0 }
    : props.now
);
/** The first date of each picked day, in date order. */
const firsts = computed(() =>
  form.days.map((d) => nextDate(d, form.start, from.value)).sort((a, b) => a.localeCompare(b))
);
/** Monday of the week it plays once, or of its first week with a rhythm. */
const week = computed(() => {
  const d = props.draft;
  if (form.every === 0) return mondayOf(d.date ?? d.week ?? props.week);
  // A rhythm that is kept keeps its weeks.
  if (d.id && d.every === form.every && d.week) return d.week;
  return firsts.value.length ? mondayOf(firsts.value[0]) : props.week;
});
/** Under the tiles: when it plays. */
const plays = computed(() => {
  if (form.every === 0) {
    const dates = [...form.days].sort().map((d) => dateText(addDays(week.value, d - 1)));
    return dates.length ? `Plays once: ${listText(dates)}.` : null;
  }
  if (form.every === 1 || !form.days.length) return null;
  const step = 7 * form.every;
  const three = (date: string) => [0, 1, 2].map((i) => addDays(date, i * step));
  if (form.days.length === 1) {
    // The first date of its weeks that is still ahead.
    let date = addDays(week.value, form.days[0] - 1);
    while (date < firsts.value[0]) date = addDays(date, step);
    return `Plays ${three(date).map(dateText).join(', ')} and on.`;
  }
  let monday = week.value;
  while (monday < mondayOf(firsts.value[0])) monday = addDays(monday, step);
  return `Plays in the weeks of ${three(monday)
    .map((d) => dateText(d).slice(3))
    .join(', ')} and on.`;
});

const pad = (n: number) => String(n).padStart(2, '0');
const ampm = (m: number) => {
  const h = Math.floor(m / 60) % 24;
  return `${pad(((h + 11) % 12) + 1)}:${pad(m % 60)} ${h < 12 ? 'AM' : 'PM'}`;
};
const ends = computed(() => {
  const end = form.start + form.length;
  return `Ends at ${ampm(end % 1440)}${end >= 1440 ? ', the next day.' : '.'}`;
});
function setTime(s: number, length: number) {
  form.start = s;
  form.length = length;
}

const slot = computed<SlotSave>(() => ({
  id: props.draft.id,
  playlist_id: form.playlist_id,
  days: [...form.days].sort(),
  start: clock(form.start),
  end: clock(form.start + form.length),
  every: form.every,
  week: form.every === 1 ? null : week.value,
  cut: form.cut,
  target: form.target,
  variant_ids: form.target === 'all' ? [] : [...form.variant_ids].sort((a, b) => a - b),
}));
const complete = computed(() => !!form.days.length);
const clash = computed(() => {
  const taken = complete.value && !rerun.value ? takenBy(slot.value, props.slots) : null;
  if (!taken) return null;
  const name = props.playlists.find((p) => p.id === taken.slot.playlist_id)?.name;
  return `${taken.when} is taken by ${name}. Only one playlist can play at a time.`;
});
const ready = computed(
  () => complete.value && (rerun.value || (!clash.value && !pickWrong.value)) && !props.busy
);
/** Add was clicked without a day. */
const marked = ref(false);
const noDay = computed(() => marked.value && !form.days.length);

function save() {
  if (!ready.value) marked.value = true;
  else if (!rerun.value) emit('save', slot.value);
  else {
    const { days, start, end } = slot.value;
    emit('saveTime', { id: props.time?.id, days, start, end });
  }
}

function toggle(day: number) {
  form.days = form.days.includes(day) ? form.days.filter((d) => d !== day) : [...form.days, day];
}
</script>

<template>
  <PlaylistDialog :title="title" @close="emit('close')">
    <p v-if="context" class="context">{{ context }}</p>
    <form @submit.prevent="save">
      <div v-if="rerunTime && !time && !draft.id" class="kind" role="radiogroup" aria-label="Add">
        <label class="radio"
          ><input
            v-model="kind"
            type="radio"
            value="playlist"
            :disabled="!playlists.length"
          />Playlist</label
        >
        <label class="radio"><input v-model="kind" type="radio" value="rerun" />Rerun time</label>
      </div>
      <label v-if="!rerun" class="pl-field"
        ><span class="label">Playlist</span
        ><select v-model="form.playlist_id" data-focus>
          <option v-for="p in playlists" :key="p.id" :value="p.id">{{ p.name }}</option>
        </select></label
      >
      <WhatPlays
        v-if="!rerun"
        v-model:target="form.target"
        v-model:variants="form.variant_ids"
        :playlist="playlist"
      />
      <div v-if="!rerun">
        <p class="pl-label">Rhythm</p>
        <RhythmTiles v-model="form.every" label="Rhythm" />
        <p v-if="noDay && form.every === 0" class="field-error" role="alert">
          Pick a day under Every week first.
        </p>
        <p v-else-if="plays" class="plays">{{ plays }}</p>
      </div>
      <div v-if="rerun || form.every !== 0">
        <p class="pl-label">Day</p>
        <div :class="['days', { 'has-error': noDay }]" role="group" aria-label="Day">
          <button
            v-for="(name, i) in DAYS"
            :key="name"
            type="button"
            :class="['day', { on: form.days.includes(i + 1) }]"
            :aria-pressed="form.days.includes(i + 1)"
            @click="toggle(i + 1)"
          >
            {{ name }}
          </button>
        </div>
        <p v-if="noDay" class="field-error" role="alert">Pick a day</p>
      </div>
      <div>
        <p class="pl-label">Time</p>
        <TimeSpinners long :start="form.start" :length="form.length" @change="setTime" />
        <p class="ends">{{ ends }}</p>
      </div>
      <p v-if="clash" class="clash" role="alert">
        <BoardIcon name="warn" /><span>{{ clash }}</span>
      </p>
      <fieldset v-if="!rerun">
        <legend class="pl-label">Start</legend>
        <label class="radio"
          ><input v-model="form.cut" type="radio" :value="false" />When the current track
          ends</label
        >
        <label class="radio"
          ><input v-model="form.cut" type="radio" :value="true" />On time, cuts the current
          track</label
        >
      </fieldset>
      <div class="pl-actions">
        <BaseButton
          v-if="mode === 'change' || time"
          variant="secondary"
          class="quiet-danger delete"
          :disabled="busy"
          @click="time ? emit('removeTime', time.id) : emit('remove', draft.id!)"
          ><BoardIcon name="trash" :size="16" />Delete</BaseButton
        >
        <BaseButton variant="secondary" @click="emit('close')">Cancel</BaseButton>
        <BaseButton
          type="submit"
          :disabled="busy || (!rerun && (!!clash || !!pickWrong))"
          :aria-disabled="!ready"
          >{{ mode === 'book' ? 'Book' : draft.id || time ? 'Save' : 'Add' }}</BaseButton
        >
      </div>
    </form>
  </PlaylistDialog>
</template>

<style scoped>
fieldset {
  margin: 0;
  padding: 0;
  border: 0;
}

legend {
  padding: 0;
  margin-bottom: 6px;
}

.pl-label {
  margin-bottom: 8px;
}

.kind {
  display: flex;
  gap: 22px;
}

.context,
.plays,
.ends {
  color: #c8c8d4;
  font-size: var(--font-size-sm);
}

.plays {
  margin-top: 8px;
}

.ends {
  margin-top: 8px;
  text-align: center;
}

/* The day buttons of the show form: a picked day is taller and yellow. */
.days {
  display: flex;
  align-items: center;
  gap: 6px;
}

.day {
  flex: 1 0 auto;
  min-height: 52px;
  padding: 0 4px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font: 700 0.95rem var(--font-family);
  white-space: nowrap;
  cursor: pointer;
  transition:
    flex-grow 0.15s,
    min-height 0.15s;
}

.day.on {
  flex: 3 0 auto;
  min-height: 68px;
  padding: 0 12px;
  border: 2px solid var(--color-primary);
  background: rgb(255 236 68 / 10%);
  color: var(--color-primary);
  font-size: 1.2rem;
}

.has-error .day {
  border-color: var(--color-error);
}

.radio {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  font-weight: 600;
  cursor: pointer;
}

.radio input {
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: var(--color-primary);
}

.clash {
  display: flex;
  gap: 10px;
  padding: 10px 12px;
  border: 1px solid var(--color-warning);
  border-radius: var(--radius-lg);
  background: var(--color-warning-bg);
  color: #fbbf24;
  font-size: var(--font-size-sm);
}

.clash svg {
  flex: none;
}

.delete {
  margin-right: auto;
}

@media (max-width: 480px) {
  .days {
    gap: 4px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .day {
    transition: none;
  }
}
</style>
