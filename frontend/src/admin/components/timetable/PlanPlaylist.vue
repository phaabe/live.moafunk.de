<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import type { Playlist, PlaylistSlot } from '../../api';
import { episodeDay } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import PatternCover from '../playlists/PatternCover.vue';
import type { SlotSave } from '../playlists/SlotDialog.vue';
import { variantColor } from '../playlists/variants';
import {
  addDays,
  clock,
  countText,
  mondayOf,
  nextDate,
  sizeText,
  slotRepeats,
  takenBy,
  DAYS,
} from '../playlists/weekPlan';
import { firstLength, hoursText, lengths, spanText, type Draft, type PlanHour } from './plan';

// Flow screens `schedule-playlist` and `schedule-playlist-time` (rev 137,
// draft 3E). First All playlists as covers (`list`), then the picked
// playlist's card: its cover, Repeat, the day chips (one date, or with a
// rhythm one or more weekdays), the Time and Length boxes and Variant. A new
// time starts when the current track ends; Start is set on the playlist page.
// With `edit` the card starts with that time and keeps its Start and a set of
// variants. The draft is the clicked day and time: the page draws it in the
// week and drags it; the other picked weekdays stay.
const props = defineProps<{
  hour: PlanHour;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** Berlin now, for past days and the first date of a rhythm. */
  now: { date: string; minute: number };
  busy: boolean;
  readOnly: string | null;
  edit?: PlaylistSlot | null;
  /** A new time starts with the draft's length: it was set in the week. */
  keep?: boolean;
}>();
const emit = defineEmits<{
  cancel: [];
  length: [minutes: number];
  save: [slot: SlotSave];
  bad: [bad: boolean];
  /** Edit: take the time off the plan, with all its days. */
  remove: [];
  /** With a rhythm, the other picked weekdays (0 = Monday): the week shows copies there. */
  copies: [days: number[]];
}>();
/** Where the time will be; the page draws it in the week and drags it. */
const draft = defineModel<Draft | null>('draft', { default: null });
/** All playlists shows instead of the playlist's card. */
const list = defineModel<boolean>('list', { default: false });

const edit = props.edit;
const own = ref(0);
const length = computed({
  get: () => draft.value?.length ?? own.value,
  set: (l) => (draft.value ? (draft.value = { ...draft.value, length: l }) : (own.value = l)),
});
const steps = computed(() => {
  const s = lengths(props.hour.until - props.hour.from, true);
  return length.value && !s.includes(length.value) ? [...s, length.value].sort((a, b) => a - b) : s;
});
if (!edit && !props.keep) length.value = firstLength(steps.value);
watch(length, (l) => emit('length', l), { immediate: true });
const at = computed(() => Math.max(0, steps.value.indexOf(length.value)));
const stepLength = (by: number) => (length.value = steps.value[at.value + by]);

const playlistId = ref(edit?.playlist_id ?? props.playlists[0]?.id);
const playlist = computed(() => props.playlists.find((p) => p.id === playlistId.value));
/** A playlist was picked here or comes with the edit: All playlists marks it. */
const chosen = ref(!!edit);
function pick(id: number) {
  playlistId.value = id;
  chosen.value = true;
  list.value = false;
}
const variantsText = (p: Playlist) =>
  p.variants.length ? countText(p.variants.length, 'variant') : 'No variants';

/** Variants together (set on the playlist page): kept until another choice. */
const kept = edit?.target === 'variants' && edit.variant_ids.length > 1 ? edit.variant_ids : null;
/** 'all', 'random', 'kept' or a variant id. */
const plays = ref<'all' | 'random' | 'kept' | number>(
  !edit || edit.target === 'all'
    ? 'all'
    : edit.target === 'random'
      ? 'random'
      : kept
        ? 'kept'
        : edit.variant_ids[0]
);
watch(playlistId, () => (plays.value = 'all'));
const variants = computed(() => playlist.value?.variants ?? []);
const keptName = computed(() =>
  kept && playlistId.value === edit?.playlist_id
    ? variants.value
        .filter((v) => kept.includes(v.id))
        .map((v) => v.name)
        .join(' + ')
    : ''
);
const tiles = computed(() => {
  const p = playlist.value;
  if (!p || !variants.value.length) return [];
  const tile = (key: typeof plays.value, name: string, count?: number, color?: string) => ({
    key,
    name,
    label: count === undefined ? name : `${name} · ${count}`,
    count,
    color,
  });
  return [
    tile('all', 'All tracks', p.tracks),
    ...variants.value.map((v) => tile(v.id, v.name, v.tracks, variantColor(p, v.id))),
    ...(keptName.value ? [tile('kept', keptName.value)] : []),
    ...(variants.value.length > 1 ? [tile('random', 'Random variant')] : []),
  ];
});

