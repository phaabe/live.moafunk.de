<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue';
import { onBeforeRouteLeave } from 'vue-router';
import { BaseButton } from '@shared/components';
import { playlistsApi, type TrackItem, type TrackOwner } from '../../api';
import { setLength } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import ConfirmDialog from './ConfirmDialog.vue';
import ListenButton from './ListenButton.vue';
import { stopListening } from './listen';
import { countText, sizeText } from './weekPlan';

// The tracks of a playlist, or the jingles: drop files, the table with a
// listen button and play count, and × to remove one. `sortable` (shuffle is
// off, and always for the jingles) adds numbers and handles.
const props = defineProps<{
  owner: TrackOwner;
  title: string;
  noun: 'track' | 'jingle';
  dropText: string;
  /** Tracks and seconds from the overview; a new count loads the list again. */
  size: { tracks: number; seconds: number };
  canChange: boolean;
  sortable?: boolean;
  /** No drop field: the jingles on Playlist settings are added on a playlist. */
  noUpload?: boolean;
  /** The song on the stream, when it comes from this list. */
  playing?: string | null;
  change: (run: () => Promise<unknown>, show?: () => void) => Promise<boolean>;
}>();

const FIRST = 50;
const AUDIO = '.mp3,.wav,.flac,.aac,.m4a,.ogg,.aif,.aiff,audio/*';

const tracks = ref<TrackItem[] | null>(null);
const error = ref<string | null>(null);
const all = ref(false);
const shown = computed(() => (all.value ? tracks.value : tracks.value?.slice(0, FIRST)) ?? []);

async function load() {
  try {
    tracks.value = await playlistsApi.tracks(props.owner);
    error.value = null;
  } catch (e) {
    console.error('Failed to load the tracks:', e);
    if (!tracks.value) error.value = `Could not load the ${props.noun}s.`;
  }
}
watch(() => props.size.tracks, load, { immediate: true });

// ---------- upload: one file after another ----------
interface Upload {
  file: File;
  percent: number;
}
const input = ref<HTMLInputElement | null>(null);
const dragging = ref(false);
const uploads = ref<Upload[]>([]);
const failed = ref<{ name: string; why: string }[]>([]);
let gone = false;

async function add(files: FileList | null | undefined) {
  dragging.value = false;
  if (!files?.length || !props.canChange) return;
  const running = uploads.value.length > 0;
  uploads.value.push(...[...files].map((file) => ({ file, percent: 0 })));
  if (running) return;
  while (uploads.value.length && !gone) {
    const next = uploads.value[0];
    try {
      await playlistsApi.addTrack(props.owner, next.file, (p) => (next.percent = p));
      // Only loads the overview again: the new count then loads the list.
      await props.change(async () => undefined);
    } catch (e) {
      failed.value.push({
        name: next.file.name,
        why: e instanceof Error ? e.message : 'The upload failed.',
      });
    }
    uploads.value.shift();
  }
}
function picked(e: Event) {
  const field = e.target as HTMLInputElement;
  void add(field.files);
  field.value = '';
}

const LEAVE = 'Files are still uploading. Leave this page and stop the upload?';
onBeforeRouteLeave(() => !uploads.value.length || window.confirm(LEAVE));
function beforeUnload(e: BeforeUnloadEvent) {
  if (!uploads.value.length) return;
  e.preventDefault();
  e.returnValue = '';
}
window.addEventListener('beforeunload', beforeUnload);

// ---------- remove ----------
const removing = ref<TrackItem | null>(null);
const busy = ref(false);

async function remove(track: TrackItem) {
  busy.value = true;
  const ok = await props.change(() => playlistsApi.removeTrack(props.owner, track.id));
  busy.value = false;
  if (!ok) return;
  removing.value = null;
  tracks.value = tracks.value?.filter((t) => t.id !== track.id) ?? null;
}

// ---------- order ----------
const rows = ref<HTMLElement | null>(null);
const moving = ref<number | null>(null);
let moved = false;
let saveTimer: ReturnType<typeof setTimeout> | undefined;

