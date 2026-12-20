<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { seriesApi, type SeriesOverviewItem } from '../../api';
import { useAuthStore } from '../../stores/auth';
import { initials } from '../show-page/showPage';
import { clock } from '../playlists/weekPlan';
import LengthStepper from './LengthStepper.vue';
import { firstLength, lengths, spanText, type Draft, type PlanHour } from './plan';

// Flow screen `schedule-premiere` (rev 131, draft P1): Length, the Shows as
// covers 2 per row (only the list scrolls), Live or Pre-recorded, Book. Hosts
// see their own Shows (also co-hosted ones), admins every Show. Book books
// the episode and opens it with the calendar dialog, as Book Slot does.
// With a draft (the new item in the week) Length follows it, so a drag in
// the week sets it; `keep` starts with the length set there.
const props = defineProps<{
  hour: PlanHour;
  /** Why nothing can be booked here; null = it can. */
  readOnly: string | null;
  /** Start with the draft's length: it was set in the week. */
  keep?: boolean;
}>();
const emit = defineEmits<{ cancel: []; length: [minutes: number] }>();
const draft = defineModel<Draft | null>('draft', { default: null });
/** The picked Show. */
const slug = ref<string | null>(null);

type Show = Pick<SeriesOverviewItem, 'id' | 'slug' | 'name' | 'cover_url' | 'cover_srcset'>;
const auth = useAuthStore();
const router = useRouter();
const shows = ref<Show[] | null>(null);
const loadError = ref<string | null>(null);
async function load() {
  try {
    shows.value = auth.isAdmin
      ? (await seriesApi.overview()).series
      : (await seriesApi.list()).series;
    slug.value = shows.value[0]?.slug ?? null;
  } catch (e) {
    console.error('Failed to load the Shows:', e);
    loadError.value = 'Could not load the Shows.';
  }
}
void load();

const own = ref(0);
const length = computed({
  get: () => draft.value?.length ?? own.value,
  set: (l) => (draft.value ? (draft.value = { ...draft.value, length: l }) : (own.value = l)),
});
const steps = computed(() => {
  const s = lengths(props.hour.until - props.hour.from);
  return length.value && !s.includes(length.value) ? [...s, length.value].sort((a, b) => a - b) : s;
});
if (!props.keep) length.value = firstLength(steps.value);
watch(length, (l) => emit('length', l), { immediate: true });

const mode = ref<'live' | 'prerecorded' | null>(null);
const modeMissing = ref(false);
const hint = computed(() =>
  mode.value === 'live'
    ? 'You go on air from the Studio.'
    : mode.value === 'prerecorded'
      ? 'Upload the set later on the Episode page.'
      : 'Pick Live or Pre-recorded to book.'
);
const span = computed(() => spanText(props.hour.from, length.value));
const booking = ref(false);
const error = ref<string | null>(null);
const ready = computed(() => !!mode.value && !!slug.value && !booking.value);

async function book() {
  if (!mode.value) {
    modeMissing.value = true;
    return;
  }
  if (!ready.value) return;
  booking.value = true;
  error.value = null;
  try {
    const { from } = props.hour;
    const episode = await seriesApi.book(slug.value!, {
      date: props.hour.date,
      start_time: clock(from),
      end_time: clock(from + length.value),
      mode: mode.value,
    });
    await router.push({ path: `/shows/${episode.id}`, state: { episodeBooked: episode.id } });
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not book the episode';
  } finally {
    booking.value = false;
  }
}
</script>

<template>
  <div :class="['plan-form', { ro: readOnly }]">
    <LengthStepper v-model="length" :steps="steps" :from="hour.from" :disabled="!!readOnly" />
    <h2 class="pl-label">Show</h2>
    <p v-if="loadError" class="field-error" role="alert">{{ loadError }}</p>
    <p v-else-if="shows && !shows.length" class="pl-text">You host no Show yet.</p>
    <div class="list covers" role="radiogroup" aria-label="Show">
      <button
        v-for="s in shows ?? []"
        :key="s.id"
        type="button"
        role="radio"
        class="cover-pick"
        :aria-checked="slug === s.slug"
        :aria-label="s.name"
        @click="slug = s.slug"
      >
        <img
          v-if="s.cover_url || s.cover_srcset"
          class="cover"
          :src="s.cover_url ?? undefined"
          :srcset="s.cover_srcset ?? undefined"
          sizes="150px"
          alt=""
          loading="lazy"
        />
        <span v-else class="cover initials" aria-hidden="true">{{ initials(s.name) }}</span>
        <b>{{ s.name }}</b>
      </button>
    </div>
    <div class="bar">
      <div class="modes" role="radiogroup" aria-label="Mode">
        <label class="mode" :class="{ on: mode === 'live' }">
          <input
            v-model="mode"
            type="radio"
            name="plan-mode"
            value="live"
            :disabled="!!readOnly"
            @change="modeMissing = false"
          />Live</label
        >
        <label class="mode" :class="{ on: mode === 'prerecorded' }">
          <input
            v-model="mode"
            type="radio"
            name="plan-mode"
            value="prerecorded"
            :disabled="!!readOnly"
            @change="modeMissing = false"
          />Pre-recorded</label
        >
      </div>
      <p v-if="readOnly" class="pl-text">{{ readOnly }}</p>
      <p v-else-if="error" class="field-error" role="alert">{{ error }}</p>
      <p v-else :class="['hint', { bad: modeMissing }]" :role="modeMissing ? 'alert' : undefined">
        {{ hint }}
      </p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
        <BaseButton v-if="!readOnly" :aria-disabled="!ready" :loading="booking" @click="book"
          >Book · {{ span }}</BaseButton
        >
      </div>
    </div>
  </div>
</template>

<style scoped src="./planForm.css"></style>

<style scoped>
.modes {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}

.mode {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 44px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font: 600 var(--font-size-md) var(--font-ui);
  cursor: pointer;
}

.mode.on {
  border-color: #7ea2ff;
  background: rgb(126 162 255 / 14%);
  color: #7ea2ff;
}

.mode input {
  position: absolute;
  inset: 0;
  margin: 0;
  opacity: 0;
  cursor: pointer;
}

.mode:has(input:focus-visible) {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.hint {
  margin: 0;
  color: #c8c8d4;
  font-size: var(--font-size-sm);
}

.hint.bad {
  color: var(--color-error);
}
</style>
