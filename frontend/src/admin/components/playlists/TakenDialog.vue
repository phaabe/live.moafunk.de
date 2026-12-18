<script setup lang="ts">
import { computed, ref } from 'vue';
import { BaseButton } from '@shared/components';
import type { BookedTime, Playlist, PlaylistSlot, playlistsApi } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import RhythmTiles, { type Every } from '../RhythmTiles.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import type { SlotSave } from './SlotDialog.vue';
import WhatPlays from './WhatPlays.vue';
import { pickError, variantsOf } from './variants';
import {
  addDays,
  clock,
  dateText,
  lengthOf,
  minutes,
  mondayOf,
  nextDate,
  nextFree,
  slotDays,
  slotRepeats,
  type Block,
} from './weekPlan';

export type ShareBody = Parameters<typeof playlistsApi.shareSlot>[1];

// Flow screen `playlist-taken` (rev 123): a click on a grey block of When it
// plays. This playlist gets the next free date at that time, or shares the
// time: the other playlist then plays every 2 or 4 weeks from its next date
// and this one every week, so it plays in the weeks between. Only a time of
// every week can be shared; a show keeps its time.
const props = defineProps<{
  block: Block;
  /** The date the clicked time starts. */
  date: string;
  playlist: Playlist;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** The booked shows of the next 8 weeks. */
  shows: BookedTime[];
  now: { date: string; minute: number };
  busy: boolean;
}>();
const emit = defineEmits<{
  close: [];
  share: [id: number, share: ShareBody];
  book: [slot: SlotSave];
}>();

const show = props.block.show;
const other = props.block.slot;
const name = show
  ? (show.name ?? 'Show')
  : (props.playlists.find((p) => p.id === other?.playlist_id)?.name ?? '');
const start = show?.start_time ?? other!.start;
const end = show ? (show.end_time ?? clock(minutes(start) + 60)) : other!.end;
const time = `${start}–${end}`;
/** 1 = Monday. */
const day = (Date.parse(props.date) - Date.parse(mondayOf(props.date))) / 86_400_000 + 1;
const canShare = !show && other!.every === 1;

const title = show ? `Taken by the show ${name}` : `Taken by ${name}`;
const context = show
  ? `Show ${name} · booked for ${dateText(show.date)} · ${time}`
  : `Playlist ${name} · ${slotDays(other!)} ${time} · ${slotRepeats(other!).toLowerCase()}`;
const link = show
  ? show.id && {
      to: { name: 'show-detail', params: { id: show.id } },
      text: `Open the show ${name}`,
    }
  : {
      to: { name: 'playlist', params: { id: other!.playlist_id } },
      text: `Open the playlist ${name}`,
    };

const free = computed(() =>
  nextFree(
    day,
    minutes(start),
    lengthOf(start, end),
    props.playlist.id,
    props.slots,
    props.shows,
    props.now
  )
);
const WEEKDAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
const freeText = computed(() =>
  free.value
    ? `${dateText(free.value)}, ${time} is free.`
    : `No free ${WEEKDAYS[day - 1]} ${time} in the next 8 weeks.`
);

const way = ref<'share' | 'book'>(canShare ? 'share' : 'book');
const every = ref<Every>(2);
/** Book: every week from the free date on, not only that date. */
const later = ref(false);
const target = ref<PlaylistSlot['target']>('all');
const variantIds = ref<number[]>([]);
const pickWrong = computed(() =>
  pickError(target.value, variantsOf(props.playlist, variantIds.value).length)
);

/** Share: who plays in the next six weeks of that day. */
const weeks = computed(() => {
  const first = nextDate(day, minutes(start), props.now);
  return [0, 1, 2, 3, 4, 5].map((i) => ({
    date: dateText(addDays(first, i * 7)),
    own: i % every.value !== 0,
  }));
});

const ready = computed(
  () => !props.busy && !pickWrong.value && (way.value === 'share' || !!free.value)
);
function save() {
  if (!ready.value) return;
  const what = {
    target: target.value,
    variant_ids: target.value === 'all' ? [] : variantIds.value,
  };
  if (way.value === 'share')
    emit('share', other!.id, {
      day,
      every: every.value as 2 | 4,
      playlist_id: props.playlist.id,
      cut: false,
      ...what,
    });
  else
    emit('book', {
      playlist_id: props.playlist.id,
      days: [day],
      start,
      end,
      every: later.value ? 1 : 0,
      week: later.value ? null : mondayOf(free.value!),
      cut: false,
      ...what,
    });
}
</script>