function move(id: number, to: number) {
  const list = tracks.value;
  if (!list || to < 0 || to >= shown.value.length) return;
  const from = list.findIndex((t) => t.id === id);
  if (from < 0 || from === to) return;
  list.splice(to, 0, ...list.splice(from, 1));
  moved = true;
}
/** Saved a moment later, so a few arrow keys are one request. */
function saveOrder(wait = 0) {
  if (!moved) return;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(sendOrder, wait);
}
async function sendOrder() {
  saveTimer = undefined;
  moved = false;
  const { owner } = props;
  const ids = tracks.value?.map((t) => t.id) ?? [];
  if (!(await props.change(() => playlistsApi.setOrder(owner, ids)))) await load();
}

function grab(id: number) {
  if (!props.canChange) return;
  moving.value = id;
  // On the window: moving the row in the page ends a pointer capture.
  window.addEventListener('pointermove', drag);
  window.addEventListener('pointerup', letGo);
  window.addEventListener('pointercancel', letGo);
}
function drag(e: PointerEvent) {
  if (moving.value === null) return;
  const to = [...(rows.value?.children ?? [])].findIndex((row) => {
    const box = row.getBoundingClientRect();
    return e.clientY >= box.top && e.clientY < box.bottom;
  });
  move(moving.value, to);
}
function letGo() {
  moving.value = null;
  window.removeEventListener('pointermove', drag);
  window.removeEventListener('pointerup', letGo);
  window.removeEventListener('pointercancel', letGo);
  saveOrder();
}
async function step(e: KeyboardEvent, id: number, index: number, by: number) {
  if (!props.canChange) return;
  const handle = e.currentTarget as HTMLElement;
  move(id, index + by);
  saveOrder(800);
  await nextTick();
  handle.focus();
}

onUnmounted(() => {
  gone = true;
  stopListening();
  window.removeEventListener('beforeunload', beforeUnload);
  letGo();
  if (saveTimer) {
    clearTimeout(saveTimer);
    void sendOrder();
  }
});
</script>

