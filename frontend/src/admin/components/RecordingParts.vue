<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { recordingPartsApi, type RecordingPartsState } from '../api';
import { postTime } from '../promotion';
import { span } from './recording-editor/edit';
import EpisodeIcon from './episode/EpisodeIcon.vue';

// Parts under the show recording (flow `episode-recording-parts`): every part
// the server recorded, to play and to join into a new recording. A new part
// starts when the recording started again. Parts are never changed or deleted.

const props = defineProps<{ showId: number; state: RecordingPartsState }>();
const emit = defineEmits<{
  /** A join started: load the parts again. */
  joining: [];
  /** Another file is the show recording now. */
  picked: [];
}>();

const error = ref<string | null>(null);
const fail = (e: unknown, text: string) => (error.value = e instanceof Error ? e.message : text);

const missing = computed(() => props.state.parts.filter((p) => !p.covered).length);
const missingText = computed(() => {
  const all = props.state.parts.length;
  if (missing.value === all) return 'No part of the show is in the recording.';
  return `The recording misses ${missing.value} ${missing.value === 1 ? 'part' : 'parts'} of the show.`;
});

/** Opens by itself when there is something to do, until the host opens or closes it. */
const chosen = ref<boolean | null>(null);
const open = computed(() => chosen.value ?? (missing.value > 0 || props.state.joined.length > 0));
const panelId = computed(() => `rec-${props.showId}-parts`);

/** "14:00:05" in Berlin. */
const time = (ms: number) =>
  new Date(ms).toLocaleTimeString('de-DE', { timeZone: 'Europe/Berlin' });
const rows = computed(() =>
  props.state.parts.map((part, i, all) => {
    const from = Date.parse(part.started_at);
    const to = part.duration_ms === null ? null : from + part.duration_ms;
    const next = all[i + 1];
    return {
      ...part,
      name: `Part ${i + 1}`,
      facts: to === null ? time(from) : `${time(from)}–${time(to)} · ${span((to - from) / 1000)}`,
      /** Seconds without a recording before the next part. */
      gap: to !== null && next ? Math.round((Date.parse(next.started_at) - to) / 1000) : 0,
    };
  })
);

// ---- Play ------------------------------------------------------------------

const playing = ref<string | null>(null);
const url = ref<string | null>(null);
async function play(id: string) {
  url.value = null;
  error.value = null;
  playing.value = playing.value === id ? null : id;
  if (!playing.value) return;
  try {
    const result = await recordingPartsApi.audio(props.showId, id);
    if (playing.value === id) url.value = result.url;
  } catch (e) {
    if (playing.value !== id) return;
    playing.value = null;
    fail(e, 'Could not play the part');
  }
}

// ---- Join ------------------------------------------------------------------

/** The parts the host took out of the join. */
const left = ref<string[]>([]);
const toJoin = computed(() =>
  props.state.parts.map((p) => p.id).filter((id) => !left.value.includes(id))
);
function toggle(id: string) {
  left.value = left.value.includes(id) ? left.value.filter((l) => l !== id) : [...left.value, id];
}

const starting = ref(false);
const joining = computed(() => props.state.joined.some((j) => j.status === 'joining'));
/** Why the last join failed. */
const joinError = computed(() => {
  const last = props.state.joined[0];
  return last?.status === 'failed' ? (last.error ?? 'The parts could not be joined.') : null;
});
async function join() {
  chosen.value = true;
  starting.value = true;
  error.value = null;
  try {
    await recordingPartsApi.join(props.showId, toJoin.value);
    emit('joining');
  } catch (e) {
    fail(e, 'Could not join the parts');
  } finally {
    starting.value = false;
  }
}

// ---- Which file is the show recording ----------------------------------------

const ready = computed(() => props.state.joined.filter((j) => j.status === 'ready'));
const joinedText = (j: RecordingPartsState['joined'][number]) =>
  [
    `Joined ${postTime(j.created_at)}`,
    `${j.parts} ${j.parts === 1 ? 'part' : 'parts'}`,
    ...(j.duration_ms === null ? [] : [span(j.duration_ms / 1000)]),
  ].join(' · ');
const current = computed(() => ready.value.find((j) => j.picked)?.id ?? null);
const choice = ref<number | null>(null);
watch(current, (id) => (choice.value = id), { immediate: true });
const picking = ref(false);
async function pick() {
  chosen.value = true;
  picking.value = true;
  error.value = null;
  try {
    await recordingPartsApi.pick(props.showId, choice.value);
    emit('picked');
  } catch (e) {
    choice.value = current.value;
    fail(e, 'Could not pick the recording');
  } finally {
    picking.value = false;
  }
}
</script>

