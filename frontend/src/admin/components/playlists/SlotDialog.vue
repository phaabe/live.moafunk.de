<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, type Playlist, type PlaylistSlot, type TrackItem } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import { variantColor } from './variants';
import { DAYS, countText, takenBy } from './weekPlan';

/** What the popup starts with; `id` = change this time. */
export type SlotDraft = Partial<PlaylistSlot>;

// Flow screen `playlist-slot` (rev 122): add a time to the week plan or change
// one. What plays: the whole playlist, variants together, or one random
// variant each time. Two times can never overlap: Add stays grey and the
// line says who has it.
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
  save: [slot: Omit<PlaylistSlot, 'id' | 'picks'> & { id?: number }];
}>();

const form = reactive({
  playlist_id: props.draft.playlist_id ?? props.playlists[0]?.id,
  days: [...(props.draft.days ?? [])],
  start: props.draft.start ?? '18:00',
  end: props.draft.end ?? '22:00',
  cut: props.draft.cut ?? false,
  target: props.draft.target ?? 'all',
  variant_ids: [...(props.draft.variant_ids ?? [])],
});
const once = ref(!!props.draft.week);

const playlist = computed(() => props.playlists.find((p) => p.id === form.playlist_id));
const variants = computed(() => playlist.value?.variants ?? []);
// Another playlist has other variants: start again with the whole playlist.
watch(
  () => form.playlist_id,
  () => {
    form.target = 'all';
    form.variant_ids = [];
  }
);
function pick(target: PlaylistSlot['target']) {
  form.target = target;
  if (target === 'all') form.variant_ids = [];
}
function toggleVariant(v: number) {
  const ids = form.variant_ids;
  form.variant_ids = ids.includes(v) ? ids.filter((x) => x !== v) : [...ids, v];
}

/** The tracks of the playlist, for the count of variants together (a track in two counts once). */
const tracks = ref<TrackItem[] | null>(null);
watch(
  () => (form.target === 'variants' ? form.playlist_id : null),
  async (id) => {
    tracks.value = null;
    if (id === null || id === undefined) return;
    try {
      const list = await playlistsApi.tracks(id);
      if (form.playlist_id === id) tracks.value = list;
    } catch (e) {
      console.error('Failed to load the tracks:', e);
    }
  },
  { immediate: true }
);
const picked = computed(() => variants.value.filter((v) => form.variant_ids.includes(v.id)));
const together = computed(() =>
  tracks.value
    ? tracks.value.filter((t) => t.variants?.some((v) => form.variant_ids.includes(v))).length
    : picked.value.reduce((n, v) => n + v.tracks, 0)
);
/** Variants needs one pick, random two. */
const pickError = computed(() =>
  form.target === 'variants' && !picked.value.length
    ? 'Pick a variant.'
    : form.target === 'random' && picked.value.length < 2
      ? 'Pick at least 2 variants to pick from.'
      : null
);
/** How it shows in the week plan. */
const showsAs = computed(() => {
  const name = playlist.value?.name ?? '';
  if (form.target === 'variants' && picked.value.length)
    return `${name} · ${picked.value.map((v) => v.name).join(' + ')} · ${countText(together.value, 'track')}`;
  if (form.target === 'random' && picked.value.length >= 2)
    return `${name} · random. On air: ${name} · random: ${picked.value[0].name}`;
  return name;
});

const slot = computed(() => ({
  ...form,
  id: props.draft.id,
  days: [...form.days].sort(),
  variant_ids: form.target === 'all' ? [] : [...form.variant_ids].sort((a, b) => a - b),
  week: once.value ? (props.draft.week ?? props.week) : null,
}));
const complete = computed(() => !!form.days.length && !!form.start && !!form.end);
const clash = computed(() => {
  const taken = complete.value ? takenBy(slot.value, props.slots) : null;
  if (!taken) return null;
  const name = props.playlists.find((p) => p.id === taken.slot.playlist_id)?.name;
  return `${taken.when} is taken by ${name}. Only one playlist can play at a time.`;
});
const ready = computed(() => complete.value && !clash.value && !pickError.value && !props.busy);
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
        <legend class="pl-label">What plays</legend>
        <div class="whats">
          <div :class="['what', { on: form.target === 'all' }]" @click="pick('all')">
            <label
              ><input
                type="radio"
                name="target"
                :checked="form.target === 'all'"
                @change="pick('all')"
              />Whole playlist</label
            >
            <small v-if="form.target === 'all'">{{
              `All ${countText(playlist?.tracks ?? 0, 'track')}`
            }}</small>
          </div>
          <template v-if="variants.length">
            <div :class="['what', { on: form.target === 'variants' }]" @click="pick('variants')">
              <label
                ><input
                  type="radio"
                  name="target"
                  :checked="form.target === 'variants'"
                  @change="pick('variants')"
                />Variants</label
              >
              <small v-if="form.target === 'variants'"
                >All tracks of the ones you pick, mixed together</small
              >
            </div>
            <div :class="['what', { on: form.target === 'random' }]" @click="pick('random')">
              <label
                ><input
                  type="radio"
                  name="target"
                  :checked="form.target === 'random'"
                  @change="pick('random')"
                />One random variant</label
              >
              <small v-if="form.target === 'random'"
                >Each time this starts, one is picked. All its tracks play.</small
              >
            </div>
          </template>
        </div>
        <div v-if="form.target !== 'all'" class="vchips">
          <button
            v-for="v in variants"
            :key="v.id"
            type="button"
            :class="['vchip', { on: form.variant_ids.includes(v.id) }]"
            :style="{ '--c': variantColor(playlist!, v.id) }"
            :aria-pressed="form.variant_ids.includes(v.id)"
            @click="toggleVariant(v.id)"
          >
            <i aria-hidden="true"></i>{{ v.name }} · {{ v.tracks }}
          </button>
        </div>
        <p :class="['shows-as', { bad: pickError }]">
          {{ pickError ?? `Shows as: ${showsAs}` }}
        </p>
      </fieldset>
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
        <BaseButton
          type="submit"
          :disabled="busy || !!clash || !!pickError"
          :aria-disabled="!ready"
          >{{ draft.id ? 'Save' : 'Add' }}</BaseButton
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

.whats {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.what {
  flex: 1 1 140px;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  min-height: 44px;
  padding: 10px 12px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  font-weight: 700;
  cursor: pointer;
}

.what.on {
  border-color: #b7a3ff;
  background: #17123a;
}

.what label {
  display: flex;
  align-items: center;
  gap: 10px;
  cursor: pointer;
}

.what input {
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: #b7a3ff;
}

.what small {
  flex-basis: 100%;
  color: #c8c8d4;
  font-size: 13px;
  font-weight: 400;
}

.vchips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
}

.vchip {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  padding: 0 12px;
  border: 1px solid #34344c;
  border-radius: 18px;
  background: #06060f;
  color: #c8c8d4;
  font: 700 14px var(--font-ui);
  cursor: pointer;
}

.vchip i {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--c);
}

.vchip.on {
  border-color: var(--c);
  background: #1d1d36;
  color: #fff;
  box-shadow: inset 0 0 0 1px var(--c);
}

.shows-as {
  margin: 10px 0 0;
  color: #d3c5ff;
  font-size: var(--font-size-sm);
  font-weight: 600;
}

.shows-as.bad {
  color: var(--color-error);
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