<template>
  <section class="board-card" data-tour="pl-tracks">
    <div class="board-card-head">
      <h2 class="board-card-title">
        <BoardIcon :name="noun === 'jingle' ? 'jingle' : 'music'" :size="16" />{{ title }}
      </h2>
      <span class="head-text">{{ sizeText(size.tracks, size.seconds, noun) }}</span>
    </div>

    <div
      v-if="!noUpload"
      :class="['drop', { over: dragging }]"
      data-tour="pl-drop"
      @dragover.prevent="dragging = canChange"
      @dragleave="dragging = false"
      @drop.prevent="add($event.dataTransfer?.files)"
    >
      <BoardIcon name="upload" :size="20" />
      <span>{{ dropText }}</span>
      <BaseButton variant="secondary" :disabled="!canChange" @click="input?.click()"
        >Pick files</BaseButton
      >
      <input ref="input" type="file" multiple hidden :accept="AUDIO" @change="picked" />
    </div>

    <div v-if="uploads.length || failed.length" class="uploads">
      <div v-for="(u, i) in uploads" :key="i" class="upload">
        <span class="file">{{ u.file.name }}</span>
        <div
          role="progressbar"
          :aria-label="`Upload of ${u.file.name}`"
          aria-valuemin="0"
          aria-valuemax="100"
          :aria-valuenow="u.percent"
        >
          <i :style="{ width: `${u.percent}%` }"></i>
        </div>
        <span class="percent">{{ i ? 'waits' : `${u.percent} %` }}</span>
      </div>
      <div v-for="(f, i) in failed" :key="`f${i}`" class="failed" role="alert">
        <span
          ><b v-if="!f.why.includes(f.name)">{{ f.name }}: </b>{{ f.why }}</span
        >
        <button
          type="button"
          class="pl-icon-button"
          aria-label="Close this message"
          @click="failed.splice(i, 1)"
        >
          <BoardIcon name="close" />
        </button>
      </div>
    </div>

    <p v-if="error" class="field-error load-error" role="alert">{{ error }}</p>
    <div v-else-if="tracks && !tracks.length" class="none">
      <p>No {{ noun }}s yet</p>
      <p><slot name="empty" /></p>
    </div>
    <table v-else-if="tracks">
      <thead>
        <tr>
          <th scope="col">{{ noun === 'jingle' ? 'Jingle' : 'Track' }}</th>
          <th scope="col" class="by">Added by</th>
          <th
            scope="col"
            class="plays"
            :title="`How often it played${noun === 'track' ? ' in this playlist' : ''}`"
          >
            Played
          </th>
          <th scope="col" class="length">Length</th>
          <th scope="col" class="last">Remove</th>
        </tr>
      </thead>
      <tbody ref="rows">
        <tr
          v-for="(t, i) in shown"
          :key="t.id"
          :class="{ now: playing && t.song_id === playing, moving: moving === t.id }"
        >
          <th scope="row">
            <div class="track">
              <template v-if="sortable">
                <button
                  type="button"
                  class="grip"
                  :aria-label="`Move ${t.title}`"
                  :disabled="!canChange"
                  @pointerdown.prevent="grab(t.id)"
                  @keydown.up.prevent="step($event, t.id, i, -1)"
                  @keydown.down.prevent="step($event, t.id, i, 1)"
                >
                  <BoardIcon name="grip" />
                </button>
                <span class="number">{{ i + 1 }}</span>
              </template>
              <ListenButton :track="t" class="listen" />
              <div class="track-text">
                <span class="track-title"
                  >{{ t.title
                  }}<span v-if="playing && t.song_id === playing" class="pl-tag playing"
                    >Playing<span class="tag-now"> now</span></span
                  ></span
                >
                <span v-if="t.artist" class="artist">{{ t.artist }}</span>
                <span class="played">Played {{ t.plays }}×</span>
              </div>
            </div>
          </th>
          <td class="by">{{ t.added_by }}</td>
          <td class="plays">{{ t.plays }}</td>
          <td class="length">{{ setLength(t.length) }}</td>
          <td class="last">
            <button
              v-if="t.can_remove"
              type="button"
              class="pl-icon-button"
              :aria-label="`Remove ${t.title}`"
              :disabled="!canChange"
              @click="removing = t"
            >
              <BoardIcon name="close" />
            </button>
          </td>
        </tr>
      </tbody>
    </table>
    <p v-if="$slots.foot && tracks?.length" class="foot"><slot name="foot" /></p>
    <div v-if="tracks && shown.length < tracks.length" class="more">
      <BaseButton variant="secondary" class="block" @click="all = true"
        >Show all {{ countText(tracks.length, noun) }}</BaseButton
      >
    </div>

    <ConfirmDialog
      v-if="removing"
      :title="`Remove ${noun}?`"
      action="Remove"
      :busy="busy"
      @close="removing = null"
      @confirm="remove(removing)"
    >
      <b>{{ removing.title }}</b>
      {{
        noun === 'jingle'
          ? 'no longer plays and the file is deleted.'
          : 'leaves this playlist and the file is deleted.'
      }}
    </ConfirmDialog>
  </section>
</template>

<style scoped>
.board-card-title svg {
  color: #b7a3ff;
}

.head-text {
  color: #a8a8bc;
  font-size: 13px;
}

.drop {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 14px;
  margin: 16px;
  padding: 12px 16px;
  border: 1.5px dashed #7ea2ff;
  border-radius: var(--radius-lg);
  background: rgba(126, 162, 255, 0.05);
  color: #c8c8d4;
  font-size: 15px;
}

.drop.over {
  background: rgba(126, 162, 255, 0.18);
}

.drop > svg {
  flex: none;
  color: #7ea2ff;
}

.drop > span {
  flex: 1 1 200px;
}

.uploads {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin: 0 16px 16px;
  font-size: var(--font-size-sm);
}

.upload {
  display: flex;
  align-items: center;
  gap: 12px;
}