const RHYTHMS = [
  { every: 0, name: 'No rhythm' },
  { every: 1, name: '1 week' },
  { every: 2, name: '2 weeks' },
  { every: 4, name: '4 weeks' },
] as const;
const every = ref<0 | 1 | 2 | 4>(edit?.every ?? 0);
const rhythmName = computed(() => RHYTHMS.find((r) => r.every === every.value)!.name);

/** The draft's weekday (1 = Monday). */
const day = computed(() => props.hour.day + 1);
// The chips start with today's weekday: seven days in a row that hold the
// draft's date (this week: today and the next six days).
const first = computed(() => Math.floor(props.now.minute / 1440));
const order = computed(() => Array.from({ length: 7 }, (_, i) => ((first.value + i) % 7) + 1));
/** Days from the draft's chip to weekday `d`'s chip. */
const fromDraft = (d: number) =>
  ((d - 1 - first.value + 7) % 7) - ((day.value - 1 - first.value + 7) % 7);
const dateOf = (d: number) => addDays(props.hour.date, fromDraft(d));
/** A date in another week moves the draft out of this one: the page follows it. */
const moveTo = (d: number, from: number) => {
  if (draft.value)
    draft.value = { ...draft.value, start: (props.hour.day + fromDraft(d)) * 1440 + from };
};
/** Has this day and time begun? A new time, and one without a rhythm, may not go there. */
const over = (date: string, from: number) =>
  date < props.now.date || (date === props.now.date && from < props.now.minute % 1440);
const guarded = computed(() => !edit || every.value === 0);
/** The other picked weekdays: the draft's day is always picked. */
const others = ref(edit ? edit.days.filter((d) => d !== day.value) : []);
const days = computed(() =>
  every.value ? [...new Set([...others.value, day.value])].sort((a, b) => a - b) : [day.value]
);
const isPicked = (d: number) => days.value.includes(d);
watch(
  () => (every.value ? days.value.filter((d) => d !== day.value).map((d) => d - 1) : []),
  (c) => emit('copies', c),
  { immediate: true }
);
onBeforeUnmount(() => emit('copies', []));
/**
 * The start the draft gets on weekday `d`'s date. When that time is over
 * today, the next full hour; null when that is over too (a past date, or no
 * full hour left today).
 */
function startOn(d: number): number | null {
  const date = dateOf(d);
  if (!guarded.value || !over(date, props.hour.from)) return props.hour.from;
  const next = Math.ceil((props.now.minute % 1440) / 60) * 60;
  return date === props.now.date && next < 1440 ? next : null;
}
const dayOff = (d: number) => !!props.readOnly || (!every.value && startOn(d) === null);
function pickRhythm(e: 0 | 1 | 2 | 4) {
  // From one date to a rhythm: start with that date's weekday.
  if (e && !every.value) others.value = [];
  every.value = e;
}
function pickDay(d: number) {
  if (!every.value) {
    const from = startOn(d) ?? props.hour.from;
    // A later start fits the length into its free time, like Time does.
    refit = !edit && from !== props.hour.from;
    return moveTo(d, from);
  }
  if (others.value.includes(d)) {
    others.value = others.value.filter((o) => o !== d);
  } else if (d !== day.value) {
    others.value = [...others.value, d];
  } else {
    // The draft's day goes: the draft moves to the next picked day; the last one stays.
    const next = [...others.value]
      .sort((a, b) => ((a - d + 7) % 7) - ((b - d + 7) % 7))
      .find((o) => !guarded.value || !over(dateOf(o), props.hour.from));
    if (!next) return;
    others.value = others.value.filter((o) => o !== next);
    moveTo(next, props.hour.from);
  }
}

