<script setup lang="ts">
import { computed, reactive, ref } from 'vue';
import { BaseButton } from '@shared/components';
import type { Playlist, PlaylistSlot } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import { DAYS, takenBy } from './weekPlan';

/** What the popup starts with; `id` = change this time. */
export type SlotDraft = Partial<PlaylistSlot>;

// Flow screen `playlist-slot`: add a time to the week plan or change one.
// Two times can never overlap: Add stays grey and the line says who has it.
const props = defineProps<{
  draft: SlotDraft;
  playlists: Playlist[];
  slots: PlaylistSlot[];
  /** Monday of the week "Only once" means. */
  week: string;
  busy: boolean;
}>();
const emit = defineEmits<{
  close: [];
  save: [slot: Omit<PlaylistSlot, 'id'> & { id?: number }];
}>();

const form = reactive({
  playlist_id: props.draft.playlist_id ?? props.playlists[0]?.id,
  days: [...(props.draft.days ?? [])],
  start: props.draft.start ?? '18:00',
  end: props.draft.end ?? '22:00',
  cut: props.draft.cut ?? false,
});
const once = ref(!!props.draft.week);

const slot = computed(() => ({
  ...form,
  id: props.draft.id,
  days: [...form.days].sort(),
  week: once.value ? (props.draft.week ?? props.week) : null,
}));
const complete = computed(() => !!form.days.length && !!form.start && !!form.end);
const clash = computed(() => {
  const taken = complete.value ? takenBy(slot.value, props.slots) : null;
  if (!taken) return null;
  const name = props.playlists.find((p) => p.id === taken.slot.playlist_id)?.name;
  return `${taken.when} is taken by ${name}. Only one playlist can play at a time.`;
});
const ready = computed(() => complete.value && !clash.value && !props.busy);
/** Add was clicked without a day. */
const marked = ref(false);
const noDay = computed(() => marked.value && !form.days.length);

function save() {
  if (ready.value) emit('save', slot.value);
  else marked.value = true;
}

function toggle(day: number) {
  form.days = form.days.includes(day) ? form.days.filter((d) => d !== day) : [...form.days, day];
}
</script>

<template>
  <PlaylistDialog :title="draft.id ? 'Edit time' : 'Add to the week'" @close="emit('close')">
    <form @submit.prevent="save">
      <label class="pl-field"
        ><span class="label">Playlist</span
        ><select v-model="form.playlist_id" data-focus>
          <option v-for="p in playlists" :key="p.id" :value="p.id">{{ p.name }}</option>
        </select></label
      >
      <fieldset>
        <legend class="pl-label">Days</legend>
        <div :class="['days', { 'has-error': noDay }]">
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
      </fieldset>
      <div class="pair">
        <label class="pl-field"
          ><span class="label">From</span><input v-model="form.start" type="time" required
        /></label>
        <label class="pl-field"
          ><span class="label">To</span><input v-model="form.end" type="time" required
        /></label>
      </div>
      <p v-if="clash" class="clash" role="alert">
        <BoardIcon name="warn" /><span>{{ clash }}</span>
      </p>
      <fieldset>
        <legend class="pl-label">Repeat</legend>
        <label class="radio"><input v-model="once" type="radio" :value="false" />Every week</label>
        <label class="radio"><input v-model="once" type="radio" :value="true" />Only once</label>
      </fieldset>
      <fieldset>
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
        <BaseButton variant="secondary" @click="emit('close')">Cancel</BaseButton>
        <BaseButton type="submit" :disabled="busy || !!clash" :aria-disabled="!ready">{{
          draft.id ? 'Save' : 'Add'
        }}</BaseButton>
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

.days {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 5px;
}

.day {
  min-width: 0;
  height: 44px;
  padding: 0;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: #c8c8d4;
  font: 700 14px var(--font-ui);
  cursor: pointer;
}

.has-error .day {
  border-color: var(--color-error);
}

.day.on {
  border-color: var(--color-primary);
  background: rgba(255, 236, 68, 0.1);
  color: var(--color-primary);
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
</style>