<template>
  <PlaylistDialog :title="title" @close="emit('close')">
    <p class="context">{{ context }}</p>
    <form @submit.prevent="save">
      <fieldset v-if="canShare">
        <legend class="pl-label">What should happen?</legend>
        <div class="ways">
          <div :class="['way', { on: way === 'share' }]" @click="way = 'share'">
            <label
              ><input v-model="way" type="radio" name="way" value="share" data-focus />Share this
              time with {{ name }}</label
            >
            <small
              >{{ name }} gets a wider rhythm. {{ playlist.name }} plays in the weeks
              between.</small
            >
          </div>
          <div :class="['way', { on: way === 'book', off: !free }]" @click="free && (way = 'book')">
            <label
              ><input v-model="way" type="radio" name="way" value="book" :disabled="!free" />Book
              the next free time</label
            >
            <small>{{ freeText }}</small>
          </div>
        </div>
      </fieldset>
      <div v-else :class="['way', 'on', 'one', { off: !free }]">
        <b>Book the next free time</b><small>{{ freeText }}</small>
      </div>
      <p v-if="show" class="note">
        A show keeps its time: its hosts book it. So there is no rhythm option here.
      </p>

      <template v-if="way === 'share'">
        <div>
          <p class="pl-label">New rhythm for {{ name }}</p>
          <RhythmTiles v-model="every" :only="[2, 4]" :label="`New rhythm for ${name}`" />
        </div>
        <div>
          <p class="pl-label">Next 6 weeks</p>
          <ul class="weeks">
            <li v-for="w in weeks" :key="w.date" :class="{ own: w.own }">
              <span>{{ w.date }}</span
              ><b>{{ w.own ? playlist.name : name }}</b>
            </li>
          </ul>
        </div>
      </template>
      <label v-else-if="free" class="more"
        ><input v-model="later" type="checkbox" />{{
          show ? 'Every week. A booked show still cuts in.' : 'Also book the later free weeks'
        }}</label
      >

      <WhatPlays v-model:target="target" v-model:variants="variantIds" :playlist="playlist" />

      <div class="pl-actions">
        <router-link v-if="link" :to="link.to" class="pl-link open"
          ><span>{{ link.text }}</span
          ><BoardIcon name="chevron" :size="14"
        /></router-link>
        <BaseButton variant="secondary" @click="emit('close')">Cancel</BaseButton>
        <BaseButton type="submit" :disabled="busy || !!pickWrong" :aria-disabled="!ready">{{
          way === 'share' ? 'Share time' : 'Book'
        }}</BaseButton>
      </div>
    </form>
  </PlaylistDialog>
</template>

<style scoped>
form {
  display: flex;
  flex-direction: column;
  gap: 18px;
}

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

.context,
.note {
  color: #c8c8d4;
  font-size: var(--font-size-sm);
}

.ways {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.way {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 12px 14px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  cursor: pointer;
}

.way.on {
  border: 2px solid var(--color-primary);
  background: #17160d;
}

.way.off {
  opacity: 0.55;
  cursor: default;
}

.way.one {
  cursor: default;
}

.way label {
  display: flex;
  align-items: center;
  gap: 10px;
  font-weight: 700;
  cursor: inherit;
}

.way input,
.more input {
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: var(--color-primary);
}

.way small {
  color: #c8c8d4;
  font-size: 14px;
}

.weeks {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.weeks li {
  display: flex;
  flex-direction: column;
  padding: 8px 10px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: #14142a;
  color: #a8a8bc;
  font-size: 13px;
}

.weeks li b {
  color: #e4e4ee;
  font-size: 15px;
}

.weeks li.own {
  border-color: var(--color-primary);
  background: rgb(255 236 68 / 10%);
}

.weeks li.own b {
  color: var(--color-primary);
}

.more {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  font-weight: 600;
  cursor: pointer;
}

.open {
  margin-right: auto;
}

@media (max-width: 480px) {
  .weeks {
    grid-template-columns: repeat(2, 1fr);
  }
}
</style>