/** Time moves the start by 1 h and keeps its minutes; a new time then fits its free time. */
const canEarlier = computed(
  () =>
    !props.readOnly &&
    props.hour.from >= 60 &&
    !(guarded.value && over(props.hour.date, props.hour.from - 60))
);
const canLater = computed(() => !props.readOnly && props.hour.from + 60 < 1440);
let refit = false;
function retime(by: number) {
  refit = !edit;
  moveTo(day.value, props.hour.from + by);
}
watch(
  () => props.hour.from,
  () => {
    const room = props.hour.until - props.hour.from;
    if (refit && room > 0 && length.value > room) length.value = room;
    refit = false;
  }
);
const free = computed(() => props.hour.until > props.hour.from);

const slot = computed<SlotSave>(() => {
  // A rhythm starts from the clicked date when it is still ahead, else from now.
  const after = props.hour.date > props.now.date ? { date: props.hour.date, minute: 0 } : props.now;
  return {
    ...(edit ? { id: edit.id } : {}),
    playlist_id: playlistId.value!,
    days: days.value,
    start: clock(props.hour.from),
    end: clock(props.hour.from + length.value),
    every: every.value,
    week:
      every.value === 1
        ? null
        : edit && every.value === edit.every
          ? edit.week
          : mondayOf(
              every.value === 0 ? props.hour.date : nextDate(day.value, props.hour.from, after)
            ),
    cut: edit?.cut ?? false,
    target: plays.value === 'all' ? 'all' : plays.value === 'random' ? 'random' : 'variants',
    variant_ids:
      plays.value === 'all'
        ? []
        : plays.value === 'random'
          ? variants.value.map((v) => v.id)
          : plays.value === 'kept'
            ? kept!
            : [plays.value],
  };
});
/** "Every 2 weeks from Do 17.12.": the first of its days that is still ahead. */
const startsText = computed(() => {
  const s = slot.value;
  if (!s.every) return '';
  const first = s.days
    .map((d) => {
      let date = addDays(s.week ?? mondayOf(props.now.date), d - 1);
      while (over(date, props.hour.from)) date = addDays(date, 7 * s.every);
      return date;
    })
    .sort()[0];
  return `${slotRepeats(s)} from ${episodeDay(first)}`;
});
const clash = computed(() => {
  const taken = takenBy(slot.value, props.slots);
  if (!taken) return null;
  const name = props.playlists.find((p) => p.id === taken.slot.playlist_id)?.name;
  return `${taken.when} is taken by ${name}. Only one playlist can play at a time.`;
});
const ready = computed(
  () => !!playlist.value && !clash.value && !props.busy && (!!edit || free.value)
);
watch(clash, (c) => emit('bad', !!c), { immediate: true });
</script>