.file {
  flex: 0 1 180px;
  min-width: 0;
  overflow-wrap: anywhere;
  color: #e4e4ee;
  font-weight: 600;
}

.upload > [role='progressbar'] {
  flex: 1;
  height: 6px;
  overflow: hidden;
  border-radius: 3px;
  background: #1a1a2e;
}

.upload i {
  display: block;
  height: 100%;
  background: var(--color-waiting);
}

.percent {
  width: 52px;
  color: var(--color-waiting-text);
  font: 700 13px var(--font-family);
  text-align: right;
}

.failed {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 4px 4px 4px 12px;
  border: 1px solid var(--color-error);
  border-radius: var(--radius-lg);
  background: rgba(239, 68, 68, 0.12);
  color: #ffb3ab;
}

.failed > span {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.load-error {
  padding: 0 16px 16px;
}

.none {
  padding: 20px 16px 28px;
  border-top: 1px solid #2a2a42;
  text-align: center;
}

.none p {
  margin: 0;
  color: #a8a8bc;
  font-size: var(--font-size-sm);
}

.none p:first-child {
  margin-bottom: 6px;
  color: #dcdce6;
  font: 700 18px var(--font-family);
}

table {
  width: 100%;
  border-top: 1px solid #2a2a42;
  border-spacing: 0;
  font-size: 15px;
}

th,
td {
  padding: 6px 16px;
  border-bottom: 1px solid #1e1e34;
  font-weight: 400;
  text-align: left;
}

thead th {
  padding: 10px 16px;
  border-bottom-color: #2a2a42;
  color: #a8a8bc;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  white-space: nowrap;
}

tbody tr:last-child > * {
  border-bottom: 0;
}

tr.now > * {
  background: #17123a;
}

tr.moving > * {
  background: #1d1d36;
}

.by {
  width: 18%;
  color: #c8c8d4;
}

.plays {
  width: 60px;
  padding-right: 0;
  color: #d0d0dc;
  text-align: right;
}

td.plays {
  font: 700 14px var(--font-family);
}

.played {
  display: none;
  color: #a0a0b4;
  font-size: 13px;
  white-space: nowrap;
}

.listen {
  margin-left: -12px;
}

.grip + .number + .listen {
  margin-left: -4px;
}

.length {
  width: 14%;
  color: #d0d0dc;
  text-align: right;
}

td.length {
  font: 700 14px var(--font-family);
}

.last {
  width: 60px;
  height: 56px;
  padding-left: 0;
  text-align: right;
}

thead .last {
  height: auto;
}

.track {
  display: flex;
  align-items: center;
  gap: 8px;
}

.grip {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 44px;
  margin-left: -8px;
  padding: 0;
  border: 0;
  background: none;
  color: #a8a8bc;
  cursor: grab;
  touch-action: none;
}

.number {
  flex: none;
  min-width: 20px;
  color: #a0a0b4;
  font: 700 13px var(--font-family);
}

.track-text {
  min-width: 0;
}

.track-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  overflow-wrap: anywhere;
  color: #fff;
  font-weight: 700;
}

.artist {
  display: block;
  color: #a0a0b4;
  font-size: var(--font-size-sm);
}

.foot {
  margin: 0;
  padding: 12px 16px;
  border-top: 1px solid #1e1e34;
  color: #b0b0c4;
  font-size: var(--font-size-sm);
}

.more {
  padding: 12px 16px;
  border-top: 1px solid #1e1e34;
}

@media (max-width: 640px) {
  .by,
  .plays {
    display: none;
  }

  .played {
    display: block;
  }

  .number {
    display: none;
  }

  .tag-now {
    display: none;
  }

  .track {
    gap: 4px;
  }

  th,
  td {
    padding-right: 8px;
    padding-left: 8px;
  }

  th[scope='row'] {
    padding-left: 12px;
  }
}

/* The column names need more room than a 320 px phone has; screen readers keep them. */
@media (max-width: 360px) {
  thead {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }

  .played {
    white-space: normal;
  }
}
</style>
