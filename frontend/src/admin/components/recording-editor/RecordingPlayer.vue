<script lang="ts">
/** Pauses the player that plays now: one plays at a time. */
let pauseCurrent: (() => void) | null = null;
</script>

<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { recordingEditApi, recordingPartsApi, type RecordingPeaks } from '../../api';
import { clock, newEdit, span, type RecordingEdit } from './edit';
import WaveBars from './WaveBars.vue';

// The player of the Recording tab (#1082): the picked file as a waveform with
// the marks of its applied edit, like Edit recording. The waveform shows the
// whole original; with an edit, Play plays the edited file, so its time starts
// at the edit's start. As a `card` (File row, flow rev 151) the links sit in the
// head and Play sits left of the waveform.

const props = defineProps<{
  showId: number;
  /** Changes when the picked file changes, so the peaks load again. */
  fileKey: string;
  title: string;
  /** What Play plays. One recording (`part`) loads it on the first Play. */
  src?: string | null;
  /** One recording of a show that has several, by its id. */
  part?: string;
  /** The applied edit: its marks show and `src` is the edited file. */
  edit: RecordingEdit | null;
  downloads?: { label: string; url: string }[];
  /** Where Edit recording leads; a small link next to the downloads. */
  editTo?: string | null;
  card?: boolean;
  /** Card: "20:00:05–20:36:57", when it was recorded. */
  times?: string;
  /** Card: the length before the waveform is there. */
  seconds?: number | null;
}>();

const peaks = ref<RecordingPeaks | null>(null);
const peaksError = ref(false);
const playing = ref(false);
/** Seconds into the original. */
const head = ref(0);

const duration = computed(() => peaks.value?.duration ?? 0);
const offset = computed(() => props.edit?.start ?? 0);
const length = computed(() => (props.edit ? props.edit.end - props.edit.start : duration.value));
const drawEdit = computed(() => props.edit ?? newEdit(duration.value));
/** Card: "20:00:05–20:36:57 · 36:52 · Edited" */
const facts = computed(() => {
  const secs = props.seconds ?? length.value;
  return [props.times, secs && span(secs), props.edit && 'Edited'].filter(Boolean).join(' · ');
});
const pct = (t: number) => `${duration.value ? (t / duration.value) * 100 : 0}%`;

const marks = computed(() => {
  const e = props.edit;
  if (!e || !duration.value) return [];
  const box = (kind: string, a: number, b: number) => ({
    kind,
    style: { left: pct(a), width: pct(Math.max(0, b - a)) },
  });
  return [
    box('cut', 0, e.start),
    box('cut', e.end, duration.value),
    ...e.sections.map((s) => box('section', s.start, s.end)),
  ];
});

let poll: ReturnType<typeof setTimeout> | undefined;
let loadId = 0;
async function loadPeaks() {
  clearTimeout(poll);
  const id = ++loadId;
  peaks.value = null;
  peaksError.value = false;
  if (!props.fileKey) return;
  try {
    const result = await recordingEditApi.peaks(props.showId, props.part);
    if (id !== loadId) return;
    if ('peaks' in result) peaks.value = result;
    else poll = setTimeout(loadPeaks, 2000);
  } catch {
    if (id === loadId) peaksError.value = true;
  }
}
watch(() => [props.showId, props.fileKey], loadPeaks, { immediate: true });

let audio: HTMLAudioElement | null = null;
let frame = 0;
const audioError = ref<string | null>(null);
/** Play waits for the address of the recording: a second click must not start it twice. */
const opening = ref(false);
function stop() {
  cancelAnimationFrame(frame);
  audio?.pause();
  playing.value = false;
  if (pauseCurrent === stop) pauseCurrent = null;
}
/** Playback broke: say so. The next Play starts again with a new element. */
function fail() {
  stop();
  audio = null;
  audioError.value = 'The recording could not be played. Reload the page and try again.';
}
// The file without its signature: every reload of the episode signs it again.
watch([() => props.src?.split('?')[0], () => props.fileKey], () => {
  stop();
  audio = null;
  audioError.value = null;
  head.value = offset.value;
});
// The same file, signed again: a running player goes on. A paused one takes the
// new address on the next Play, since the old one expires.
watch(
  () => props.src,
  () => {
    if (!audio?.paused) return;
    if (audio.ended) head.value = offset.value;
    audio = null;
  }
);
watch(offset, (t) => (head.value = t), { immediate: true });

function tick() {
  if (!audio) return;
  head.value = offset.value + audio.currentTime;
  frame = requestAnimationFrame(tick);
}

/** The files of one recording: to play and to download. */
async function partFiles() {
  audioError.value = null;
  try {
    return await recordingPartsApi.audio(props.showId, props.part!);
  } catch (e) {
    audioError.value = e instanceof Error ? e.message : 'The recording could not be loaded.';
    return null;
  }
}