<template>
  <div v-if="list" :class="['plan-form', { ro: readOnly }]">
    <h2 class="pl-label">Playlist</h2>
    <p v-if="!playlists.length" class="pl-text">There is no playlist yet.</p>
    <div class="list covers">
      <button
        v-for="p in playlists"
        :key="p.id"
        type="button"
        class="cover-pick"
        :aria-pressed="chosen && playlistId === p.id"
        :aria-label="p.name"
        :aria-describedby="`pl-size-${p.id} pl-vars-${p.id}`"
        @click="pick(p.id)"
      >
        <PatternCover class="cover" :name="p.name" />
        <b>{{ p.name }}</b>
        <small :id="`pl-size-${p.id}`">{{ sizeText(p.tracks, p.seconds) }}</small>
        <small :id="`pl-vars-${p.id}`">{{ variantsText(p) }}</small>
      </button>
    </div>
    <div class="bar">
      <p v-if="readOnly" class="pl-text">{{ readOnly }}</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
      </div>
    </div>
  </div>
  <div v-else :class="['plan-form', { ro: readOnly }]">
    <div v-if="playlist" class="banner">
      <PatternCover class="banner-cover" :name="playlist.name" />
      <span class="banner-name">
        <b>{{ playlist.name }}</b>
        <small
          >{{ sizeText(playlist.tracks, playlist.seconds)
          }}{{ variants.length ? ` · ${variantsText(playlist)}` : '' }}</small
        >
      </span>
    </div>
    <div class="fields">
      <h2 class="pl-label">Repeat</h2>
      <div class="rhythms">
        <div role="radiogroup" aria-label="Repeat">
          <button
            v-for="r in RHYTHMS"
            :key="r.every"
            type="button"
            role="radio"
            :class="{ free: !r.every }"
            :aria-checked="every === r.every"
            :aria-label="r.name"
            @click="pickRhythm(r.every)"
          >
            <svg viewBox="0 0 28 28" aria-hidden="true">
              <rect
                v-for="w in 4"
                :key="w"
                x="4"
                :y="(w - 1) * 7 + 1.5"
                width="20"
                height="5"
                rx="2"
                :class="{ air: r.every && (w - 1) % r.every === 0 }"
              />
            </svg>
          </button>
        </div>
        <span class="rhythm-name">{{ rhythmName }}</span>
      </div>
      <div class="days-head">
        <h2 class="pl-label">{{ every ? 'Weekdays' : 'Date' }}</h2>
        <small>{{ every ? 'one or more' : 'one date' }}</small>
      </div>
      <div class="days" role="group" :aria-label="every ? 'Weekdays' : 'Date'">
        <button
          v-for="d in order"
          :key="d"
          type="button"
          :aria-pressed="isPicked(d)"
          :aria-label="every ? DAYS[d - 1] : episodeDay(dateOf(d))"
          :disabled="dayOff(d)"
          @click="pickDay(d)"
        >
          <b>{{ DAYS[d - 1] }}</b
          ><small v-if="!every">{{ episodeDay(dateOf(d)).slice(3) }}</small>
        </button>
      </div>
      <p v-if="every" class="pl-text">{{ startsText }}</p>
      <div class="boxes">
        <div class="box">
          <span class="label pl-label">Time</span>
          <b>{{ clock(hour.from) }}</b>
          <small>{{ free ? `free until ${clock(hour.until)}` : 'This hour is not free.' }}</small>
          <div>
            <button type="button" aria-label="Earlier" :disabled="!canEarlier" @click="retime(-60)">
              −
            </button>
            <button type="button" aria-label="Later" :disabled="!canLater" @click="retime(60)">
              +
            </button>
          </div>
        </div>
        <div class="box">
          <span class="label pl-label">Length</span>
          <b>{{ hoursText(length) }}</b>
          <small>{{ spanText(hour.from, length) }}</small>
          <div>
            <button
              type="button"
              aria-label="Shorter"
              :disabled="!!readOnly || at === 0"
              @click="stepLength(-1)"
            >
              −
            </button>
            <button
              type="button"
              aria-label="Longer"
              :disabled="!!readOnly || at === steps.length - 1"
              @click="stepLength(1)"
            >
              +
            </button>
          </div>
        </div>
      </div>
      <h2 class="pl-label">Variant</h2>
      <div v-if="tiles.length" class="variants" role="radiogroup" aria-label="Variant">
        <button
          v-for="t in tiles"
          :key="t.key"
          type="button"
          role="radio"
          :aria-checked="plays === t.key"
          :aria-label="t.label"
          @click="plays = t.key"
        >
          <i :class="{ none: !t.color }" :style="{ background: t.color }" aria-hidden="true"></i
          ><span>{{ t.name }}</span
          ><small v-if="t.count !== undefined">{{ t.count }}</small>
        </button>
      </div>
      <p v-else-if="playlist" class="pl-text">
        No variants: all {{ playlist.tracks }} tracks play.
      </p>
    </div>
    <div class="bar">
      <p v-if="clash" class="clash" role="alert">
        <BoardIcon name="warn" /><span>{{ clash }}</span>
      </p>
      <p v-if="readOnly" class="pl-text">{{ readOnly }}</p>
      <div class="pl-actions">
        <BaseButton
          v-if="edit && !readOnly"
          variant="secondary"
          class="remove"
          :disabled="busy"
          @click="emit('remove')"
          ><BoardIcon name="trash" :size="16" />Remove</BaseButton
        >
        <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
        <BaseButton v-if="!readOnly" :disabled="!ready" @click="emit('save', slot)"
          >{{ edit ? `Save · ${DAYS[hour.day]}` : 'Add ·' }}
          {{ spanText(hour.from, length) }}</BaseButton
        >
      </div>
    </div>
  </div>