<template>
  <div class="parts">
    <button
      type="button"
      class="parts-toggle"
      :aria-expanded="open"
      :aria-controls="panelId"
      @click="chosen = !open"
    >
      Parts
      <EpisodeIcon name="down" :size="18" class="parts-chev" />
    </button>
    <div v-if="open" :id="panelId" class="parts-body">
      <p v-if="missing" class="parts-missing">{{ missingText }}</p>
      <div role="list" class="parts-list">
        <template v-for="row in rows" :key="row.id">
          <div role="listitem" class="part">
            <label class="part-pick">
              <input
                type="checkbox"
                :checked="!left.includes(row.id)"
                :disabled="joining || starting"
                @change="toggle(row.id)"
              />
              <span class="part-text">
                <span class="part-name">{{ `${row.name} ` }}</span>
                <span class="part-facts"
                  >{{ row.facts
                  }}<span v-if="!row.covered" class="part-missing">{{
                    ' · Not in the recording'
                  }}</span></span
                >
              </span>
            </label>
            <button
              type="button"
              class="part-play"
              :aria-label="`${playing === row.id ? 'Close' : 'Play'} ${row.name.toLowerCase()}`"
              @click="play(row.id)"
            >
              {{ playing === row.id ? 'Close' : 'Play' }}
            </button>
            <template v-if="playing === row.id">
              <audio v-if="url" class="part-audio" :src="url" controls autoplay></audio>
              <p v-else class="part-audio parts-help" role="status">
                {{ `Loading ${row.name.toLowerCase()}…` }}
              </p>
            </template>
          </div>
          <p v-if="row.gap > 0" class="part-gap">{{ `Gap ${span(row.gap)}` }}</p>
        </template>
      </div>
      <div class="parts-join">
        <BaseButton
          variant="secondary"
          :loading="starting || joining"
          :disabled="!toJoin.length"
          @click="join"
          >Join parts</BaseButton
        >
        <p class="parts-help" role="status">
          {{
            joining
              ? 'Joining the parts…'
              : 'Makes a new recording from the picked parts. The parts and the other recordings stay.'
          }}
        </p>
      </div>
      <p v-if="error || joinError" class="parts-error" role="alert">{{ error ?? joinError }}</p>
      <fieldset v-if="ready.length" class="parts-files" :disabled="picking">
        <legend>Show recording</legend>
        <label>
          <input
            v-model="choice"
            type="radio"
            :name="`${panelId}-file`"
            :value="null"
            @change="pick"
          />
          As recorded
        </label>
        <label v-for="j in ready" :key="j.id">
          <input
            v-model="choice"
            type="radio"
            :name="`${panelId}-file`"
            :value="j.id"
            @change="pick"
          />
          {{ joinedText(j) }}
        </label>
      </fieldset>
    </div>
  </div>
</template>

<style scoped>
.parts {
  border: 1px solid #2a2a42;
  border-radius: 10px;
}

.parts-toggle {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  min-height: 48px;
  padding: 0 14px;
  border: 0;
  border-radius: 10px;
  background: transparent;
  color: #a8a8bc;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  cursor: pointer;
}

.parts-toggle:hover {
  background: #151530;
}

.parts-chev {
  transition: transform 0.15s;
}

.parts-toggle[aria-expanded='true'] .parts-chev {
  transform: rotate(180deg);
}

.parts-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 2px 14px 16px;
}

.parts-body p {
  margin: 0;
}

.parts-missing,
.part-missing {
  color: #fcd34d;
}

.parts-missing {
  font-size: 15px;
}

.part {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 12px;
}

.part-pick {
  flex: 1 1 140px;
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  font-size: 14px;
  cursor: pointer;
}

.part-pick input,
.parts-files input {
  flex: none;
  width: 18px;
  height: 18px;
  margin: 0;
  accent-color: var(--color-primary);
}

.part-text {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 10px;
}

.part-name {
  font-weight: 600;
  color: #e4e4ee;
}

.part-facts {
  color: #a8a8bc;
  font-variant-numeric: tabular-nums;
}

.part-play {
  min-height: 36px;
  padding: 0 14px;
  border: 1px solid #34344c;
  border-radius: 999px;
  background: transparent;
  color: #e4e4ee;
  font: 600 13px var(--font-ui);
  cursor: pointer;
}

.part-play:hover {
  border-color: var(--color-primary);
}

.part-audio {
  flex: 1 1 100%;
  width: 100%;
}

.parts-body .part-gap {
  margin-left: 28px;
  padding: 4px 0;
  font-size: 13px;
  color: #8a8aa3;
}

.parts-join {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 14px;
}

.parts-join .parts-help {
  flex: 1 1 240px;
}

.parts-help {
  font-size: 13px;
  line-height: 1.5;
  color: #a8a8bc;
}

.parts-error {
  font-size: 14px;
  color: #f87171;
}

.parts-files {
  display: flex;
  flex-direction: column;
  min-width: 0;
  margin: 8px 0 0;
  padding: 0;
  border: 0;
}

.parts-files legend {
  padding: 0;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #a8a8bc;
}

.parts-files label {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  font-size: 14px;
  color: #e4e4ee;
  cursor: pointer;
}

button:focus-visible,
input:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}
</style>