async function toggle() {
  if (playing.value) return stop();
  audioError.value = null;
  if (!audio) {
    const id = loadId;
    opening.value = true;
    const src = props.part ? (await partFiles())?.url : props.src;
    opening.value = false;
    // Another file by now, or the player is gone.
    if (!src || id !== loadId) return;
    const made = new Audio(src);
    made.preload = 'metadata';
    made.addEventListener('ended', stop);
    made.addEventListener('error', () => {
      if (audio === made) fail();
    });
    audio = made;
  }
  const current = audio;
  current.currentTime = Math.max(0, head.value - offset.value);
  try {
    await current.play();
  } catch {
    // Another file by now: not an error.
    if (audio === current) fail();
    return;
  }
  pauseCurrent?.();
  pauseCurrent = stop;
  playing.value = true;
  frame = requestAnimationFrame(tick);
}

async function downloadPart() {
  const files = await partFiles();
  if (!files) return;
  const link = document.createElement('a');
  link.href = files.download_url;
  link.download = '';
  link.click();
}

/** A click on the waveform jumps there; cut parts are not in the edited file. */
function jump(event: MouseEvent) {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  if (!box.width || !duration.value) return;
  let t = ((event.clientX - box.left) / box.width) * duration.value;
  if (props.edit) t = Math.min(props.edit.end, Math.max(props.edit.start, t));
  head.value = t;
  if (audio) audio.currentTime = t - offset.value;
}

onBeforeUnmount(() => {
  loadId++;
  clearTimeout(poll);
  stop();
  audio?.removeAttribute('src');
});
</script>

<template>
  <div :class="['rp', { card }]">
    <div class="rp-head">
      <slot name="number" />
      <dl v-if="card" class="rp-about">
        <div>
          <dt class="rp-title">{{ title }}</dt>
          <dd class="rp-facts">{{ facts }}<slot name="state" /></dd>
        </div>
      </dl>
      <span v-else class="rp-title">{{ title }}</span>
      <span class="rp-links">
        <RouterLink v-if="editTo" :to="editTo" class="rp-dl">
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path d="M4 20h4L19 9l-4-4L4 16v4zM14 6l4 4" /></svg
          ><span>Edit recording</span>
        </RouterLink>
        <button v-if="part" type="button" class="rp-dl" @click="downloadPart">
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path d="M12 4v11M7 10l5 5 5-5M5 20h14" /></svg
          ><span>Download</span>
        </button>
        <a v-for="d in downloads" :key="d.label" class="rp-dl" :href="d.url" download>
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path d="M12 4v11M7 10l5 5 5-5M5 20h14" /></svg
          ><span>{{ d.label }}</span>
        </a>
      </span>
    </div>
    <template v-if="peaks">
      <button type="button" class="rp-wave" aria-label="Waveform" @click="jump">
        <WaveBars
          :peaks="peaks.peaks"
          :per-second="peaks.per_second"
          :from="0"
          :to="duration"
          :edit="drawEdit"
          :playhead="head"
          mode="main"
        />
        <span v-for="(m, i) in marks" :key="i" :class="['rp-mark', m.kind]" :style="m.style"></span>
        <template v-if="edit">
          <span class="rp-edge" :style="{ left: pct(edit.start) }"
            ><span class="rp-flag start">START</span></span
          >
          <span class="rp-edge" :style="{ left: pct(edit.end) }"
            ><span class="rp-flag end">END</span></span
          >
        </template>
        <span class="rp-head-line" :style="{ left: pct(head) }"></span>
      </button>
    </template>
    <div class="rp-controls">
      <template v-if="peaks">
        <button
          type="button"
          class="rp-play"
          :aria-label="playing ? 'Pause' : 'Play'"
          :disabled="opening || (!src && !part)"
          @click="toggle"
        >
          <svg v-if="playing" width="20" height="20" viewBox="0 0 24 24" aria-hidden="true">
            <path fill="currentColor" d="M7 5h4v14H7zM13 5h4v14h-4z" />
          </svg>
          <svg v-else width="20" height="20" viewBox="0 0 24 24" aria-hidden="true">
            <path fill="currentColor" d="M8 5v14l11-7z" />
          </svg>
        </button>
        <span v-if="!card || playing || head !== offset" class="rp-time"
          >{{ clock(head - offset) }} / {{ clock(length) }}</span
        >
      </template>
      <p v-else class="rp-msg">
        {{
          peaksError
            ? 'The waveform could not be loaded.'
            : 'Reading the recording for the waveform…'
        }}
      </p>
    </div>
    <p v-if="audioError" class="rp-error" role="alert">{{ audioError }}</p>
  </div>
</template>

<style scoped>
.rp {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 14px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
  background: #06060f;
}

.rp-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
}

.rp-about,
.rp-facts {
  margin: 0;
}

.rp-about > div {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 2px 12px;
}

.rp-title {
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #a8a8bc;
}

.rp-facts {
  font-size: 13px;
  color: #a8a8bc;
  font-variant-numeric: tabular-nums;
}

