<script lang="ts">
import { recordingPartsApi, type RecordingPart, type RecordingPartsState } from '../api';

/** Too short to be part of the show by itself, like the server's MIN_RECORDING_SECS. */
export const isShort = (part: RecordingPart) =>
  part.duration_ms !== null && part.duration_ms < 60_000;

/** "14:00:05–14:36:57" in Berlin. */
export function recordedTimes(part: RecordingPart): string {
  const time = (ms: number) =>
    new Date(ms).toLocaleTimeString('de-DE', { timeZone: 'Europe/Berlin' });
  const from = Date.parse(part.started_at);
  return part.duration_ms === null ? time(from) : `${time(from)}–${time(from + part.duration_ms)}`;
}
</script>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { BaseButton } from '@shared/components';
import RecordingPlayer from './recording-editor/RecordingPlayer.vue';
import { span } from './recording-editor/edit';

// The recordings of a show that has several (flow `episode-recording-parts`,
// design A): on top a bar with the recordings of the full recording, under it
// one waveform per recording. A new recording starts when the recording started
// again. Use this recording joins the ones in the bar on the server.

const props = defineProps<{ showId: number; state: RecordingPartsState }>();
const emit = defineEmits<{
  /** The server makes the full recording: load the recordings again. */
  joining: [];
  /** It was there already and is the show recording now. */
  used: [];
}>();

const rows = computed(() =>
  props.state.parts.map((part, i, all) => {
    const next = all[i + 1];
    const end = part.duration_ms === null ? null : Date.parse(part.started_at) + part.duration_ms;
    return {
      ...part,
      number: i + 1,
      times: recordedTimes(part),
      /** With its edit. */
      seconds: part.edited_seconds ?? (part.duration_ms === null ? null : part.duration_ms / 1000),
      /** Seconds without a recording before the next one. */
      gap: end !== null && next ? Math.round((Date.parse(next.started_at) - end) / 1000) : 0,
    };
  })
);
/** One recording needs no bar. */
const single = computed(() => rows.value.length === 1);

// ---- The bar -----------------------------------------------------------------

/** What the host clicked together; before that what was used, else all but the short ones. */
const clicked = ref<string[] | null>(null);
const picked = computed(() =>
  rows.value.filter((r) => {
    if (single.value) return true;
    if (clicked.value) return clicked.value.includes(r.id);
    return props.state.picked ? r.covered : !isShort(r);
  })
);
const isIn = (id: string) => picked.value.some((r) => r.id === id);
function toggle(id: string) {
  const ids = picked.value.map((r) => r.id);
  clicked.value = ids.includes(id) ? ids.filter((i) => i !== id) : [...ids, id];
}
const total = computed(() => span(picked.value.reduce((sum, r) => sum + (r.seconds ?? 0), 0)));
const verb = window.matchMedia?.('(pointer: coarse)').matches ? 'Tap' : 'Click';

// ---- Use this recording ------------------------------------------------------

const starting = ref(false);
const error = ref<string | null>(null);
const joining = computed(() => props.state.join?.status === 'joining');
const busy = computed(() => starting.value || joining.value);
const failed = computed(() =>
  props.state.join?.status === 'failed'
    ? (props.state.join.error ?? 'The recording could not be made.')
    : null
);
const rendering = computed(() => picked.value.find((r) => r.edit_status === 'rendering'));

const note = computed(() => {
  if (joining.value) return 'You can leave this page. SoundCloud opens when the file is ready.';
  const numbers = picked.value.map((r) => r.number);
  if (!numbers.length) return 'Add at least one recording.';
  if (rendering.value) return `The edit of recording ${rendering.value.number} is not ready yet.`;
  if (single.value) return '';
  if (numbers.length === 1) return `Uses only recording ${numbers[0]}.`;
  return `Joins recordings ${numbers.slice(0, -1).join(', ')} and ${numbers.at(-1)} into one file.`;
});

async function use() {
  starting.value = true;
  error.value = null;
  try {
    const { status } = await recordingPartsApi.use(
      props.showId,
      picked.value.map((r) => r.id)
    );
    if (status === 'ready') emit('used');
    else emit('joining');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not use this recording';
  } finally {
    starting.value = false;
  }
}
</script>

