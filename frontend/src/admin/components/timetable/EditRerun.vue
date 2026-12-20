<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { rerunsApi, type RerunFit, type WeekRerun } from '../../api';
import { lengthBetween, parseHhmm } from '../../bookSlot';
import { episodeDay } from '../../episodeRow';
import { clock, minutes } from '../playlists/weekPlan';
import { draftAt, hoursText, weekMinute, type Draft } from './plan';

// Flow screen `schedule-edit-rerun` (rev 134): Date and Start of a planned
// rerun, as Change on the episode page. Its length is the episode's and does
// not change; a premiere after it cuts it (amber). The week shows the draft
// and it can be dragged; the fields follow it. A taken time is red text in
// the bar and Save stays grey.
const props = defineProps<{
  rerun: WeekRerun;
  monday: string;
  now: { date: string; minute: number };
}>();
const emit = defineEmits<{ cancel: []; saved: []; bad: [bad: boolean] }>();
const draft = defineModel<Draft>('draft', { required: true });

const first = props.rerun.first;
const full =
  first.start_time && first.end_time
    ? lengthBetween(minutes(first.start_time), minutes(first.end_time))
    : draft.value.length;

const at = computed(() => draftAt(props.monday, draft.value.start));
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

/** Where it would end at the draft's time; the server knows the other shows and reruns. */
const fit = ref<RerunFit | null>(null);
const taken = ref<string | null>(null);
let asked = 0;
watch(
  () => `${at.value.date} ${at.value.time}`,
  async (when) => {
    const [d, t] = when.split(' ');
    const mine = ++asked;
    try {
      const { episodes } = await rerunsApi.candidates(d, t);
      if (mine !== asked) return;
      const e = episodes.find((x) => x.show_id === props.rerun.show_id);
      const next = e?.reruns.find((r) => r.id === props.rerun.id)?.fit ?? null;
      fit.value = next;
      taken.value = e?.after
        ? 'A rerun plays only after its premiere.'
        : next
          ? null
          : 'Another rerun or show plays then.';
      const length = next?.cut ? lengthBetween(minutes(t), minutes(next.end_time)) : full;
      if (length !== draft.value.length) draft.value = { ...draft.value, length };
    } catch (err) {
      if (mine !== asked) return;
      fit.value = null;
      taken.value = err instanceof Error ? err.message : 'Could not check this time.';
    }
  },
  { immediate: true }
);
const clash = computed(() => {
  const now = `${props.now.date} ${clock(props.now.minute % 1440)}`;
  return `${at.value.date} ${at.value.time}` < now ? 'This time is over.' : taken.value;
});
watch(clash, (c) => emit('bad', !!c), { immediate: true });

const end = computed(() => clock(draft.value.start + draft.value.length));
const saving = ref(false);
const error = ref<string | null>(null);
async function save() {
  if (!fit.value) return;
  saving.value = true;
  error.value = null;
  try {
    await rerunsApi.change(props.rerun.show_id, props.rerun.id, {
      date: at.value.date,
      start_time: at.value.time,
      cut: fit.value.cut,
    });
    emit('saved');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not move the rerun.';
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <div class="plan-form">
    <p class="picked-name">{{ rerun.title }} · Rerun {{ rerun.number }} of {{ rerun.total }}</p>
    <label class="pl-field">
      <span class="label">Date</span>
      <input v-model.lazy="date" type="date" class="input" />
    </label>
    <label class="pl-field">
      <span class="label">Start</span>
      <input v-model.lazy="start" type="time" step="900" class="input" />
    </label>
    <dl class="facts">
      <div>
        <dt>Length</dt>
        <dd>{{ hoursText(full) }} · {{ at.time }}–{{ clock(draft.start + full) }}</dd>
      </div>
    </dl>
    <p v-if="fit?.cut" class="notice">
      Needs {{ hoursText(full) }}; it gets cut at {{ fit.end_time }}.
    </p>
    <div class="bar">
      <p v-if="clash || error" class="field-error" role="alert">{{ clash ?? error }}</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
        <BaseButton :disabled="!!clash || !fit || saving" :loading="saving" @click="save"
          >Save · {{ episodeDay(at.date) }} {{ at.time }}–{{ end }}</BaseButton
        >
      </div>
    </div>
  </div>
</template>

<style scoped src="./planForm.css"></style>

<style scoped>
.facts {
  margin: 0;
}

.facts div {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  font-size: var(--font-size-sm);
}

.facts dt {
  color: #a0a0b4;
}

.facts dd {
  margin: 0;
  color: #fff;
}
</style>