.rp-links {
  display: flex;
  flex-wrap: wrap;
  margin-left: auto;
}

.rp-dl {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-height: 44px;
  padding: 0 12px;
  border: 0;
  border-radius: var(--radius-lg);
  background: transparent;
  color: #c4c4d4;
  font: 700 13px var(--font-family);
  letter-spacing: 0.05em;
  text-transform: uppercase;
  text-decoration: none;
  white-space: nowrap;
  cursor: pointer;
}

.rp-dl:hover {
  background: #151530;
  color: #fff;
}

.rp-wave {
  position: relative;
  display: block;
  width: 100%;
  height: 96px;
  padding: 0;
  border: 1px solid #1e1e34;
  border-radius: 8px;
  background: #0a0a18;
  cursor: pointer;
  overflow: hidden;
}

.rp-mark {
  position: absolute;
  top: 0;
  bottom: 0;
  pointer-events: none;
}

.rp-mark.cut {
  background: repeating-linear-gradient(
    135deg,
    rgba(6, 6, 15, 0.72) 0 5px,
    rgba(6, 6, 15, 0.35) 5px 10px
  );
}

.rp-mark.section {
  background: rgba(96, 165, 250, 0.14);
  border-top: 3px solid #60a5fa;
}

.rp-edge {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 2px;
  margin-left: -1px;
  background: var(--color-primary);
  pointer-events: none;
}

.rp-flag {
  position: absolute;
  top: 4px;
  padding: 2px 6px;
  background: var(--color-primary);
  color: #000;
  font: 700 11px var(--font-family);
  white-space: nowrap;
}

.rp-flag.start {
  left: 1px;
  border-radius: 0 4px 4px 0;
}

.rp-flag.end {
  right: 1px;
  border-radius: 4px 0 0 4px;
}

.rp-head-line {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 2px;
  margin-left: -1px;
  background: #fff;
  box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.6);
  pointer-events: none;
}

.rp-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 14px;
  margin-top: 4px;
}

.rp-play {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 48px;
  border: 0;
  border-radius: 50%;
  background: var(--color-primary);
  color: #000;
  cursor: pointer;
}

.rp-play:disabled {
  opacity: 0.35;
  cursor: default;
}

.rp-time {
  font: 700 18px var(--font-family);
  color: #fff;
  font-variant-numeric: tabular-nums;
}

.rp-msg {
  flex: 1 1 240px;
  margin: 0;
  padding: 24px 0;
  font-size: 14px;
  color: #a8a8bc;
}

.rp-error {
  margin: 0;
  font-size: 14px;
  color: #f87171;
}

/* Card: the links in the head, Play left of the waveform. */
.rp.card {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  align-items: center;
  gap: 8px 14px;
  padding: 10px 14px 14px;
}

.card .rp-head,
.card .rp-error {
  grid-column: 1 / -1;
}

.card .rp-title {
  color: #ddd;
}

.card .rp-controls {
  display: contents;
}

.card .rp-play {
  grid-area: 2 / 1;
  border: 1px solid #55556a;
  background: #16162c;
  color: #fff;
}

.card .rp-play:hover:not(:disabled) {
  border-color: #fff;
}

.card .rp-wave {
  grid-area: 2 / 2;
  height: 72px;
}

/* On the waveform, once it plays. */
.card .rp-time {
  grid-area: 2 / 2;
  z-index: 1;
  place-self: end start;
  margin: 0 0 6px 6px;
  padding: 2px 6px;
  border-radius: 4px;
  background: rgba(6, 6, 15, 0.8);
  font-size: 12px;
  pointer-events: none;
}

.card .rp-msg {
  grid-column: 1 / -1;
}

/* Phone: name, facts, waveform and links each on a line of their own. */
@media (max-width: 640px) {
  .rp.card {
    gap: 8px 10px;
    padding: 14px 12px 6px;
  }

  .card .rp-head,
  .card .rp-about,
  .card .rp-about > div {
    display: contents;
  }

  /* The number (24px) sits in the column of Play (44px): the name moves next to it. */
  .card .rp-title {
    margin-left: -20px;
  }

  .card .rp-about:first-child .rp-title {
    grid-column: 1 / -1;
    margin-left: 0;
  }

  .card .rp-facts,
  .card .rp-links {
    grid-column: 1 / -1;
  }

  .card .rp-play {
    grid-row: 3;
    width: 44px;
    height: 44px;
  }

  .card .rp-wave,
  .card .rp-time {
    grid-row: 3;
  }

  .card .rp-wave {
    height: 64px;
  }

  .card .rp-links {
    grid-row: 4;
    justify-content: space-between;
    margin: 0 -4px;
  }

  .card .rp-dl {
    gap: 6px;
    padding: 0 4px;
    font-size: 12px;
    letter-spacing: 0;
  }
}

button:focus-visible,
a:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}
</style>
