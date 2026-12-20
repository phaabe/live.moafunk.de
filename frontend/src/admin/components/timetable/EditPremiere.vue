<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { announcementsApi, showsApi, type AnnouncementStatus, type BookedTime } from '../../api';
import { lengthBetween, MAX_LENGTH, MIN_LENGTH, parseHhmm } from '../../bookSlot';
import { episodeDay } from '../../episodeRow';
import { moveWarning } from '../../promotion';
import { clock, minutes } from '../playlists/weekPlan';
import { draftAt, weekMinute, type Draft } from './plan';

// Flow screen `schedule-edit-premiere` (rev 134): Date and Time of a booked
// premiere, the fields of the Episode page. The week shows the draft and it
// can be dragged; the fields follow it. A new date or start unsets the booked
// Instagram times, so an amber line says so before Save. A clash with another
// premiere or a past time is red text in the bar and Save stays grey.
const props = defineProps<{
  show: BookedTime;
  monday: string;
  /** The premieres of the week, for the clash. */
  booked: BookedTime[];
  now: { date: string; minute: number };
}>();
const emit = defineEmits<{ cancel: []; saved: []; bad: [bad: boolean] }>();
const draft = defineModel<Draft>('draft', { required: true });

const at = computed(() => draftAt(props.monday, draft.value.start));
const end = computed(() => clock(draft.value.start + draft.value.length));
const date = computed({
  get: () => at.value.date,
  set: (d) => {
    if (d) draft.value = { ...draft.value, start: weekMinute(props.monday, d, at.value.time) };
  },
});
const start = computed({
  get: () => at.value.time,
  set: (t) => {
    if (parseHhmm(t) !== null) {
      draft.value = { ...draft.value, start: weekMinute(props.monday, at.value.date, t) };
    }
  },
});
const finish = computed({
  get: () => end.value,
  set: (t) => {
    const e = parseHhmm(t);
    if (e !== null)
      draft.value = { ...draft.value, length: lengthBetween(minutes(start.value), e) };
  },
});

const moved = computed(
  () => at.value.date !== props.show.date || at.value.time !== props.show.start_time
);
const posts = ref<AnnouncementStatus[]>([]);
// shortcut: without the list there is no warning; the move itself still works.
announcementsApi
  .status(props.show.id!)
  .then((list) => (posts.value = list))
  .catch(() => (posts.value = []));
const warning = computed(() => (moved.value ? moveWarning(posts.value) : []));

const range = (t: BookedTime) => {
  const s = weekMinute(props.monday, t.date, t.start_time);
  const e = t.end_time ? lengthBetween(minutes(t.start_time), minutes(t.end_time)) : 60;
  return [s, s + e];
};
const clash = computed(() => {
  const { start: s, length } = draft.value;
  if (length < MIN_LENGTH || length > MAX_LENGTH) return 'A show is 15 min to 12 h long.';
  const now = `${props.now.date} ${clock(props.now.minute % 1440)}`;
  if (`${at.value.date} ${at.value.time}` < now) return 'This time is over.';
  const other = props.booked.find((t) => {
    const [from, to] = range(t);
    return t.id !== props.show.id && from < s + length && s < to;
  });
  return other ? `This time overlaps ${other.name ?? other.title ?? 'another show'}.` : null;
});
watch(clash, (c) => emit('bad', !!c), { immediate: true });

const saving = ref(false);
const error = ref<string | null>(null);
async function save() {
  saving.value = true;
  error.value = null;
  try {
    await showsApi.update(props.show.id!, {
      date: at.value.date,
      start_time: at.value.time,
      end_time: end.value,
    });
    emit('saved');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not save the premiere.';
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <div class="plan-form">
    <p class="picked-name">{{ show.title ?? show.name }}</p>
    <label class="pl-field">
      <span class="label">Date</span>
      <input v-model.lazy="date" type="date" class="input" />
    </label>
    <div class="pl-field">
      <span class="label">Time</span>
      <div class="time-range">
        <input v-model.lazy="start" type="time" step="900" class="input" aria-label="Start time" />
        <span>–</span>
        <input v-model.lazy="finish" type="time" step="900" class="input" aria-label="End time" />
      </div>
    </div>
    <p v-for="line in warning" :key="line" class="notice" role="alert">{{ line }}</p>
    <div class="bar">
      <p v-if="clash || error" class="field-error" role="alert">{{ clash ?? error }}</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
        <BaseButton :disabled="!!clash || saving" :loading="saving" @click="save"
          >Save · {{ episodeDay(at.date) }} {{ at.time }}–{{ end }}</BaseButton
        >
      </div>
    </div>
  </div>
</template>

<style scoped src="./planForm.css"></style>