</template>

<style scoped src="./planForm.css"></style>

<style scoped>
/* Remove sits on the left, apart from Cancel and Save. */
.pl-actions .remove {
  margin-right: auto;
}

.cover-pick[aria-pressed='true'] {
  border-color: var(--color-primary);
  background: rgb(255 236 68 / 8%);
}

/* The playlist's cover as a wide banner, its name on it. */
.banner {
  position: relative;
  flex: none;
  height: 92px;
  overflow: hidden;
  border-radius: 10px;
}

.banner-cover {
  width: 100%;
  height: 100%;
}

.banner-name {
  position: absolute;
  bottom: 10px;
  left: 12px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-width: calc(100% - 24px);
  padding: 6px 10px;
  border-radius: 8px;
  background: rgb(15 15 35 / 94%);
}

.banner-name b {
  overflow: hidden;
  color: #fff;
  font: 700 17px var(--font-ui);
  white-space: nowrap;
  text-overflow: ellipsis;
}

.banner-name small,
.days-head small {
  color: #c8c8d4;
  font: 12px var(--font-family);
}

/* Only the fields scroll: the cover and the bar stay. */
.fields {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 14px;
  min-height: 0;
  overflow-y: auto;
}

.rhythms {
  display: flex;
  align-items: center;
  gap: 12px;
}

.rhythms > div {
  display: flex;
  gap: 6px;
}

.rhythms button {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  cursor: pointer;
}

.rhythms button[aria-checked='true'] {
  border: 2px solid var(--color-primary);
  background: rgb(255 236 68 / 10%);
}

.rhythms svg {
  width: 26px;
  height: 26px;
}

/* The week bars of the rhythm tiles: filled = weeks it plays. */
.rhythms rect {
  fill: none;
  stroke: #6c6c88;
  stroke-width: 1.2;
}

.rhythms rect.air {
  fill: var(--color-primary);
  stroke: var(--color-primary);
}

.rhythms button.free rect {
  stroke-dasharray: 2 2;
}

.rhythm-name {
  color: var(--color-primary);
  font: 700 14px var(--font-ui);
}

.days-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}

/* Seven day chips: the weekday over the date. */
.days {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 4px;
}

.days button,
.box button,
.variants button {
  border: 1px solid #34344c;
  border-radius: 8px;
  background: #141430;
  color: #eee;
  font-family: var(--font-ui);
  cursor: pointer;
}

.days button {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  min-width: 0;
  min-height: 48px;
  padding: 4px 0;
}

.days b {
  font-size: 13px;
}

.days small {
  font: 11px var(--font-family);
}

.days button[aria-pressed='true'],
.variants button[aria-checked='true'] {
  border-color: var(--color-primary);
  background: rgb(255 236 68 / 12%);
  color: var(--color-primary);
}

.days button:disabled,
.box button:disabled {
  cursor: not-allowed;
  opacity: 0.4;
}

/* Time and Length side by side. */
.boxes {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}

.box {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 12px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
}

.box b {
  color: #fff;
  font: 700 24px/1.15 var(--font-family);
}

.box small {
  min-height: 32px;
  color: #c8c8d4;
  font: 12px/1.3 var(--font-family);
}

.box div {
  display: flex;
  gap: 8px;
}

.box button {
  width: 44px;
  height: 44px;
  font: 700 20px var(--font-ui);
}

.variants {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 6px;
}

.variants button {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  min-height: 40px;
  padding: 0 10px;
  font-size: 13px;
  font-weight: 700;
  text-align: left;
}

.variants span {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.variants small {
  color: #c8c8d4;
  font: 11px var(--font-family);
}

.variants i {
  flex: none;
  width: 10px;
  height: 10px;
  border-radius: 50%;
}

.variants i.none {
  border: 1px solid #6c6c88;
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
</style>