<template>
  <section v-if="!single" class="full" aria-label="Full recording">
    <div class="full-head">
      <h3>Full recording</h3>
      <span class="full-total">{{ total }}</span>
    </div>
    <div class="full-bar">
      <label
        v-for="row in rows"
        :key="row.id"
        class="full-part"
        :style="{ flexGrow: Math.max(row.seconds ?? 0, 1) }"
      >
        <input
          type="checkbox"
          :aria-label="`Recording ${row.number}`"
          :checked="isIn(row.id)"
          :disabled="busy"
          @change="toggle(row.id)"
        />
        <span class="full-box">
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.6"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path :d="isIn(row.id) ? 'M5 12.5l4.5 4.5L19 7.5' : 'M12 5v14M5 12h14'" />
          </svg>
          <span
            >{{ row.number }} <b v-if="row.seconds !== null">{{ span(row.seconds) }}</b></span
          >
        </span>
      </label>
    </div>
    <div v-if="joining" class="full-busy" role="progressbar" aria-label="Making the full recording">
      <span></span>
    </div>
    <p v-else class="full-help">{{ verb }} a recording to add it or take it out.</p>
  </section>

  <template v-for="row in rows" :key="row.id">
    <section :aria-label="single ? 'Show recording' : `Recording ${row.number}`">
      <RecordingPlayer
        card
        :show-id="showId"
        :part="row.id"
        :file-key="`${row.id}:${row.edit_status}`"
        :title="single ? 'Show recording' : `Recording ${row.number}`"
        :times="row.times"
        :seconds="row.seconds"
        :edit="row.edit"
        :edit-to="`/shows/${showId}/edit-recording?part=${encodeURIComponent(row.id)}`"
      >
        <template v-if="!single" #number>
          <span :class="['chip', { in: isIn(row.id) }]" aria-hidden="true">{{ row.number }}</span>
        </template>
        <template #state>
          <span v-if="row.edit_status === 'rendering'" class="state">
            · Making the edited file…</span
          >
          <span v-else-if="row.edit_status === 'failed'" class="state bad">
            · Edit failed. Open Edit recording to try again.</span
          >
          <span v-if="!isIn(row.id)" class="state"> · Not in the full recording</span>
        </template>
      </RecordingPlayer>
    </section>
    <p v-if="row.gap > 0" class="gap">Gap {{ span(row.gap) }} · nothing was recorded</p>
  </template>

  <p v-if="error || (failed && !busy)" class="use-error" role="alert">{{ error ?? failed }}</p>
  <div class="use">
    <p role="status">{{ note }}</p>
    <BaseButton :loading="busy" :disabled="!picked.length || !!rendering" @click="use">{{
      busy ? 'Making the recording…' : 'Use this recording'
    }}</BaseButton>
  </div>
</template>

<style scoped>
.full {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
  background: #06060f;
}

.full-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.full-head h3 {
  margin: 0;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #ddd;
}

.full-total {
  font: 700 18px var(--font-family);
  color: #fff;
  font-variant-numeric: tabular-nums;
}

.full-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.full-part {
  position: relative;
  flex: 1 1 132px;
  min-width: 132px;
}

/* The box shows the state; the checkbox itself lies invisible over it. */
.full-part input {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  opacity: 0;
  cursor: pointer;
}

.full-box {
  display: flex;
  align-items: center;
  gap: 10px;
  box-sizing: border-box;
  height: 100%;
  min-height: 52px;
  padding: 0 14px;
  border: 1px dashed #6b6b86;
  border-radius: 8px;
  background: transparent;
  color: #c4c4d4;
  font: 700 15px var(--font-family);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.full-box b {
  margin-left: 6px;
}

.full-part input:not(:disabled):hover + .full-box {
  border-color: var(--color-primary);
}

.full-part input:checked + .full-box {
  border: 1px solid #8f8536;
  background: rgba(255, 236, 68, 0.14);
  color: var(--color-primary);
}

.full-part input:checked + .full-box b {
  color: #fff;
}

.full-part input:disabled {
  cursor: default;
}

.full-part input:disabled + .full-box {
  opacity: 0.6;
}

.full-busy {
  height: 6px;
  border-radius: 3px;
  background: #2a2a42;
  overflow: hidden;
}

.full-busy span {
  display: block;
  width: 30%;
  height: 100%;
  background: #fbbf24;
  animation: full-slide 1.4s linear infinite;
}

@keyframes full-slide {
  from {
    transform: translateX(-100%);
  }
  to {
    transform: translateX(340%);
  }
}

.full-help {
  margin: 0;
  font-size: 13px;
  line-height: 1.5;
  color: #a8a8bc;
}

.chip {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border: 1px dashed #55556a;
  border-radius: 6px;
  color: #a8a8bc;
  font: 700 13px var(--font-family);
}

.chip.in {
  border: 1px solid #8f8536;
  background: rgba(255, 236, 68, 0.14);
  color: var(--color-primary);
}

.state {
  color: #fcd34d;
}

.state.bad {
  color: #f87171;
}

.gap {
  margin: -4px 0;
  padding-left: 14px;
  font-size: 13px;
  color: #9a9ab2;
}

.use-error {
  margin: 0;
  font-size: 14px;
  color: #f87171;
}

.use {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 10px 16px;
}

.use p {
  margin: 0;
  font-size: 14px;
  line-height: 1.45;
  color: #a8a8bc;
}

input:focus-visible + .full-box {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

@media (max-width: 640px) {
  .full {
    padding: 12px;
  }

  /* Three of them fit next to each other at 375px. */
  .full-part {
    flex-basis: 80px;
    min-width: 80px;
  }

  .full-box {
    justify-content: center;
    gap: 4px;
    padding: 0;
    font-size: 12px;
  }

  .full-box svg {
    width: 14px;
    height: 14px;
  }

  .full-box b {
    margin: 0;
  }

  .use {
    flex-direction: column;
    align-items: stretch;
  }
}
</style>
